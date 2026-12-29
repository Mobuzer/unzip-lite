//! 密码库的本地保存：用 Windows DPAPI 加密后写入当前用户目录。
//! 只保存用户在密码框里勾选「保存到密码库」且验证成功的密码；用过的密码只在内存里记录，不落盘。
//! 自动化测试可通过环境变量 `UNZIPLITE_VAULT_PATH` 指定独立的密码库文件。

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultEntry {
    pub password: String,
    pub source: String,
}

const MAGIC: &[u8; 5] = b"UZLV1";

fn vault_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("UNZIPLITE_VAULT_PATH") {
        if !p.is_empty() {
            return Some(PathBuf::from(p));
        }
    }
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|d| d.join("UnzipLite").join("passwords.dat"))
}

fn encode(entries: &[VaultEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in entries {
        let pw = e.password.as_bytes();
        let src = e.source.as_bytes();
        out.extend_from_slice(&(pw.len() as u32).to_le_bytes());
        out.extend_from_slice(pw);
        out.extend_from_slice(&(src.len() as u32).to_le_bytes());
        out.extend_from_slice(src);
    }
    out
}

fn take_u32(data: &[u8], pos: &mut usize) -> Option<u32> {
    let end = pos.checked_add(4)?;
    let bytes: [u8; 4] = data.get(*pos..end)?.try_into().ok()?;
    *pos = end;
    Some(u32::from_le_bytes(bytes))
}

fn take_bytes(data: &[u8], pos: &mut usize, len: usize) -> Option<Vec<u8>> {
    let end = pos.checked_add(len)?;
    let v = data.get(*pos..end)?.to_vec();
    *pos = end;
    Some(v)
}

fn decode(data: &[u8]) -> Option<Vec<VaultEntry>> {
    if data.len() < MAGIC.len() || &data[..MAGIC.len()] != MAGIC {
        return None;
    }
    let mut pos = MAGIC.len();
    let count = take_u32(data, &mut pos)? as usize;
    if count > 10_000 {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let pw_len = take_u32(data, &mut pos)? as usize;
        let pw = String::from_utf8(take_bytes(data, &mut pos, pw_len)?).ok()?;
        let src_len = take_u32(data, &mut pos)? as usize;
        let src = String::from_utf8(take_bytes(data, &mut pos, src_len)?).ok()?;
        out.push(VaultEntry {
            password: pw,
            source: src,
        });
    }
    Some(out)
}

#[cfg(windows)]
mod dpapi {
    use std::ffi::c_void;

    #[repr(C)]
    pub struct DataBlob {
        pub cb_data: u32,
        pub pb_data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        pub fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
        pub fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }
}

#[cfg(windows)]
fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    use dpapi::{CryptProtectData, DataBlob, LocalFree};
    let input = DataBlob {
        cb_data: data.len() as u32,
        pb_data: data.as_ptr() as *mut u8,
    };
    let mut output = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            &mut output,
        )
    };
    if ok == 0 || output.pb_data.is_null() {
        return Err(crate::i18n::tr("系统加密失败").to_string());
    }
    let out =
        unsafe { std::slice::from_raw_parts(output.pb_data, output.cb_data as usize).to_vec() };
    unsafe {
        LocalFree(output.pb_data as *mut std::ffi::c_void);
    }
    Ok(out)
}

#[cfg(windows)]
fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    use dpapi::{CryptUnprotectData, DataBlob, LocalFree};
    let input = DataBlob {
        cb_data: data.len() as u32,
        pb_data: data.as_ptr() as *mut u8,
    };
    let mut output = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            &mut output,
        )
    };
    if ok == 0 || output.pb_data.is_null() {
        return Err(crate::i18n::tr("系统解密失败").to_string());
    }
    let out =
        unsafe { std::slice::from_raw_parts(output.pb_data, output.cb_data as usize).to_vec() };
    unsafe {
        LocalFree(output.pb_data as *mut std::ffi::c_void);
    }
    Ok(out)
}

#[cfg(not(windows))]
fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    Ok(data.to_vec())
}

#[cfg(not(windows))]
fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    Ok(data.to_vec())
}

pub fn load() -> Vec<VaultEntry> {
    let Some(path) = vault_path() else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(plain) = unprotect(&raw) else {
        return Vec::new();
    };
    decode(&plain).unwrap_or_default()
}

pub fn save(entries: &[VaultEntry]) -> Result<(), String> {
    let Some(path) = vault_path() else {
        return Err(crate::i18n::tr("找不到保存位置").to_string());
    };
    if entries.is_empty() {
        if path.exists() {
            std::fs::remove_file(&path).map_err(|e| crate::trf!("无法删除密码库文件：{e}"))?;
        }
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| crate::trf!("无法创建密码库目录：{e}"))?;
    }
    let plain = encode(entries);
    let cipher = protect(&plain)?;
    // 先写同目录临时文件再改名，避免写入中途出错时把密码库文件截断成损坏文件。
    let tmp = path.with_extension("dat.tmp");
    std::fs::write(&tmp, &cipher).map_err(|e| crate::trf!("无法写入密码库：{e}"))?;
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        std::fs::write(&path, cipher).map_err(|e| crate::trf!("无法写入密码库：{e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_roundtrip() {
        let entries = vec![
            VaultEntry {
                password: "123456".to_string(),
                source: "资料.zip".to_string(),
            },
            VaultEntry {
                password: "中文密码!@#".to_string(),
                source: "备份 2026.7z".to_string(),
            },
        ];
        let data = encode(&entries);
        assert_eq!(decode(&data), Some(entries));
    }

    #[test]
    fn decode_rejects_garbage() {
        assert_eq!(decode(b"not a vault"), None);
        assert_eq!(decode(b"UZLV1"), None);
        let mut data = encode(&[]);
        data.push(0);
        assert_eq!(decode(&data), Some(Vec::new()));
    }

    #[cfg(windows)]
    #[test]
    fn protected_blob_hides_plaintext_password() {
        let entries = vec![VaultEntry {
            password: "PlainText-Secret-2026".to_string(),
            source: "demo.zip".to_string(),
        }];
        let cipher = protect(&encode(&entries)).expect("DPAPI 加密应成功");
        assert!(!cipher
            .windows(b"PlainText-Secret-2026".len())
            .any(|w| w == b"PlainText-Secret-2026"));
        let plain = unprotect(&cipher).expect("DPAPI 解密应成功");
        assert_eq!(decode(&plain), Some(entries));
    }
}
