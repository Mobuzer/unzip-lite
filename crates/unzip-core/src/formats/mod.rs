//! 格式适配层：每种压缩格式一个子模块，对外只暴露统一的列表 / 解压接口。

pub mod rar_fmt;
pub mod sevenz_fmt;
pub mod tar_fmt;
pub mod zip_fmt;

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

static PART_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Windows 长路径兼容：路径接近 MAX_PATH 时加上 `\\?\` 前缀，避免超过 260 字符时创建/改名失败。
#[cfg(windows)]
fn fs_path(path: &Path) -> PathBuf {
    if path.as_os_str().len() < 220 {
        return path.to_path_buf();
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|d| d.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let s = abs.to_string_lossy();
    if s.starts_with(r"\\?\") {
        return abs;
    }
    if let Some(rest) = s.strip_prefix(r"\\") {
        return PathBuf::from(format!(r"\\?\UNC\{rest}"));
    }
    PathBuf::from(format!(r"\\?\{s}"))
}

#[cfg(not(windows))]
fn fs_path(path: &Path) -> PathBuf {
    path.to_path_buf()
}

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

fn le_u16(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

fn le_u32(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

/// 在目录里找同名但扩展名大小写不敏感的文件（如 archive.z01 / ARCHIVE.Z01）。
fn sibling_ignore_case(path: &Path, suffix: &str) -> Option<PathBuf> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let stem = path.file_stem()?.to_string_lossy().to_ascii_lowercase();
    let want = format!("{stem}{suffix}").to_ascii_lowercase();
    let rd = std::fs::read_dir(parent).ok()?;
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name == want && entry.path().is_file() {
            return Some(entry.path());
        }
    }
    None
}

/// 找到 `.z01` 分卷对应的完整卷名：`.zip` 结尾返回对应的 z01；`.z01` 结尾返回配套 `.zip`。
fn z01_related(path: &Path) -> Result<Option<(PathBuf, Option<PathBuf>)>, UnzipError> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name.ends_with(".z01") {
        let Some(final_zip) = sibling_ignore_case(path, ".zip") else {
            return Err(UnzipError::MissingVolume(format!(
                "找不到配套的 .zip 分卷：{}",
                path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()
            )));
        };
        return Ok(Some((final_zip, None)));
    }
    if name.ends_with(".zip") {
        if let Some(z01) = sibling_ignore_case(path, ".z01") {
            return Ok(Some((path.to_path_buf(), Some(z01))));
        }
    }
    Ok(None)
}

/// 把 Info-ZIP / WinZip 风格的 `.z01/.z02/.../.zip` 分卷整理成 zip crate 能读的单文件临时 ZIP。
/// 只支持普通单卷 CD 与单层 ZIP64 以外的基本分卷；遇到 ZIP64 分卷会给出明确错误。
fn merge_z01_split(final_zip: &Path) -> Result<Option<PathBuf>, UnzipError> {
    let parent = final_zip
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = final_zip
        .file_stem()
        .ok_or_else(|| UnzipError::Other("分卷文件名无效".into()))?
        .to_string_lossy()
        .to_ascii_lowercase();
    // 按 z01、z02… 序号收集分卷，要求从 1 开始连续。
    let rd = std::fs::read_dir(parent)?;
    let mut numbered: Vec<(u32, PathBuf)> = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let prefix = format!("{stem}.z");
        let Some(rest) = name.strip_prefix(&prefix) else {
            continue;
        };
        if rest.len() < 2 || !rest.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if let Ok(num) = rest.parse::<u32>() {
            if num >= 1 && entry.path().is_file() {
                numbered.push((num, entry.path()));
            }
        }
    }
    numbered.sort_by_key(|(n, _)| *n);
    if numbered.is_empty() {
        return Ok(None);
    }
    for (idx, (num, _)) in numbered.iter().enumerate() {
        if *num != idx as u32 + 1 {
            return Err(UnzipError::MissingVolume(format!(
                "{stem}.z{:02}",
                idx + 1
            )));
        }
    }

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let merged_path = std::env::temp_dir().join(format!(
        "unziplite_z01_merged_{}_{}.bin",
        std::process::id(),
        stamp
    ));
    let fixed_path = std::env::temp_dir().join(format!(
        "unziplite_z01_fixed_{}_{}.zip",
        std::process::id(),
        stamp
    ));

    let res: Result<Option<PathBuf>, UnzipError> = (|| {
        // 1) 依次拼出虚拟连续流；去掉首卷开头的 4 字节跨卷标记 PK\x07\x08。
        let numbered_parts = numbered.len();
        let mut disks: Vec<PathBuf> = numbered.into_iter().map(|(_, p)| p).collect();
        disks.push(final_zip.to_path_buf());
        let mut base: Vec<u64> = Vec::with_capacity(disks.len());
        let mut skip: Vec<u64> = Vec::with_capacity(disks.len());
        let mut written = 0u64;
        {
            let mut out = std::fs::File::create(&merged_path)?;
            let mut buf = [0u8; 64 * 1024];
            for (i, disk_path) in disks.iter().enumerate() {
                let mut f = std::fs::File::open(disk_path)?;
                let len = f.metadata()?.len();
                let mut skip_n = 0u64;
                if i == 0 && len >= 4 {
                    let mut sig = [0u8; 4];
                    if f.read_exact(&mut sig).is_ok() && sig == *b"PK\x07\x08" {
                        skip_n = 4;
                    } else {
                        f.seek(SeekFrom::Start(0))?;
                    }
                }
                base.push(written);
                skip.push(skip_n);
                let mut remaining = len.saturating_sub(skip_n);
                while remaining > 0 {
                    let want = remaining.min(buf.len() as u64) as usize;
                    let n = f.read(&mut buf[..want])?;
                    if n == 0 {
                        break;
                    }
                    out.write_all(&buf[..n])?;
                    written += n as u64;
                    remaining -= n as u64;
                }
            }
            out.flush()?;
        }
        let merged_len = written;
        let mut file = File::open(&merged_path)?;
        let global = |disk_no: u16, off: u64| -> Result<u64, UnzipError> {
            let idx = disk_no as usize;
            let Some(&b) = base.get(idx) else {
                return Err(UnzipError::Other("分卷 ZIP 的卷号无效".into()));
            };
            let s = skip[idx];
            if off < s {
                return Err(UnzipError::Other("分卷 ZIP 的偏移无效".into()));
            }
            let g = b + (off - s);
            if g > merged_len {
                return Err(UnzipError::Other("分卷 ZIP 数据不完整".into()));
            }
            Ok(g)
        };
        // 2) 在拼接流末尾找 EOCD。
        let tail_len = merged_len.min(65557) as usize;
        let mut tail = vec![0u8; tail_len];
        file.seek(SeekFrom::Start(merged_len - tail_len as u64))?;
        file.read_exact(&mut tail)?;
        let eocd_rel = tail
            .windows(4)
            .rposition(|w| w == b"PK\x05\x06")
            .ok_or_else(|| corrupt("找不到分卷 ZIP 的目录结尾"))?;
        let e = &tail[eocd_rel..];
        if e.len() < 22 {
            return Err(corrupt("分卷 ZIP 的目录结尾不完整"));
        }
        let disk_no = le_u16(e, 4);
        let cd_disk = le_u16(e, 6);
        let entries_disk = le_u16(e, 8);
        let entries_total = le_u16(e, 10);
        let cd_size = le_u32(e, 12);
        let cd_off = le_u32(e, 16);
        let comment_len = le_u16(e, 20) as usize;
        if disk_no == 0 && cd_disk == 0 {
            // 其实是普通单卷 ZIP（可能残留了无关的 .z01），按原文件处理。
            return Ok(None);
        }
        if disk_no == 0xFFFF
            || cd_disk == 0xFFFF
            || entries_disk == 0xFFFF
            || entries_total == 0xFFFF
            || cd_size == 0xFFFFFFFF
            || cd_off == 0xFFFFFFFF
        {
            return Err(UnzipError::Other(
                "暂不支持 ZIP64 格式的 .z01 分卷".into(),
            ));
        }
        if entries_total != entries_disk {
            return Err(UnzipError::Other(
                "暂不支持中央目录跨多个分卷的 .z01 分卷".into(),
            ));
        }
        // 目录里只放了前几个分卷、后面的 .z02/.z03 缺失时，按卷号直接指出缺的是哪一个。
        let disks_in_archive = disk_no.max(cd_disk) as usize + 1;
        // 除 .z01/.z02/… 外，最后的 .zip 本身也是最后一卷。
        if disks_in_archive > numbered_parts + 1 {
            return Err(UnzipError::MissingVolume(format!(
                "{stem}.z{:02}",
                numbered_parts + 1
            )));
        }
        if 22 + comment_len > e.len() {
            return Err(corrupt("分卷 ZIP 的目录结尾不完整"));
        }
        let cd_global = global(cd_disk, cd_off as u64)?;
        if cd_global
            .checked_add(cd_size as u64)
            .map(|end| end > merged_len)
            .unwrap_or(true)
        {
            return Err(corrupt("分卷 ZIP 的中央目录不完整"));
        }
        file.seek(SeekFrom::Start(cd_global))?;
        let mut cd_buf = vec![0u8; cd_size as usize];
        file.read_exact(&mut cd_buf)?;

        // 3) 逐个条目重建本地文件头 + 数据，并修正中央目录里的卷号与本地偏移。
        let mut out = File::create(&fixed_path)?;
        let mut patched_cd: Vec<u8> = Vec::with_capacity(cd_buf.len());
        let mut p = 0usize;
        for _ in 0..entries_total {
            if p + 46 > cd_buf.len() || &cd_buf[p..p + 4] != b"PK\x01\x02" {
                return Err(corrupt("分卷 ZIP 的中央目录不完整"));
            }
            let csize = le_u32(&cd_buf, p + 20) as u64;
            let usize_field = le_u32(&cd_buf, p + 24);
            let name_len = le_u16(&cd_buf, p + 28) as usize;
            let extra_len = le_u16(&cd_buf, p + 30) as usize;
            let comment_len_cd = le_u16(&cd_buf, p + 32) as usize;
            let entry_disk = le_u16(&cd_buf, p + 34);
            let local_off = le_u32(&cd_buf, p + 42) as u64;
            let end = p + 46 + name_len + extra_len + comment_len_cd;
            if end > cd_buf.len() {
                return Err(corrupt("分卷 ZIP 的中央目录不完整"));
            }
            if csize == 0xFFFFFFFF || usize_field == 0xFFFFFFFF || local_off == 0xFFFFFFFF {
                return Err(UnzipError::Other(
                    "暂不支持 ZIP64 格式的 .z01 分卷".into(),
                ));
            }
            let local_global = global(entry_disk, local_off)?;
            file.seek(SeekFrom::Start(local_global))?;
            let mut lh = [0u8; 30];
            file.read_exact(&mut lh)
                .map_err(|_| corrupt("分卷 ZIP 的本地文件头不完整"))?;
            if &lh[0..4] != b"PK\x03\x04" {
                return Err(corrupt("分卷 ZIP 的本地文件头无效"));
            }
            let lh_name = le_u16(&lh, 26) as u64;
            let lh_extra = le_u16(&lh, 28) as u64;
            let header_len = 30 + lh_name + lh_extra;
            let total = header_len
                .checked_add(csize)
                .ok_or_else(|| corrupt("分卷 ZIP 条目过大"))?;
            if local_global
                .checked_add(total)
                .map(|end| end > merged_len)
                .unwrap_or(true)
            {
                return Err(corrupt("分卷 ZIP 条目数据不完整"));
            }
            let new_off = out.stream_position()?;
            if new_off > u32::MAX as u64 {
                return Err(UnzipError::Other(
                    "暂不支持 ZIP64 格式的 .z01 分卷".into(),
                ));
            }
            file.seek(SeekFrom::Start(local_global))?;
            let copied = std::io::copy(&mut Read::by_ref(&mut file).take(total), &mut out)?;
            if copied != total {
                return Err(corrupt("分卷 ZIP 条目数据不完整"));
            }
            let mut entry = cd_buf[p..end].to_vec();
            entry[34..36].copy_from_slice(&0u16.to_le_bytes());
            entry[42..46].copy_from_slice(&(new_off as u32).to_le_bytes());
            patched_cd.extend_from_slice(&entry);
            p = end;
        }
        let new_cd_off = out.stream_position()?;
        if new_cd_off > u32::MAX as u64 {
            return Err(UnzipError::Other(
                "暂不支持 ZIP64 格式的 .z01 分卷".into(),
            ));
        }
        out.write_all(&patched_cd)?;
        let mut eocd = e[..22 + comment_len].to_vec();
        eocd[4..6].copy_from_slice(&0u16.to_le_bytes());
        eocd[6..8].copy_from_slice(&0u16.to_le_bytes());
        eocd[8..10].copy_from_slice(&entries_total.to_le_bytes());
        eocd[12..16].copy_from_slice(&(patched_cd.len() as u32).to_le_bytes());
        eocd[16..20].copy_from_slice(&(new_cd_off as u32).to_le_bytes());
        out.write_all(&eocd)?;
        out.flush()?;
        Ok(Some(fixed_path.clone()))
    })();

    let _ = std::fs::remove_file(&merged_path);
    match res {
        Ok(Some(p)) => Ok(Some(p)),
        Ok(None) => {
            let _ = std::fs::remove_file(&fixed_path);
            Ok(None)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&fixed_path);
            Err(e)
        }
    }
}

/// 判断是否是普通的分卷 `.001` 或 `.z01/.z02/.../.zip` 分卷，并整理成临时完整 ZIP。
fn resolve_split_volume(path: &Path) -> Result<SplitVolume, UnzipError> {
    let name_owned = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lower = name_owned.to_ascii_lowercase();
    // .z01/.z02/…/.zip 分卷：重建为单个标准 ZIP。
    if let Some((final_zip, _)) = z01_related(path)? {
        if let Some(temp) = merge_z01_split(&final_zip)? {
            return Ok(SplitVolume {
                path: temp.clone(),
                temp: Some(temp),
            });
        }
        return Ok(SplitVolume {
            path: final_zip,
            temp: None,
        });
    }
    if !lower.ends_with(".001") {
        return Ok(SplitVolume {
            path: path.to_path_buf(),
            temp: None,
        });
    }
    let name = name_owned.as_str();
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
        return Err(UnzipError::MissingVolume(format!(
            "{base_name}.002"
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

/// 根据文件名后缀识别格式（只按后缀判断，不解码文件头）。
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
        "z01" => Ok(Format::Zip),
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
    /// 是否知道确切的解压后大小；单文件流等无法从元数据得知时为 false，界面显示“未知”而不是“0 B”。
    pub size_known: bool,
    pub compressed_size: Option<u64>,
    /// 修改时间（UNIX 秒，UTC）；压缩包未记录时为空。
    pub modified: Option<i64>,
    /// 未压缩数据的 CRC-32；格式不提供或不是 CRC 校验时为空。
    pub crc32: Option<u32>,
    /// 压缩方式（如“存储”“Deflate”“BZIP2”）；格式无法逐条得知时为空。
    pub method: Option<String>,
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
    /// 保留较新的文件：压缩包里的条目比目标位置现有文件新才覆盖，否则跳过。
    KeepNewer,
}

/// 同名文件冲突时用户的选择（界面弹窗询问后用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    Overwrite,
    Skip,
    Rename,
    /// 保留修改时间较新的那一份；压缩包条目更新时覆盖，否则跳过。
    KeepNewer,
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

/// 测试压缩包（只校验、不写出文件）的结果。
#[derive(Debug, Clone, Default)]
pub struct VerifySummary {
    pub files_checked: usize,
    pub bytes_checked: u64,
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

/// 测试压缩包完整性：只读取并校验数据，不在磁盘上写出解压文件。
/// 支持与解压相同的格式、分卷、密码与取消；遇到损坏/校验失败返回 [`UnzipError::Corrupt`]。
pub fn verify(
    path: &Path,
    password: Option<&str>,
    name_encoding: Option<NameEncoding>,
    progress: Option<ProgressCallback>,
) -> Result<VerifySummary, UnzipError> {
    let mut noop = |_: &Progress| true;
    let progress: ProgressCallback = match progress {
        Some(p) => p,
        None => &mut noop,
    };
    let resolved = resolve_split_volume(path)?;
    match detect_format(&resolved.path)? {
        Format::Zip => zip_fmt::verify(&resolved.path, password, name_encoding, progress),
        Format::SevenZ => sevenz_fmt::verify(&resolved.path, password, progress),
        Format::Rar => rar_fmt::verify(&resolved.path, progress),
        Format::Tar | Format::TarGz | Format::TarBz2 | Format::TarXz | Format::TarZst => {
            tar_fmt::verify(&resolved.path, progress)
        }
        Format::Gz | Format::Bz2 | Format::Xz | Format::Zst => {
            tar_fmt::verify_single(&resolved.path, progress)
        }
    }
}

/// 解压写入器：所有格式的解压最终都通过它落盘，保证路径校验与覆盖策略统一。
pub(crate) struct ExtractSink<'a> {
    root: &'a Path,
    policy: OverwritePolicy,
    resolver: Option<&'a dyn Fn(&str) -> ConflictChoice>,
    pub summary: ExtractSummary,
    pending_target: Option<PathBuf>,
    pending_temp: Option<PathBuf>,
    pending_new: bool,
    /// 本次解压新建的文件/目录（按创建顺序），解压失败或取消时倒序删除。
    created: Vec<PathBuf>,
    /// 被覆盖的原有文件先改名备份（备份路径, 原目标路径）。全部成功后才删除备份；
    /// 中途取消或失败时按相反顺序恢复原文件，避免覆盖操作把原文件也一起破坏。
    backups: Vec<(PathBuf, PathBuf)>,
    committed: bool,
}

impl<'a> Drop for ExtractSink<'a> {
    fn drop(&mut self) {
        // 解压中途取消或失败时，不留下写到一半的文件或新建的文件/目录。
        if let Some(temp) = self.pending_temp.take() {
            let _ = std::fs::remove_file(fs_path(&temp));
        }
        if self.committed {
            for (backup, _) in self.backups.drain(..) {
                let _ = std::fs::remove_file(fs_path(&backup));
            }
            return;
        }
        // 先恢复被覆盖的原有文件（倒序，支持同名条目多次覆盖），再清掉本次新建的条目。
        for (backup, target) in self.backups.drain(..).rev() {
            let disk_target = fs_path(&target);
            let disk_backup = fs_path(&backup);
            let _ = std::fs::remove_file(&disk_target);
            if std::fs::rename(&disk_backup, &disk_target).is_err() {
                // 改名失败时退回复制，尽量恢复原文件；仍失败则保留备份文件不删，避免丢数据。
                if std::fs::copy(&disk_backup, &disk_target).is_ok() {
                    let _ = std::fs::remove_file(&disk_backup);
                } else {
                    eprintln!(
                        "[UnzipLite] 无法恢复被覆盖的文件，原文件备份保留在：{}",
                        backup.display()
                    );
                }
            }
        }
        for p in self.created.drain(..).rev() {
            let disk_p = fs_path(&p);
            if p.is_dir() {
                let _ = std::fs::remove_dir(&disk_p);
            } else {
                let _ = std::fs::remove_file(&disk_p);
            }
        }
    }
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
            pending_target: None,
            pending_temp: None,
            pending_new: false,
            created: Vec::new(),
            backups: Vec::new(),
            committed: false,
        }
    }

    /// 逐级创建目录，并把本次新建的目录记入回滚列表。
    fn ensure_dir_tracked(&mut self, dir: &Path) -> Result<(), UnzipError> {
        if dir.as_os_str().is_empty() {
            return Ok(());
        }
        let mut missing = Vec::new();
        let mut cur = Some(dir);
        while let Some(d) = cur {
            if fs_path(d).exists() {
                break;
            }
            missing.push(d.to_path_buf());
            if d == self.root {
                break;
            }
            cur = d.parent();
        }
        if !missing.is_empty() {
            std::fs::create_dir_all(fs_path(dir))?;
            for d in missing.into_iter().rev() {
                self.created.push(d);
            }
        }
        Ok(())
    }

    /// 创建目录条目（同样走路径安全校验）。
    pub fn create_dir(&mut self, raw_name: &str) -> Result<(), UnzipError> {
        let rel = safety::sanitize_entry_path(raw_name)?;
        let target = self.root.join(rel);
        self.ensure_dir_tracked(&target)?;
        Ok(())
    }

    /// 为该条目准备输出文件：走路径安全校验、创建父目录、处理覆盖策略。
    /// 返回 `Ok(None)` 表示按策略跳过；Ask 遇到冲突返回 [`UnzipError::Conflict`]。
    pub fn open_target(&mut self, raw_name: &str) -> Result<Option<std::fs::File>, UnzipError> {
        self.open_target_with_mtime(raw_name, None)
    }

    /// 同 [`Self::open_target`]，并携带压缩包记录的修改时间，用于「保留较新文件」策略。
    pub fn open_target_with_mtime(
        &mut self,
        raw_name: &str,
        mtime: Option<SystemTime>,
    ) -> Result<Option<std::fs::File>, UnzipError> {
        let rel = safety::sanitize_entry_path(raw_name)?;
        let mut target = self.root.join(&rel);
        if fs_path(&target).exists() {
            match self.policy {
                OverwritePolicy::Overwrite => {}
                OverwritePolicy::Skip => {
                    self.summary.files_skipped += 1;
                    return Ok(None);
                }
                OverwritePolicy::Rename => target = unique_target(&target),
                OverwritePolicy::KeepNewer => {
                    if existing_is_newer_or_equal(&target, mtime) {
                        self.summary.files_skipped += 1;
                        return Ok(None);
                    }
                }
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
                            ConflictChoice::KeepNewer => {
                                if existing_is_newer_or_equal(&target, mtime) {
                                    self.summary.files_skipped += 1;
                                    return Ok(None);
                                }
                            }
                            ConflictChoice::Cancel => return Err(UnzipError::Cancelled),
                        }
                    }
                    None => return Err(UnzipError::Conflict(rel.display().to_string())),
                },
            }
        }
        let is_new = !fs_path(&target).exists();
        if let Some(parent) = target.parent() {
            self.ensure_dir_tracked(parent)?;
        }
        // 先写到同目录临时文件，完整写完后再改名成目标文件；
        // 中途取消或出错时只会留下临时文件，由 Drop 删除，不会留下半截目标文件。
        let parent = target.parent().unwrap_or_else(|| Path::new("."));
        let seq = PART_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(".unziplite-part-{}-{seq}.tmp", std::process::id()));
        let file = std::fs::File::create(fs_path(&temp))?;
        // 覆盖已有文件前，先把原文件改名为同目录备份；全部解压成功后再删备份，
        // 失败或取消则由 Drop 还原，保证“覆盖了也还能恢复原文件”。
        if !is_new && fs_path(&target).is_file() {
            let backup = parent.join(format!(".unziplite-bak-{}-{seq}.tmp", std::process::id()));
            if let Err(e) = std::fs::rename(fs_path(&target), fs_path(&backup)) {
                let _ = std::fs::remove_file(fs_path(&temp));
                return Err(e.into());
            }
            self.backups.push((backup, target.clone()));
        }
        self.pending_target = Some(target);
        self.pending_temp = Some(temp);
        self.pending_new = is_new;
        Ok(Some(file))
    }

    pub fn into_summary(mut self) -> ExtractSummary {
        self.committed = true;
        std::mem::take(&mut self.summary)
    }

    pub fn finish_file(&mut self, bytes: u64) -> Result<(), UnzipError> {
        let (Some(target), Some(temp)) = (self.pending_target.take(), self.pending_temp.take())
        else {
            self.summary.files_written += 1;
            self.summary.bytes_written += bytes;
            return Ok(());
        };
        if let Err(e) = std::fs::rename(fs_path(&temp), fs_path(&target)) {
            let _ = std::fs::remove_file(fs_path(&temp));
            self.pending_new = false;
            return Err(e.into());
        }
        if self.pending_new {
            self.created.push(target);
            self.pending_new = false;
        }
        self.summary.files_written += 1;
        self.summary.bytes_written += bytes;
        Ok(())
    }

    fn discard_pending(&mut self) {
        self.pending_target = None;
        self.pending_new = false;
        if let Some(temp) = self.pending_temp.take() {
            let _ = std::fs::remove_file(fs_path(&temp));
        }
    }

    /// 把 reader 的内容写到该条目对应的文件里（带取消检查的分块复制）。
    pub fn write_file(
        &mut self,
        raw_name: &str,
        reader: &mut dyn Read,
        progress: &mut dyn FnMut(&Progress) -> bool,
        p: &mut Progress,
    ) -> Result<u64, UnzipError> {
        self.write_file_with_mtime(raw_name, reader, progress, p, None)
    }

    /// 同 [`Self::write_file`]，并在落盘前把压缩包记录的修改时间写回文件（失败则忽略，不影响解压）。
    pub fn write_file_with_mtime(
        &mut self,
        raw_name: &str,
        reader: &mut dyn Read,
        progress: &mut dyn FnMut(&Progress) -> bool,
        p: &mut Progress,
        mtime: Option<std::time::SystemTime>,
    ) -> Result<u64, UnzipError> {
        let Some(mut out) = self.open_target_with_mtime(raw_name, mtime)? else {
            return Ok(0);
        };
        match copy_with_progress(reader, &mut out, progress, p) {
            Ok(n) => {
                if let Some(t) = mtime {
                    let _ = out.set_modified(t);
                }
                drop(out);
                self.finish_file(n)?;
                Ok(n)
            }
            Err(e) => {
                drop(out);
                self.discard_pending();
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

/// 判断目标位置已有文件是否不旧于压缩包里的条目（用于「保留较新文件」）。
/// 压缩包条目没有修改时间时，为避免误覆盖本机可能更新的文件，选择保留现有文件。
fn existing_is_newer_or_equal(target: &Path, incoming: Option<SystemTime>) -> bool {
    let Some(incoming) = incoming else {
        return true;
    };
    let Ok(md) = std::fs::metadata(fs_path(target)) else {
        return false;
    };
    let Ok(existing) = md.modified() else {
        return false;
    };
    existing >= incoming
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
        if !fs_path(&candidate).exists() {
            return candidate;
        }
    }
    target.to_path_buf()
}

/// 把格式库返回的字符串类错误转成中文可读的损坏提示。
pub(crate) fn corrupt(detail: impl ToString) -> UnzipError {
    UnzipError::Corrupt(detail.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../m0_fixtures")
            .join(name)
    }

    #[test]
    fn verify_passes_for_supported_plain_formats() {
        for name in [
            "zip_plain.zip",
            "zip_gbk.zip",
            "sevenz_plain.7z",
            "rar4_normal.rar",
            "rar5_compressed.rar",
            "rar5_multiple_files.rar",
            "tar_plain.tar",
            "tar_gz.tar.gz",
            "tar_bz2.tar.bz2",
            "tar_xz.tar.xz",
            "tar_zst.tar.zst",
            "single_hello.txt.gz",
            "single_hello.txt.bz2",
            "single_hello.txt.xz",
            "single_hello.txt.zst",
        ] {
            let s = verify(&fixture(name), None, None, None)
                .unwrap_or_else(|e| panic!("{name} 应通过校验：{e}"));
            assert!(s.files_checked >= 1, "{name} 应至少检查 1 个文件");
            assert!(s.bytes_checked > 0, "{name} 应统计已检查字节数");
        }
    }

    #[test]
    fn verify_detects_corrupt_zip() {
        let e = verify(&fixture("corrupt.zip"), None, None, None).unwrap_err();
        assert!(
            matches!(
                e,
                UnzipError::Corrupt(_)
                    | UnzipError::ChecksumMismatch(_)
                    | UnzipError::Truncated(_)
                    | UnzipError::Io(_)
                    | UnzipError::Other(_)
            ),
            "损坏 ZIP 应返回错误：{e}"
        );
        assert!(
            e.to_string().contains("损坏") || e.to_string().contains("校验"),
            "损坏提示应可读：{e}"
        );
    }

    fn test_temp_root(tag: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "unziplite-unit-{tag}-{}-{stamp}",
            std::process::id()
        ))
    }

    #[test]
    fn keep_newer_skips_existing_file_and_overwrites_older() {
        let root = test_temp_root("keepnewer");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), b"local-new").unwrap();
        let existing_time = std::fs::metadata(root.join("a.txt"))
            .unwrap()
            .modified()
            .unwrap();
        let old_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        let new_time = existing_time + std::time::Duration::from_secs(3600);
        let mut p = Progress {
            files_done: 0,
            files_total: 1,
            current_name: String::new(),
            bytes_done: 0,
            bytes_total: 0,
        };
        let mut ok = |_p: &Progress| true;
        {
            let mut sink = ExtractSink::new(&root, OverwritePolicy::KeepNewer, None);
            let mut data: &[u8] = b"archive-old";
            sink.write_file_with_mtime(
                "a.txt",
                &mut data,
                &mut ok,
                &mut p,
                Some(old_time),
            )
            .unwrap();
            let s = sink.into_summary();
            assert_eq!(s.files_skipped, 1);
            assert_eq!(s.files_written, 0);
        }
        assert_eq!(std::fs::read(root.join("a.txt")).unwrap(), b"local-new");
        {
            let mut sink = ExtractSink::new(&root, OverwritePolicy::KeepNewer, None);
            let mut data: &[u8] = b"archive-new";
            sink.write_file_with_mtime(
                "a.txt",
                &mut data,
                &mut ok,
                &mut p,
                Some(new_time),
            )
            .unwrap();
            let s = sink.into_summary();
            assert_eq!(s.files_skipped, 0);
            assert_eq!(s.files_written, 1);
        }
        assert_eq!(std::fs::read(root.join("a.txt")).unwrap(), b"archive-new");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn extracts_long_and_special_character_paths() {
        let root = test_temp_root("longpath");
        std::fs::create_dir_all(&root).unwrap();
        let mut parts = Vec::new();
        for i in 0..8 {
            parts.push(format!("长目录名称_{i}_中文和空格 mixed_case"));
        }
        parts.push("特殊 #&%+()[]".to_string());
        let raw = format!("{}/说明 文件?.txt", parts.join("/"));
        let rel = safety::sanitize_entry_path(&raw).unwrap();
        assert!(
            root.join(&rel).as_os_str().len() > 260,
            "测试路径应超过 260 字符"
        );
        let mut p = Progress {
            files_done: 0,
            files_total: 1,
            current_name: String::new(),
            bytes_done: 0,
            bytes_total: 0,
        };
        let mut ok = |_p: &Progress| true;
        {
            let mut sink = ExtractSink::new(&root, OverwritePolicy::Ask, None);
            let mut data: &[u8] = b"long-path-ok";
            sink.write_file(&raw, &mut data, &mut ok, &mut p).unwrap();
            let s = sink.into_summary();
            assert_eq!(s.files_written, 1);
        }
        let disk = fs_path(&root.join(&rel));
        assert!(disk.is_file(), "长路径文件应成功落盘：{}", disk.display());
        assert_eq!(std::fs::read(&disk).unwrap(), b"long-path-ok");
        let _ = std::fs::remove_dir_all(fs_path(&root));
    }

    #[test]
    fn verify_encrypted_archives_handles_passwords() {
        for name in ["zip_aes256.zip", "zip_zipcrypto.zip", "sevenz_aes.7z"] {
            let p = fixture(name);
            let e = verify(&p, None, None, None).unwrap_err();
            assert!(matches!(e, UnzipError::PasswordRequired), "{name}: {e}");
            let e = verify(&p, Some("wrong-password"), None, None).unwrap_err();
            assert!(matches!(e, UnzipError::WrongPassword), "{name}: {e}");
            let s = verify(&p, Some("123456"), None, None)
                .unwrap_or_else(|e| panic!("{name} 用正确密码应通过：{e}"));
            assert!(s.files_checked >= 1, "{name}");
        }
    }

    #[test]
    fn list_reports_detail_metadata() {
        let zip = list(&fixture("zip_plain.zip"), None).unwrap();
        assert!(
            zip.iter()
                .any(|e| !e.is_dir && e.modified.is_some() && e.crc32.is_some() && e.method.is_some()),
            "ZIP 列表应带修改时间、CRC-32 和压缩方式：{zip:?}"
        );
        let sz = list(&fixture("sevenz_plain.7z"), None).unwrap();
        assert!(
            sz.iter().any(|e| !e.is_dir && e.modified.is_some() && e.crc32.is_some()),
            "7Z 列表应带修改时间和 CRC：{sz:?}"
        );
        for name in ["rar5_compressed.rar", "tar_plain.tar", "tar_gz.tar.gz"] {
            let es = list(&fixture(name), None).unwrap();
            assert!(
                es.iter()
                    .any(|e| !e.is_dir && e.modified.is_some() && e.method.is_some()),
                "{name} 列表应带修改时间和压缩方式：{es:?}"
            );
        }
        let rar = list(&fixture("rar5_compressed.rar"), None).unwrap();
        assert!(
            rar.iter().any(|e| !e.is_dir && e.crc32.is_some()),
            "RAR5 列表应带 CRC-32：{rar:?}"
        );
        let gz = list(&fixture("single_hello.txt.gz"), None).unwrap();
        assert_eq!(gz.len(), 1);
        assert!(gz[0].compressed_size.is_some());
        assert_eq!(gz[0].method.as_deref(), Some("GZIP"));
        assert!(gz[0].crc32.is_some(), "GZ 应能从尾部读出 CRC-32");
    }

    #[test]
    fn verify_can_be_cancelled() {
        let mut calls = 0usize;
        let mut cb = |_p: &Progress| -> bool {
            calls += 1;
            calls < 2
        };
        let e = verify(&fixture("zip_plain.zip"), None, None, Some(&mut cb)).unwrap_err();
        assert!(matches!(e, UnzipError::Cancelled), "{e}");
    }
}
