//! 格式适配层：每种压缩格式一个子模块，对外只暴露统一的列表 / 解压接口。

pub mod rar_fmt;
pub mod sevenz_fmt;
pub mod tar_fmt;
pub mod zip_fmt;

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::encoding::NameEncoding;
use crate::error::UnzipError;
use crate::safety;

/// 分卷 .001 拼接后的临时文件：操作结束后自动清理。
struct SplitVolume {
    path: PathBuf,
    temp: Option<PathBuf>,
}

impl Drop for SplitVolume {
    fn drop(&mut self) {
        if let Some(t) = &self.temp {
            let _ = std::fs::remove_file(t);
        }
    }
}

/// 判断是否是普通的分卷 `.001` 文件，并把同目录的 `.002/.003…` 拼成临时完整文件。
fn resolve_split_volume(path: &Path) -> Result<SplitVolume, UnzipError> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    if !lower.ends_with(".001") {
        return Ok(SplitVolume {
            path: path.to_path_buf(),
            temp: None,
        });
    }
    let base_name = &name[..name.len() - 4];
    if base_name.is_empty() {
        return Ok(SplitVolume {
            path: path.to_path_buf(),
            temp: None,
        });
    }
    let Some(parent) = path.parent() else {
        return Ok(SplitVolume {
            path: path.to_path_buf(),
            temp: None,
        });
    };
    // 仅在去掉 .001 后确实像支持的压缩包时才拼接，避免误处理普通数据分卷。
    let base_lower = base_name.to_ascii_lowercase();
    const SUPPORTED: [&str; 12] = [
        ".zip", ".7z", ".rar", ".tar", ".tar.gz", ".tgz", ".gz", ".bz2", ".xz", ".zst", ".tbz2",
        ".txz",
    ];
    if !SUPPORTED.iter().any(|s| base_lower.ends_with(s)) {
        return Ok(SplitVolume {
            path: path.to_path_buf(),
            temp: None,
        });
    }
    // 临时文件保留原（复合）后缀，方便 detect_format 识别。
    const COMPOUND: [&str; 4] = [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst"];
    let suffix = COMPOUND
        .iter()
        .find(|s| base_lower.ends_with(*s))
        .map(|s| s.trim_start_matches('.').to_string())
        .or_else(|| base_name.rsplit_once('.').map(|(_, ext)| ext.to_string()))
        .unwrap_or_else(|| "bin".to_string());
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let ext_owned = suffix;
    let temp = std::env::temp_dir().join(format!(
        "unziplite_split_{}_{}.{}",
        std::process::id(),
        stamp,
        ext_owned
    ));
    let mut out = std::fs::File::create(&temp)?;
    let mut n = 1u32;
    loop {
        let part = parent.join(format!("{base_name}.{n:03}"));
        if !part.is_file() {
            break;
        }
        let mut f = std::fs::File::open(&part)?;
        std::io::copy(&mut f, &mut out)?;
        n += 1;
    }
    if n == 1 {
        let _ = std::fs::remove_file(&temp);
        return Err(UnzipError::Other(format!(
            "找不到分卷文件：缺少 {base_name}.002"
        )));
    }
    Ok(SplitVolume {
        path: temp.clone(),
        temp: Some(temp),
    })
}

/// 支持的格式（首版只解压，不创建压缩包）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Zip,
    SevenZ,
    Rar,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    TarZst,
    Gz,
    Bz2,
    Xz,
    Zst,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Zip => "ZIP",
            Format::SevenZ => "7Z",
            Format::Rar => "RAR",
            Format::Tar => "TAR",
            Format::TarGz => "TAR.GZ",
            Format::TarBz2 => "TAR.BZ2",
            Format::TarXz => "TAR.XZ",
            Format::TarZst => "TAR.ZST",
            Format::Gz => "GZ",
            Format::Bz2 => "BZ2",
            Format::Xz => "XZ",
            Format::Zst => "ZST",
        }
    }
}

/// 根据文件名后缀识别格式（M0 阶段先按后缀，M1 加文件头嗅探）。
pub fn detect_format(path: &Path) -> Result<Format, UnzipError> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(UnzipError::UnsupportedFormat)?
        .to_ascii_lowercase();

    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        return Ok(Format::TarGz);
    }
    if name.ends_with(".tar.bz2") || name.ends_with(".tbz2") || name.ends_with(".tbz") {
        return Ok(Format::TarBz2);
    }
    if name.ends_with(".tar.xz") || name.ends_with(".txz") {
        return Ok(Format::TarXz);
    }
    if name.ends_with(".tar.zst") || name.ends_with(".tzst") {
        return Ok(Format::TarZst);
    }
    if name.ends_with(".tar") {
        return Ok(Format::Tar);
    }
    let ext = name.rsplit('.').next().unwrap_or("");
    match ext {
        "zip" => Ok(Format::Zip),
        "7z" => Ok(Format::SevenZ),
        "rar" => Ok(Format::Rar),
        "gz" => Ok(Format::Gz),
        "bz2" => Ok(Format::Bz2),
        "xz" => Ok(Format::Xz),
        "zst" => Ok(Format::Zst),
        _ => Err(UnzipError::UnsupportedFormat),
    }
}

/// 压缩包内一个条目的展示信息。
#[derive(Debug, Clone)]
pub struct EntryInfo {
    /// 在压缩包内的序号（解压时用它来选中条目）。
    pub index: usize,
    /// 解码后的显示名，统一用 `/` 分隔。
    pub name: String,
    pub size: u64,
    pub compressed_size: Option<u64>,
    pub is_dir: bool,
    pub encrypted: bool,
    /// 附加说明（例如“文件名按 GBK 解码”）。
    pub note: Option<String>,
}

/// 覆盖策略：禁止静默覆盖（默认询问由界面层处理）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverwritePolicy {
    /// 遇到同名文件立即返回 [`UnzipError::Conflict`]，由界面询问用户。
    Ask,
    Overwrite,
    Skip,
    Rename,
}

/// 同名文件冲突时用户的选择（界面弹窗询问后用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    Overwrite,
    Skip,
    Rename,
    Cancel,
}

#[derive(Clone)]
pub struct ExtractOptions<'a> {
    pub dest: &'a Path,
    pub password: Option<&'a str>,
    pub overwrite: OverwritePolicy,
    /// `None` 表示解压全部文件；`Some` 时只解压这些序号的条目。
    pub selected: Option<&'a [usize]>,
    /// 可选：当 `overwrite` 为 [`OverwritePolicy::Ask`] 且遇到同名文件时，
    /// 逐次询问用户怎么处理；为 `None` 时直接返回 [`UnzipError::Conflict`]。
    pub conflict_resolver: Option<&'a dyn Fn(&str) -> ConflictChoice>,
    /// ZIP 文件名编码；`None` 表示自动识别 UTF-8 / GBK。
    pub name_encoding: Option<NameEncoding>,
}

impl<'a> ExtractOptions<'a> {
    pub fn new(dest: &'a Path) -> Self {
        Self {
            dest,
            password: None,
            overwrite: OverwritePolicy::Ask,
            selected: None,
            conflict_resolver: None,
            name_encoding: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ExtractSummary {
    pub files_written: usize,
    pub files_skipped: usize,
    pub bytes_written: u64,
}

/// 进度回调：返回 `false` 表示用户取消，解压应尽快停止并返回 [`UnzipError::Cancelled`]。
#[derive(Debug, Clone)]
pub struct Progress {
    pub files_done: usize,
    pub files_total: usize,
    pub current_name: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

pub type ProgressCallback<'a> = &'a mut dyn FnMut(&Progress) -> bool;

/// 列出压缩包内容。
pub fn list(path: &Path, password: Option<&str>) -> Result<Vec<EntryInfo>, UnzipError> {
    list_with_encoding(path, password, None)
}

/// 列出压缩包内容；`name_encoding` 仅对 ZIP 生效，用于手动切换中文文件名编码。
pub fn list_with_encoding(
    path: &Path,
    password: Option<&str>,
    name_encoding: Option<NameEncoding>,
) -> Result<Vec<EntryInfo>, UnzipError> {
    let resolved = resolve_split_volume(path)?;
    match detect_format(&resolved.path)? {
        Format::Zip => zip_fmt::list(&resolved.path, name_encoding),
        Format::SevenZ => sevenz_fmt::list(&resolved.path, password),
        Format::Rar => rar_fmt::list(&resolved.path),
        Format::Tar | Format::TarGz | Format::TarBz2 | Format::TarXz | Format::TarZst => {
            tar_fmt::list(&resolved.path)
        }
        Format::Gz | Format::Bz2 | Format::Xz | Format::Zst => tar_fmt::list_single(&resolved.path),
    }
}

/// 解压压缩包。
pub fn extract(
    path: &Path,
    opts: &ExtractOptions,
    progress: Option<ProgressCallback>,
) -> Result<ExtractSummary, UnzipError> {
    let mut noop = |_: &Progress| true;
    let progress: ProgressCallback = match progress {
        Some(p) => p,
        None => &mut noop,
    };
    std::fs::create_dir_all(opts.dest)?;
    let resolved = resolve_split_volume(path)?;
    match detect_format(&resolved.path)? {
        Format::Zip => zip_fmt::extract(&resolved.path, opts, progress),
        Format::SevenZ => sevenz_fmt::extract(&resolved.path, opts, progress),
        Format::Rar => rar_fmt::extract(&resolved.path, opts, progress),
        Format::Tar | Format::TarGz | Format::TarBz2 | Format::TarXz | Format::TarZst => {
            tar_fmt::extract(&resolved.path, opts, progress)
        }
        Format::Gz | Format::Bz2 | Format::Xz | Format::Zst => {
            tar_fmt::extract_single(&resolved.path, opts, progress)
        }
    }
}

/// 解压写入器：所有格式的解压最终都通过它落盘，保证路径校验与覆盖策略统一。
pub(crate) struct ExtractSink<'a> {
    root: &'a Path,
    policy: OverwritePolicy,
    resolver: Option<&'a dyn Fn(&str) -> ConflictChoice>,
    pub summary: ExtractSummary,
}

impl<'a> ExtractSink<'a> {
    pub fn new(
        root: &'a Path,
        policy: OverwritePolicy,
        resolver: Option<&'a dyn Fn(&str) -> ConflictChoice>,
    ) -> Self {
        Self {
            root,
            policy,
            resolver,
            summary: ExtractSummary::default(),
        }
    }

    /// 创建目录条目（同样走路径安全校验）。
    pub fn create_dir(&mut self, raw_name: &str) -> Result<(), UnzipError> {
        let rel = safety::sanitize_entry_path(raw_name)?;
        let target = self.root.join(rel);
        std::fs::create_dir_all(&target)?;
        Ok(())
    }

    /// 为该条目准备输出文件：走路径安全校验、创建父目录、处理覆盖策略。
    /// 返回 `Ok(None)` 表示按策略跳过；Ask 遇到冲突返回 [`UnzipError::Conflict`]。
    pub fn open_target(&mut self, raw_name: &str) -> Result<Option<std::fs::File>, UnzipError> {
        let rel = safety::sanitize_entry_path(raw_name)?;
        let mut target = self.root.join(&rel);
        if target.exists() {
            match self.policy {
                OverwritePolicy::Overwrite => {}
                OverwritePolicy::Skip => {
                    self.summary.files_skipped += 1;
                    return Ok(None);
                }
                OverwritePolicy::Rename => target = unique_target(&target),
                OverwritePolicy::Ask => match self.resolver {
                    Some(resolve) => {
                        let display = rel.display().to_string();
                        match resolve(&display) {
                            ConflictChoice::Overwrite => {}
                            ConflictChoice::Skip => {
                                self.summary.files_skipped += 1;
                                return Ok(None);
                            }
                            ConflictChoice::Rename => target = unique_target(&target),
                            ConflictChoice::Cancel => return Err(UnzipError::Cancelled),
                        }
                    }
                    None => return Err(UnzipError::Conflict(rel.display().to_string())),
                },
            }
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Ok(Some(std::fs::File::create(&target)?))
    }

    pub fn finish_file(&mut self, bytes: u64) {
        self.summary.files_written += 1;
        self.summary.bytes_written += bytes;
    }

    /// 把 reader 的内容写到该条目对应的文件里（带取消检查的分块复制）。
    pub fn write_file(
        &mut self,
        raw_name: &str,
        reader: &mut dyn Read,
        progress: &mut dyn FnMut(&Progress) -> bool,
        p: &mut Progress,
    ) -> Result<u64, UnzipError> {
        let Some(mut out) = self.open_target(raw_name)? else {
            return Ok(0);
        };
        match copy_with_progress(reader, &mut out, progress, p) {
            Ok(n) => {
                self.finish_file(n);
                Ok(n)
            }
            Err(e) => {
                drop(out);
                Err(e)
            }
        }
    }

    pub fn skip(&mut self) {
        self.summary.files_skipped += 1;
    }
}

/// 分块复制并上报进度；回调返回 `false` 立即中止并返回取消错误。
pub(crate) fn copy_with_progress(
    reader: &mut dyn Read,
    out: &mut std::fs::File,
    progress: &mut dyn FnMut(&Progress) -> bool,
    p: &mut Progress,
) -> Result<u64, UnzipError> {
    use std::io::Write;
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        total += n as u64;
        p.bytes_done += n as u64;
        if !progress(p) {
            return Err(UnzipError::Cancelled);
        }
    }
    Ok(total)
}

/// 同名文件改名：“名字.txt” → “名字 (1).txt”。
pub(crate) fn unique_target(target: &Path) -> PathBuf {
    let parent = target.parent().unwrap_or_else(|| Path::new(""));
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = target.extension().and_then(|s| s.to_str());
    for i in 1..10_000 {
        let name = match ext {
            Some(e) => format!("{stem} ({i}).{e}"),
            None => format!("{stem} ({i})"),
        };
        let candidate = parent.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    target.to_path_buf()
}

/// 把格式库返回的字符串类错误转成中文可读的损坏提示。
pub(crate) fn corrupt(detail: impl ToString) -> UnzipError {
    UnzipError::Corrupt(detail.to_string())
}
