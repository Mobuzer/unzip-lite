//! 集成测试：取消响应与覆盖策略（不静默覆盖）。

use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use unzip_core::formats::{extract, ExtractOptions, OverwritePolicy};
use unzip_core::UnzipError;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("unzip_lite_test_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 生成一个包含 128MB 零数据的 ZIP（不压缩，便于测试大文件流式解压）。
fn make_big_zip(path: &std::path::Path, megabytes: usize) {
    let file = std::fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(true);
    zip.start_file("big.bin", opts).unwrap();
    let chunk = vec![0u8; 1024 * 1024];
    for _ in 0..megabytes {
        zip.write_all(&chunk).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn cancel_stops_within_one_second() {
    let dir = temp_dir("cancel");
    let zip_path = dir.join("big.zip");
    make_big_zip(&zip_path, 128);

    let dest = dir.join("out");
    let mut opts = ExtractOptions::new(&dest);
    opts.overwrite = OverwritePolicy::Rename;

    let start = Instant::now();
    let mut calls = 0usize;
    let mut cancelled_at = None;
    let result = extract(
        &zip_path,
        &opts,
        Some(&mut |_p| {
            calls += 1;
            if calls >= 4 {
                if cancelled_at.is_none() {
                    cancelled_at = Some(Instant::now());
                }
                return false;
            }
            true
        }),
    );
    let elapsed_after_cancel = cancelled_at.map(|t| t.elapsed()).unwrap_or(start.elapsed());

    assert!(
        matches!(result, Err(UnzipError::Cancelled)),
        "应返回已取消：{result:?}"
    );
    assert!(
        elapsed_after_cancel.as_millis() < 1000,
        "取消后应在 1 秒内停止，实际 {:?}",
        elapsed_after_cancel
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rename_policy_never_silently_overwrites() {
    let dir = temp_dir("rename");
    let zip_path = dir.join("a.zip");
    make_big_zip(&zip_path, 1);

    let dest = dir.join("out");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("big.bin"), b"keep me").unwrap();

    let mut opts = ExtractOptions::new(&dest);
    opts.overwrite = OverwritePolicy::Rename;
    let summary = extract(&zip_path, &opts, None).unwrap();
    assert_eq!(summary.files_written, 1);
    // 原文件保持不变，新文件改名为 big (1).bin
    assert_eq!(std::fs::read(dest.join("big.bin")).unwrap(), b"keep me");
    assert!(dest.join("big (1).bin").exists());

    // Ask 策略下遇到同名应返回 Conflict
    let mut ask = ExtractOptions::new(&dest);
    ask.overwrite = OverwritePolicy::Ask;
    let err = extract(&zip_path, &ask, None).unwrap_err();
    assert!(
        matches!(err, UnzipError::Conflict(_)),
        "应返回冲突：{err:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
