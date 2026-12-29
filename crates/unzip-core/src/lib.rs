//! UnzipLite 核心库。
//!
//! 分层：格式适配层（[`formats`]）→ 路径安全层（[`safety`]）→ 编码识别（[`encoding`]）。
//! 核心库不依赖任何界面框架，方便单元测试与跨平台复用。

pub mod encoding;
pub mod error;
pub mod formats;
pub mod i18n;
mod i18n_table;
pub mod redact;
pub mod safety;
mod timeutil;

pub use encoding::NameEncoding;
pub use error::UnzipError;
