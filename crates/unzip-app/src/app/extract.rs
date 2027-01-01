use super::*;

/// 选解压目标位置：默认放进与压缩包同名的单独文件夹，取消勾选则直接放在所选目录。
pub(crate) fn pick_extract_dest(state: &AppState, path: &Path, subfolder: bool) -> Option<PathBuf> {
    // 自动化自测时可跳过系统文件夹选择框
    let parent = if let Ok(dir) = std::env::var("UNZIPLITE_SELFTEST_DEST_DIR") {
        PathBuf::from(dir)
    } else {
        let mut dlg = rfd::FileDialog::new().set_title(crate::i18n::tr("选择解压到的位置"));
        if let Some(last) = state.last_extract_dir.lock().unwrap().clone() {
            if last.is_dir() {
                dlg = dlg.set_directory(last);
            }
        }
        dlg.pick_folder()?
    };
    *state.last_extract_dir.lock().unwrap() = Some(parent.clone());
    save_settings_file(state);
    Some(if subfolder {
        parent.join(archive_stem(path))
    } else {
        parent
    })
}

/// 压缩包所在目录；没有父目录时退回当前目录。
pub(crate) fn archive_parent_dir(path: &Path) -> PathBuf {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// “解压到这里”的目标目录：勾选“单独的文件夹”时放在压缩包旁边的同名文件夹，
/// 未勾选时才直接放到压缩包所在目录。
pub(crate) fn extract_here_dest(path: &Path, subfolder: bool) -> PathBuf {
    let parent = archive_parent_dir(path);
    if subfolder {
        parent.join(archive_stem(path))
    } else {
        parent
    }
}

/// 给定目标父目录，按“解压到单独的文件夹”勾选状态得到最终解压目录。
pub(crate) fn dest_with_subfolder(base: &Path, archive: &Path, subfolder: bool) -> PathBuf {
    if subfolder {
        base.join(archive_stem(archive))
    } else {
        base.to_path_buf()
    }
}

/// 常见文件夹（桌面/下载/文档）的路径。
pub(crate) fn shell_folder_path(label: &str, fallback_name: &str) -> Option<PathBuf> {
    if let Some((p, _)) = today_scan_roots().into_iter().find(|(_, l)| *l == label) {
        return Some(p);
    }
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|base| base.join(fallback_name))
        .filter(|p| p.is_dir())
}

/// 解析「全部解压」菜单里的常用目标文件夹；不可用时返回 None。
pub(crate) fn resolve_dest_base(action: &str, state: &AppState, archive: &Path) -> Option<PathBuf> {
    match action {
        "desktop" => shell_folder_path(crate::i18n::tr("桌面"), "Desktop"),
        "downloads" => shell_folder_path(crate::i18n::tr("下载"), "Downloads"),
        "documents" => shell_folder_path(crate::i18n::tr("文档"), "Documents"),
        "last" => state
            .last_extract_dir
            .lock()
            .unwrap()
            .clone()
            .filter(|p| p.is_dir()),
        "archive" => {
            let parent = archive_parent_dir(archive);
            if parent.is_dir() {
                Some(parent)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// 智能解压到此处：只有一个顶层文件夹时直接解到当前目录，避免多套一层；
/// 多个顶层文件/文件夹或单文件时，自动建同名文件夹。
pub(crate) fn smart_extract_here_dest(path: &Path, entries: &[formats::EntryInfo]) -> PathBuf {
    let parent = archive_parent_dir(path);
    let mut roots: HashSet<String> = HashSet::new();
    let mut root_file = false;
    let mut has_nested = false;
    for e in entries {
        let n = normalize_entry_name(&e.name);
        if n.is_empty() {
            continue;
        }
        let mut parts = n.split('/').filter(|s| !s.is_empty());
        let Some(first) = parts.next() else { continue };
        roots.insert(first.to_string());
        if parts.next().is_some() {
            has_nested = true;
        } else if !e.is_dir {
            root_file = true;
        }
    }
    if roots.len() == 1 && !root_file {
        let only = roots.into_iter().next().unwrap_or_default();
        let explicit_dir = entries
            .iter()
            .any(|e| e.is_dir && normalize_entry_name(&e.name).as_str() == only.as_str());
        if explicit_dir || has_nested {
            return parent;
        }
    }
    parent.join(archive_stem(path))
}

/// 从设置里读取同名文件默认处理策略。
pub(crate) fn conflict_policy_from_state(state: &AppState) -> OverwritePolicy {
    match state.conflict_default.lock().unwrap().as_str() {
        "rename" => OverwritePolicy::Rename,
        "skip" => OverwritePolicy::Skip,
        "keepnewer" => OverwritePolicy::KeepNewer,
        _ => OverwritePolicy::Ask,
    }
}

/// 刷新工具栏「全部解压」「解压到这里」的下拉菜单和复选框旁的结果提示。
pub(crate) fn refresh_destination_menu(ui: &AppWindow, state: &AppState) {
    let archive = current_archive(state);
    let subfolder = *state.extract_subfolder.lock().unwrap();
    let mut items: Vec<ActionItem> = Vec::new();
    if let Some(ref archive) = archive {
        let destinations: [(&str, &str); 5] = [
            ("desktop", crate::i18n::tr("桌面")),
            ("downloads", crate::i18n::tr("下载")),
            ("documents", crate::i18n::tr("文档")),
            ("last", crate::i18n::tr("上次解压位置")),
            ("archive", crate::i18n::tr("压缩包所在文件夹")),
        ];
        for (action, label) in destinations {
            if let Some(base) = resolve_dest_base(action, state, archive) {
                let target = dest_with_subfolder(&base, archive, subfolder);
                items.push(ActionItem {
                    label: label.into(),
                    detail: format!("→ {}", target.display()).into(),
                    action: action.into(),
                    checked: false,
                    sep: false,
                });
            }
        }
        items.push(ActionItem {
            label: crate::i18n::tr("选择其他位置…").into(),
            detail: crate::i18n::tr("打开文件夹选择窗口，自己选位置").into(),
            action: "pick".into(),
            checked: false,
            sep: false,
        });
        items.push(ActionItem {
            label: "".into(),
            detail: "".into(),
            action: "".into(),
            checked: false,
            sep: true,
        });
        let policy = state.conflict_default.lock().unwrap().clone();
        for (action, label, key) in [
            (
                "policy-ask",
                crate::i18n::tr("同名文件：每次询问（推荐）"),
                "ask",
            ),
            (
                "policy-keepnewer",
                crate::i18n::tr("同名文件：保留较新文件（按修改时间）"),
                "keepnewer",
            ),
            (
                "policy-rename",
                crate::i18n::tr("同名文件：自动保留两份"),
                "rename",
            ),
            ("policy-skip", crate::i18n::tr("同名文件：自动跳过"), "skip"),
        ] {
            items.push(ActionItem {
                label: label.into(),
                detail: "".into(),
                action: action.into(),
                checked: policy == key,
                sep: false,
            });
        }
        items.push(ActionItem {
            label: "".into(),
            detail: "".into(),
            action: "".into(),
            checked: false,
            sep: true,
        });
        let auto_open = *state.auto_open_folder.lock().unwrap();
        items.push(ActionItem {
            label: crate::i18n::tr("解压完成后打开文件夹").into(),
            detail: "".into(),
            action: "toggle-autoopen".into(),
            checked: auto_open,
            sep: false,
        });

        let here_dest = extract_here_dest(archive, subfolder);
        let here_hint = if subfolder {
            crate::trf!("「解压到这里」→ 当前文件夹\\{}\\", archive_stem(archive))
        } else {
            crate::i18n::tr("「解压到这里」→ 直接放在当前文件夹").to_string()
        };
        ui.set_extract_here_hint(here_hint.into());
        ui.set_here_items(ModelRc::new(VecModel::from(vec![
            ActionItem {
                label: crate::i18n::tr("按当前设置解压到这里").into(),
                detail: format!("→ {}", here_dest.display()).into(),
                action: "here-normal".into(),
                checked: false,
                sep: false,
            },
            ActionItem {
                label: crate::i18n::tr("智能解压到此处").into(),
                detail: crate::i18n::tr("只有一个顶层文件夹时直接展开，多文件自动建同名文件夹")
                    .into(),
                action: "here-smart".into(),
                checked: false,
                sep: false,
            },
        ])));
    } else {
        ui.set_extract_here_hint("".into());
        ui.set_here_items(ModelRc::new(VecModel::from(Vec::<ActionItem>::new())));
    }
    let height: f32 = items
        .iter()
        .map(|it| {
            if it.sep {
                9.0
            } else if !it.detail.is_empty() {
                42.0
            } else {
                28.0
            }
        })
        .sum::<f32>()
        + 6.0;
    ui.set_dest_menu_height(height.max(12.0));
    ui.set_dest_items(ModelRc::new(VecModel::from(items)));
}

/// 点“全部解压”：选位置（默认放进与压缩包同名的单独文件夹），然后开始解压。
pub(crate) fn choose_and_extract(ui: &AppWindow, state: &AppState, subfolder: bool) {
    let Some(path) = current_archive(state) else {
        return;
    };
    let Some(dest) = pick_extract_dest(state, &path, subfolder) else {
        return;
    };
    start_extract(ui, state, path, dest, None);
}

/// 右键“解压所选…”：只解压右侧列表里选中的一个或多个条目（选中文件夹时包含里面全部内容）。
pub(crate) fn choose_and_extract_selected(ui: &AppWindow, state: &AppState, subfolder: bool) {
    let Some(path) = current_archive(state) else {
        return;
    };
    let selected = state.multi_selected.lock().unwrap().clone();
    let indices = {
        let entries = state.entries_all.lock().unwrap();
        entry_indices_for_selection(&entries, &selected)
    };
    if indices.is_empty() {
        ui.set_status_text(crate::i18n::tr("请先选中要解压的文件或文件夹").into());
        return;
    }
    let Some(dest) = pick_extract_dest(state, &path, subfolder) else {
        return;
    };
    start_extract(ui, state, path, dest, Some(indices));
}

/// 解压前检查：磁盘空间不足或压缩比异常高时先弹确认框，确认后再继续；否则直接开始。
pub(crate) fn start_extract(
    ui: &AppWindow,
    state: &AppState,
    archive: PathBuf,
    dest: PathBuf,
    selected: Option<Vec<usize>>,
) {
    let (unpacked, packed) = {
        let entries = state.entries_all.lock().unwrap().clone();
        let is_current = current_archive(state)
            .map(|p| same_archive_path(&p, &archive))
            .unwrap_or(false);
        let entries = if is_current {
            entries
        } else {
            let enc = *state.name_encoding.lock().unwrap();
            Arc::new(list_archive_auto(&archive, None, enc).unwrap_or_default())
        };
        footprint_for_entries(&entries, selected.as_deref(), &archive)
    };
    let free = available_space_at(&dest);
    if let Some(risk) = evaluate_extract_risk(unpacked, packed, free) {
        let message = precheck_risk_message(&risk, &dest);
        *state.pending_extract.lock().unwrap() = Some(PendingExtractAction::Single {
            archive,
            dest,
            selected,
        });
        ui.set_risk_title(crate::i18n::tr("解压前请确认").into());
        ui.set_risk_message(message.into());
        ui.set_risk_visible(true);
        ui.set_info_visible(false);
        ui.set_conflict_visible(false);
        return;
    }
    start_extract_now(ui, state, archive, dest, selected);
}

/// 构造同名冲突解析器：把提示发到界面线程并阻塞等待用户选择；
/// 勾选“后面都这样处理”后，本次解压剩余冲突直接复用该选择。
pub(crate) fn make_conflict_resolver(
    weak: slint::Weak<AppWindow>,
    reply_slot: Arc<Mutex<Option<mpsc::Sender<ConflictChoice>>>>,
    remembered_slot: Arc<Mutex<Option<ConflictChoice>>>,
    waited_ms: Arc<AtomicU64>,
) -> impl Fn(&str) -> ConflictChoice + Send + 'static {
    move |shown: &str| -> ConflictChoice {
        if let Some(choice) = *remembered_slot.lock().unwrap() {
            return choice;
        }
        let (tx, rx) = mpsc::channel::<ConflictChoice>();
        let w = weak.clone();
        let slot = reply_slot.clone();
        let name = shown.to_string();
        let wait_started = Instant::now();
        let posted = slint::invoke_from_event_loop(move || {
            if let Some(ui) = w.upgrade() {
                *slot.lock().unwrap() = Some(tx);
                ui.set_conflict_name(name.into());
                ui.set_conflict_remember(false);
                ui.set_conflict_visible(true);
                ui.set_info_visible(false);
                ui.set_password_visible(false);
                set_window_ime(&ui, true);
            }
        });
        if posted.is_err() {
            return ConflictChoice::Cancel;
        }
        let choice = rx.recv().unwrap_or(ConflictChoice::Cancel);
        // 用户看弹窗、思考、点击的时间不算进解压耗时
        waited_ms.fetch_add(wait_started.elapsed().as_millis() as u64, Ordering::Relaxed);
        choice
    }
}

pub(crate) fn start_extract_now(
    ui: &AppWindow,
    state: &AppState,
    archive: PathBuf,
    dest: PathBuf,
    selected: Option<Vec<usize>>,
) {
    ui.set_busy(true);
    ui.set_busy_label(crate::i18n::tr("取消解压").into());
    ui.set_progress(0.0);
    ui.set_status_text(crate::i18n::tr("正在解压…").into());
    if let Ok(marker) = std::env::var("UNZIPLITE_SELFTEST_EXTRACT_MARKER") {
        if !marker.is_empty() {
            let _ = std::fs::write(&marker, b"started");
        }
    }

    let weak = ui.as_weak();
    let state2 = state.clone();
    let cancel = state_cancel(state);
    cancel.store(false, Ordering::Relaxed);
    *state.conflict_reply.lock().unwrap() = None;
    *state.batch_password_reply.lock().unwrap() = None;
    ui.set_conflict_visible(false);
    let manual_pw = state.password.lock().unwrap().clone();
    let remember_pw = *state.password_remember.lock().unwrap();
    *state.password_remember.lock().unwrap() = false;
    let candidates = vault_candidates(state);
    let encoding = *state.name_encoding.lock().unwrap();
    let entries_snapshot = state.entries_all.lock().unwrap().clone();
    let default_policy = conflict_policy_from_state(state);
    let dest_existed = dest.exists();
    println!(
        "{}",
        redact::log_line(crate::i18n::tr("开始解压"), Some(&archive))
    );

    let conflict_waited_ms = Arc::new(AtomicU64::new(0));
    let conflict_waited_for_thread = conflict_waited_ms.clone();
    std::thread::spawn(move || {
        let attempt_clock = Instant::now();
        let conflict_resolver = make_conflict_resolver(
            weak.clone(),
            state2.conflict_reply.clone(),
            state2.conflict_remember.clone(),
            conflict_waited_for_thread,
        );
        // 第一次尝试：用户手动输入的密码（或空密码）；若报密码错误，再依次自动尝试密码库里的密码
        let mut tries: Vec<(Option<String>, bool)> = vec![(manual_pw.clone(), manual_pw.is_some())];
        for cand in candidates {
            if manual_pw.as_deref() != Some(cand.as_str()) && !cand.is_empty() {
                tries.push((Some(cand), false));
            }
        }
        let mut used_pw: Option<String> = None;
        let mut from_manual = false;
        let mut auto_notified = false;
        let mut result: Result<formats::ExtractSummary, UnzipError> = Err(UnzipError::Cancelled);
        for (idx, (cand, is_manual)) in tries.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                result = Err(UnzipError::Cancelled);
                used_pw = None;
                break;
            }
            if idx > 0 && !auto_notified {
                auto_notified = true;
                let w = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = w.upgrade() {
                        ui.set_status_text(crate::i18n::tr("正在用密码库里的密码自动尝试…").into());
                    }
                });
            }
            let mut opts = ExtractOptions::new(&dest);
            opts.overwrite = default_policy;
            opts.password = cand.as_deref();
            opts.conflict_resolver = if default_policy == OverwritePolicy::Ask {
                Some(&conflict_resolver)
            } else {
                None
            };
            opts.name_encoding = encoding;
            if let Some(sel) = selected.as_deref() {
                opts.selected = Some(sel);
            }
            let mut last_update = Instant::now() - Duration::from_secs(1);
            let attempt_started = Instant::now();
            let weak_progress = weak.clone();
            let cancel_cb = cancel.clone();
            let mut cb = |p: &formats::Progress| -> bool {
                if cancel_cb.load(Ordering::Relaxed) {
                    return false;
                }
                if last_update.elapsed() >= Duration::from_millis(100) {
                    last_update = Instant::now();
                    let frac = if p.bytes_total > 0 {
                        (p.bytes_done as f32 / p.bytes_total as f32).clamp(0.0, 1.0)
                    } else if p.files_total > 0 {
                        (p.files_done as f32 / p.files_total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let name = p.current_name.clone();
                    let pct = (frac * 100.0).round() as u32;
                    let active_elapsed =
                        attempt_started
                            .elapsed()
                            .saturating_sub(Duration::from_millis(
                                conflict_waited_ms.load(Ordering::Relaxed),
                            ));
                    let detail = format_progress_eta(p, active_elapsed.as_secs_f64());
                    let w = weak_progress.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = w.upgrade() {
                            ui.set_progress(frac);
                            let text = if detail.is_empty() {
                                crate::trf!("正在解压：{name}（{pct}%）")
                            } else {
                                crate::trf!("正在解压：{name}（{pct}% · {detail}）")
                            };
                            ui.set_status_text(text.into());
                        }
                    });
                }
                true
            };
            let r = extract_archive_auto(&archive, &opts, &entries_snapshot, Some(&mut cb));
            match r {
                Ok(s) => {
                    result = Ok(s);
                    used_pw = cand.clone();
                    from_manual = *is_manual;
                    break;
                }
                Err(e @ UnzipError::PasswordRequired | e @ UnzipError::WrongPassword) => {
                    used_pw = None;
                    let is_last = idx + 1 == tries.len();
                    if is_last {
                        // 没手动输过密码就回到“需要密码”的干净提示，不让用户误以为自己输错了
                        result = Err(if manual_pw.is_none() {
                            UnzipError::PasswordRequired
                        } else {
                            e
                        });
                        break;
                    }
                    result = Err(e);
                }
                Err(e) => {
                    result = Err(e);
                    used_pw = None;
                    break;
                }
            }
        }
        // 解压中途取消或失败：如果目标位置是本次新建的，整个删掉，不留半截文件或空目录
        if result.is_err() && !dest_existed && dest.is_dir() {
            let _ = std::fs::remove_dir_all(&dest);
        }
        match &result {
            Ok(s) => {
                // 解压成功说明密码正确：记入用过的密码；手动输入且勾选保存的才写入已保存密码库
                if let Some(ref pw_used) = used_pw {
                    if !pw_used.is_empty() {
                        record_used_password(&state2, &archive, pw_used);
                        if from_manual && remember_pw {
                            save_password(&state2, &archive, pw_used);
                        }
                    }
                }
                println!(
                    "{}",
                    redact::log_line(
                        &crate::trf!("解压完成，写入 {} 个文件", s.files_written),
                        None
                    )
                );
            }
            Err(e) => println!(
                "{}",
                redact::log_line(&crate::trf!("解压失败：{e}"), Some(&archive))
            ),
        }
        let waited = Duration::from_millis(conflict_waited_ms.load(Ordering::Relaxed));
        let elapsed_secs = attempt_clock.elapsed().saturating_sub(waited).as_secs_f64();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_busy(false);
            // 密码错误时把刚才手动输入的错误密码放回状态，供密码框预填并全选
            if matches!(&result, Err(UnzipError::WrongPassword)) {
                *state2.password.lock().unwrap() = manual_pw.clone();
            }
            handle_extract_result(&ui, &state2, archive, dest, selected, result, elapsed_secs);
        });
    });
}

pub(crate) fn handle_extract_result(
    ui: &AppWindow,
    state: &AppState,
    path: PathBuf,
    dest: PathBuf,
    selected: Option<Vec<usize>>,
    result: Result<formats::ExtractSummary, UnzipError>,
    elapsed_secs: f64,
) {
    match result {
        Ok(s) => {
            ui.set_progress(1.0);
            let elapsed_text = format_elapsed_short(elapsed_secs);
            ui.set_status_text(
                crate::trf!(
                    "解压完成：写入 {} 个文件（{}），跳过 {} 个，用时 {} → {}",
                    s.files_written,
                    format_size(s.bytes_written),
                    s.files_skipped,
                    elapsed_text,
                    dest.display()
                )
                .into(),
            );
            let mut msg = crate::trf!(
                "成功写入：{} 个文件（{}）\n跳过：{} 个\n失败：0 个\n用时：{}\n\n保存位置：\n{}",
                s.files_written,
                format_size(s.bytes_written),
                s.files_skipped,
                elapsed_text,
                dest.display()
            );
            if s.files_skipped > 0 {
                msg.push_str("\n\n");
                msg.push_str(&crate::trf!(
                    "提示：有 {} 个同名条目按冲突策略跳过了。",
                    s.files_skipped
                ));
            }
            refresh_destination_menu(ui, state);
            if *state.auto_open_folder.lock().unwrap() {
                open_folder_in_explorer(&dest);
            } else {
                show_info_with_folder(ui, state, crate::i18n::tr("解压完成"), &msg, &dest);
                ui.set_info_summary(true);
            }
        }
        Err(UnzipError::PasswordRequired) => {
            *state.password.lock().unwrap() = None;
            ui.set_progress(0.0);
            ui.set_status_text(crate::i18n::tr("这个压缩包需要密码").into());
            show_password_dialog(
                ui,
                state,
                Pending::Extract {
                    path,
                    dest,
                    selected,
                },
                crate::i18n::tr("这个压缩包需要密码"),
                "",
                "",
            );
        }
        Err(UnzipError::WrongPassword) => {
            let prefill = state.password.lock().unwrap().take().unwrap_or_default();
            ui.set_progress(0.0);
            ui.set_status_text(crate::i18n::tr("密码不对，请重新输入").into());
            show_password_dialog(
                ui,
                state,
                Pending::Extract {
                    path,
                    dest,
                    selected,
                },
                crate::i18n::tr("这个压缩包需要密码"),
                crate::i18n::tr("密码不对，请重新输入"),
                &prefill,
            );
        }
        Err(UnzipError::RarEncrypted) => {
            ui.set_status_text(crate::i18n::tr("无法解压：这个 RAR 有密码").into());
            show_unrar_needed(ui, crate::i18n::tr("无法解压加密的 RAR"));
        }
        Err(UnzipError::Cancelled) => {
            ui.set_progress(0.0);
            ui.set_status_text(crate::i18n::tr("已取消解压").into());
        }
        Err(other) => {
            let (title, hint) = extract_error_presentation(&other);
            let elapsed_text = format_elapsed_short(elapsed_secs);
            ui.set_status_text(crate::trf!("解压失败：{other}").into());
            let msg = crate::trf!(
                "成功写入：0 个（失败后已自动清理本次写入的临时文件）\n用时：{}\n目标位置：\n{}\n\n错误原因：\n{}\n\n{}",
                elapsed_text,
                dest.display(),
                other,
                hint
            );
            show_info(ui, &title, &msg);
            ui.set_info_summary(true);
        }
    }
}

/// 细分错误的标题与处理建议，帮助用户判断是重新下载、补全分卷还是换位置。
pub(crate) fn extract_error_presentation(e: &UnzipError) -> (String, String) {
    match e {
        UnzipError::ChecksumMismatch(_) => (
            crate::i18n::tr("文件校验失败（CRC 不匹配）").to_string(),
            crate::i18n::tr(
                "建议：压缩包可能已损坏或数据被改动，请重新下载或重新获取压缩包后再试。",
            )
            .to_string(),
        ),
        UnzipError::Truncated(_) => (
            crate::i18n::tr("压缩包不完整或已截断").to_string(),
            crate::i18n::tr(
                "建议：文件可能没有下载完整，或分卷压缩包缺少后续分卷，请确认文件完整后重试。",
            )
            .to_string(),
        ),
        UnzipError::MissingVolume(_) => (
            crate::i18n::tr("缺少分卷").to_string(),
            crate::i18n::tr(
                "建议：把该压缩包的所有分卷放在同一个文件夹里，再打开第一卷或主文件重试。",
            )
            .to_string(),
        ),
        UnzipError::UnsafePath(_) => (
            crate::i18n::tr("压缩包包含不安全的路径").to_string(),
            crate::i18n::tr("建议：压缩包可能被恶意构造，已拒绝解压以保护本机文件。").to_string(),
        ),
        _ => (crate::i18n::tr("解压失败").to_string(), String::new()),
    }
}
