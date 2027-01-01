use thiserror::Error;

/// 统一的错误类型：所有给用户看的文案都是中文。
#[derive(Debug, Error)]
pub enum UnzipError {
    #[error("读写文件失败：{0}")]
    Io(std::io::Error),

    #[error("不支持的压缩格式")]
    UnsupportedFormat,

    #[error("压缩包已损坏或格式不正确：{0}")]
    Corrupt(String),

    /// CRC/校验和不匹配：数据损坏或被篡改。
    #[error("文件校验失败（CRC 不匹配），压缩包可能已损坏：{0}")]
    ChecksumMismatch(String),

    /// 文件不完整、被截断，或分卷数据不齐全。
    #[error("压缩包不完整或已截断，可能缺少分卷：{0}")]
    Truncated(String),

    /// 多卷压缩包缺少某一卷。
    #[error("缺少分卷：{0}")]
    MissingVolume(String),

    #[error("需要输入密码")]
    PasswordRequired,

    #[error("密码错误")]
    WrongPassword,

    #[error("该 RAR 压缩包已加密，内置开源引擎不支持解密 RAR（需要可选的 UnRAR 模块）")]
    RarEncrypted,

    #[error("压缩包内包含不安全的路径：{0}")]
    UnsafePath(String),

    #[error("目标位置已存在同名文件：{0}")]
    Conflict(String),

    #[error("操作已取消")]
    Cancelled,

    #[error("{0}")]
    Other(String),
}

impl From<std::io::Error> for UnzipError {
    fn from(e: std::io::Error) -> Self {
        let raw = e.raw_os_error().unwrap_or(0);
        // Windows: 112=磁盘空间不足，39=磁盘已满，5=拒绝访问；Linux: 28=设备无剩余空间
        if raw == 112 || raw == 39 || raw == 28 {
            return UnzipError::Other("磁盘空间不足，请清理目标磁盘后重试".to_string());
        }
        if raw == 5 {
            return UnzipError::Other(
                "没有权限访问文件或目标位置，请检查权限或换一个保存位置".to_string(),
            );
        }
        UnzipError::Io(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_disk_full_maps_to_chinese() {
        for code in [112, 39, 28] {
            let e: UnzipError = std::io::Error::from_raw_os_error(code).into();
            assert!(e.to_string().contains("磁盘空间不足"), "code {code}: {e}");
        }
    }

    #[test]
    fn io_permission_denied_maps_to_chinese() {
        let e: UnzipError = std::io::Error::from_raw_os_error(5).into();
        assert!(e.to_string().contains("没有权限"), "{e}");
    }
}
