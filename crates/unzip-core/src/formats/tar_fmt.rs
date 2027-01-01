//! TAR 系列与单文件流压缩适配器：
//! TAR / TAR.GZ / TAR.BZ2 / TAR.XZ / TAR.ZST，以及单文件 GZ / BZ2 / XZ / ZST。

use std::fs::File;
use std::io::Read;
use std::path::Path;

use super::{
    detect_format, EntryInfo, ExtractOptions, ExtractSink, ExtractSummary, Format, Progress,
    ProgressCallback, VerifySummary,
};
use crate::error::UnzipError;

fn open_decoder(path: &Path, format: Format) -> Result<Box<dyn Read>, UnzipError> {
    let file = File::open(path)?;
    let reader: Box<dyn Read> = match format {
        Format::Gz | Format::TarGz => Box::new(flate2::read::GzDecoder::new(file)),
        Format::Bz2 | Format::TarBz2 => Box::new(bzip2::read::BzDecoder::new(file)),
        Format::Xz | Format::TarXz => Box::new(xz2::read::XzDecoder::new(file)),
        Format::Zst | Format::TarZst => Box::new(zstd::stream::read::Decoder::new(file)?),
        Format::Tar => Box::new(file),
        _ => return Err(UnzipError::UnsupportedFormat),
    };
    Ok(reader)
}

fn tar_err(e: std::io::Error) -> UnzipError {
    match e.kind() {
        std::io::ErrorKind::UnexpectedEof => {
            UnzipError::Truncated(format!("压缩包数据不完整：{e}"))
        }
        std::io::ErrorKind::InvalidData => {
            UnzipError::ChecksumMismatch(format!("压缩数据校验失败或格式不正确：{e}"))
        }
        _ => UnzipError::Io(e),
    }
}

fn entry_path(entry: &tar::Entry<'_, Box<dyn Read>>) -> Result<String, UnzipError> {
    let p = entry.path().map_err(tar_err)?;
    Ok(p.to_string_lossy().replace('\\', "/"))
}

fn compression_method_label(format: Format) -> &'static str {
    match format {
        Format::Tar => "存储",
        Format::TarGz | Format::Gz => "GZIP",
        Format::TarBz2 | Format::Bz2 => "BZIP2",
        Format::TarXz | Format::Xz => "XZ",
        Format::TarZst | Format::Zst => "ZSTD",
        _ => "—",
    }
}

pub fn list(path: &Path) -> Result<Vec<EntryInfo>, UnzipError> {
    let format = detect_format(path)?;
    let reader = open_decoder(path, format)?;
    let mut archive = tar::Archive::new(reader);
    let mut out = Vec::new();
    for (i, entry) in archive.entries().map_err(tar_err)?.enumerate() {
        let entry = entry.map_err(tar_err)?;
        let name = entry_path(&entry)?;
        let header = entry.header();
        let kind = header.entry_type();
        let is_dir = kind.is_dir();
        let is_link = kind.is_symlink() || kind.is_hard_link();
        let size = header.size().unwrap_or(0);
        let modified = header
            .mtime()
            .ok()
            .filter(|&s| s > 0)
            .and_then(|s| i64::try_from(s).ok());
        out.push(EntryInfo {
            index: i,
            name,
            size,
            size_known: true,
            compressed_size: None,
            modified,
            crc32: None,
            method: Some(compression_method_label(format).to_string()),
            is_dir,
            encrypted: false,
            note: if is_link {
                Some("链接条目（解压时跳过）".to_string())
            } else {
                None
            },
        });
    }
    Ok(out)
}

pub fn extract(
    path: &Path,
    opts: &ExtractOptions,
    progress: ProgressCallback,
) -> Result<ExtractSummary, UnzipError> {
    let format = detect_format(path)?;
    let reader = open_decoder(path, format)?;
    let mut archive = tar::Archive::new(reader);

    // 第一遍：统计要处理的文件数与总大小（tar 只能顺序读，压缩流需要重新打开）。
    let mut files_total = 0usize;
    let mut bytes_total = 0u64;
    for (i, entry) in archive.entries().map_err(tar_err)?.enumerate() {
        let entry = entry.map_err(tar_err)?;
        if let Some(sel) = opts.selected {
            if !sel.contains(&i) {
                continue;
            }
        }
        let kind = entry.header().entry_type();
        if !kind.is_dir() && !kind.is_symlink() && !kind.is_hard_link() {
            files_total += 1;
            bytes_total += entry.header().size().unwrap_or(0);
        }
    }

    let reader = open_decoder(path, format)?;
    let mut archive = tar::Archive::new(reader);
    let mut sink = ExtractSink::new(opts.dest, opts.overwrite, opts.conflict_resolver);
    let mut p = Progress {
        files_done: 0,
        files_total,
        current_name: String::new(),
        bytes_done: 0,
        bytes_total,
    };

    for (i, entry) in archive.entries().map_err(tar_err)?.enumerate() {
        if !progress(&p) {
            return Err(UnzipError::Cancelled);
        }
        if let Some(sel) = opts.selected {
            if !sel.contains(&i) {
                continue;
            }
        }
        let mut entry = entry.map_err(tar_err)?;
        let name = entry_path(&entry)?;
        p.current_name = name.clone();

        let kind = entry.header().entry_type();
        if kind.is_dir() {
            sink.create_dir(&name)?;
            continue;
        }
        if kind.is_symlink() || kind.is_hard_link() {
            sink.skip();
            continue;
        }
        let mtime = entry
            .header()
            .mtime()
            .ok()
            .and_then(|s| crate::timeutil::from_unix(s as i64, 0));
        sink.write_file_with_mtime(&name, &mut entry, progress, &mut p, mtime)?;
        p.files_done += 1;
        progress(&p);
    }

    Ok(sink.into_summary())
}

/// 单文件流压缩包（GZ / BZ2 / XZ / ZST）的解压后文件名：去掉压缩后缀。
fn single_output_name(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("解压文件");
    let lower = name.to_ascii_lowercase();
    for ext in [".gz", ".bz2", ".xz", ".zst"] {
        if lower.ends_with(ext) && name.len() > ext.len() {
            return name[..name.len() - ext.len()].to_string();
        }
    }
    format!("{name}.out")
}

pub fn list_single(path: &Path) -> Result<Vec<EntryInfo>, UnzipError> {
    // 读一点点确认流能打开（截断/伪造的包在列表阶段就报错）
    let format = detect_format(path)?;
    let reader = open_decoder(path, format)?;
    let mut probe = [0u8; 1];
    let _ = reader.take(1).read(&mut probe).map_err(tar_err)?;
    // GZ 尾部 4 字节按规范保存解压后大小（未压缩数据 mod 2^32），可以直接显示；
    // BZ2/XZ/ZST 的流头通常不携带解压后大小，标为未知，界面显示“未知”而不是“0 B”。
    let known_size = if format == Format::Gz {
        gz_trailer_size(path)
    } else {
        None
    };
    Ok(vec![EntryInfo {
        index: 0,
        name: single_output_name(path),
        size: known_size.unwrap_or(0),
        size_known: known_size.is_some(),
        compressed_size: std::fs::metadata(path).ok().map(|m| m.len()),
        modified: if format == Format::Gz {
            gz_header_mtime(path)
        } else {
            None
        },
        crc32: if format == Format::Gz {
            gz_trailer_crc(path)
        } else {
            None
        },
        method: Some(compression_method_label(format).to_string()),
        is_dir: false,
        encrypted: false,
        note: Some(if known_size.is_some() {
            "单文件压缩流".to_string()
        } else {
            "解压后确定大小".to_string()
        }),
    }])
}

/// 读取 GZ 头部的原始修改时间（MTIME，UNIX 秒）；0 表示未记录。
fn gz_header_mtime(path: &Path) -> Option<i64> {
    let mut file = File::open(path).ok()?;
    let mut hdr = [0u8; 10];
    file.read_exact(&mut hdr).ok()?;
    if hdr[0] != 0x1f || hdr[1] != 0x8b {
        return None;
    }
    let m = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
    if m == 0 {
        None
    } else {
        Some(m as i64)
    }
}

/// 读取 GZ 尾部 CRC32（ISIZE 前 4 字节），仅用于详细信息展示。
fn gz_trailer_crc(path: &Path) -> Option<u32> {
    use std::io::{Seek, SeekFrom};
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len < 18 {
        return None;
    }
    file.seek(SeekFrom::End(-8)).ok()?;
    let mut buf = [0u8; 4];
    file.read_exact(&mut buf).ok()?;
    Some(u32::from_le_bytes(buf))
}

/// 读取 GZ 尾部 ISIZE（解压后大小 mod 2^32）。文件过短或读取失败时返回 None。
fn gz_trailer_size(path: &Path) -> Option<u64> {
    use std::io::{Seek, SeekFrom};
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len < 18 {
        return None;
    }
    file.seek(SeekFrom::End(-4)).ok()?;
    let mut buf = [0u8; 4];
    file.read_exact(&mut buf).ok()?;
    Some(u32::from_le_bytes(buf) as u64)
}

pub fn extract_single(
    path: &Path,
    opts: &ExtractOptions,
    progress: ProgressCallback,
) -> Result<ExtractSummary, UnzipError> {
    if let Some(sel) = opts.selected {
        if !sel.contains(&0) {
            return Ok(ExtractSummary::default());
        }
    }
    let format = detect_format(path)?;
    let mut reader = open_decoder(path, format)?;
    let name = single_output_name(path);
    let mut sink = ExtractSink::new(opts.dest, opts.overwrite, opts.conflict_resolver);
    let mut p = Progress {
        files_done: 0,
        files_total: 1,
        current_name: name.clone(),
        bytes_done: 0,
        bytes_total: 0,
    };
    sink.write_file(&name, &mut reader, progress, &mut p)?;
    p.files_done = 1;
    progress(&p);
    Ok(sink.into_summary())
}

/// 测试 TAR 系列：逐个条目读取并丢弃数据（校验压缩流与校验和），不写出文件。
pub fn verify(path: &Path, progress: ProgressCallback) -> Result<VerifySummary, UnzipError> {
    let format = detect_format(path)?;
    let reader = open_decoder(path, format)?;
    let mut archive = tar::Archive::new(reader);
    let (mut files_total, mut bytes_total) = (0usize, 0u64);
    for entry in archive.entries().map_err(tar_err)? {
        let entry = entry.map_err(tar_err)?;
        let kind = entry.header().entry_type();
        if !kind.is_dir() && !kind.is_symlink() && !kind.is_hard_link() {
            files_total += 1;
            bytes_total = bytes_total.saturating_add(entry.header().size().unwrap_or(0));
        }
    }
    drop(archive);

    let reader = open_decoder(path, format)?;
    let mut archive = tar::Archive::new(reader);
    let mut p = Progress {
        files_done: 0,
        files_total,
        current_name: String::new(),
        bytes_done: 0,
        bytes_total,
    };
    for entry in archive.entries().map_err(tar_err)? {
        if !progress(&p) {
            return Err(UnzipError::Cancelled);
        }
        let mut entry = entry.map_err(tar_err)?;
        p.current_name = entry_path(&entry)?;
        let kind = entry.header().entry_type();
        if kind.is_dir() || kind.is_symlink() || kind.is_hard_link() {
            continue;
        }
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = entry.read(&mut buf).map_err(|e| {
                let mapped = tar_err(e);
                match mapped {
                    UnzipError::Corrupt(d) => UnzipError::Corrupt(format!(
                        "TAR 数据校验失败，文件「{}」可能已损坏：{d}",
                        p.current_name
                    )),
                    other => other,
                }
            })?;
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
    // 把 TAR 末尾的填充块和压缩流尾部（如 GZIP 的 CRC/长度）也读到底，确保校验完整。
    let mut rest = archive.into_inner();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = rest.read(&mut buf).map_err(tar_err)?;
        if n == 0 {
            break;
        }
    }
    Ok(VerifySummary {
        files_checked: p.files_done,
        bytes_checked: p.bytes_done,
    })
}

/// 测试单文件流压缩包（GZ/BZ2/XZ/ZST）：把解压流读到底以触发校验，不写出文件。
pub fn verify_single(path: &Path, progress: ProgressCallback) -> Result<VerifySummary, UnzipError> {
    let format = detect_format(path)?;
    let mut reader = open_decoder(path, format)?;
    let name = single_output_name(path);
    let mut p = Progress {
        files_done: 0,
        files_total: 1,
        current_name: name,
        bytes_done: 0,
        bytes_total: 0,
    };
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| {
            let mapped = tar_err(e);
            match mapped {
                UnzipError::Corrupt(d) => UnzipError::Corrupt(format!(
                    "压缩数据校验失败，文件「{}」可能已损坏：{d}",
                    p.current_name
                )),
                other => other,
            }
        })?;
        if n == 0 {
            break;
        }
        p.bytes_done = p.bytes_done.saturating_add(n as u64);
        if !progress(&p) {
            return Err(UnzipError::Cancelled);
        }
    }
    p.files_done = 1;
    progress(&p);
    Ok(VerifySummary {
        files_checked: 1,
        bytes_checked: p.bytes_done,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../m0_fixtures")
            .join(name)
    }

    #[test]
    fn single_stream_reports_known_gz_size_and_unknown_stream_size() {
        let gz = list_single(&fixture("single_hello.txt.gz")).unwrap();
        assert_eq!(gz.len(), 1);
        assert!(gz[0].size_known);
        assert_eq!(gz[0].size, 34);
        assert_eq!(gz[0].note.as_deref(), Some("单文件压缩流"));

        for name in [
            "single_hello.txt.bz2",
            "single_hello.txt.xz",
            "single_hello.txt.zst",
        ] {
            let entries = list_single(&fixture(name)).unwrap();
            assert_eq!(entries.len(), 1, "{name}");
            assert!(!entries[0].size_known, "{name} 不应显示为已知 0 B");
            assert_eq!(entries[0].note.as_deref(), Some("解压后确定大小"), "{name}");
        }
    }
}
