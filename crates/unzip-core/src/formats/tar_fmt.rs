//! TAR 系列与单文件流压缩适配器：
//! TAR / TAR.GZ / TAR.BZ2 / TAR.XZ / TAR.ZST，以及单文件 GZ / BZ2 / XZ / ZST。

use std::fs::File;
use std::io::Read;
use std::path::Path;

use super::{
    detect_format, EntryInfo, ExtractOptions, ExtractSink, ExtractSummary, Format, Progress,
    ProgressCallback,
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
        std::io::ErrorKind::InvalidData | std::io::ErrorKind::UnexpectedEof => {
            UnzipError::Corrupt(format!("压缩包已损坏或格式不正确：{e}"))
        }
        _ => UnzipError::Io(e),
    }
}

fn entry_path(entry: &tar::Entry<'_, Box<dyn Read>>) -> Result<String, UnzipError> {
    let p = entry.path().map_err(tar_err)?;
    Ok(p.to_string_lossy().replace('\\', "/"))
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
        out.push(EntryInfo {
            index: i,
            name,
            size,
            compressed_size: None,
            is_dir,
            encrypted: false,
            note: if is_link {
                Some("链接条目（首版不创建链接）".to_string())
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
    Ok(vec![EntryInfo {
        index: 0,
        name: single_output_name(path),
        size: 0,
        compressed_size: None,
        is_dir: false,
        encrypted: false,
        note: Some("单文件压缩流，大小解压后确定".to_string()),
    }])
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
