//! RAR 适配器：使用 rar-reader（BSD-2-Clause，纯 Rust，移植自 libarchive 的 RAR4/RAR5 读取器）。
//!
//! 能力边界（libarchive 本身如此）：
//! - 支持 RAR 1.5~4.x、RAR 5 的普通解压（含多卷、固实、过滤器、校验和）；
//! - 加密的 RAR（数据加密或文件名加密）只能识别并提示，不能解密——交给可选的 UnRAR 外置模块。

use std::io::Write;
use std::path::Path;

use rar_reader::{Archive, Error as RarError, Limits};

use super::{
    corrupt, EntryInfo, ExtractOptions, ExtractSink, ExtractSummary, Progress, ProgressCallback,
    VerifySummary,
};
use crate::error::UnzipError;

fn map_err(e: RarError) -> UnzipError {
    match e {
        RarError::Io(io) | RarError::Output(io) => UnzipError::Io(io),
        RarError::NotRar => UnzipError::Corrupt("不是有效的 RAR 文件".to_string()),
        RarError::Corrupt(d) => UnzipError::Corrupt(format!("RAR 数据损坏：{d}")),
        RarError::Truncated => UnzipError::Truncated("RAR 文件不完整".to_string()),
        RarError::ChecksumMismatch => {
            UnzipError::ChecksumMismatch("RAR 文件校验和不匹配".to_string())
        }
        RarError::Unsupported(u) => match u {
            rar_reader::Unsupported::EncryptedData | rar_reader::Unsupported::EncryptedHeaders => {
                UnzipError::RarEncrypted
            }
            other => UnzipError::Other(format!("该 RAR 使用了暂不支持的特性：{other:?}")),
        },
        RarError::Limit(_) => UnzipError::Other("RAR 超出安全限制（可能已损坏或异常）".to_string()),
        RarError::MissingVolume(n) => UnzipError::MissingVolume(format!("RAR 第 {n} 卷")),
        RarError::WrongVolume { expected, found } => UnzipError::Other(format!(
            "RAR 分卷顺序不对：需要第 {expected} 卷，实际是第 {found} 卷"
        )),
        RarError::NotFirstVolume => {
            UnzipError::Other("请选择第一卷（.part1.rar）再解压".to_string())
        }
        RarError::NoSuchEntry(i) => UnzipError::Other(format!("RAR 条目不存在：{i}")),
        RarError::NotAFile => UnzipError::Other("该目录或链接条目没有数据".to_string()),
        other => corrupt(format!("{other}")),
    }
}

fn rar_method_label(m: rar_reader::Method) -> String {
    match m {
        rar_reader::Method::Store => "存储".to_string(),
        rar_reader::Method::Fastest => "最快".to_string(),
        rar_reader::Method::Fast => "较快".to_string(),
        rar_reader::Method::Normal => "标准".to_string(),
        rar_reader::Method::Good => "较好".to_string(),
        rar_reader::Method::Best => "最好".to_string(),
        rar_reader::Method::Unknown(n) => format!("方法 {n}"),
        _ => "其他".to_string(),
    }
}

pub fn list(path: &Path) -> Result<Vec<EntryInfo>, UnzipError> {
    let archive = Archive::open_path(path, Limits::default()).map_err(map_err)?;
    let mut out = Vec::with_capacity(archive.entries().len());
    for (i, e) in archive.entries().iter().enumerate() {
        let mut notes: Vec<&str> = Vec::new();
        if e.is_link() {
            notes.push("链接条目（解压时跳过）");
        }
        if e.solid {
            notes.push("固实压缩");
        }
        let note = if notes.is_empty() {
            None
        } else {
            Some(notes.join(" · "))
        };
        let crc32 = match e.checksum {
            Some(rar_reader::Checksum::Crc32(v)) => Some(v),
            _ => None,
        };
        out.push(EntryInfo {
            index: i,
            name: e.name.replace('\\', "/"),
            size: e.size,
            size_known: true,
            compressed_size: Some(e.packed_size),
            modified: e
                .modified
                .and_then(rar_mtime)
                .and_then(crate::timeutil::unix_seconds),
            crc32,
            method: Some(rar_method_label(e.method)),
            is_dir: e.is_dir(),
            encrypted: e.encrypted,
            note,
        });
    }
    Ok(out)
}

/// 把写入包装成可中断、可报进度的 Writer，供 rar-reader 一次性写出条目内容。
struct ProgressWriter<'a> {
    file: &'a mut std::fs::File,
    p: &'a mut Progress,
    progress: &'a mut dyn FnMut(&Progress) -> bool,
    cancelled: bool,
}

impl Write for ProgressWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.file.write_all(buf)?;
        self.p.bytes_done += buf.len() as u64;
        if !(self.progress)(self.p) {
            self.cancelled = true;
            return Err(std::io::Error::other("cancelled"));
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// RAR 条目记录的修改时间：RAR5 为 UTC，RAR4 为打包机器的本地时间（按本机时区换算）。
fn rar_mtime(dt: rar_reader::DateTime) -> Option<std::time::SystemTime> {
    use crate::timeutil;
    if dt.utc {
        timeutil::from_unix(dt.unix_seconds(), dt.nanosecond)
    } else {
        timeutil::from_local_civil(dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second)
    }
}

pub fn extract(
    path: &Path,
    opts: &ExtractOptions,
    progress: ProgressCallback,
) -> Result<ExtractSummary, UnzipError> {
    let mut archive = Archive::open_path(path, Limits::default()).map_err(map_err)?;

    let files_total = archive
        .entries()
        .iter()
        .enumerate()
        .filter(|(i, e)| e.is_file() && opts.selected.is_none_or(|sel| sel.contains(i)))
        .count();
    let bytes_total: u64 = archive
        .entries()
        .iter()
        .enumerate()
        .filter(|(i, e)| e.is_file() && opts.selected.is_none_or(|sel| sel.contains(i)))
        .map(|(_, e)| e.size)
        .sum();

    let mut sink = ExtractSink::new(opts.dest, opts.overwrite, opts.conflict_resolver);
    let mut p = Progress {
        files_done: 0,
        files_total,
        current_name: String::new(),
        bytes_done: 0,
        bytes_total,
    };

    for i in 0..archive.entries().len() {
        if let Some(sel) = opts.selected {
            if !sel.contains(&i) {
                continue;
            }
        }
        let entry = &archive.entries()[i];
        if !progress(&p) {
            return Err(UnzipError::Cancelled);
        }
        p.current_name = entry.name.clone();

        if entry.is_dir() {
            sink.create_dir(&entry.name)?;
            continue;
        }
        if entry.is_link() {
            sink.skip();
            continue;
        }
        if entry.encrypted {
            return Err(UnzipError::RarEncrypted);
        }
        let mtime = entry.modified.and_then(rar_mtime);
        let Some(mut out) = sink.open_target_with_mtime(&entry.name, mtime)? else {
            continue;
        };
        let mut writer = ProgressWriter {
            file: &mut out,
            p: &mut p,
            progress,
            cancelled: false,
        };
        let res = archive.extract(i, &mut writer);
        let cancelled = writer.cancelled;
        if cancelled {
            drop(out);
            return Err(UnzipError::Cancelled);
        }
        match res {
            Ok(bytes) => {
                if let Some(t) = mtime {
                    let _ = out.set_modified(t);
                }
                drop(out);
                sink.finish_file(bytes)?;
                p.files_done += 1;
                progress(&p);
            }
            Err(e) => {
                drop(out);
                return Err(map_err(e));
            }
        }
    }

    Ok(sink.into_summary())
}

/// 校验 RAR 时丢弃解压数据的 Writer：只统计进度并支持取消。
struct VerifyWriter<'a> {
    p: &'a mut Progress,
    progress: &'a mut dyn FnMut(&Progress) -> bool,
    cancelled: bool,
}

impl Write for VerifyWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.p.bytes_done = self.p.bytes_done.saturating_add(buf.len() as u64);
        if !(self.progress)(self.p) {
            self.cancelled = true;
            return Err(std::io::Error::other("cancelled"));
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// 只校验 RAR：逐个条目解压读取并检查校验和，不写出任何文件。
pub fn verify(path: &Path, progress: ProgressCallback) -> Result<VerifySummary, UnzipError> {
    let mut archive = Archive::open_path(path, Limits::default()).map_err(map_err)?;
    let files_total = archive.entries().iter().filter(|e| e.is_file()).count();
    let bytes_total = archive
        .entries()
        .iter()
        .filter(|e| e.is_file())
        .map(|e| e.size)
        .sum();
    let mut p = Progress {
        files_done: 0,
        files_total,
        current_name: String::new(),
        bytes_done: 0,
        bytes_total,
    };

    for i in 0..archive.entries().len() {
        let entry = &archive.entries()[i];
        if !progress(&p) {
            return Err(UnzipError::Cancelled);
        }
        p.current_name = entry.name.clone();
        if entry.is_dir() || entry.is_link() {
            continue;
        }
        if entry.encrypted {
            return Err(UnzipError::RarEncrypted);
        }
        let mut writer = VerifyWriter {
            p: &mut p,
            progress,
            cancelled: false,
        };
        let res = archive.extract(i, &mut writer);
        let cancelled = writer.cancelled;
        if cancelled {
            return Err(UnzipError::Cancelled);
        }
        match res {
            Ok(_) => {
                p.files_done += 1;
                progress(&p);
            }
            Err(e) => {
                let name = p.current_name.clone();
                return Err(match map_err(e) {
                    UnzipError::Corrupt(d) => UnzipError::Corrupt(format!(
                        "RAR 数据校验失败，文件「{name}」可能已损坏：{d}"
                    )),
                    other => other,
                });
            }
        }
    }

    Ok(VerifySummary {
        files_checked: p.files_done,
        bytes_checked: p.bytes_done,
    })
}
