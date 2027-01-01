//! 可选的 UnRAR 外置模块：只在用户于「关于」窗口主动下载并安装后才可用。
//!
//! 主程序不依赖、不捆绑 UnRAR；没有安装时完全不会调用它。
//! 安装位置：`%APPDATA%\UnzipLite\unrar\UnRAR.exe`（可用环境变量覆盖，便于测试）。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use unzip_core::formats::{
    self, EntryInfo, ExtractOptions, ExtractSummary, OverwritePolicy, Progress,
};
use unzip_core::UnzipError;

const DOWNLOAD_URL: &str = "https://www.rarlab.com/rar/unrarw64.exe";
const RAR5_SIG: &[u8] = b"Rar!\x1a\x07\x01\x00";
const RAR4_SIG: &[u8] = b"Rar!\x1a\x07\x00";

pub fn install_dir() -> PathBuf {
    if let Ok(p) = std::env::var("UNZIPLITE_UNRAR_DIR") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("UnzipLite").join("unrar")
}

/// 返回已经安装好的 UnRAR.exe 路径；没有安装则返回 None。
pub fn installed_path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("UNZIPLITE_UNRAR_PATH") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let p = install_dir().join("UnRAR.exe");
    if p.is_file() {
        Some(p)
    } else {
        None
    }
}

/// 解析 `UnRAR 7.30 x64 freeware` 这样的首行版本输出，返回 `7.30`。
fn parse_version(text: &str) -> Option<String> {
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("UNRAR ") {
            let v = rest.split_whitespace().next()?;
            if v.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn exe_version(exe: &Path) -> Option<String> {
    let mut cmd = Command::new(exe);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().ok()?;
    let text = format!(
        "{}\n{}",
        decode_output(&out.stdout),
        decode_output(&out.stderr)
    );
    parse_version(&text)
}

/// 返回已安装 UnRAR 的版本号（例如 `7.30`）；未安装或读取失败时返回 None。
pub fn installed_version() -> Option<String> {
    installed_path().and_then(|p| exe_version(&p))
}

fn version_parts(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<u64>().ok())
        .collect()
}

/// 比较两个 UnRAR 版本号：a 比 b 新返回正数，相同返回 0，更旧返回负数。
fn compare_versions(a: &str, b: &str) -> i32 {
    let av = version_parts(a);
    let bv = version_parts(b);
    for i in 0..av.len().max(bv.len()) {
        let x = av.get(i).copied().unwrap_or(0);
        let y = bv.get(i).copied().unwrap_or(0);
        if x != y {
            return if x > y { 1 } else { -1 };
        }
    }
    0
}

#[derive(Debug)]
pub enum UnrarUpdate {
    /// 原先未安装，本次从 RARLAB 官方地址下载并安装成功。
    Installed { version: String },
    /// 从 RARLAB 官方地址下载到更新版本并已升级。
    Updated { from: String, to: String },
    /// 官方最新版本与当前已安装版本相同。
    UpToDate { version: String },
}

/// 从 RARLAB 官方地址下载 Windows x64 UnRAR 安装包（自解压包），抽出 UnRAR.exe 和许可声明。
/// 保留给测试与旧调用；界面上的按钮现在走 `check_and_update_official`。
#[allow(dead_code)]
pub fn download_and_install() -> Result<PathBuf, String> {
    let work = temp_work_dir();
    fs::create_dir_all(&work).map_err(|e| crate::trf!("无法创建临时目录：{e}"))?;
    let result = (|| {
        let pkg = download_package(&work)?;
        install_extracted(&pkg.exe_src, &pkg.license_src)
    })();
    let _ = fs::remove_dir_all(&work);
    result
}

/// 检查并跟随 RARLAB 官方地址升级 UnRAR：每次都从官方地址取最新安装包并比对版本；
/// 有新版本才替换，已是最新则不改动现有文件。
pub fn check_and_update_official() -> Result<UnrarUpdate, String> {
    let work = temp_work_dir();
    fs::create_dir_all(&work).map_err(|e| crate::trf!("无法创建临时目录：{e}"))?;
    let result = (|| {
        let pkg = download_package(&work)?;
        let new_ver = pkg.version.clone();
        match installed_path() {
            Some(old_exe) => {
                let old_ver = exe_version(&old_exe);
                if let (Some(old), Some(new)) = (&old_ver, &new_ver) {
                    if compare_versions(new, old) <= 0 {
                        return Ok(UnrarUpdate::UpToDate {
                            version: old.clone(),
                        });
                    }
                }
                install_extracted(&pkg.exe_src, &pkg.license_src)?;
                Ok(UnrarUpdate::Updated {
                    from: old_ver.unwrap_or_default(),
                    to: new_ver.unwrap_or_default(),
                })
            }
            None => {
                install_extracted(&pkg.exe_src, &pkg.license_src)?;
                Ok(UnrarUpdate::Installed {
                    version: new_ver.unwrap_or_default(),
                })
            }
        }
    })();
    let _ = fs::remove_dir_all(&work);
    result
}

fn temp_work_dir() -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("UnzipLite_unrar_{}_{}", std::process::id(), stamp))
}

struct DownloadedUnrar {
    exe_src: PathBuf,
    license_src: PathBuf,
    version: Option<String>,
}

fn download_package(work: &Path) -> Result<DownloadedUnrar, String> {
    let url = std::env::var("UNZIPLITE_UNRAR_DOWNLOAD_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DOWNLOAD_URL.to_string());
    let sfx_path = work.join("unrarw64.exe");

    // Windows 10/11 自带 curl.exe，走系统 TLS 与代理设置，比旧的 URLDownloadToFileW 可靠。
    #[cfg(windows)]
    let mut cmd = Command::new("curl.exe");
    #[cfg(not(windows))]
    let mut cmd = Command::new("curl");
    cmd.args([
        "--location",
        "--fail",
        "--silent",
        "--show-error",
        "--connect-timeout",
        "20",
        "--max-time",
        "180",
        // 官网下载偶发中途断开（curl 18/56），自动重试几次，避免用户看到英文 curl 报错后只能手动再点一次。
        "--retry",
        "3",
        "--retry-delay",
        "2",
        "--retry-all-errors",
        "-o",
    ])
    .arg(&sfx_path)
    .arg(&url)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd
        .output()
        .map_err(|e| crate::trf!("无法启动下载程序 curl：{e}"))?;
    if !out.status.success() {
        let detail = String::from_utf8_lossy(&out.stderr);
        let detail = detail.trim();
        return Err(if detail.is_empty() {
            crate::i18n::tr("下载 UnRAR 失败：网络错误").to_string()
        } else {
            crate::trf!("下载 UnRAR 失败：{detail}")
        });
    }

    let bytes = fs::read(&sfx_path).map_err(|e| crate::trf!("读取下载文件失败：{e}"))?;
    if bytes.len() < 200_000 || &bytes[..2] != b"MZ" {
        return Err(crate::i18n::tr("下载到的 UnRAR 安装包不完整，请稍后重试").to_string());
    }
    let offset = find_subslice(&bytes, RAR5_SIG)
        .or_else(|| find_subslice(&bytes, RAR4_SIG))
        .ok_or_else(|| crate::i18n::tr("下载到的 UnRAR 安装包里没有找到程序数据").to_string())?;
    let payload = work.join("payload.rar");
    fs::write(&payload, &bytes[offset..]).map_err(|e| crate::trf!("写入临时文件失败：{e}"))?;

    // 用内置纯 Rust RAR 读取器解出自解压包里自带的 UnRAR.exe 与 license.txt
    let entries =
        formats::list(&payload, None).map_err(|e| crate::trf!("解析 UnRAR 安装包失败：{e}"))?;
    let has_unrar = entries
        .iter()
        .any(|e| !e.is_dir && e.name.to_ascii_lowercase().ends_with("unrar.exe"));
    let has_license = entries
        .iter()
        .any(|e| !e.is_dir && e.name.to_ascii_lowercase().ends_with("license.txt"));
    if !has_unrar || !has_license {
        return Err(crate::i18n::tr("UnRAR 安装包结构与预期不一致，已取消安装").to_string());
    }
    let extracted = work.join("extracted");
    fs::create_dir_all(&extracted).map_err(|e| crate::trf!("无法创建解压目录：{e}"))?;
    let mut opts = ExtractOptions::new(&extracted);
    opts.overwrite = OverwritePolicy::Overwrite;
    formats::extract(&payload, &opts, None).map_err(|e| crate::trf!("解出 UnRAR 程序失败：{e}"))?;

    let exe_src = find_file_recursive(&extracted, "unrar.exe")
        .ok_or_else(|| crate::i18n::tr("UnRAR 安装包里没有找到 UnRAR.exe").to_string())?;
    let license_src = find_file_recursive(&extracted, "license.txt")
        .ok_or_else(|| crate::i18n::tr("UnRAR 安装包里没有找到 license.txt").to_string())?;
    let meta = fs::metadata(&exe_src).map_err(|e| e.to_string())?;
    if meta.len() < 100_000 {
        return Err(crate::i18n::tr("解出的 UnRAR.exe 不完整，已取消安装").to_string());
    }
    let version = exe_version(&exe_src);
    Ok(DownloadedUnrar {
        exe_src,
        license_src,
        version,
    })
}

fn install_extracted(exe_src: &Path, license_src: &Path) -> Result<PathBuf, String> {
    let dir = install_dir();
    fs::create_dir_all(&dir).map_err(|e| crate::trf!("无法创建 UnRAR 目录：{e}"))?;
    let target = dir.join("UnRAR.exe");
    let tmp_target = dir.join("UnRAR.tmp");
    fs::copy(exe_src, &tmp_target).map_err(|e| crate::trf!("安装 UnRAR.exe 失败：{e}"))?;
    fs::rename(&tmp_target, &target)
        .or_else(|_| {
            let _ = fs::remove_file(&target);
            fs::rename(&tmp_target, &target)
        })
        .map_err(|e| crate::trf!("安装 UnRAR.exe 失败：{e}"))?;
    let _ = fs::copy(license_src, dir.join("license.txt"));
    Ok(target)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn find_file_recursive(dir: &Path, lower_name: &str) -> Option<PathBuf> {
    let rd = fs::read_dir(dir).ok()?;
    for ent in rd.flatten() {
        let p = ent.path();
        if p.is_dir() {
            if let Some(found) = find_file_recursive(&p, lower_name) {
                return Some(found);
            }
        } else if p
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase() == lower_name)
            .unwrap_or(false)
        {
            return Some(p);
        }
    }
    None
}

/// 把 `.rar.001/.002...` 连续分卷临时拼成一个完整 RAR，结束后自动删除。
struct SplitGuard {
    path: PathBuf,
    temp: Option<PathBuf>,
}

impl Drop for SplitGuard {
    fn drop(&mut self) {
        if let Some(t) = &self.temp {
            let _ = fs::remove_file(t);
        }
    }
}

fn resolve_rar_split(path: &Path) -> Result<SplitGuard, UnzipError> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    if !lower.ends_with(".rar.001") {
        return Ok(SplitGuard {
            path: path.to_path_buf(),
            temp: None,
        });
    }
    let base_name = &name[..name.len() - 4];
    let Some(parent) = path.parent() else {
        return Ok(SplitGuard {
            path: path.to_path_buf(),
            temp: None,
        });
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp = std::env::temp_dir().join(format!(
        "unziplite_unrar_split_{}_{}.rar",
        std::process::id(),
        stamp
    ));
    let mut out = fs::File::create(&temp)?;
    let mut n = 1u32;
    loop {
        let part = parent.join(format!("{base_name}.{n:03}"));
        if !part.is_file() {
            break;
        }
        let mut f = fs::File::open(&part)?;
        std::io::copy(&mut f, &mut out)?;
        n += 1;
    }
    if n == 1 {
        let _ = fs::remove_file(&temp);
        return Err(UnzipError::Other(crate::trf!(
            "找不到分卷文件：缺少 {base_name}.002"
        )));
    }
    Ok(SplitGuard {
        path: temp.clone(),
        temp: Some(temp),
    })
}

fn decode_output(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let (cow, _, _) = encoding_rs::GBK.decode(bytes);
            cow.into_owned()
        }
    }
}

fn password_switch(password: Option<&str>) -> String {
    match password {
        Some(p) if !p.is_empty() => format!("-p{p}"),
        _ => "-p-".to_string(),
    }
}

fn run_unrar(
    exe: &Path,
    args: &[String],
    cwd: Option<&Path>,
) -> Result<std::process::Output, UnzipError> {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.output()
        .map_err(|e| UnzipError::Other(crate::trf!("无法启动 UnRAR：{e}")))
}

fn map_exit(code: Option<i32>, had_password: bool, output: &str) -> UnzipError {
    // UnRAR 对“密码不对”的退出码不统一：RAR5 返回 11，RAR4 返回 3 并在输出里写
    // “Checksum error in the encrypted file ... wrong password”。先看输出里的密码提示，
    // 避免 RAR4 的密码错误被误报成“压缩包已损坏”。
    let lower = output.to_ascii_lowercase();
    if lower.contains("incorrect password")
        || lower.contains("wrong password")
        || lower.contains("checksum error in the encrypted file")
    {
        return if had_password {
            UnzipError::WrongPassword
        } else {
            UnzipError::PasswordRequired
        };
    }
    match code {
        Some(0) | Some(1) | Some(10) => UnzipError::Cancelled, // 仅作占位，不会从这里返回成功
        Some(11) => {
            if had_password {
                UnzipError::WrongPassword
            } else {
                UnzipError::PasswordRequired
            }
        }
        Some(3) => UnzipError::Corrupt(crate::i18n::tr("RAR 数据校验失败").to_string()),
        Some(2) => UnzipError::Corrupt(crate::i18n::tr("RAR 文件损坏或不是有效的 RAR").to_string()),
        Some(5) | Some(6) | Some(9) => UnzipError::Other(crate::trf!(
            "无法写入解压文件：{}",
            first_error_line(output)
        )),
        Some(4) => UnzipError::Other(crate::i18n::tr("RAR 被占用或已锁定").to_string()),
        Some(7) => UnzipError::Other(crate::i18n::tr("UnRAR 不接受当前参数").to_string()),
        Some(8) => UnzipError::Other(crate::i18n::tr("内存不足，UnRAR 无法继续").to_string()),
        Some(c) => UnzipError::Other(crate::trf!(
            "UnRAR 解压失败（退出码 {c}）：{}",
            first_error_line(output)
        )),
        None => UnzipError::Other(crate::i18n::tr("UnRAR 异常退出").to_string()),
    }
}

fn first_error_line(output: &str) -> String {
    output
        .lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty() && !l.starts_with("UNRAR "))
        .unwrap_or(crate::i18n::tr("未知错误"))
        .to_string()
}

/// 用 UnRAR 列出压缩包内容（用于内置引擎无法读取的加密 RAR，例如加密文件名）。
pub fn list_archive(
    exe: &Path,
    archive: &Path,
    password: Option<&str>,
) -> Result<Vec<EntryInfo>, UnzipError> {
    let resolved = resolve_rar_split(archive)?;
    let args = vec![
        "lt".to_string(),
        "-c-".to_string(),
        password_switch(password),
        "--".to_string(),
        resolved.path.to_string_lossy().into_owned(),
    ];
    let out = run_unrar(exe, &args, None)?;
    let text = format!(
        "{}\n{}",
        decode_output(&out.stdout),
        decode_output(&out.stderr)
    );
    match out.status.code() {
        Some(0) | Some(1) => {}
        code => {
            return Err(map_exit(
                code,
                password.is_some_and(|p| !p.is_empty()),
                &text,
            ))
        }
    }
    let entries = parse_lt(&text);
    if entries.is_empty() {
        // 空压缩包也会返回成功；真正失败的情况已在退出码处理
        return Ok(entries);
    }
    Ok(entries)
}

fn parse_lt(text: &str) -> Vec<EntryInfo> {
    let mut out = Vec::new();
    let mut name: Option<String> = None;
    let mut ty: Option<String> = None;
    let mut size: u64 = 0;
    let mut packed: Option<u64> = None;
    let mut encrypted = false;

    let mut flush = |name: &mut Option<String>,
                     ty: &mut Option<String>,
                     size: &mut u64,
                     packed: &mut Option<u64>,
                     encrypted: &mut bool| {
        if let Some(n) = name.take() {
            let is_dir = ty
                .as_deref()
                .map(|t| t.eq_ignore_ascii_case("Directory"))
                .unwrap_or(false);
            let mut norm = n.replace('\\', "/");
            if is_dir && !norm.ends_with('/') {
                norm.push('/');
            }
            let index = out.len();
            out.push(EntryInfo {
                index,
                name: norm,
                size: *size,
                size_known: true,
                compressed_size: *packed,
                modified: None,
                crc32: None,
                // 外置 UnRAR 的详细列表不给出逐条压缩方式，详细信息里显示“—”
                method: None,
                is_dir,
                encrypted: *encrypted,
                note: if ty
                    .as_deref()
                    .map(|t| t.to_ascii_lowercase().contains("link"))
                    .unwrap_or(false)
                {
                    Some(crate::i18n::tr("链接条目（解压时跳过）").to_string())
                } else {
                    None
                },
            });
        }
        *ty = None;
        *size = 0;
        *packed = None;
        *encrypted = false;
    };

    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("Name:") {
            // 新条目的 Name 行出现前，先把上一条收尾
            flush(&mut name, &mut ty, &mut size, &mut packed, &mut encrypted);
            let val = rest.strip_prefix(' ').unwrap_or(rest);
            name = Some(val.to_string());
        } else if let Some(rest) = trimmed.strip_prefix("Type:") {
            if name.is_some() {
                ty = Some(rest.trim().to_string());
            }
        } else if let Some(rest) = trimmed.strip_prefix("Size:") {
            if name.is_some() {
                if let Ok(v) = rest.trim().parse::<u64>() {
                    size = v;
                }
            }
        } else if let Some(rest) = trimmed.strip_prefix("Packed size:") {
            if name.is_some() {
                packed = rest.trim().parse::<u64>().ok();
            }
        } else if let Some(rest) = trimmed.strip_prefix("Flags:") {
            if name.is_some() && rest.to_ascii_lowercase().contains("encrypted") {
                encrypted = true;
            }
        } else if trimmed.is_empty() {
            flush(&mut name, &mut ty, &mut size, &mut packed, &mut encrypted);
        }
    }
    flush(&mut name, &mut ty, &mut size, &mut packed, &mut encrypted);
    out
}

/// 与内置引擎共用同一套路径安全规则：拒绝绝对路径、`..`、盘符/数据流、
/// Windows 保留设备名（含 CONIN$/CONOUT$）以及以点或空格结尾的路径段。
fn safe_rel_path(name: &str) -> Option<PathBuf> {
    unzip_core::safety::sanitize_entry_path(name).ok()
}

/// 用 UnRAR 解压。`entries` 是当前列表（索引与 `selected` 对应）。
/// 冲突处理：按条目预先询问界面，再用 UnRAR 的 -o+/-or 分批处理，跳过的条目不解。
#[allow(clippy::too_many_arguments)]
pub fn extract_archive(
    exe: &Path,
    archive: &Path,
    dest: &Path,
    password: Option<&str>,
    overwrite: OverwritePolicy,
    resolver: Option<&dyn Fn(&str) -> formats::ConflictChoice>,
    selected: Option<&[usize]>,
    entries: &[EntryInfo],
    mut progress: Option<&mut dyn FnMut(&Progress) -> bool>,
) -> Result<ExtractSummary, UnzipError> {
    fs::create_dir_all(dest)?;
    let resolved = resolve_rar_split(archive)?;

    let wanted: Vec<&EntryInfo> = entries
        .iter()
        .filter(|e| !e.is_dir && selected.is_none_or(|sel| sel.contains(&e.index)))
        .collect();
    let files_total = wanted.len();
    let bytes_total: u64 = wanted.iter().map(|e| e.size).sum();
    // 链接条目在列表里标了“解压时跳过”；只要存在链接条目，就不能让 UnRAR 整包解压，
    // 必须逐个指定普通文件，避免把链接条目一并创建出来。
    let has_link_entries = entries
        .iter()
        .any(|e| !e.is_dir && e.note.as_deref().is_some_and(|n| n.contains("链接条目")));

    let mut go_overwrite: Vec<&EntryInfo> = Vec::new();
    let mut go_rename: Vec<&EntryInfo> = Vec::new();
    let mut skipped = 0usize;

    let keep_existing = |target: &std::path::Path, entry: &EntryInfo| -> bool {
        let Some(modified) = entry.modified else {
            return true;
        };
        let Ok(meta) = fs::metadata(target) else {
            return false;
        };
        let Ok(m) = meta.modified() else {
            return false;
        };
        let existing = m
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        existing >= modified
    };

    for e in &wanted {
        let Some(rel) = safe_rel_path(&e.name) else {
            skipped += 1;
            continue;
        };
        let target = dest.join(&rel);
        let exists = target.exists();
        match overwrite {
            OverwritePolicy::Ask => {
                if exists {
                    match resolver {
                        Some(resolve) => match resolve(&rel.display().to_string()) {
                            formats::ConflictChoice::Overwrite => go_overwrite.push(e),
                            formats::ConflictChoice::Skip => {
                                skipped += 1;
                            }
                            formats::ConflictChoice::Rename => go_rename.push(e),
                            formats::ConflictChoice::KeepNewer => {
                                if keep_existing(&target, e) {
                                    skipped += 1;
                                } else {
                                    go_overwrite.push(e);
                                }
                            }
                            formats::ConflictChoice::Cancel => return Err(UnzipError::Cancelled),
                        },
                        None => return Err(UnzipError::Conflict(rel.display().to_string())),
                    }
                } else {
                    go_overwrite.push(e);
                }
            }
            OverwritePolicy::Overwrite => go_overwrite.push(e),
            OverwritePolicy::Skip => {
                if exists {
                    skipped += 1;
                } else {
                    go_overwrite.push(e);
                }
            }
            OverwritePolicy::Rename => {
                if exists {
                    go_rename.push(e);
                } else {
                    go_overwrite.push(e);
                }
            }
            OverwritePolicy::KeepNewer => {
                if exists && keep_existing(&target, e) {
                    skipped += 1;
                } else {
                    go_overwrite.push(e);
                }
            }
        }
    }

    let mut summary = ExtractSummary {
        files_written: 0,
        files_skipped: skipped,
        bytes_written: 0,
    };

    let total_groups = (!go_overwrite.is_empty() as usize) + (!go_rename.is_empty() as usize);
    let mut group_idx = 0usize;
    let mut p = Progress {
        files_done: 0,
        files_total,
        current_name: String::new(),
        bytes_done: 0,
        bytes_total,
    };

    for (list, switch) in [(&go_overwrite, "-o+"), (&go_rename, "-or")] {
        if list.is_empty() {
            continue;
        }
        group_idx += 1;
        p.current_name = crate::trf!("解压中（第 {group_idx}/{total_groups} 批）");
        if let Some(cb) = progress.as_deref_mut() {
            if !cb(&p) {
                return Err(UnzipError::Cancelled);
            }
        }
        let extract_all =
            selected.is_none() && skipped == 0 && list.len() == wanted.len() && !has_link_entries;
        let mut args = vec![
            "x".to_string(),
            "-y".to_string(),
            switch.to_string(),
            "-c-".to_string(),
            password_switch(password),
            "--".to_string(),
            resolved.path.to_string_lossy().into_owned(),
        ];
        if !extract_all {
            // 逐个指定文件名（UnRAR 用反斜杠分隔路径）
            for e in list.iter() {
                args.push(e.name.replace('/', "\\"));
            }
        }
        let out = run_unrar(exe, &args, Some(dest))?;
        let text = format!(
            "{}\n{}",
            decode_output(&out.stdout),
            decode_output(&out.stderr)
        );
        match out.status.code() {
            Some(0) | Some(1) | Some(10) => {}
            code => {
                return Err(map_exit(
                    code,
                    password.is_some_and(|p| !p.is_empty()),
                    &text,
                ))
            }
        }
        for e in list.iter() {
            summary.files_written += 1;
            summary.bytes_written += e.size;
            p.files_done += 1;
        }
        p.bytes_done = summary.bytes_written.min(bytes_total);
    }

    if let Some(cb) = progress {
        let _ = cb(&p);
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lt_technical_listing() {
        let sample = "\nUNRAR 7.30 x64 freeware\n\nArchive: D:\\x.rar\nDetails: RAR 5\n\n        Name: dir\\a.txt\n        Type: File\n        Size: 18\n Packed size: 48\n       Flags: encrypted \n\n        Name: dir\n        Type: Directory\n\n";
        let entries = parse_lt(sample);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "dir/a.txt");
        assert_eq!(entries[0].size, 18);
        assert!(entries[0].encrypted);
        assert_eq!(entries[1].name, "dir/");
        assert!(entries[1].is_dir);
    }

    #[test]
    fn parses_unrar_version_output() {
        assert_eq!(
            parse_version("UNRAR 7.30 x64 freeware      Copyright (c) 1993-2026 Alexander Roshal")
                .as_deref(),
            Some("7.30")
        );
        assert_eq!(parse_version("Usage: UNRAR ...").as_deref(), None);
        assert!(compare_versions("7.30", "7.29") > 0);
        assert!(compare_versions("7.30", "7.30") == 0);
        assert!(compare_versions("7.9", "7.30") < 0);
        assert!(compare_versions("8.0", "7.99") > 0);
    }

    #[test]
    fn rar4_checksum_error_is_password_error() {
        let out = "Checksum error in the encrypted file foo.txt. Corrupt file or wrong password.";
        assert!(matches!(
            map_exit(Some(3), false, out),
            UnzipError::PasswordRequired
        ));
        assert!(matches!(
            map_exit(Some(3), true, out),
            UnzipError::WrongPassword
        ));
        assert!(matches!(
            map_exit(Some(11), true, ""),
            UnzipError::WrongPassword
        ));
        assert!(matches!(
            map_exit(Some(3), true, "Data error in foo.txt"),
            UnzipError::Corrupt(_)
        ));
    }

    #[test]
    #[ignore]
    fn checks_and_updates_official_unrar_in_temp_dir() {
        let dir =
            std::env::temp_dir().join(format!("unziplite_unrar_check_{}", std::process::id()));
        std::env::set_var("UNZIPLITE_UNRAR_DIR", &dir);
        std::env::remove_var("UNZIPLITE_UNRAR_PATH");
        let first = check_and_update_official().expect("first install/check");
        match first {
            UnrarUpdate::Installed { version } => assert!(!version.is_empty()),
            other => panic!("expected Installed, got {other:?}"),
        }
        let second = check_and_update_official().expect("second check");
        match second {
            UnrarUpdate::UpToDate { version } => assert!(!version.is_empty()),
            other => panic!("expected UpToDate, got {other:?}"),
        }
        let _ = fs::remove_dir_all(&dir);
        std::env::remove_var("UNZIPLITE_UNRAR_DIR");
    }

    #[test]
    #[ignore]
    fn downloads_and_installs_unrar_from_official_site() {
        let dir = std::env::temp_dir().join(format!("unziplite_unrar_test_{}", std::process::id()));
        std::env::set_var("UNZIPLITE_UNRAR_DIR", &dir);
        let exe = download_and_install().expect("download and install");
        assert!(exe.is_file());
        let list = list_archive(
            &exe,
            Path::new(r"D:\解压软件\UnzipLite\m0_fixtures\rar4_unicode.rar"),
            None,
        )
        .expect("list unicode rar");
        assert!(list.iter().any(|e| e.name.contains("新しいフォルダ")));

        // 普通 RAR 用 UnRAR 解压（覆盖 x 命令、-o+ 与当前目录写法）
        let dest = dir.join("out_multi");
        let multi = Path::new(r"D:\解压软件\UnzipLite\m0_fixtures\rar5_multiple_files.rar");
        let entries = list_archive(&exe, multi, None).expect("list multi");
        let s = extract_archive(
            &exe,
            multi,
            &dest,
            None,
            OverwritePolicy::Overwrite,
            None,
            None,
            &entries,
            None,
        )
        .expect("extract multi");
        assert!(s.files_written >= 1, "summary {s:?}");
        assert!(
            dest.join(&entries[0].name).exists(),
            "first entry should exist: {}",
            entries[0].name
        );

        // 加密 RAR：错密码应返回 WrongPassword，未给密码应返回 PasswordRequired
        let enc = Path::new(r"D:\解压软件\UnzipLite\m0_fixtures\rar5_encrypted.rar");
        let enc_entries = list_archive(&exe, enc, None).expect("encrypted data list names");
        let dest_enc = dir.join("out_enc");
        let e1 = extract_archive(
            &exe,
            enc,
            &dest_enc,
            None,
            OverwritePolicy::Overwrite,
            None,
            None,
            &enc_entries,
            None,
        )
        .unwrap_err();
        assert!(matches!(e1, UnzipError::PasswordRequired), "got {e1:?}");
        let e2 = extract_archive(
            &exe,
            enc,
            &dest_enc,
            Some("definitely-wrong-pw"),
            OverwritePolicy::Overwrite,
            None,
            None,
            &enc_entries,
            None,
        )
        .unwrap_err();
        assert!(matches!(e2, UnzipError::WrongPassword), "got {e2:?}");

        // RAR4 加密样本：UnRAR 对错密码返回退出码 3，必须正确识别为密码错误并能用正确密码解压
        let enc4 = Path::new(r"D:\解压软件\UnzipLite\m0_fixtures\rar4_encrypted.rar");
        let enc4_entries = list_archive(&exe, enc4, None).expect("rar4 list names");
        let dest_enc4 = dir.join("out_enc4");
        let e3 = extract_archive(
            &exe,
            enc4,
            &dest_enc4,
            None,
            OverwritePolicy::Overwrite,
            None,
            None,
            &enc4_entries,
            None,
        )
        .unwrap_err();
        assert!(matches!(e3, UnzipError::PasswordRequired), "got {e3:?}");
        extract_archive(
            &exe,
            enc4,
            &dest_enc4,
            Some("12345678"),
            OverwritePolicy::Overwrite,
            None,
            None,
            &enc4_entries,
            None,
        )
        .expect("extract rar4 with correct password");
        assert!(dest_enc4.join("foo.txt").exists());
        assert!(dest_enc4.join("bar.txt").exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
