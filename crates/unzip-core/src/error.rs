use thiserror::Error;

/// 统一的错误类型：所有给用户看的文案都是中文。
#[derive(Debug, Error)]
pub enum UnzipError {
    #[error("读写文件失败：{0}")]
    Io(#[from] std::io::Error),

    #[error("不支持的压缩格式")]
    UnsupportedFormat,

    #[error("压缩包已损坏或格式不正确：{0}")]
    Corrupt(String),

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
