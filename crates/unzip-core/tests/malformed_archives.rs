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

/// 对单个压缩包依次执行列表/解压/校验，并断言三者都不 panic；返回是否成功。
fn exercise_without_panic(archive: &Path, out_root: &Path) -> (bool, bool, bool) {
    let listed = catch_unwind(AssertUnwindSafe(|| list(archive, None)));
    assert!(listed.is_ok(), "list panicked on {}", archive.display());
    let list_ok = matches!(listed, Ok(Ok(_)));

    let label = archive
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .replace('.', "_");
    let dest = out_root.join(label);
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
    let extract_ok = matches!(extracted, Ok(Ok(_)));

    let verified = catch_unwind(AssertUnwindSafe(|| verify(archive, None, None, None)));
    assert!(verified.is_ok(), "verify panicked on {}", archive.display());
    let verify_ok = matches!(verified, Ok(Ok(_)));
    (list_ok, extract_ok, verify_ok)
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

// ---------- 多格式真实样本构造、截断、确定性变异与模糊测试 ----------

fn make_tar_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (name, data) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(1_700_000_000);
        header.set_cksum();
        builder.append_data(&mut header, *name, *data).unwrap();
    }
    builder.into_inner().unwrap()
}

/// 手工拼一个 TAR 头，允许写入路径穿越、绝对路径等恶意条目名。
fn raw_tar_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, data) in entries {
        let mut h = [0u8; 512];
        let nb = name.as_bytes();
        assert!(nb.len() < 100);
        h[..nb.len()].copy_from_slice(nb);
        h[100..108].copy_from_slice(b"0000644\0");
        h[108..116].copy_from_slice(b"0000000\0");
        h[116..124].copy_from_slice(b"0000000\0");
        let size = format!("{:011o}\0", data.len());
        h[124..136].copy_from_slice(size.as_bytes());
        h[136..148].copy_from_slice(b"00000000000\0");
        h[148..156].fill(b' ');
        h[156] = b'0';
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        let sum: u32 = h.iter().map(|&b| b as u32).sum();
        let ck = format!("{:06o}\0 ", sum);
        h[148..156].copy_from_slice(ck.as_bytes());
        out.extend_from_slice(&h);
        out.extend_from_slice(data);
        let pad = (512 - data.len() % 512) % 512;
        out.extend(std::iter::repeat_n(0u8, pad));
    }
    out.extend_from_slice(&[0u8; 1024]);
    out
}

fn make_7z_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = sevenz_rust2::ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
    for (name, data) in files {
        let entry = sevenz_rust2::ArchiveEntry::new_file(name);
        writer
            .push_archive_entry(entry, Some(std::io::Cursor::new(data.to_vec())))
            .unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn gzip_bytes(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn bzip2_bytes(data: &[u8]) -> Vec<u8> {
    let mut e = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn xz_bytes(data: &[u8]) -> Vec<u8> {
    let mut e = xz2::write::XzEncoder::new(Vec::new(), 1);
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn zstd_bytes(data: &[u8]) -> Vec<u8> {
    let mut e = zstd::stream::write::Encoder::new(Vec::new(), 1).unwrap();
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

/// 生成 7Z / RAR4 / RAR5 / TAR / TAR.GZ / TAR.BZ2 / TAR.XZ / TAR.ZST 以及单文件 GZ/BZ2/XZ/ZST 的有效样本。
fn sample_archives() -> Vec<(&'static str, Vec<u8>)> {
    let payload = b"hello multi-format malformed archive test payload 0123456789";
    let nested = garbage(77, 1536);
    let files: [(&str, &[u8]); 2] = [
        ("folder/hello.txt", payload),
        ("folder/nested.bin", &nested),
    ];
    let tar = make_tar_bytes(&files);
    vec![
        ("valid.zip", zip_bytes(&files)),
        ("valid.7z", make_7z_bytes(&files)),
        (
            "valid-rar4.rar",
            include_bytes!("fixtures/rar4_normal.rar").to_vec(),
        ),
        (
            "valid-rar5.rar",
            include_bytes!("fixtures/rar5_multiple_files.rar").to_vec(),
        ),
        ("valid.tar", tar.clone()),
        ("valid.tar.gz", gzip_bytes(&tar)),
        ("valid.tar.bz2", bzip2_bytes(&tar)),
        ("valid.tar.xz", xz_bytes(&tar)),
        ("valid.tar.zst", zstd_bytes(&tar)),
        ("valid.gz", gzip_bytes(payload)),
        ("valid.bz2", bzip2_bytes(payload)),
        ("valid.xz", xz_bytes(payload)),
        ("valid.zst", zstd_bytes(payload)),
    ]
}

fn with_suffix(name: &str, suffix: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem}-{suffix}.{ext}"),
        None => format!("{name}-{suffix}"),
    }
}

fn assert_no_escape(dir: &Path, out: &Path) {
    for escaped in [
        dir.join("evil.txt"),
        dir.join("evil2.txt"),
        dir.join("evil3.txt"),
        dir.join("abs.txt"),
    ] {
        assert!(!escaped.exists(), "越界文件被写出：{}", escaped.display());
    }
    assert!(
        !out.join("safe").join("ok.txt").exists(),
        "失败后不应留下解压文件"
    );
}

#[test]
fn valid_multi_format_samples_are_readable() {
    let dir = temp_dir("samples");
    for (name, bytes) in sample_archives() {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        let listed = list(&p, None);
        assert!(
            matches!(&listed, Ok(entries) if !entries.is_empty()),
            "有效样本 {name} 应能列出条目，实际：{listed:?}"
        );
        let verified = verify(&p, None, None, None);
        assert!(
            verified.is_ok(),
            "有效样本 {name} 校验应通过，实际：{verified:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn truncated_known_format_archives_never_panic() {
    let dir = temp_dir("trunc-multi");
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    for (name, bytes) in sample_archives() {
        let len = bytes.len();
        let mut cuts = vec![
            0usize,
            1,
            2,
            4,
            len / 4,
            len / 2,
            (len * 3) / 4,
            len - 2,
            len - 1,
        ];
        cuts.sort_unstable();
        cuts.dedup();
        for (i, cut) in cuts.into_iter().enumerate() {
            if cut > len {
                continue;
            }
            let p = dir.join(with_suffix(name, &format!("trunc{i}")));
            std::fs::write(&p, &bytes[..cut]).unwrap();
            let (list_ok, extract_ok, verify_ok) = exercise_without_panic(&p, &out);
            if cut == len / 2 {
                assert!(
                    !(list_ok && extract_ok && verify_ok),
                    "{name} 截断到一半仍被当作完整压缩包成功处理"
                );
            }
        }
    }
    assert_no_escape(&dir, &out);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn all_formats_byte_mutations_never_panic_or_escape() {
    let dir = temp_dir("mutate-multi");
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    for (name, bytes) in sample_archives() {
        let len = bytes.len();
        let mut positions = Vec::new();
        for p in [0usize, 1, 2, 3, 4, 5, 6, 7, 10, 15, 20, 31] {
            if p < len {
                positions.push(p);
            }
        }
        for frac in [2usize, 4, 6, 8] {
            positions.push(len * frac / 10);
        }
        for back in [1usize, 2, 3, 4, 5, 6, 7, 8, 12, 16, 24, 32] {
            if back <= len {
                positions.push(len - back);
            }
        }
        positions.sort_unstable();
        positions.dedup();
        for (i, pos) in positions.into_iter().enumerate() {
            let mut data = bytes.clone();
            data[pos] ^= 0xA5;
            let p = dir.join(with_suffix(name, &format!("flip{i}")));
            std::fs::write(&p, data).unwrap();
            exercise_without_panic(&p, &out);
        }
    }
    assert_no_escape(&dir, &out);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn deterministic_mutation_fuzz_never_panics_or_escapes() {
    let dir = temp_dir("fuzz-multi");
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let mut seed = 0x1234_5678_9ABC_DEF0u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize
    };
    for (name, bytes) in sample_archives() {
        for case in 0..12usize {
            let mut data = bytes.clone();
            let flips = 1 + next() % 3;
            for _ in 0..flips {
                let pos = next() % data.len();
                data[pos] ^= (((next() >> 7) as u8) | 1) ^ 0x5A;
            }
            // 每 4 个变异再叠加一次随机截断，覆盖“改坏后又截断”的组合。
            if case % 4 == 3 && data.len() > 1 {
                let cut = 1 + next() % (data.len() - 1);
                data.truncate(cut);
            }
            let p = dir.join(with_suffix(name, &format!("fuzz{case}")));
            std::fs::write(&p, data).unwrap();
            exercise_without_panic(&p, &out);
        }
    }
    assert_no_escape(&dir, &out);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tar_traversal_and_absolute_paths_are_rejected_without_escaping_dest() {
    let dir = temp_dir("tar-escape");
    let archive = dir.join("evil.tar");
    let bytes = raw_tar_bytes(&[
        ("../evil.txt", b"evil"),
        ("a/../../evil2.txt", b"evil2"),
        ("/abs.txt", b"abs"),
        ("C:\\evil3.txt", b"evil3"),
        ("safe/ok.txt", b"ok"),
    ]);
    std::fs::write(&archive, bytes).unwrap();

    let out = dir.join("out");
    let mut opts = ExtractOptions::new(&out);
    opts.overwrite = OverwritePolicy::Rename;
    let res = catch_unwind(AssertUnwindSafe(|| extract(&archive, &opts, None)));
    assert!(res.is_ok(), "extract panicked on hostile TAR paths");
    assert!(
        matches!(res.unwrap(), Err(UnzipError::UnsafePath(_))),
        "含路径穿越/绝对路径的 TAR 必须被拒绝"
    );
    assert_no_escape(&dir, &out);
    let _ = std::fs::remove_dir_all(&dir);
}
