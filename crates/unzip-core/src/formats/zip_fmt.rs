//! ZIP 适配器：使用 `zip` crate（MIT）。
//! - 支持 ZipCrypto 与 AES-256 解密；
//! - 文件名自动识别 UTF-8 / GBK。

use std::fs::File;
use std::io::Read;
use std::path::Path;

use zip::result::ZipError;
use zip::{ZipArchive, ZipReadOptions};

use super::{
    corrupt, EntryInfo, ExtractOptions, ExtractSink, ExtractSummary, Progress, ProgressCallback,
    VerifySummary,
};
use crate::encoding::{decode_zip_name_with, NameEncoding};
use crate::error::UnzipError;

fn map_zip_err(e: ZipError) -> UnzipError {
    match e {
        ZipError::InvalidPassword => UnzipError::WrongPassword,
        ZipError::UnsupportedArchive(msg) if msg == ZipError::PASSWORD_REQUIRED => {
            UnzipError::PasswordRequired
        }
        ZipError::Io(io) => UnzipError::Io(io),
        // 面向普通用户的坏包/截断包统一用中文，不把 zip 库的英文内部信息直接露在界面上；
        // 分卷主文件缺少 .z01/.z02 时保留原始标记，交给 refine_split_err 给出缺卷提示
        ZipError::InvalidArchive(msg) if msg.contains("Multi-disk") => corrupt(msg),
        ZipError::InvalidArchive(msg) if msg.contains("Truncated") || msg.contains("truncated") => {
            UnzipError::Truncated(msg.to_string())
        }
        ZipError::InvalidArchive(msg) if msg.contains("CRC") || msg.contains("checksum") => {
            UnzipError::ChecksumMismatch(msg.to_string())
        }
        ZipError::InvalidArchive(_) => {
            UnzipError::Corrupt("不是有效的 ZIP 压缩包，文件可能已损坏或被截断".to_string())
        }
        ZipError::CompressionMethodNotSupported(_) => corrupt("ZIP 使用了暂不支持的压缩方式"),
        other => corrupt(other),
    }
}

fn entry_name(raw: &[u8], forced: Option<NameEncoding>) -> (String, Option<String>) {
    let (name, enc) = decode_zip_name_with(raw, forced);
    let name = name.replace('\\', "/");
    let note = match (forced, enc) {
        (Some(NameEncoding::Gbk), _) => Some("文件名按 GBK 解码（手动）".to_string()),
        (Some(NameEncoding::Utf8), _) => Some("文件名按 UTF-8 解码（手动）".to_string()),
        (Some(NameEncoding::Raw), _) => Some("文件名按原始字节显示（手动）".to_string()),
        (_, NameEncoding::Gbk) => Some("文件名按 GBK 解码".to_string()),
        (_, NameEncoding::Raw) => Some("文件名编码无法识别".to_string()),
        (_, NameEncoding::Utf8) => None,
    };
    (name, note)
}

fn refine_split_err(path: &Path, e: UnzipError) -> UnzipError {
    let detail = match &e {
        UnzipError::Corrupt(m) | UnzipError::Other(m) => m,
        _ => return e,
    };
    if detail.contains("Multi-disk") {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        return UnzipError::MissingVolume(format!(
            "「{name}」是分卷压缩包的主文件，但缺少配套的 .z01/.z02 分卷；请把所有分卷放在同一文件夹后再打开"
        ));
    }
    e
}

fn zip_entry_modified(entry: &zip::read::ZipFileEntry<'_>) -> Option<i64> {
    let dt = entry.last_modified()?;
    let t = crate::timeutil::from_local_civil(
        dt.year() as i32,
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second(),
    )?;
    crate::timeutil::unix_seconds(t)
}

fn zip_method_label(m: zip::CompressionMethod) -> String {
    let name = match m {
        zip::CompressionMethod::Stored => "存储",
        zip::CompressionMethod::Deflated => "Deflate",
        zip::CompressionMethod::Deflate64 => "Deflate64",
        zip::CompressionMethod::Bzip2 => "BZIP2",
        zip::CompressionMethod::Aes => "AES",
        zip::CompressionMethod::Zstd => "ZSTD",
        zip::CompressionMethod::Lzma => "LZMA",
        zip::CompressionMethod::Xz => "XZ",
        zip::CompressionMethod::Ppmd => "PPMd",
        _ => return format!("{m:?}"),
    };
    name.to_string()
}

pub fn list(
    path: &Path,
    name_encoding: Option<NameEncoding>,
) -> Result<Vec<EntryInfo>, UnzipError> {
    let file = File::open(path)?;
    let zip = ZipArchive::new(file)
        .map_err(map_zip_err)
        .map_err(|e| refine_split_err(path, e))?;
    let mut out = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        let entry = zip.by_index_data(i).map_err(map_zip_err)?;
        let (name, note) = entry_name(entry.name_raw(), name_encoding);
        out.push(EntryInfo {
            index: i,
            name,
            size: entry.size(),
            size_known: true,
            compressed_size: Some(entry.compressed_size()),
            modified: zip_entry_modified(&entry),
            crc32: Some(entry.crc32()),
            method: Some(zip_method_label(entry.compression())),
            is_dir: entry.is_dir(),
            encrypted: entry.encrypted(),
            note,
        });
    }
    Ok(out)
}

/// 读取 ZIP 条目的修改时间。优先级：扩展时间戳（UTC 秒）> NTFS 时间（FILETIME）> DOS 本地时间。
/// 劣质压缩包里的 0 或越界时间返回 `None`，此时保持解压时的当前时间。
fn zip_mtime<R: std::io::Read>(entry: &zip::read::ZipFile<'_, R>) -> Option<std::time::SystemTime> {
    use crate::timeutil;
    use zip::extra_fields::ExtraField;

    let mut ext_secs: Option<u32> = None;
    let mut ntfs_ft: Option<u64> = None;
    for field in entry.extra_data_fields() {
        match field {
            ExtraField::ExtendedTimestamp(ts) if ext_secs.is_none() => {
                ext_secs = ts.mod_time();
            }
            ExtraField::Ntfs(ntfs) if ntfs_ft.is_none() => {
                ntfs_ft = Some(ntfs.mtime());
            }
            _ => {}
        }
    }
    if let Some(t) = ext_secs.and_then(|s| timeutil::from_unix(s as i64, 0)) {
        return Some(t);
    }
    if let Some(t) = ntfs_ft.and_then(timeutil::from_filetime) {
        return Some(t);
    }
    // 没有额外时间字段（或无效）时退回 DOS 时间；DOS 时间按本机时区解释
    entry.last_modified().and_then(|dt| {
        timeutil::from_local_civil(
            dt.year() as i32,
            dt.month(),
            dt.day(),
            dt.hour(),
            dt.minute(),
            dt.second(),
        )
    })
}

pub fn extract(
    path: &Path,
    opts: &ExtractOptions,
    progress: ProgressCallback,
) -> Result<ExtractSummary, UnzipError> {
    let file = File::open(path)?;
    let mut zip = ZipArchive::new(file)
        .map_err(map_zip_err)
        .map_err(|e| refine_split_err(path, e))?;
    let total = zip.len();

    // 先收集要处理的条目（序号 → 名字 → 是否目录），文件总数用于进度条。
    let mut jobs: Vec<(usize, String, bool)> = Vec::new();
    for i in 0..total {
        if let Some(sel) = opts.selected {
            if !sel.contains(&i) {
                continue;
            }
        }
        let entry = zip.by_index_data(i).map_err(map_zip_err)?;
        let (name, _) = entry_name(entry.name_raw(), opts.name_encoding);
        jobs.push((i, name, entry.is_dir()));
    }
    let files_total = jobs.iter().filter(|(_, _, is_dir)| !is_dir).count();
    let bytes_total = jobs
        .iter()
        .map(|(i, _, _)| zip.by_index_data(*i).map(|e| e.size()).unwrap_or(0))
        .sum();

    let mut sink = ExtractSink::new(opts.dest, opts.overwrite, opts.conflict_resolver);
    let mut p = Progress {
        files_done: 0,
        files_total,
        current_name: String::new(),
        bytes_done: 0,
        bytes_total,
    };

    for (index, name, is_dir) in jobs {
        if !progress(&p) {
            return Err(UnzipError::Cancelled);
        }
        p.current_name = name.clone();
        if is_dir {
            sink.create_dir(&name)?;
            continue;
        }
        let mut options = ZipReadOptions::new();
        if let Some(pw) = opts.password {
            options = options.password(Some(pw.as_bytes()));
        }
        let mut entry = zip.by_index_with_options(index, options).map_err(|e| {
            // 打开阶段就遇到加密校验失败时，补上“需要密码”的准确提示
            match &e {
                ZipError::UnsupportedArchive(msg) if *msg == ZipError::PASSWORD_REQUIRED => {
                    UnzipError::PasswordRequired
                }
                _ => map_zip_err(e),
            }
        })?;
        // 安全起见：即使压缩包声明为符号链接，也按普通文件内容写出，不创建链接
        let mtime = zip_mtime(&entry);
        sink.write_file_with_mtime(&name, &mut entry, progress, &mut p, mtime)?;
        p.files_done += 1;
        progress(&p);
    }

    Ok(sink.into_summary())
}

/// 只校验 ZIP：逐个条目解压读取到缓冲区并检查 CRC，不写出任何文件。
pub fn verify(
    path: &Path,
    password: Option<&str>,
    name_encoding: Option<NameEncoding>,
    progress: ProgressCallback,
) -> Result<VerifySummary, UnzipError> {
    let file = File::open(path)?;
    let mut zip = ZipArchive::new(file)
        .map_err(map_zip_err)
        .map_err(|e| refine_split_err(path, e))?;

    let mut jobs: Vec<(usize, String)> = Vec::new();
    let mut bytes_total = 0u64;
    for i in 0..zip.len() {
        let entry = zip.by_index_data(i).map_err(map_zip_err)?;
        if entry.is_dir() {
            continue;
        }
        let (name, _) = entry_name(entry.name_raw(), name_encoding);
        bytes_total = bytes_total.saturating_add(entry.size());
        jobs.push((i, name));
    }

    let mut p = Progress {
        files_done: 0,
        files_total: jobs.len(),
        current_name: String::new(),
        bytes_done: 0,
        bytes_total,
    };
    for (index, name) in jobs {
        if !progress(&p) {
            return Err(UnzipError::Cancelled);
        }
        p.current_name = name;
        let mut options = ZipReadOptions::new();
        if let Some(pw) = password {
            options = options.password(Some(pw.as_bytes()));
        }
        let mut entry = zip
            .by_index_with_options(index, options)
            .map_err(|e| match &e {
                ZipError::UnsupportedArchive(msg) if *msg == ZipError::PASSWORD_REQUIRED => {
                    UnzipError::PasswordRequired
                }
                _ => map_zip_err(e),
            })?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = match entry.read(&mut buf) {
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                    return Err(UnzipError::ChecksumMismatch(format!(
                        "文件「{}」CRC 校验不一致或数据被截断",
                        p.current_name
                    )));
                }
                Err(e) => return Err(UnzipError::Io(e)),
            };
            if n == 0 {
                break;
            }
            p.bytes_done = p.bytes_done.saturating_add(n as u64);
            if !progress(&p) {
                return Err(UnzipError::Cancelled);
            }
        }
        p.files_done += 1;
        progress(&p);
    }

    Ok(VerifySummary {
        files_checked: p.files_done,
        bytes_checked: p.bytes_done,
    })
}
