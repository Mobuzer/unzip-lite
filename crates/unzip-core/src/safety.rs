//! 路径安全层：压缩包里的文件名不可信，任何落盘路径都必须先经过这里。
//!
//! 规则（拦截即返回 [`UnzipError::UnsafePath`]）：
//! - 空路径、含 NUL 字符；
//! - 绝对路径（`/`、`\` 开头）；
//! - `..` 上级目录穿越；
//! - 盘符（`C:`）、NTFS 数据流（`:`）；
//! - Windows 保留设备名（CON、PRN、AUX、NUL、COM1-9、LPT1-9、CONIN$、CONOUT$，含带扩展名的形式）会自动加下划线重命名；
//! - 以点或空格结尾的路径段自动去掉结尾的点和空格；
//! - Windows 文件名非法字符（`< > " | ? *` 和控制字符）替换为下划线。

use std::path::{Path, PathBuf};

use crate::error::UnzipError;

const RESERVED_NAMES: [&str; 24] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "CONIN$",
    "CONOUT$",
];

/// 把压缩包里的原始文件名转成安全的相对路径。
///
/// 对 Windows 不允许但可正常改名的条目（保留设备名、末尾点/空格）自动改名；
/// 对目录穿越、盘符、NTFS 数据流等危险路径仍然拒绝。
pub fn sanitize_entry_path(raw: &str) -> Result<PathBuf, UnzipError> {
    let bad = || UnzipError::UnsafePath(raw.to_string());
    if raw.is_empty() || raw.contains('\0') {
        return Err(bad());
    }

    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(bad());
    }

    let mut out = PathBuf::new();
    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(bad());
        }
        // 盘符、NTFS 备用数据流等
        if segment.contains(':') {
            return Err(bad());
        }
        // Windows 文件名不允许 < > " | ? * 和控制字符；按常见解压软件的做法替换成下划线。
        let mut safe_segment: String = segment
            .chars()
            .map(|c| match c {
                '<' | '>' | '"' | '|' | '?' | '*' => '_',
                c if c.is_control() => '_',
                c => c,
            })
            .collect();
        // Windows 会悄悄去掉结尾的点和空格，这里显式去掉，避免同名覆盖或绕过检查。
        let trimmed_len = safe_segment
            .trim_end_matches(['.', ' '])
            .len();
        safe_segment.truncate(trimmed_len);
        if safe_segment.is_empty() {
            return Err(bad());
        }
        // 保留设备名不能落盘：保留扩展名，在主文件名后加下划线（CON.txt -> CON_.txt）。
        let first_dot = safe_segment.find('.').unwrap_or(safe_segment.len());
        let stem = &safe_segment[..first_dot];
        if RESERVED_NAMES.contains(&stem.trim().to_ascii_uppercase().as_str()) {
            let suffix = safe_segment[first_dot..].to_string();
            safe_segment = format!("{}_", stem.trim_end_matches(' '));
            safe_segment.push_str(&suffix);
        }
        out.push(safe_segment);
    }

    if out.as_os_str().is_empty() {
        return Err(bad());
    }
    Ok(out)
}

/// 在输出根目录下拼出目标绝对路径，并再次确认它仍在根目录内。
pub fn join_under_root(root: &Path, raw: &str) -> Result<PathBuf, UnzipError> {
    let rel = sanitize_entry_path(raw)?;
    let target = root.join(&rel);
    if !target.starts_with(root) {
        return Err(UnzipError::UnsafePath(raw.to_string()));
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_normal_names() {
        assert_eq!(
            sanitize_entry_path("文档/资料/说明.txt").unwrap(),
            PathBuf::from("文档").join("资料").join("说明.txt")
        );
        assert_eq!(
            sanitize_entry_path("a\\b\\c.txt").unwrap(),
            PathBuf::from("a").join("b").join("c.txt")
        );
        assert_eq!(
            sanitize_entry_path("./a/./b.txt").unwrap(),
            PathBuf::from("a").join("b.txt")
        );
    }

    #[test]
    fn rejects_traversal_and_absolute() {
        for raw in [
            "../evil.txt",
            "a/../../evil.txt",
            "a\\..\\evil.txt",
            "/etc/passwd",
            "\\\\server\\share\\x.txt",
            "C:\\Windows\\x.txt",
            "C:relative.txt",
            "file.txt:stream",
            "",
            "a\0b",
            "...",
            "sub/ /x",
        ] {
            assert!(sanitize_entry_path(raw).is_err(), "应拦截: {raw}");
        }
    }

    #[test]
    fn renames_windows_reserved_and_trailing_dot() {
        assert_eq!(
            sanitize_entry_path("CON").unwrap(),
            PathBuf::from("CON_")
        );
        assert_eq!(
            sanitize_entry_path("con.txt").unwrap(),
            PathBuf::from("con_.txt")
        );
        assert_eq!(
            sanitize_entry_path("sub/NUL").unwrap(),
            PathBuf::from("sub").join("NUL_")
        );
        assert_eq!(
            sanitize_entry_path("COM1.log").unwrap(),
            PathBuf::from("COM1_.log")
        );
        assert_eq!(
            sanitize_entry_path("CONIN$").unwrap(),
            PathBuf::from("CONIN$_")
        );
        assert_eq!(
            sanitize_entry_path("sub/conout$.txt").unwrap(),
            PathBuf::from("sub").join("conout$_.txt")
        );
        assert_eq!(
            sanitize_entry_path("a./b").unwrap(),
            PathBuf::from("a").join("b")
        );
        assert_eq!(
            sanitize_entry_path("a /b").unwrap(),
            PathBuf::from("a").join("b")
        );
        assert_eq!(
            sanitize_entry_path("目录/name... ").unwrap(),
            PathBuf::from("目录").join("name")
        );
    }

    #[test]
    fn join_stays_under_root() {
        let root = Path::new("C:\\out");
        let p = join_under_root(root, "中文/文件.txt").unwrap();
        assert!(p.starts_with(root));
        assert!(join_under_root(root, "../x").is_err());
    }

    #[test]
    fn replaces_windows_invalid_chars_and_keeps_special_names() {
        assert_eq!(
            sanitize_entry_path("目录/a?b*c.txt").unwrap(),
            PathBuf::from("目录").join("a_b_c.txt")
        );
        assert_eq!(
            sanitize_entry_path("中文 空格/#&%+()[]/说明.txt").unwrap(),
            PathBuf::from("中文 空格")
                .join("#&%+()[]")
                .join("说明.txt")
        );
    }
}