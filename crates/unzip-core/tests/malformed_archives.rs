//! 集成测试：异常/损坏/截断/恶意路径压缩包回归。
//!
//! 这些输入不保证能解压，但必须满足三条底线：
//! 1. 任何情况下都不 panic、不崩溃；
//! 2. 不写出目标目录之外的任何文件（路径穿越无效）；
//! 3. 明确损坏的数据要返回错误，而不是悄悄当作成功。

use std::fs::File;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use unzip_core::formats::{extract, list, verify, ExtractOptions, OverwritePolicy};
use unzip_core::UnzipError;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "unzip_lite_malformed_{}_{}_{}",
        tag,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
    let file = File::create(path).unwrap();
    let mut zw = zip::ZipWriter::new(file);
    for (name, data) in files {
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zw.start_file(*name, opts).unwrap();
        zw.write_all(data).unwrap();
    }
    zw.finish().unwrap();
}

fn zip_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zw.start_file(*name, opts).unwrap();
        zw.write_all(data).unwrap();
    }
    zw.finish().unwrap().into_inner()
}

fn garbage(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| seed.wrapping_add((i as u8).wrapping_mul(37)))
        .collect()
}

/// 对单个压缩包依次执行列表/解压/校验，并断言三者都不 panic。
fn exercise_without_panic(archive: &Path, out_root: &Path) {
    let listed = catch_unwind(AssertUnwindSafe(|| list(archive, None)));
    assert!(listed.is_ok(), "list panicked on {}", archive.display());

    let dest = out_root.join(archive.file_stem().unwrap_or_default());
    let extracted = catch_unwind(AssertUnwindSafe(|| {
        let mut opts = ExtractOptions::new(&dest);
        opts.overwrite = OverwritePolicy::Rename;
        extract(archive, &opts, None)
    }));
    assert!(
        extracted.is_ok(),
        "extract panicked on {}",
        archive.display()
    );

    let verified = catch_unwind(AssertUnwindSafe(|| verify(archive, None, None, None)));
    assert!(verified.is_ok(), "verify panicked on {}", archive.display());
}

#[test]
fn malformed_and_truncated_inputs_never_panic_or_write_unsafe_paths() {
    let dir = temp_dir("corrupt");
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();

    let valid_zip = dir.join("valid.zip");
    make_zip(&valid_zip, &[("ok.txt", b"hello malformed world")]);
    let valid_bytes = std::fs::read(&valid_zip).unwrap();

    let mut cases: Vec<(String, Vec<u8>)> = vec![
        ("empty.zip".to_string(), Vec::new()),
        ("empty.7z".to_string(), Vec::new()),
        ("empty.rar".to_string(), Vec::new()),
        ("empty.tar".to_string(), Vec::new()),
        ("empty.tar.gz".to_string(), Vec::new()),
        ("empty.gz".to_string(), Vec::new()),
        ("random.zip".to_string(), garbage(1, 512)),
        ("random.7z".to_string(), garbage(2, 256)),
        ("random.rar".to_string(), garbage(3, 256)),
        ("random.tar".to_string(), garbage(4, 512)),
        ("random.tar.gz".to_string(), garbage(5, 256)),
        ("random.gz".to_string(), garbage(6, 128)),
        ("random.bz2".to_string(), garbage(7, 128)),
        ("random.xz".to_string(), garbage(8, 128)),
        ("random.zst".to_string(), garbage(9, 128)),
        (
            "sig.7z".to_string(),
            [b"\x37\x7A\xBC\xAF\x27\x1C".as_slice(), &garbage(10, 40)].concat(),
        ),
        (
            "sig.rar".to_string(),
            [b"Rar!\x1a\x07\x00".as_slice(), &garbage(11, 40)].concat(),
        ),
        (
            "sig.gz".to_string(),
            [b"\x1f\x8b\x08\x00".as_slice(), &garbage(12, 40)].concat(),
        ),
        (
            "sig.bz2".to_string(),
            [b"BZh9".as_slice(), &garbage(13, 40)].concat(),
        ),
        (
            "sig.xz".to_string(),
            [b"\xfd7zXZ\x00".as_slice(), &garbage(14, 40)].concat(),
        ),
        (
            "sig.zst".to_string(),
            [b"\x28\xb5\x2f\xfd".as_slice(), &garbage(15, 40)].concat(),
        ),
    ];
    // 截断到不同长度：头部、半个文件、只缺结尾中央目录。
    for (i, cut) in [1usize, 4, 20, valid_bytes.len() / 2, valid_bytes.len() - 1]
        .into_iter()
        .enumerate()
    {
        cases.push((format!("trunc{i}.zip"), valid_bytes[..cut].to_vec()));
    }

    for (name, bytes) in cases {
        let path = dir.join(&name);
        std::fs::write(&path, bytes).unwrap();
        exercise_without_panic(&path, &out);
    }
    // 所有活动都只能发生在 out 目录内，不能在夹具目录或上层留下文件。
    assert!(
        !dir.join("evil.txt").exists(),
        "异常包在夹具目录留下了越界文件"
    );
    assert!(
        !dir.parent().unwrap_or(&dir).join("evil.txt").exists(),
        "异常包在上层目录留下了越界文件"
    );

    // 明确损坏的 ZIP/TAR 必须在列表阶段给出错误，而不是当成空压缩包成功。
    for name in [
        "empty.zip",
        "random.zip",
        "empty.7z",
        "random.7z",
        "empty.rar",
        "random.rar",
        "random.tar",
    ] {
        let p = dir.join(name);
        let res = list(&p, None);
        assert!(res.is_err(), "{name} 应返回错误，实际：{res:?}");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn zip_byte_mutations_never_panic() {
    let dir = temp_dir("mutate");
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let original = zip_bytes(&[
        ("ok/hello.txt", &garbage(21, 4096)),
        ("dir/nested.bin", &garbage(22, 2048)),
        ("empty.txt", b""),
    ]);

    // 覆盖文件头、中央目录、EOCD 等位置的确定性单字节翻转，以及各长度截断。
    let mut positions: Vec<usize> = (0..original.len().min(96)).collect();
    for frac in [1, 2, 3, 4, 5, 8] {
        positions.push(original.len() * frac / 10);
    }
    let len = original.len();
    positions.extend(len.saturating_sub(32)..len);
    positions.sort_unstable();
    positions.dedup();

    let mut case_no = 0usize;
    for pos in positions {
        let mut data = original.clone();
        data[pos] ^= 0xA5;
        let p = dir.join(format!("flip{case_no}.zip"));
        std::fs::write(&p, data).unwrap();
        exercise_without_panic(&p, &out);
        case_no += 1;
    }
    for cut in [0usize, 1, 22, len / 2, len.saturating_sub(1)] {
        let p = dir.join(format!("cut{case_no}.zip"));
        std::fs::write(&p, &original[..cut.min(len)]).unwrap();
        exercise_without_panic(&p, &out);
        case_no += 1;
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_payload_crc_is_reported_and_not_left_on_disk() {
    let dir = temp_dir("crc");
    let archive = dir.join("bad-crc.zip");
    let payload = b"hello unziplite crc-check payload";
    let mut bytes = zip_bytes(&[("data.txt", payload)]);
    // 找到原始数据（Stored 条目在本地文件头后原样保存）并翻转一个字节。
    let pos = bytes
        .windows(payload.len())
        .position(|w| w == payload)
        .expect("应能在未压缩 ZIP 中找到原始数据");
    bytes[pos] ^= 0xFF;
    std::fs::write(&archive, bytes).unwrap();

    let out = dir.join("out");
    let mut opts = ExtractOptions::new(&out);
    opts.overwrite = OverwritePolicy::Rename;
    let extract_res = catch_unwind(AssertUnwindSafe(|| extract(&archive, &opts, None)));
    assert!(extract_res.is_ok(), "extract panicked on corrupt payload");
    let extract_res = extract_res.unwrap();
    let verify_res = catch_unwind(AssertUnwindSafe(|| verify(&archive, None, None, None)));
    assert!(verify_res.is_ok(), "verify panicked on corrupt payload");
    let verify_res = verify_res.unwrap();

    assert!(
        extract_res.is_err() || verify_res.is_err(),
        "CRC 被破坏却未报错：extract={extract_res:?}, verify={verify_res:?}"
    );
    if let Err(e) = &verify_res {
        assert!(
            matches!(
                e,
                UnzipError::ChecksumMismatch(_) | UnzipError::Corrupt(_) | UnzipError::Truncated(_)
            ),
            "损坏数据应归类为校验失败/损坏/截断，实际：{e:?}"
        );
    }
    assert!(
        !out.join("data.txt").exists(),
        "校验失败后不应留下损坏的 data.txt"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn traversal_and_absolute_paths_are_rejected_without_escaping_dest() {
    let dir = temp_dir("escape");
    let archive = dir.join("evil.zip");
    // zip writer 允许写入这些恶意条目名；核心库必须在落盘前拦截。
    make_zip(
        &archive,
        &[
            ("../evil.txt", b"evil"),
            ("a/../../evil2.txt", b"evil2"),
            ("/abs.txt", b"abs"),
            ("C:\\evil3.txt", b"evil3"),
            ("safe/ok.txt", b"ok"),
        ],
    );

    let out = dir.join("out");
    let mut opts = ExtractOptions::new(&out);
    opts.overwrite = OverwritePolicy::Rename;
    let res = catch_unwind(AssertUnwindSafe(|| extract(&archive, &opts, None)));
    assert!(res.is_ok(), "extract panicked on hostile paths");
    let res = res.unwrap();
    assert!(
        matches!(res, Err(UnzipError::UnsafePath(_))),
        "含路径穿越/绝对路径的压缩包必须被拒绝，实际：{res:?}"
    );

    for escaped in [
        dir.join("evil.txt"),
        dir.join("evil2.txt"),
        dir.join("abs.txt"),
        dir.join("evil3.txt"),
    ] {
        assert!(!escaped.exists(), "越界文件被写出：{}", escaped.display());
    }
    assert!(
        !out.join("safe").join("ok.txt").exists(),
        "失败后应清理本次已创建的文件"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
