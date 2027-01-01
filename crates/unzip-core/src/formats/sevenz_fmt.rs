//! 7Z 适配器：使用 sevenz-rust2（Apache-2.0，纯 Rust，支持 AES-256 解密）。

use std::collections::{HashMap, HashSet};
use std::path::Path;

use sevenz_rust2::{ArchiveReader, Error as SzError, Password};

use super::{
    corrupt, EntryInfo, ExtractOptions, ExtractSink, ExtractSummary, Progress, ProgressCallback,
    VerifySummary,
};
use crate::error::UnzipError;

fn map_err(e: SzError) -> UnzipError {
    match e {
        SzError::PasswordRequired => UnzipError::PasswordRequired,
        SzError::MaybeBadPassword(_) => UnzipError::WrongPassword,
        SzError::Io(io, _) => UnzipError::Io(io),
        SzError::FileOpen(io, _) => UnzipError::Io(io),
        SzError::BadSignature(_) => UnzipError::Corrupt("不是有效的 7Z 文件".to_string()),
        SzError::UnsupportedCompressionMethod(m) => {
            UnzipError::Other(format!("不支持的 7Z 压缩算法：{m}"))
        }
        SzError::ChecksumVerificationFailed | SzError::NextHeaderCrcMismatch => {
            UnzipError::ChecksumMismatch("7Z 数据校验失败，压缩包可能已损坏".to_string())
        }
        other => corrupt(other),
    }
}

fn open(path: &Path, password: Option<&str>) -> Result<ArchiveReader<std::fs::File>, UnzipError> {
    let pw = Password::new(password.unwrap_or(""));
    ArchiveReader::open(path, pw).map_err(map_err)
}

pub fn list(path: &Path, password: Option<&str>) -> Result<Vec<EntryInfo>, UnzipError> {
    let reader = open(path, password)?;
    let archive = reader.archive();
    let mut out = Vec::with_capacity(archive.files.len());
    for (i, f) in archive.files.iter().enumerate() {
        out.push(EntryInfo {
            index: i,
            name: f.name.replace('\\', "/"),
            size: f.size,
            size_known: true,
            compressed_size: Some(f.compressed_size),
            modified: if f.has_last_modified_date {
                crate::timeutil::from_filetime(u64::from(f.last_modified_date))
                    .and_then(crate::timeutil::unix_seconds)
            } else {
                None
            },
            crc32: if f.has_crc { Some(f.crc as u32) } else { None },
            // sevenz-rust2 按文件夹记录编码器，不逐条暴露压缩方式；详细信息里显示“—”
            method: None,
            is_dir: f.is_directory,
            encrypted: archive.is_file_encrypted(i),
            note: None,
        });
    }
    Ok(out)
}

/// 单个条目的元数据（用于按名字定位，因为 for_each_entries 的回调不携带索引，
/// 且回调只遍历有数据的条目，目录可能不在其中）。
struct Meta {
    encrypted: bool,
    is_dir: bool,
}

pub fn extract(
    path: &Path,
    opts: &ExtractOptions,
    progress: ProgressCallback,
) -> Result<ExtractSummary, UnzipError> {
    let mut reader = open(path, opts.password)?;

    // 用元数据算好进度总量，并建立“名字 → 元数据”映射。
    let mut metas: HashMap<String, Meta> = HashMap::new();
    let mut selected_names: Option<HashSet<String>> = opts.selected.map(|_| HashSet::new());
    let (mut files_total, mut bytes_total) = (0usize, 0u64);
    let mut any_encrypted = false;
    {
        let archive = reader.archive();
        for (i, f) in archive.files.iter().enumerate() {
            let encrypted = archive.is_file_encrypted(i);
            any_encrypted |= encrypted;
            let chosen = opts.selected.is_none_or(|sel| sel.contains(&i));
            if chosen {
                if let Some(set) = selected_names.as_mut() {
                    set.insert(f.name.clone());
                }
                if !f.is_directory {
                    files_total += 1;
                    bytes_total += f.size;
                }
            }
            metas.insert(
                f.name.clone(),
                Meta {
                    encrypted,
                    is_dir: f.is_directory,
                },
            );
        }
    }

    let mut sink = ExtractSink::new(opts.dest, opts.overwrite, opts.conflict_resolver);
    let mut p = Progress {
        files_done: 0,
        files_total,
        current_name: String::new(),
        bytes_done: 0,
        bytes_total,
    };
    let mut abort_err: Option<UnzipError> = None;

    let result = reader.for_each_entries(|entry, data| {
        if let Some(set) = &selected_names {
            if !set.contains(&entry.name) {
                return Ok(true);
            }
        }
        if !progress(&p) {
            abort_err = Some(UnzipError::Cancelled);
            return Err(SzError::Other("cancelled".into()));
        }
        p.current_name = entry.name.clone();
        let meta = metas.get(&entry.name);
        let encrypted = meta.map(|m| m.encrypted).unwrap_or(false);

        if entry.is_directory || meta.map(|m| m.is_dir).unwrap_or(false) {
            if let Err(e) = sink.create_dir(&entry.name) {
                abort_err = Some(e);
                return Err(SzError::Other("abort".into()));
            }
            return Ok(true);
        }
        if !entry.has_stream {
            return Ok(true);
        }
        if encrypted && opts.password.is_none() {
            abort_err = Some(UnzipError::PasswordRequired);
            return Err(SzError::Other("abort".into()));
        }
        let mtime = if entry.has_last_modified_date {
            crate::timeutil::from_filetime(u64::from(entry.last_modified_date))
        } else {
            None
        };
        match sink.write_file_with_mtime(&entry.name, data, progress, &mut p, mtime) {
            Ok(_) => {
                p.files_done += 1;
                progress(&p);
                Ok(true)
            }
            Err(e) => {
                // 加密条目在密码错误时，sevenz-rust2 常表现为读取/校验失败（IO 错误）
                let mapped = match (&e, encrypted, opts.password) {
                    (UnzipError::Io(_), true, Some(_)) => UnzipError::WrongPassword,
                    (UnzipError::Io(_), true, None) => UnzipError::PasswordRequired,
                    _ => e,
                };
                abort_err = Some(mapped);
                Err(SzError::Other("abort".into()))
            }
        }
    });

    if let Some(e) = abort_err {
        return Err(e);
    }
    match result {
        Ok(()) => Ok(sink.into_summary()),
        Err(e) => {
            // 密码错误时，7z 解码层也可能在进入回调前就报错
            if any_encrypted {
                if let SzError::Io(_, _) = &e {
                    return Err(if opts.password.is_some() {
                        UnzipError::WrongPassword
                    } else {
                        UnzipError::PasswordRequired
                    });
                }
            }
            Err(map_err(e))
        }
    }
}

/// 只校验 7Z：顺序读取每个条目的数据并校验 CRC，不写出任何文件。
pub fn verify(
    path: &Path,
    password: Option<&str>,
    progress: ProgressCallback,
) -> Result<VerifySummary, UnzipError> {
    let mut reader = open(path, password)?;
    let mut encrypted_names: HashSet<String> = HashSet::new();
    let (mut files_total, mut bytes_total, mut any_encrypted) = (0usize, 0u64, false);
    {
        let archive = reader.archive();
        for (i, f) in archive.files.iter().enumerate() {
            if f.is_directory {
                continue;
            }
            files_total += 1;
            bytes_total = bytes_total.saturating_add(f.size);
            if archive.is_file_encrypted(i) {
                any_encrypted = true;
                encrypted_names.insert(f.name.clone());
            }
        }
    }

    let mut p = Progress {
        files_done: 0,
        files_total,
        current_name: String::new(),
        bytes_done: 0,
        bytes_total,
    };
    let mut abort_err: Option<UnzipError> = None;

    let result = reader.for_each_entries(|entry, data| {
        if !progress(&p) {
            abort_err = Some(UnzipError::Cancelled);
            return Err(SzError::Other("abort".into()));
        }
        if entry.is_directory {
            return Ok(true);
        }
        p.current_name = entry.name.clone();
        if !entry.has_stream {
            p.files_done += 1;
            progress(&p);
            return Ok(true);
        }
        let encrypted = encrypted_names.contains(&entry.name);
        if encrypted && password.is_none() {
            abort_err = Some(UnzipError::PasswordRequired);
            return Err(SzError::Other("abort".into()));
        }
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = match data.read(&mut buf) {
                Ok(n) => n,
                Err(e) => {
                    let mapped = if encrypted {
                        if password.is_some() {
                            UnzipError::WrongPassword
                        } else {
                            UnzipError::PasswordRequired
                        }
                    } else if matches!(
                        e.kind(),
                        std::io::ErrorKind::InvalidData
                            | std::io::ErrorKind::UnexpectedEof
                            | std::io::ErrorKind::Other
                    ) {
                        corrupt(format!(
                            "7Z 数据校验失败，文件「{}」可能已损坏",
                            entry.name
                        ))
                    } else {
                        UnzipError::Io(e)
                    };
                    abort_err = Some(mapped);
                    return Err(SzError::Other("abort".into()));
                }
            };
            if n == 0 {
                break;
            }
            p.bytes_done = p.bytes_done.saturating_add(n as u64);
            if !progress(&p) {
                abort_err = Some(UnzipError::Cancelled);
                return Err(SzError::Other("abort".into()));
            }
        }
        p.files_done += 1;
        progress(&p);
        Ok(true)
    });

    if let Some(e) = abort_err {
        return Err(e);
    }
    match result {
        Ok(()) => Ok(VerifySummary {
            files_checked: p.files_done,
            bytes_checked: p.bytes_done,
        }),
        Err(e) => {
            if any_encrypted {
                if let SzError::Io(_, _) = &e {
                    return Err(if password.is_some() {
                        UnzipError::WrongPassword
                    } else {
                        UnzipError::PasswordRequired
                    });
                }
            }
            Err(map_err(e))
        }
    }
}
