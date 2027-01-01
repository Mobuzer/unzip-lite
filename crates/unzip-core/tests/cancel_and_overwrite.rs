//! 集成测试：取消响应与覆盖策略（不静默覆盖）。

use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use unzip_core::formats::{extract, list, ConflictChoice, ExtractOptions, OverwritePolicy};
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
    // 取消后不能留下半截目标文件或临时文件
    assert!(!dest.join("big.bin").exists(), "取消后不应留下半截 big.bin");
    if let Ok(rd) = std::fs::read_dir(&dest) {
        let leftovers: Vec<_> = rd.flatten().map(|e| e.file_name()).collect();
        assert!(
            leftovers.is_empty(),
            "取消后目录应为空，实际还有：{leftovers:?}"
        );
    }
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

#[test]
fn extracts_only_selected_entries() {
    let dir = temp_dir("selected");
    let zip_path = dir.join("pick.zip");
    {
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.add_directory("docs/", opts).unwrap();
        zip.start_file("docs/a.txt", opts).unwrap();
        zip.write_all(b"aaa").unwrap();
        zip.start_file("docs/b.txt", opts).unwrap();
        zip.write_all(b"bbb").unwrap();
        zip.start_file("other.txt", opts).unwrap();
        zip.write_all(b"other").unwrap();
        zip.finish().unwrap();
    }
    let entries = list(&zip_path, None).unwrap();
    // 模拟界面：选中文件夹 docs/ 和单独的 other.txt，自动包含 docs 下的全部文件
    let selected: Vec<usize> = entries
        .iter()
        .filter(|e| e.name == "docs/" || e.name.starts_with("docs/") || e.name == "other.txt")
        .map(|e| e.index)
        .collect();
    assert_eq!(selected.len(), 4);

    let dest = dir.join("out");
    let mut opts = ExtractOptions::new(&dest);
    opts.overwrite = OverwritePolicy::Rename;
    opts.selected = Some(&selected);
    let summary = extract(&zip_path, &opts, None).unwrap();
    assert_eq!(summary.files_written, 3);
    assert_eq!(std::fs::read(dest.join("docs/a.txt")).unwrap(), b"aaa");
    assert_eq!(std::fs::read(dest.join("docs/b.txt")).unwrap(), b"bbb");
    assert_eq!(std::fs::read(dest.join("other.txt")).unwrap(), b"other");

    // 只选一个文件时，其他文件不应出现
    let dest2 = dir.join("one");
    let only_a: Vec<usize> = entries
        .iter()
        .filter(|e| e.name == "docs/a.txt")
        .map(|e| e.index)
        .collect();
    let mut opts2 = ExtractOptions::new(&dest2);
    opts2.overwrite = OverwritePolicy::Rename;
    opts2.selected = Some(&only_a);
    let summary2 = extract(&zip_path, &opts2, None).unwrap();
    assert_eq!(summary2.files_written, 1);
    assert!(dest2.join("docs/a.txt").exists());
    assert!(!dest2.join("docs/b.txt").exists());
    assert!(!dest2.join("other.txt").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn conflict_resolver_handles_each_choice() {
    let dir = temp_dir("conflict");
    let zip_path = dir.join("two.zip");
    {
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("a.txt", opts).unwrap();
        zip.write_all(b"new-a").unwrap();
        zip.start_file("b.txt", opts).unwrap();
        zip.write_all(b"new-b").unwrap();
        zip.finish().unwrap();
    }
    let dest = dir.join("out");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("a.txt"), b"old-a").unwrap();
    std::fs::write(dest.join("b.txt"), b"old-b").unwrap();

    // 第一次冲突选“保留两份”，第二次选“跳过”
    let choices = [ConflictChoice::Rename, ConflictChoice::Skip];
    let idx = std::cell::Cell::new(0usize);
    let resolver = |_: &str| {
        let i = idx.get();
        idx.set(i + 1);
        choices[i.min(choices.len() - 1)]
    };
    let mut opts = ExtractOptions::new(&dest);
    opts.overwrite = OverwritePolicy::Ask;
    opts.conflict_resolver = Some(&resolver);
    let summary = extract(&zip_path, &opts, None).unwrap();
    assert_eq!(summary.files_written, 1);
    assert_eq!(summary.files_skipped, 1);
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"old-a");
    assert_eq!(std::fs::read(dest.join("a (1).txt")).unwrap(), b"new-a");
    assert_eq!(std::fs::read(dest.join("b.txt")).unwrap(), b"old-b");

    // 选“覆盖”时原文件被替换
    let overwrite_all = |_: &str| ConflictChoice::Overwrite;
    let mut opts2 = ExtractOptions::new(&dest);
    opts2.overwrite = OverwritePolicy::Ask;
    opts2.conflict_resolver = Some(&overwrite_all);
    let summary2 = extract(&zip_path, &opts2, None).unwrap();
    assert_eq!(summary2.files_written, 2);
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"new-a");
    assert_eq!(std::fs::read(dest.join("b.txt")).unwrap(), b"new-b");

    // 选“取消”时中止解压
    let cancel_all = |_: &str| ConflictChoice::Cancel;
    let mut opts3 = ExtractOptions::new(&dest);
    opts3.overwrite = OverwritePolicy::Ask;
    opts3.conflict_resolver = Some(&cancel_all);
    let err = extract(&zip_path, &opts3, None).unwrap_err();
    assert!(matches!(err, UnzipError::Cancelled), "应取消：{err:?}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cancel_rolls_back_new_files_and_dirs_but_keeps_existing() {
    let dir = temp_dir("cancel_existing");
    let zip_path = dir.join("two.zip");
    {
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("first.txt", opts).unwrap();
        zip.write_all(b"first").unwrap();
        zip.start_file("sub/big.bin", opts).unwrap();
        let chunk = vec![0u8; 1024 * 1024];
        for _ in 0..8 {
            zip.write_all(&chunk).unwrap();
        }
        zip.finish().unwrap();
    }

    let dest = dir.join("out");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("keep.txt"), b"keep").unwrap();

    let mut opts = ExtractOptions::new(&dest);
    opts.overwrite = OverwritePolicy::Ask;
    let mut calls = 0usize;
    let result = extract(
        &zip_path,
        &opts,
        Some(&mut |_p| {
            calls += 1;
            calls < 4
        }),
    );
    assert!(
        matches!(result, Err(UnzipError::Cancelled)),
        "应取消：{result:?}"
    );
    // 本次已写完的 first.txt、新建的 sub 目录和写一半的临时文件都要清掉
    assert!(
        !dest.join("first.txt").exists(),
        "取消后不应残留本次新建的 first.txt"
    );
    assert!(
        !dest.join("sub").exists(),
        "取消后不应残留本次新建的 sub 目录"
    );
    // 原有文件和目标目录必须保留
    assert_eq!(std::fs::read(dest.join("keep.txt")).unwrap(), b"keep");
    let leftovers: Vec<_> = std::fs::read_dir(&dest)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(leftovers, vec![std::ffi::OsString::from("keep.txt")]);

    let _ = std::fs::remove_dir_all(&dir);
}

fn make_two_file_zip(path: &std::path::Path) {
    let file = std::fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("a.txt", opts).unwrap();
    zip.write_all(b"new-a").unwrap();
    zip.start_file("b.txt", opts).unwrap();
    zip.write_all(b"new-b").unwrap();
    zip.finish().unwrap();
}

#[test]
fn cancel_restores_overwritten_files_and_leaves_no_temp_files() {
    let dir = temp_dir("cancel_overwrite_existing");
    let zip_path = dir.join("two.zip");
    make_two_file_zip(&zip_path);

    let dest = dir.join("out");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("a.txt"), b"old-a").unwrap();
    std::fs::write(dest.join("b.txt"), b"old-b").unwrap();

    let mut opts = ExtractOptions::new(&dest);
    opts.overwrite = OverwritePolicy::Overwrite;
    // a.txt 已覆盖写完、b.txt 还没开始时取消：a.txt 必须恢复成原内容
    let result = extract(
        &zip_path,
        &opts,
        Some(&mut |p| !(p.files_done == 1 && p.current_name == "a.txt")),
    );
    assert!(
        matches!(result, Err(UnzipError::Cancelled)),
        "应取消：{result:?}"
    );
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"old-a");
    assert_eq!(std::fs::read(dest.join("b.txt")).unwrap(), b"old-b");

    let mut names: Vec<_> = std::fs::read_dir(&dest)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            std::ffi::OsString::from("a.txt"),
            std::ffi::OsString::from("b.txt")
        ],
        "回滚后不应残留临时文件或备份文件"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn successful_overwrite_replaces_files_and_cleans_backups() {
    let dir = temp_dir("success_overwrite_existing");
    let zip_path = dir.join("two.zip");
    make_two_file_zip(&zip_path);

    let dest = dir.join("out");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("a.txt"), b"old-a").unwrap();
    std::fs::write(dest.join("b.txt"), b"old-b").unwrap();

    let mut opts = ExtractOptions::new(&dest);
    opts.overwrite = OverwritePolicy::Overwrite;
    let summary = extract(&zip_path, &opts, None).unwrap();
    assert_eq!(summary.files_written, 2);
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"new-a");
    assert_eq!(std::fs::read(dest.join("b.txt")).unwrap(), b"new-b");

    let names: Vec<_> = std::fs::read_dir(&dest)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(
        names.len(),
        2,
        "成功后应删除备份和临时文件，实际：{names:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
