//! 集成测试：Info-ZIP 风格 .z01/.z02/.../.zip 分卷 ZIP 的识别与解压。

use std::io::{Cursor, Write};
use std::path::PathBuf;

use unzip_core::formats::{extract, list, ExtractOptions};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("unzip_lite_z01_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn put_u16(buf: &mut [u8], pos: usize, v: u16) {
    buf[pos..pos + 2].copy_from_slice(&v.to_le_bytes());
}

fn put_u32(buf: &mut [u8], pos: usize, v: u32) {
    buf[pos..pos + 4].copy_from_slice(&v.to_le_bytes());
}

fn get_u16(buf: &[u8], pos: usize) -> u16 {
    u16::from_le_bytes([buf[pos], buf[pos + 1]])
}

fn get_u32(buf: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]])
}

#[test]
fn z01_split_zip_lists_and_extracts() {
    let dir = temp_dir("split");
    let content: Vec<u8> = (0..200u32).map(|i| (i * 7 % 251) as u8).collect();
    // 先做一个普通单文件 ZIP。
    let mut z = {
        let cur = Cursor::new(Vec::new());
        let mut zw = zip::ZipWriter::new(cur);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zw.start_file("hello.txt", opts).unwrap();
        zw.write_all(&content).unwrap();
        zw.finish().unwrap().into_inner()
    };
    let eocd = z.len() - 22;
    assert_eq!(&z[eocd..eocd + 4], b"PK\x05\x06");
    let cd_offset = get_u32(&z, eocd + 16) as usize;
    let local_name_len = get_u16(&z, 26) as usize;
    let local_extra_len = get_u16(&z, 28) as usize;
    let data_start = 30 + local_name_len + local_extra_len;
    // 切三卷：z01 带 4 字节跨卷标记 + 本地头 + 一半数据；z02 中间数据；zip 最后一段含中央目录。
    let cut1 = data_start + content.len() / 2;
    let cut2 = cd_offset - 5;
    assert!(cut1 < cut2 && cut2 < cd_offset);
    // 中央目录条目：卷号 0，本地偏移 4（因 z01 开头有 4 字节标记）。
    put_u16(&mut z, cd_offset + 34, 0);
    put_u32(&mut z, cd_offset + 42, 4);
    // EOCD：最后一卷是第 3 卷（卷号 2），中央目录偏移相对最后一个分卷。
    put_u16(&mut z, eocd + 4, 2);
    put_u16(&mut z, eocd + 6, 2);
    put_u16(&mut z, eocd + 8, 1);
    put_u16(&mut z, eocd + 10, 1);
    put_u32(&mut z, eocd + 16, (cd_offset - cut2) as u32);

    let mut z01 = Vec::new();
    z01.extend_from_slice(b"PK\x07\x08");
    z01.extend_from_slice(&z[..cut1]);
    std::fs::write(dir.join("sample.z01"), &z01).unwrap();
    std::fs::write(dir.join("sample.z02"), &z[cut1..cut2]).unwrap();
    let final_zip = dir.join("sample.zip");
    std::fs::write(&final_zip, &z[cut2..]).unwrap();

    let entries = list(&final_zip, None).expect("list split zip");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "hello.txt");
    assert_eq!(entries[0].size, content.len() as u64);

    // 直接打开 .z01 也应能找到同目录的 .zip 与其它分卷。
    let entries2 = list(&dir.join("sample.z01"), None).expect("list via z01");
    assert_eq!(entries2.len(), 1);

    let out = dir.join("out");
    let opts = ExtractOptions::new(&out);
    let summary = extract(&final_zip, &opts, None).expect("extract split zip");
    assert_eq!(summary.files_written, 1);
    let got = std::fs::read(out.join("hello.txt")).unwrap();
    assert_eq!(got, content);

    // 只有最后的主文件、缺少 .z01/.z02：给出明确中文缺卷提示
    let alone = temp_dir("alone");
    std::fs::copy(&final_zip, alone.join("sample.zip")).unwrap();
    let err = list(&alone.join("sample.zip"), None)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("缺少配套的 .z01/.z02 分卷"),
        "缺 .z01 提示不对：{err}"
    );

    // 缺中间分卷：提示具体缺哪一卷
    let partial = temp_dir("partial");
    std::fs::copy(&final_zip, partial.join("sample.zip")).unwrap();
    std::fs::copy(dir.join("sample.z01"), partial.join("sample.z01")).unwrap();
    let err2 = list(&partial.join("sample.zip"), None)
        .unwrap_err()
        .to_string();
    assert!(
        err2.contains("缺少分卷：sample.z02"),
        "缺 .z02 提示不对：{err2}"
    );

    let _ = std::fs::remove_dir_all(&alone);
    let _ = std::fs::remove_dir_all(&partial);
    let _ = std::fs::remove_dir_all(&dir);
}
