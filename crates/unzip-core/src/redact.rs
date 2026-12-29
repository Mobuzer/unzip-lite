//! 日志脱敏：写入日志 / 控制台的内容永不包含密码与完整文件路径。

use std::path::Path;

/// 把路径压缩成只含文件名的安全标签（例如 `C:\Users\x\资料.zip` → `资料.zip`）。
pub fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "压缩包".to_string())
}

/// 密码在日志中一律替换为该占位符，绝不输出原文。
pub fn mask_secret(_secret: &str) -> &'static str {
    "***"
}

/// 生成一条脱敏后的日志行，例如 `[UnzipLite] 已打开：资料.zip`。
pub fn log_line(event: &str, path: Option<&Path>) -> String {
    match path {
        Some(p) => format!("[UnzipLite] {event}：{}", file_label(p)),
        None => format!("[UnzipLite] {event}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_drops_directories() {
        let p = Path::new(r"C:\Users\Pinsiyan\Desktop\私密目录\资料.zip");
        let label = file_label(p);
        assert_eq!(label, "资料.zip");
        assert!(!label.contains("私密目录"));
    }

    #[test]
    fn secret_is_masked() {
        assert_eq!(mask_secret("123456"), "***");
        let line = log_line("已打开", Some(Path::new(r"D:\a\b.zip")));
        assert_eq!(line, "[UnzipLite] 已打开：b.zip");
        assert!(!line.contains(r"D:\a"));
    }
}
