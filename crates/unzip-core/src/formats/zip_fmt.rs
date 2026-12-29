//! ZIP 适配器：使用 `zip` crate（MIT）。
//! - 支持 ZipCrypto 与 AES-256 解密；
//! - 文件名自动识别 UTF-8 / GBK。

use std::fs::File;
use std::path::Path;

use zip::result::ZipError;
use zip::{ZipArchive, ZipReadOptions};

use super::{
    corrupt, EntryInfo, ExtractOptions, ExtractSink, ExtractSummary, Progress, ProgressCallback,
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
        ZipError::InvalidArchive(_) => corrupt("不是有效的 ZIP 压缩包，文件可能已损坏或被截断"),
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
        return UnzipError::Other(format!(
            "「{name}」是分卷压缩包的主文件，但缺少配套的 .z01/.z02 分卷；请把所有分卷放在同一文件夹后再打开"
        ));
    }
    e
}

pub fn list(path: &Path, name_encoding: Option<NameEncoding>) -> Result<Vec<EntryInfo>, UnzipError> {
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
            compressed_size: Some(entry.compressed_size()),
            is_dir: entry.is_dir(),
            encrypted: entry.encrypted(),
            note,
        });
    }
    Ok(out)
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

    // 先收集要处理的条目（序号 → 是否目录），文件总数用于进度条。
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
        sink.write_file(&name, &mut entry, progress, &mut p)?;
        p.files_done += 1;
        progress(&p);
    }

    Ok(sink.into_summary())
}
