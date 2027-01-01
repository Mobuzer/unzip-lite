//! 程序自身的内置更新渠道：只读取 GitHub Releases 的正式版本，不偷偷替换程序。
//!
//! - 检查：优先 GitHub Releases API，遇到限流/失败时退回 releases/latest 重定向。
//! - 下载：只使用 Release 里的安装程序与 SHA256SUMS.txt，并用 curl.exe 走系统网络设置。
//! - 校验：下载完成后计算 SHA-256，必须与 Release 公布值一致。
//! - 安装：仅安装版原位升级（启动 Inno Setup 安装程序）；便携版只打开发布页，不强行套安装器。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = "Mobuzer/unzip-lite";
const API_LATEST: &str = "https://api.github.com/repos/Mobuzer/unzip-lite/releases/latest";
const RELEASES_LATEST: &str = "https://github.com/Mobuzer/unzip-lite/releases/latest";

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub version: String,
    pub body: String,
    pub release_url: String,
    pub installer_url: String,
    pub installer_name: String,
    pub sha_url: String,
}

/// 用 Windows 自带 curl.exe 请求，避免给主程序增加 HTTP 依赖。
fn run_curl(args: &[String]) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    let mut cmd = Command::new("curl.exe");
    #[cfg(not(windows))]
    let mut cmd = Command::new("curl");
    cmd.args(args)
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
            crate::i18n::tr("网络请求失败").to_string()
        } else {
            detail.to_string()
        });
    }
    Ok(out.stdout)
}

fn curl_to_file(url: &str, dest: &Path, max_time: &str) -> Result<(), String> {
    let args: Vec<String> = vec![
        "--location".into(),
        "--fail".into(),
        "--silent".into(),
        "--show-error".into(),
        "--connect-timeout".into(),
        "15".into(),
        "--max-time".into(),
        max_time.into(),
        "-A".into(),
        format!("UnzipLite/{CURRENT_VERSION}"),
        "-o".into(),
        dest.to_string_lossy().into_owned(),
        url.to_string(),
    ];
    run_curl(&args).map(|_| ())
}

/// 解析 `v0.5.19` / `0.5.19` 这类版本号，返回按点分隔的数字部分。
fn version_parts(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<u64>().ok())
        .collect()
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    let a = version_parts(latest);
    let b = version_parts(current);
    if a.is_empty() {
        return false;
    }
    for i in 0..a.len().max(b.len()) {
        let av = a.get(i).copied().unwrap_or(0);
        let bv = b.get(i).copied().unwrap_or(0);
        if av != bv {
            return av > bv;
        }
    }
    false
}

fn normalize_version(tag: &str) -> String {
    tag.trim().trim_start_matches(['v', 'V']).to_string()
}

fn asset_url(version: &str, name: &str) -> String {
    format!("https://github.com/{REPO}/releases/download/v{version}/{name}")
}

fn release_page(version: &str) -> String {
    format!("https://github.com/{REPO}/releases/tag/v{version}")
}

/// 从 GitHub API JSON 构造更新信息（仅使用正式 Release 资产）。
fn parse_api_release(body: &[u8]) -> Result<UpdateInfo, String> {
    let v: serde_json::Value =
        serde_json::from_slice(body).map_err(|e| crate::trf!("解析更新信息失败：{e}"))?;
    let version = v
        .get("tag_name")
        .and_then(|x| x.as_str())
        .map(normalize_version)
        .ok_or_else(|| crate::i18n::tr("更新信息里没有版本号").to_string())?;
    if version.is_empty() || version_parts(&version).is_empty() {
        return Err(crate::i18n::tr("更新信息里的版本号无效").to_string());
    }
    let installer_name = format!("UnzipLite-v{version}-installer.exe");
    let mut installer_url = asset_url(&version, &installer_name);
    let mut sha_url = asset_url(&version, "SHA256SUMS.txt");
    if let Some(assets) = v.get("assets").and_then(|a| a.as_array()) {
        for a in assets {
            let Some(name) = a.get("name").and_then(|n| n.as_str()) else {
                continue;
            };
            let Some(url) = a.get("browser_download_url").and_then(|u| u.as_str()) else {
                continue;
            };
            if name == installer_name {
                installer_url = url.to_string();
            } else if name.eq_ignore_ascii_case("SHA256SUMS.txt") {
                sha_url = url.to_string();
            }
        }
    }
    let release_url = v
        .get("html_url")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| release_page(&version));
    let body_text = v
        .get("body")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    Ok(UpdateInfo {
        version,
        body: body_text,
        release_url,
        installer_url,
        installer_name,
        sha_url,
    })
}

/// API 限流或不可用时，走 releases/latest 的最终跳转 URL 取版本号，再按 Release 约定拼资产地址。
fn fallback_latest() -> Result<UpdateInfo, String> {
    let args: Vec<String> = vec![
        "--location".into(),
        "--head".into(),
        "--silent".into(),
        "--show-error".into(),
        "--connect-timeout".into(),
        "15".into(),
        "--max-time".into(),
        "30".into(),
        "--output".into(),
        if cfg!(windows) {
            "NUL".into()
        } else {
            "/dev/null".into()
        },
        "--write-out".into(),
        "%{url_effective}".into(),
        "-A".into(),
        format!("UnzipLite/{CURRENT_VERSION}"),
        RELEASES_LATEST.into(),
    ];
    let out = run_curl(&args)?;
    let eff = String::from_utf8_lossy(&out);
    let eff = eff.trim();
    let version = eff
        .rsplit('/')
        .next()
        .map(normalize_version)
        .filter(|v| !v.is_empty() && !version_parts(v).is_empty())
        .ok_or_else(|| crate::i18n::tr("无法从发布页获取最新版本号").to_string())?;
    let installer_name = format!("UnzipLite-v{version}-installer.exe");
    let installer_url = asset_url(&version, &installer_name);
    // 轻量确认安装包确实存在，避免给用户一个 404 的更新提示。
    let check_args: Vec<String> = vec![
        "--location".into(),
        "--head".into(),
        "--silent".into(),
        "--show-error".into(),
        "--connect-timeout".into(),
        "15".into(),
        "--max-time".into(),
        "30".into(),
        "--output".into(),
        if cfg!(windows) {
            "NUL".into()
        } else {
            "/dev/null".into()
        },
        "--write-out".into(),
        "%{http_code}".into(),
        "-A".into(),
        format!("UnzipLite/{CURRENT_VERSION}"),
        installer_url.clone(),
    ];
    let code = run_curl(&check_args)?;
    if String::from_utf8_lossy(&code).trim() != "200" {
        return Err(crate::i18n::tr("最新版本还没有可用的安装包").to_string());
    }
    Ok(UpdateInfo {
        body: String::new(),
        release_url: release_page(&version),
        installer_url,
        installer_name,
        sha_url: asset_url(&version, "SHA256SUMS.txt"),
        version,
    })
}

/// 检查最新正式版；与 `current` 比较，有更新时返回 `Some`。
fn check_latest_for(current: &str) -> Result<(String, Option<UpdateInfo>), String> {
    let api_args: Vec<String> = vec![
        "--location".into(),
        "--fail".into(),
        "--silent".into(),
        "--show-error".into(),
        "--connect-timeout".into(),
        "15".into(),
        "--max-time".into(),
        "30".into(),
        "-H".into(),
        "Accept: application/vnd.github+json".into(),
        "-A".into(),
        format!("UnzipLite/{CURRENT_VERSION}"),
        API_LATEST.into(),
    ];
    let info = match run_curl(&api_args).and_then(|b| parse_api_release(&b)) {
        Ok(info) => info,
        Err(_) => fallback_latest()?,
    };
    if is_newer(&info.version, current) {
        Ok((info.version.clone(), Some(info)))
    } else {
        Ok((info.version.clone(), None))
    }
}

pub fn check_latest() -> Result<(String, Option<UpdateInfo>), String> {
    check_latest_for(CURRENT_VERSION)
}

fn parse_sha_for(text: &str, asset_name: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        // 兼容 `hash  filename`、`hash *filename` 和 `hash filename`
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next().unwrap_or("").trim_start_matches('*');
        if hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
            && name.eq_ignore_ascii_case(asset_name)
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn sha256_file(path: &Path) -> Result<String, String> {
    use std::io::Read as _;
    let mut f = fs::File::open(path).map_err(|e| crate::trf!("读取安装包失败：{e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| crate::trf!("计算校验值失败：{e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    Ok(out)
}

/// 下载 Release 安装包并校验 SHA-256；成功后返回安装 Package 的本地路径。
pub fn download_update(info: &UpdateInfo) -> Result<PathBuf, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dir =
        std::env::temp_dir().join(format!("UnzipLite_update_{}_{}", std::process::id(), stamp));
    fs::create_dir_all(&dir).map_err(|e| crate::trf!("无法创建更新临时目录：{e}"))?;
    let sha_path = dir.join("SHA256SUMS.txt");
    curl_to_file(&info.sha_url, &sha_path, "60")
        .map_err(|e| crate::trf!("下载校验文件失败：{e}"))?;
    let sha_text =
        fs::read_to_string(&sha_path).map_err(|e| crate::trf!("读取校验文件失败：{e}"))?;
    let expected = parse_sha_for(&sha_text, &info.installer_name)
        .ok_or_else(|| crate::i18n::tr("发布包里没有找到安装包的校验值").to_string())?;
    let installer_path = dir.join(&info.installer_name);
    curl_to_file(&info.installer_url, &installer_path, "600")
        .map_err(|e| crate::trf!("下载安装包失败：{e}"))?;
    let meta = fs::metadata(&installer_path).map_err(|e| crate::trf!("读取安装包失败：{e}"))?;
    if meta.len() < 1_000_000 {
        let _ = fs::remove_dir_all(&dir);
        return Err(crate::i18n::tr("下载到的安装包不完整，请稍后重试").to_string());
    }
    let actual = sha256_file(&installer_path)?;
    if !actual.eq_ignore_ascii_case(&expected) {
        let _ = fs::remove_dir_all(&dir);
        return Err(crate::i18n::tr("安装包校验失败，已丢弃下载的文件").to_string());
    }
    Ok(installer_path)
}

/// 当前程序是否由安装程序安装（安装目录里存在 Inno Setup 的 unins000.exe）。
pub fn is_installed_build() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .map(|d| d.join("unins000.exe").is_file())
        .unwrap_or(false)
}

/// 便携版所在目录是否可写。便携版解压到 Program Files 等受保护目录时不可写，
/// 更新提示需要明确告知无法就地替换，只能下载新便携包。
pub fn portable_dir_writable() -> bool {
    let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    else {
        return false;
    };
    let probe = dir.join(format!(
        ".unziplite-write-test-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// 启动新版本安装程序做原位升级，保留语言、设置与密码库。
pub fn launch_installer(installer: &Path, english: bool) -> Result<(), String> {
    if !installer.is_file() {
        return Err(crate::i18n::tr("安装包文件不存在").to_string());
    }
    let lang = if english {
        "/LANG=english"
    } else {
        "/LANG=chinesesimplified"
    };
    let mut cmd = Command::new(installer);
    cmd.args([lang, "/NORESTART", "/CLOSEAPPLICATIONS"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| crate::trf!("启动安装程序失败：{e}"))
}

/// 用系统默认浏览器打开链接（用于便携版打开发布页）。
pub fn open_url(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
        let op = wide("open");
        let file = wide(url);
        let ret = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if ret as isize > 32 {
            Ok(())
        } else {
            Err(crate::i18n::tr("无法打开浏览器").to_string())
        }
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// 从 Release 正文里按当前语言截取一小段更新摘要，供「关于」窗口直接显示。
pub fn notes_summary(info: &UpdateInfo, english: bool) -> String {
    let body = info.body.trim();
    if body.is_empty() {
        return String::new();
    }
    // Release 正文是「中文说明 + --- + English」的双语合并格式。
    let section = if let Some((zh, rest)) = body.split_once("\n---\n") {
        if english {
            rest.trim()
        } else {
            zh.trim()
        }
    } else {
        body
    };
    let mut lines: Vec<String> = Vec::new();
    for raw in section.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.starts_with('#')
            || line.starts_with("发布时间")
            || line.starts_with("Released")
        {
            continue;
        }
        let cleaned = line
            .trim_start_matches("- ")
            .trim_start_matches("* ")
            .replace("**", "")
            .replace('`', "");
        if cleaned.is_empty() {
            continue;
        }
        lines.push(cleaned);
        if lines.len() >= 4 {
            break;
        }
    }
    let joined = lines.join("\n");
    let max_chars = 320usize;
    if joined.chars().count() > max_chars {
        let cut: String = joined.chars().take(max_chars).collect();
        format!("{cut}…")
    } else {
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("0.5.20", "0.5.19"));
        assert!(is_newer("0.6.0", "0.5.19"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("0.5.19", "0.5.19"));
        assert!(!is_newer("0.5.18", "0.5.19"));
        assert!(!is_newer("", "0.5.19"));
        assert!(!is_newer("0.5.19", "0.5.19.0"));
    }

    #[test]
    fn parses_sha_lines() {
        let text = "abc\nf927024fdf0df1d73548bd7608f9b9d6a1385bde6bc5593ca60c76d4485230f8  UnzipLite-v0.5.19-installer.exe\n";
        assert_eq!(
            parse_sha_for(text, "UnzipLite-v0.5.19-installer.exe").as_deref(),
            Some("f927024fdf0df1d73548bd7608f9b9d6a1385bde6bc5593ca60c76d4485230f8")
        );
        assert_eq!(parse_sha_for(text, "other.exe"), None);
    }

    #[test]
    fn parses_api_release() {
        let raw = br#"{
            "tag_name":"v0.5.20","html_url":"https://github.com/Mobuzer/unzip-lite/releases/tag/v0.5.20","body":"notes",
            "assets":[
              {"name":"UnzipLite-v0.5.20-installer.exe","browser_download_url":"https://example.com/i.exe"},
              {"name":"SHA256SUMS.txt","browser_download_url":"https://example.com/s.txt"}
            ]
        }"#;
        let info = parse_api_release(raw).expect("parse");
        assert_eq!(info.version, "0.5.20");
        assert_eq!(info.installer_name, "UnzipLite-v0.5.20-installer.exe");
        assert_eq!(info.installer_url, "https://example.com/i.exe");
        assert_eq!(info.sha_url, "https://example.com/s.txt");
    }

    #[test]
    #[ignore]
    fn downloads_and_verifies_current_release_installer() {
        let (_, info) = check_latest_for("0.5.0").expect("check latest");
        let info = info.expect("should see a newer release than 0.5.0");
        let path = download_update(&info).expect("download and verify");
        assert!(path.is_file());
        assert!(fs::metadata(&path).unwrap().len() > 1_000_000);
        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}
