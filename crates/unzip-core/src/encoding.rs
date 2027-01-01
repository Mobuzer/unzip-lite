//! 文件名编码识别：ZIP 里的中文乱码是 Windows 用户最常见的问题。
//!
//! 策略：
//! 1. ASCII 直接通过；
//! 2. 合法 UTF-8 按 UTF-8（很多工具写了 UTF-8 却没设置 UTF-8 标志位）；
//! 3. 否则按 GBK 解码（简体中文 Windows 老压缩工具默认编码）；
//! 4. GBK 也解不出来时保留原样（替换非法字节），由界面提供手动切换编码。

use encoding_rs::GBK;

/// 文件名实际采用的解码方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameEncoding {
    Utf8,
    Gbk,
    Raw,
}

impl NameEncoding {
    pub fn label(self) -> &'static str {
        match self {
            NameEncoding::Utf8 => "UTF-8",
            NameEncoding::Gbk => "GBK",
            NameEncoding::Raw => "原始字节",
        }
    }
}

/// 自动识别并解码 ZIP 内的原始文件名字节。
pub fn decode_zip_name(raw: &[u8]) -> (String, NameEncoding) {
    if raw.is_ascii() {
        return (
            String::from_utf8_lossy(raw).into_owned(),
            NameEncoding::Utf8,
        );
    }
    if let Ok(s) = std::str::from_utf8(raw) {
        return (s.to_string(), NameEncoding::Utf8);
    }
    let (cow, _, had_errors) = GBK.decode(raw);
    if !had_errors {
        return (cow.into_owned(), NameEncoding::Gbk);
    }
    (String::from_utf8_lossy(raw).into_owned(), NameEncoding::Raw)
}

/// 按用户指定的编码解码 ZIP 原始文件名字节；`None` 表示自动识别。
pub fn decode_zip_name_with(raw: &[u8], forced: Option<NameEncoding>) -> (String, NameEncoding) {
    match forced {
        None => decode_zip_name(raw),
        Some(NameEncoding::Utf8) => (
            String::from_utf8_lossy(raw).into_owned(),
            NameEncoding::Utf8,
        ),
        Some(NameEncoding::Gbk) => {
            let (cow, _, _) = GBK.decode(raw);
            (cow.into_owned(), NameEncoding::Gbk)
        }
        Some(NameEncoding::Raw) => (String::from_utf8_lossy(raw).into_owned(), NameEncoding::Raw),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf8() {
        let raw = "中文资料/说明.txt".as_bytes();
        let (name, enc) = decode_zip_name(raw);
        assert_eq!(name, "中文资料/说明.txt");
        assert_eq!(enc, NameEncoding::Utf8);
    }

    #[test]
    fn decodes_gbk() {
        // “中文.txt”的 GBK 字节
        let raw: [u8; 8] = [0xD6, 0xD0, 0xCE, 0xC4, b'.', b't', b'x', b't'];
        let (name, enc) = decode_zip_name(&raw);
        assert_eq!(name, "中文.txt");
        assert_eq!(enc, NameEncoding::Gbk);
    }
}
