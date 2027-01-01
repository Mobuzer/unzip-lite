use super::*;

fn entry(name: &str, is_dir: bool, size: u64) -> formats::EntryInfo {
    formats::EntryInfo {
        index: 0,
        name: name.to_string(),
        size,
        size_known: true,
        compressed_size: None,
        modified: None,
        crc32: None,
        method: None,
        is_dir,
        encrypted: false,
        note: None,
    }
}

fn sample() -> Vec<formats::EntryInfo> {
    let mut list = vec![
        entry("hello.txt", false, 12),
        entry("中文资料/", true, 0),
        entry("中文资料/说明.txt", false, 2048),
        entry("中文资料/子目录/", true, 0),
        entry("中文资料/子目录/deep.bin", false, 4096),
        entry("数据/data.bin", false, 1024),
        entry("数据/notes/readme.md", false, 10),
    ];
    for (i, e) in list.iter_mut().enumerate() {
        e.index = i;
    }
    list
}

#[test]
fn test_helpers_report_progress_metrics() {
    let p = formats::Progress {
        files_done: 1,
        files_total: 2,
        current_name: "a.bin".into(),
        bytes_done: 50 * 1024 * 1024,
        bytes_total: 100 * 1024 * 1024,
    };
    assert_eq!(
        test_ratio_text(25 * 1024 * 1024, 100 * 1024 * 1024),
        "压缩率：25.0%"
    );
    assert_eq!(test_ratio_text(0, 100), "压缩率：—");
    assert_eq!(test_eta_text(&p, 0.1), "剩余：—");
    assert!(test_eta_text(&p, 1.0).starts_with("剩余：约 "));
    let done = formats::Progress {
        files_done: 2,
        files_total: 2,
        current_name: String::new(),
        bytes_done: 10,
        bytes_total: 10,
    };
    assert_eq!(test_eta_text(&done, 1.0), "剩余：0 秒");
}

#[test]
fn packed_bytes_uses_archive_metadata_instead_of_disk_size() {
    let dir = std::env::temp_dir().join(format!("unziplite_packed_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let archive = dir.join("demo.zip");
    // 磁盘文件比实际内容大（含 ZIP 头尾），不能直接拿它当压缩后大小。
    std::fs::write(&archive, vec![0u8; 160]).unwrap();

    let mut file = entry("a.txt", false, 52);
    file.compressed_size = Some(52);
    let entries = vec![entry("dir/", true, 0), file];
    assert_eq!(packed_bytes_from_entries(&archive, &entries), 52);

    // 真实 ZIP：测试用的压缩后大小应与条目记录一致，而不是磁盘文件大小。
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../unzip-core/tests/fixtures/zip_plain.zip");
    if fixture.is_file() {
        let listed = formats::list_with_encoding(&fixture, None, None).unwrap();
        let from_meta = packed_bytes_from_entries(&fixture, &listed);
        let on_disk = std::fs::metadata(&fixture).unwrap().len();
        assert_eq!(archive_packed_bytes(&fixture, None, None), from_meta);
        assert!(from_meta > 0 && from_meta < on_disk);
    }

    // 缺少逐文件压缩后大小时才退回磁盘大小。
    let no_meta = vec![entry("a.txt", false, 52)];
    assert_eq!(packed_bytes_from_entries(&archive, &no_meta), 160);

    // 有目录条目也不影响判断。
    let mut second = entry("b.txt", false, 100);
    second.compressed_size = Some(30);
    let two_files = vec![
        entry("dir/", true, 0),
        {
            let mut f = entry("a.txt", false, 52);
            f.compressed_size = Some(52);
            f
        },
        second,
    ];
    assert_eq!(packed_bytes_from_entries(&archive, &two_files), 82);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn batch_error_details_limits_lines() {
    let failed: Vec<String> = (0..7)
        .map(|i| format!("bad{i}.zip：CRC 校验失败"))
        .collect();
    let skipped = vec!["locked.7z（需要密码）".to_string()];
    let text = batch_error_details(&failed, &skipped);
    assert!(text.contains("未通过（7 个）"));
    assert!(text.contains("还有 2 个未通过"));
    assert!(text.contains("跳过（1 个）"));
    assert!(text.contains("locked.7z"));
    assert_eq!(test_dialog_height("", true), 332.0);
    assert_eq!(test_dialog_height("坏了", false), 390.0);
    assert!(test_dialog_height(&text, true) <= 520.0);
    assert!(test_dialog_height("未通过（1 个）：\n· bad.zip", true) < 420.0);
}

#[test]
fn root_lists_folders_first_then_files() {
    let rows = rows_for_dir(&sample(), "");
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, vec!["中文资料", "数据", "hello.txt"]);
    assert!(rows[0].is_dir && rows[1].is_dir && !rows[2].is_dir);
    assert_eq!(rows[0].path.as_str(), "中文资料");
}

#[test]
fn extract_here_honors_subfolder_checkbox() {
    let archive = Path::new("C:/下载/demo.zip");
    assert_eq!(
        extract_here_dest(archive, true),
        PathBuf::from("C:/下载/demo")
    );
    assert_eq!(extract_here_dest(archive, false), PathBuf::from("C:/下载"));
    assert_eq!(
        extract_here_dest(Path::new("C:/下载/备份.tar.gz"), true),
        PathBuf::from("C:/下载/备份")
    );
}

#[test]
fn smart_extract_avoids_double_folder_for_single_top_dir() {
    let archive = Path::new("C:/下载/demo.zip");
    let entries = vec![
        entry("report/", true, 0),
        entry("report/notes.txt", false, 37),
    ];
    assert_eq!(
        smart_extract_here_dest(archive, &entries),
        PathBuf::from("C:/下载")
    );
    // 没有显式目录条目、只有嵌套文件时，也识别为单个顶层文件夹
    let implicit = vec![entry("report/notes.txt", false, 37)];
    assert_eq!(
        smart_extract_here_dest(archive, &implicit),
        PathBuf::from("C:/下载")
    );
    // 多个顶层文件时自动建同名文件夹，避免散落
    let multiple = vec![entry("a.txt", false, 3), entry("b.txt", false, 3)];
    assert_eq!(
        smart_extract_here_dest(archive, &multiple),
        PathBuf::from("C:/下载/demo")
    );
}

#[test]
fn summary_never_shows_zero_packed_for_nonempty_gz_and_counts_implicit_dirs() {
    let dir = std::env::temp_dir().join(format!("unziplite_summary_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let gz = dir.join("single_hello.txt.gz");
    std::fs::write(&gz, vec![0u8; 67]).unwrap();
    let mut f = entry("single_hello.txt", false, 34);
    f.size_known = false;
    f.size = 0;
    let meta = archive_summary_meta(&gz, &[f]);
    assert!(meta.contains("压缩后 67 B"), "{meta}");
    assert!(!meta.contains("压缩后 0 B"), "{meta}");
    assert!(meta.contains("未知（压缩包 67 B）"), "{meta}");

    let zip = dir.join("implicit.zip");
    std::fs::write(&zip, vec![0u8; 100]).unwrap();
    let meta = archive_summary_meta(&zip, &[entry("report/notes.txt", false, 37)]);
    assert!(meta.contains("1 个文件夹"), "{meta}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn subfolder_lists_only_direct_children() {
    let rows = rows_for_dir(&sample(), "中文资料");
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, vec!["子目录", "说明.txt"]);
    let rows = rows_for_dir(&sample(), "中文资料/子目录");
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, vec!["deep.bin"]);
    // 数据文件夹里没有显式的目录条目，notes 由文件路径推导出来
    let rows = rows_for_dir(&sample(), "数据");
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, vec!["notes", "data.bin"]);
}

#[test]
fn tree_is_ordered_and_indented() {
    let tree = build_tree_rows(&sample(), "中文资料");
    let labels: Vec<&str> = tree.iter().map(|t| t.label.as_str()).collect();
    assert_eq!(
        labels,
        vec![
            "全部文件",
            "  中文资料",
            "    子目录",
            "  数据",
            "    notes"
        ]
    );
    let paths: Vec<&str> = tree.iter().map(|t| t.path.as_str()).collect();
    assert_eq!(
        paths,
        vec!["", "中文资料", "中文资料/子目录", "数据", "数据/notes"]
    );
    assert!(tree[1].active && !tree[0].active);
}

#[test]
fn search_matches_case_insensitive_and_shows_full_path() {
    let rows = rows_for_search(&sample(), "DEEP");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name.as_str(), "中文资料/子目录/deep.bin");
    assert_eq!(rows[0].path.as_str(), "中文资料/子目录/deep.bin");
    let rows = rows_for_search(&sample(), "说明");
    assert_eq!(rows.len(), 1);
    let rows = rows_for_search(&sample(), "不存在的文件");
    assert!(rows.is_empty());
}

#[test]
fn breadcrumb_formats_nested_path() {
    assert_eq!(breadcrumb_for(""), "全部文件");
    assert_eq!(breadcrumb_for("中文资料"), "全部文件 / 中文资料");
    assert_eq!(breadcrumb_for("a/b"), "全部文件 / a / b");
}

#[test]
fn selection_expands_folders_without_matching_similar_names() {
    let entries = sample();
    let sel = vec!["中文资料".to_string()];
    assert_eq!(
        entry_indices_for_selection(&entries, &sel),
        vec![1, 2, 3, 4]
    );

    let sel = vec!["hello.txt".to_string(), "数据/notes/readme.md".to_string()];
    assert_eq!(entry_indices_for_selection(&entries, &sel), vec![0, 6]);

    // “中文”不是完整文件夹名，不能误匹配“中文资料/...”
    let sel = vec!["中文".to_string()];
    assert!(entry_indices_for_selection(&entries, &sel).is_empty());
}

#[test]
fn vault_candidates_merge_dedup_and_keep_order() {
    let e = |pw: &str, src: &str| vault::VaultEntry {
        password: pw.to_string(),
        source: src.to_string(),
    };
    let used = vec![e("used1", "a.zip"), e("123456", "b.zip"), e("", "c.zip")];
    let saved = vec![
        e("123456", "b.zip"),
        e("saved1", "d.zip"),
        e("used1", "e.zip"),
    ];
    assert_eq!(
        merge_vault_candidates(&used, &saved),
        vec!["used1", "123456", "saved1"]
    );
}

#[test]
fn local_rows_hide_dotfiles_and_windows_hidden_items() {
    let dir = std::env::temp_dir().join(format!("unzip_lite_hide_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("normal.txt"), b"ok").unwrap();
    std::fs::write(dir.join(".dotfile"), b"hidden").unwrap();
    std::fs::create_dir_all(dir.join(".dotfolder")).unwrap();
    let mut attr_hidden = None;
    #[cfg(windows)]
    {
        let f = dir.join("attr_hidden.txt");
        std::fs::write(&f, b"hidden").unwrap();
        let ok = std::process::Command::new("attrib")
            .arg("+H")
            .arg(&f)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            attr_hidden = Some(f);
        }
    }
    let names: Vec<String> = local_rows(Some(&dir))
        .into_iter()
        .map(|r| r.name.to_string())
        .collect();
    assert_eq!(names, vec!["normal.txt".to_string()]);
    assert!(is_hidden_name(".secret"));
    assert!(attr_hidden.is_none() || !names.contains(&"attr_hidden.txt".to_string()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn today_scan_filters_archive_extensions_and_depth() {
    let Some(today) = local_today() else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("unzip_lite_today_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("一级")).unwrap();
    std::fs::create_dir_all(dir.join("一级").join("二级")).unwrap();
    std::fs::write(dir.join("今天.zip"), b"zip").unwrap();
    std::fs::write(dir.join("说明.txt"), b"txt").unwrap();
    std::fs::write(dir.join("一级").join("里面的.7z"), b"7z").unwrap();
    std::fs::write(dir.join("一级").join("二级").join("太深.zip"), b"zip").unwrap();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    scan_today_dir(&dir, "下载", 0, today, &mut seen, &mut out);
    let mut names: Vec<String> = out.into_iter().map(|(n, _, _, _)| n).collect();
    names.sort();
    assert_eq!(names, vec!["今天.zip".to_string(), "里面的.7z".to_string()]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recent_archives_dedup_limit_and_filter_missing() {
    let mut list = Vec::new();
    for i in 0..15 {
        push_recent_archive(&mut list, Path::new(&format!("C:/demo/a{i}.zip")), i);
    }
    assert_eq!(list.len(), MAX_RECENT_ARCHIVES);
    assert_eq!(list[0].path, PathBuf::from("C:/demo/a14.zip"));
    push_recent_archive(&mut list, Path::new("c:/demo/A10.ZIP"), 99);
    assert_eq!(list[0].opened_at, 99);
    assert_eq!(list.len(), MAX_RECENT_ARCHIVES);
    assert_eq!(
        list.iter()
            .filter(|e| e
                .path
                .to_string_lossy()
                .eq_ignore_ascii_case("C:/demo/a10.zip"))
            .count(),
        1
    );

    let dir = std::env::temp_dir().join(format!("unzip_lite_recent_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("有.zip");
    std::fs::write(&file, b"zip").unwrap();
    let entries = vec![
        RecentArchive {
            path: file.clone(),
            opened_at: 1,
        },
        RecentArchive {
            path: dir.join("没有.zip"),
            opened_at: 2,
        },
    ];
    let rows = recent_archive_rows(&entries);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name.as_str(), "有.zip");
    assert!(rows[0].detail.contains("3 B"));
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn extract_risk_covers_disk_space_and_compression_bomb() {
    let gib = 1024u64 * 1024 * 1024;
    let mib = 1024u64 * 1024;
    assert_eq!(
        evaluate_extract_risk(10 * mib, 5 * mib, Some(100 * mib)),
        None
    );
    assert_eq!(
        evaluate_extract_risk(10 * gib, gib, Some(5 * gib)),
        Some(PrecheckRisk::DiskLow {
            need: 10 * gib,
            free: 5 * gib
        })
    );
    // 恰好等于可用空间不算磁盘不足。
    assert_eq!(evaluate_extract_risk(5 * gib, gib, Some(5 * gib)), None);
    // 不足 1 GiB 即使压缩比极高也不按压缩炸弹提示。
    assert_eq!(evaluate_extract_risk(512 * mib, mib, Some(gib)), None);
    // 解压后 >= 1 GiB、压缩比 >= 100 倍触发高压缩比提示。
    assert_eq!(
        evaluate_extract_risk(2 * gib, 10 * mib, Some(10 * gib)),
        Some(PrecheckRisk::HighRatio {
            unpacked: 2 * gib,
            packed: 10 * mib,
            ratio: (2 * gib) / (10 * mib)
        })
    );
    // 总大小未知（packed = 0）时不触发压缩比提示，但磁盘不足仍会提示。
    assert_eq!(evaluate_extract_risk(2 * gib, 0, Some(10 * gib)), None);
    assert_eq!(
        evaluate_extract_risk(12 * gib, 10 * mib, Some(4 * gib)),
        Some(PrecheckRisk::Both {
            need: 12 * gib,
            free: 4 * gib,
            unpacked: 12 * gib,
            packed: 10 * mib,
            ratio: (12 * gib) / (10 * mib)
        })
    );
    // 无法获取可用空间时只能做压缩比判断。
    assert!(matches!(
        evaluate_extract_risk(2 * gib, 10 * mib, None),
        Some(PrecheckRisk::HighRatio { .. })
    ));
}

#[test]
fn precheck_messages_include_sizes_dest_and_ratio() {
    let dest = Path::new("D:/解压目标");
    let low = precheck_risk_message(
        &PrecheckRisk::DiskLow {
            need: 2 * 1024 * 1024 * 1024,
            free: 512 * 1024 * 1024,
        },
        dest,
    );
    assert!(low.contains("D:/解压目标"), "{low}");
    assert!(low.contains(&format_size(2 * 1024 * 1024 * 1024)), "{low}");
    assert!(low.contains(&format_size(512 * 1024 * 1024)), "{low}");
    let ratio = precheck_risk_message(
        &PrecheckRisk::HighRatio {
            unpacked: 4 * 1024 * 1024 * 1024,
            packed: 16 * 1024 * 1024,
            ratio: 256,
        },
        dest,
    );
    assert!(ratio.contains("256"), "{ratio}");
    assert!(ratio.contains(&format_size(16 * 1024 * 1024)), "{ratio}");
    let both = precheck_risk_message(
        &PrecheckRisk::Both {
            need: 4 * 1024 * 1024 * 1024,
            free: 1024 * 1024 * 1024,
            unpacked: 4 * 1024 * 1024 * 1024,
            packed: 16 * 1024 * 1024,
            ratio: 256,
        },
        dest,
    );
    assert!(
        both.contains("D:/解压目标") && both.contains("256"),
        "{both}"
    );
}

#[test]
fn modified_time_shows_year_only_for_other_years() {
    let dt = LocalDateTime {
        year: 2025,
        month: 3,
        day: 4,
        hour: 5,
        minute: 6,
    };
    assert_eq!(format_modified_with_year(dt, Some(2025)), "03-04 05:06");
    assert_eq!(
        format_modified_with_year(dt, Some(2026)),
        "2025-03-04 05:06"
    );
    assert_eq!(format_modified_with_year(dt, None), "2025-03-04 05:06");
    let dt = LocalDateTime {
        year: 2026,
        month: 12,
        day: 31,
        hour: 23,
        minute: 59,
    };
    assert_eq!(
        format_modified_with_year(dt, Some(2027)),
        "2026-12-31 23:59"
    );
}

#[test]
fn about_update_view_handles_installed_and_readonly_portable() {
    let info = update::UpdateInfo {
        version: "9.9.9".to_string(),
        body: String::new(),
        release_url: "https://example.invalid/release".to_string(),
        installer_url: "https://example.invalid/setup.exe".to_string(),
        installer_name: "setup.exe".to_string(),
        sha_url: "https://example.invalid/SHA256SUMS.txt".to_string(),
    };
    let installed = about_pending_update_view(&info, true, true);
    assert_eq!(installed.button, "立即更新");
    assert!(installed.status.contains("9.9.9"), "{}", installed.status);
    assert!(
        installed.message.contains("原位升级"),
        "{}",
        installed.message
    );

    let portable_rw = about_pending_update_view(&info, false, true);
    assert_eq!(portable_rw.button, "打开发布页");
    assert!(
        portable_rw.message.contains("覆盖旧文件"),
        "{}",
        portable_rw.message
    );

    let portable_ro = about_pending_update_view(&info, false, false);
    assert_eq!(portable_ro.button, "打开发布页");
    assert!(
        portable_ro.message.contains("不可写入"),
        "{}",
        portable_ro.message
    );
    assert!(
        portable_ro.message.contains("保留"),
        "{}",
        portable_ro.message
    );
}

#[cfg(windows)]
#[test]
fn available_space_reports_positive_for_existing_temp_dir() {
    let free =
        available_space_at(&std::env::temp_dir()).expect("temp dir should report free space");
    assert!(free > 0);
    // 目标路径尚不存在（但父目录存在）时也应能向上找到磁盘。
    let missing = std::env::temp_dir()
        .join("unzip_lite_not_created_yet")
        .join("nested");
    assert!(available_space_at(&missing).is_some());
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_rs_files(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

fn parse_rust_string_literal(s: &str) -> Option<(String, usize)> {
    let b = s.as_bytes();
    if b.first() != Some(&b'"') {
        return None;
    }
    let mut out = String::new();
    let mut it = s[1..].char_indices().peekable();
    while let Some((idx, ch)) = it.next() {
        match ch {
            '"' => return Some((out, 1 + idx + 1)),
            '\\' => {
                let (_, esc) = it.next()?;
                match esc {
                    // Rust 字符串续行：反斜杠 + 换行会吞掉后续空白。
                    '\n' => {
                        while matches!(it.peek(), Some((_, ' ' | '\t'))) {
                            it.next();
                        }
                    }
                    '\r' if matches!(it.peek(), Some((_, '\n'))) => {
                        it.next();
                        while matches!(it.peek(), Some((_, ' ' | '\t'))) {
                            it.next();
                        }
                    }
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    '0' => out.push('\0'),
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    '\'' => out.push('\''),
                    'x' => {
                        let mut hex = String::new();
                        for _ in 0..2 {
                            hex.push(it.next()?.1);
                        }
                        out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                    }
                    'u' => {
                        if it.next()?.1 != '{' {
                            return None;
                        }
                        let mut hex = String::new();
                        loop {
                            let c = it.next()?.1;
                            if c == '}' {
                                break;
                            }
                            hex.push(c);
                        }
                        out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                    }
                    other => out.push(other),
                }
            }
            _ => out.push(ch),
        }
    }
    None
}

fn extract_i18n_literals(src: &str) -> Vec<String> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let prev_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        let tail = &b[i..];
        let mut name_end = None;
        if tail.starts_with(b"tr_static(") {
            name_end = Some(10);
        } else if tail.starts_with(b"trf!(") {
            name_end = Some(5);
        } else if tail.starts_with(b"tr(") {
            name_end = Some(3);
        }
        if let (true, Some(ne)) = (prev_ok, name_end) {
            let mut j = i + ne;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < b.len() && b[j] == b'"' {
                if let Some((lit, consumed)) = parse_rust_string_literal(&src[j..]) {
                    out.push(lit);
                    i = j + consumed;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

#[test]
fn i18n_table_covers_all_chinese_literals_in_app_sources() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&root, &mut files);
    assert!(!files.is_empty());
    let mut seen = HashSet::new();
    let mut missing = Vec::new();
    let mut total = 0usize;
    for file in &files {
        let Ok(src) = std::fs::read_to_string(file) else {
            continue;
        };
        for lit in extract_i18n_literals(&src) {
            if !lit.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
                continue;
            }
            if !seen.insert(lit.clone()) {
                continue;
            }
            total += 1;
            if unzip_core::i18n::translate_to_english(&lit).is_none() {
                missing.push(format!(
                    "{}: {:?}",
                    file.file_name().unwrap_or_default().to_string_lossy(),
                    lit
                ));
            }
        }
    }
    assert!(
        total > 50,
        "expected to find translatable literals, got {total}"
    );
    missing.sort();
    assert!(
        missing.is_empty(),
        "missing English translations ({}):\n{}",
        missing.len(),
        missing.join("\n")
    );
}

#[test]
fn slint_chinese_lines_have_inline_english_text() {
    let ui = include_str!("../ui/app.slint");
    let mut bad = Vec::new();
    for (idx, line) in ui.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") {
            continue;
        }
        if line.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
            && !line.contains("Lang.english")
        {
            bad.push(format!("{}: {}", idx + 1, line.trim()));
        }
    }
    assert!(
        bad.is_empty(),
        "Slint lines containing Chinese must be paired with an inline English variant:\n{}",
        bad.join("\n")
    );
}
