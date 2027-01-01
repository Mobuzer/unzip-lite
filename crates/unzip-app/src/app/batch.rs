use super::*;

/// 批量解压队列中的一项：压缩包 + 各自的目标位置。
#[derive(Clone)]
pub(crate) struct BatchItem {
    pub(crate) archive: PathBuf,
    pub(crate) dest: PathBuf,
}

/// 通过解压前风险确认后要继续执行的任务。
#[derive(Clone)]
pub(crate) enum PendingExtractAction {
    Single {
        archive: PathBuf,
        dest: PathBuf,
        selected: Option<Vec<usize>>,
    },
    Batch(Vec<BatchItem>),
}

/// 估算一次解压需要写出的字节数（已知大小之和）与压缩前字节数。
pub(crate) fn footprint_for_entries(
    entries: &[formats::EntryInfo],
    selected: Option<&[usize]>,
    archive: &Path,
) -> (u64, u64) {
    let mut unpacked: u64 = 0;
    let mut compressed: u64 = 0;
    let mut compressed_complete = true;
    for e in entries {
        if e.is_dir {
            continue;
        }
        if let Some(sel) = selected {
            if !sel.contains(&e.index) {
                continue;
            }
        }
        if e.size_known {
            unpacked = unpacked.saturating_add(e.size);
        }
        match e.compressed_size {
            Some(c) if c > 0 => compressed = compressed.saturating_add(c),
            _ => compressed_complete = false,
        }
    }
    let file_len = std::fs::metadata(archive).map(|m| m.len()).unwrap_or(0);
    let packed = if selected.is_some() {
        if compressed_complete {
            compressed
        } else {
            0
        }
    } else if compressed > 0 {
        compressed.max(file_len)
    } else {
        file_len
    };
    (unpacked, packed)
}

pub(crate) fn same_archive_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// 批量解压前检查：先把每个压缩包的目标位置与已知大小汇总起来，再决定是否弹风险确认。
pub(crate) fn start_batch_extract(ui: &AppWindow, state: &AppState, items: Vec<BatchItem>) {
    if items.is_empty() {
        return;
    }
    let enc = *state.name_encoding.lock().unwrap();
    let mut unpacked: u64 = 0;
    let mut packed_total: u64 = 0;
    for item in &items {
        let file_len = std::fs::metadata(&item.archive)
            .map(|m| m.len())
            .unwrap_or(0);
        match list_archive_auto(&item.archive, None, enc) {
            Ok(entries) => {
                let (u, p) = footprint_for_entries(&entries, None, &item.archive);
                unpacked = unpacked.saturating_add(u);
                packed_total = packed_total.saturating_add(if p > 0 { p } else { file_len });
            }
            Err(_) => {
                packed_total = packed_total.saturating_add(file_len);
            }
        }
    }
    let free = items
        .iter()
        .filter_map(|it| available_space_at(&it.dest))
        .min();
    if let Some(risk) = evaluate_extract_risk(unpacked, packed_total, free) {
        let message = precheck_risk_message(&risk, &items[0].dest);
        *state.pending_extract.lock().unwrap() = Some(PendingExtractAction::Batch(items));
        ui.set_risk_title(crate::i18n::tr("解压前请确认").into());
        ui.set_risk_message(message.into());
        ui.set_risk_visible(true);
        ui.set_info_visible(false);
        ui.set_conflict_visible(false);
        return;
    }
    start_batch_extract_now(ui, state, items);
}

/// 批量解压时向界面请求密码：弹出密码框并阻塞后台线程，等待用户输入或取消。
/// 返回 `None` 表示用户点了取消（跳过当前压缩包）。
pub(crate) fn ask_batch_password(
    weak: slint::Weak<AppWindow>,
    reply_slot: Arc<Mutex<Option<mpsc::Sender<Option<PasswordReply>>>>>,
    label: &str,
    error: &str,
    prefill: &str,
) -> Option<PasswordReply> {
    // 自动化自测：环境变量提供密码时直接使用，不弹窗
    if let Ok(pw) = std::env::var("UNZIPLITE_SELFTEST_PASSWORD") {
        if !pw.is_empty() {
            return Some(PasswordReply {
                password: pw,
                remember: false,
            });
        }
    }
    let (tx, rx) = mpsc::channel::<Option<PasswordReply>>();
    let w = weak;
    let slot = reply_slot;
    let label = label.to_string();
    let error = error.to_string();
    let prefill = prefill.to_string();
    let posted = slint::invoke_from_event_loop(move || {
        if let Some(ui) = w.upgrade() {
            *slot.lock().unwrap() = Some(tx);
            ui.set_password_title(crate::trf!("「{label}」需要密码").into());
            ui.set_password_error(error.into());
            ui.set_password_input(prefill.clone().into());
            ui.set_password_show(false);
            // 默认不勾选保存，勾选后界面会说明加密保存方式
            ui.set_password_remember(false);
            ui.set_password_visible(true);
            set_window_ime(&ui, false);
            ui.set_info_visible(false);
            ui.set_conflict_visible(false);
            ui.set_vault_confirm_clear(false);
            ui.set_about_visible(false);
            if !prefill.is_empty() {
                let next = ui.get_password_select_token().wrapping_add(1);
                ui.set_password_select_token(next);
            }
        }
    });
    if posted.is_err() {
        return None;
    }
    rx.recv().unwrap_or(None)
}

/// 批量解压：依次处理多个压缩包，各自的解压目标已确定。
/// 不逐个打开浏览，完成后弹一次汇总；加密/损坏的归档会跳过并记录原因。
pub(crate) fn start_batch_extract_now(ui: &AppWindow, state: &AppState, items: Vec<BatchItem>) {
    if items.is_empty() {
        return;
    }
    let total = items.len();
    ui.set_busy(true);
    ui.set_busy_label(crate::i18n::tr("取消解压").into());
    ui.set_progress(0.0);
    ui.set_info_visible(false);
    ui.set_password_visible(false);
    set_window_ime(ui, true);
    ui.set_conflict_visible(false);
    ui.set_status_text(crate::trf!("正在批量解压（共 {total} 个压缩包）…").into());

    let weak = ui.as_weak();
    let state2 = state.clone();
    let cancel = state_cancel(state);
    cancel.store(false, Ordering::Relaxed);
    *state.conflict_reply.lock().unwrap() = None;
    *state.batch_password_reply.lock().unwrap() = None;

    let state_ui = state.clone();
    let encoding = *state.name_encoding.lock().unwrap();

    let conflict_waited_ms = Arc::new(AtomicU64::new(0));
    let conflict_waited_for_thread = conflict_waited_ms.clone();
    std::thread::spawn(move || {
        let conflict_resolver = make_conflict_resolver(
            weak.clone(),
            state2.conflict_reply.clone(),
            state2.conflict_remember.clone(),
            conflict_waited_for_thread,
        );
        let mut ok_items: Vec<(String, usize)> = Vec::new();
        let mut fail_items: Vec<(String, String)> = Vec::new();
        let mut cancelled = false;
        // 批量整体进度按各包解压后大小加权；读不出来的加密/异常包用压缩包本身大小估个权重
        let weights: Vec<u64> = items
            .iter()
            .map(|item| {
                list_archive_auto(&item.archive, None, encoding)
                    .ok()
                    .and_then(|entries| {
                        let sum: u64 = entries.iter().map(|e| e.size).sum();
                        (sum > 0).then_some(sum)
                    })
                    .or_else(|| std::fs::metadata(&item.archive).ok().map(|m| m.len()))
                    .unwrap_or(1)
                    .max(1)
            })
            .collect();
        let total_weight = weights.iter().sum::<u64>().max(1);
        let mut completed_weight: u64 = 0;
        let mut completed_secs: f64 = 0.0;

        for (idx, item) in items.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            // 沿用用户勾选过的“后面都这样处理”，跨压缩包保持；没有记住时正常逐项询问
            *state2.conflict_reply.lock().unwrap() = None;
            let item_weight = weights[idx].max(1);
            let name = item
                .archive
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            {
                let w = weak.clone();
                let label = name.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = w.upgrade() {
                        ui.set_status_text(
                            crate::trf!("正在批量解压 ({}/{})：{}", idx + 1, total, label).into(),
                        );
                    }
                });
            }
            println!(
                "{}",
                redact::log_line(crate::i18n::tr("开始批量解压"), Some(&item.archive))
            );

            let dest_existed = item.dest.exists();
            let candidates = vault_candidates(&state2);
            let mut password: Option<String> = None;
            let mut password_from_manual = false;
            let mut batch_remember = false;
            let mut password_skipped = false;
            let mut auto_idx = 0usize;
            let mut auto_notified = false;
            let mut user_attempts = 0u32;
            let batch_policy = conflict_policy_from_state(&state2);
            let outcome: Result<formats::ExtractSummary, UnzipError> = loop {
                if cancel.load(Ordering::Relaxed) {
                    break Err(UnzipError::Cancelled);
                }
                let mut opts = ExtractOptions::new(&item.dest);
                opts.overwrite = batch_policy;
                opts.conflict_resolver = if batch_policy == OverwritePolicy::Ask {
                    Some(&conflict_resolver)
                } else {
                    None
                };
                opts.password = password.as_deref();
                opts.name_encoding = encoding;
                let mut last_update = Instant::now() - Duration::from_secs(1);
                let wait_before_attempt = conflict_waited_ms.load(Ordering::Relaxed);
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
                            (p.bytes_done as f64 / p.bytes_total as f64).clamp(0.0, 1.0)
                        } else if p.files_total > 0 {
                            (p.files_done as f64 / p.files_total as f64).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let done_weight = completed_weight
                            .saturating_add((item_weight as f64 * frac).round() as u64)
                            .min(total_weight);
                        let overall = (done_weight as f32 / total_weight as f32).clamp(0.0, 1.0);
                        let pct = (overall * 100.0).round() as u32;
                        let attempt_wait = conflict_waited_ms
                            .load(Ordering::Relaxed)
                            .saturating_sub(wait_before_attempt);
                        let active_attempt = attempt_started
                            .elapsed()
                            .saturating_sub(Duration::from_millis(attempt_wait));
                        let elapsed = completed_secs + active_attempt.as_secs_f64();
                        let eta = format_bytes_eta(done_weight, total_weight, elapsed);
                        let cur = p.current_name.clone();
                        let w = weak_progress.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = w.upgrade() {
                                ui.set_progress(overall);
                                let text = if eta.is_empty() {
                                    crate::trf!(
                                        "正在批量解压 ({}/{})：{}（{pct}%）",
                                        idx + 1,
                                        total,
                                        cur
                                    )
                                } else {
                                    crate::trf!(
                                        "正在批量解压 ({}/{})：{}（{pct}% · {eta}）",
                                        idx + 1,
                                        total,
                                        cur
                                    )
                                };
                                ui.set_status_text(text.into());
                            }
                        });
                    }
                    true
                };
                let result = if is_rar_path(&item.archive) && unrar::installed_path().is_some() {
                    // 批量列表里的每个压缩包内容不同，RAR 走 UnRAR 时按当前包重新取条目
                    match list_archive_auto(&item.archive, password.as_deref(), encoding) {
                        Ok(entries) => {
                            extract_archive_auto(&item.archive, &opts, &entries, Some(&mut cb))
                        }
                        Err(e) => Err(e),
                    }
                } else {
                    formats::extract(&item.archive, &opts, Some(&mut cb))
                };
                let need_password = matches!(
                    &result,
                    Err(UnzipError::PasswordRequired) | Err(UnzipError::WrongPassword)
                );
                if !need_password {
                    let attempt_wait = conflict_waited_ms
                        .load(Ordering::Relaxed)
                        .saturating_sub(wait_before_attempt);
                    completed_secs += attempt_started
                        .elapsed()
                        .saturating_sub(Duration::from_millis(attempt_wait))
                        .as_secs_f64();
                    break result;
                }
                let wrong = matches!(&result, Err(UnzipError::WrongPassword));
                // 需要密码 / 密码不对：先把密码库里的密码按顺序自动试一遍
                if auto_idx < candidates.len() {
                    password = Some(candidates[auto_idx].clone());
                    auto_idx += 1;
                    password_from_manual = false;
                    if !auto_notified {
                        auto_notified = true;
                        let w = weak.clone();
                        let status = crate::trf!(
                            "正在批量解压 ({}/{})：{}（正在用密码库自动尝试…）",
                            idx + 1,
                            total,
                            name
                        );
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = w.upgrade() {
                                ui.set_status_text(status.into());
                            }
                        });
                    }
                    continue;
                }
                if password_from_manual && wrong {
                    user_attempts += 1;
                    if user_attempts > 5 {
                        break result;
                    }
                }
                let password_error = if password_from_manual && wrong {
                    crate::i18n::tr("密码不对，请重新输入").to_string()
                } else if !candidates.is_empty() {
                    crate::i18n::tr("密码库里的密码都不对，请手动输入密码").to_string()
                } else {
                    String::new()
                };
                let batch_prefill = if password_from_manual && wrong {
                    password.clone().unwrap_or_default()
                } else {
                    String::new()
                };
                match ask_batch_password(
                    weak.clone(),
                    state2.batch_password_reply.clone(),
                    &name,
                    &password_error,
                    &batch_prefill,
                ) {
                    Some(reply) => {
                        password = Some(reply.password);
                        password_from_manual = true;
                        batch_remember = reply.remember;
                    }
                    None => {
                        password_skipped = true;
                        break Err(UnzipError::Cancelled);
                    }
                }
            };

            completed_weight = completed_weight
                .saturating_add(item_weight)
                .min(total_weight);

            match outcome {
                Ok(s) => {
                    if let Some(ref pw_used) = password {
                        if !pw_used.is_empty() {
                            record_used_password(&state2, &item.archive, pw_used);
                            if password_from_manual && batch_remember {
                                save_password(&state2, &item.archive, pw_used);
                            }
                        }
                    }
                    println!(
                        "{}",
                        redact::log_line(
                            &crate::trf!("批量解压完成一个，写入 {} 个文件", s.files_written),
                            None
                        )
                    );
                    ok_items.push((name, s.files_written));
                }
                Err(UnzipError::Cancelled) => {
                    if !dest_existed && item.dest.is_dir() {
                        let _ = std::fs::remove_dir_all(&item.dest);
                    }
                    if password_skipped {
                        println!(
                            "{}",
                            redact::log_line(
                                crate::i18n::tr("批量解压跳过：需要密码"),
                                Some(&item.archive)
                            )
                        );
                        fail_items.push((name, crate::i18n::tr("需要密码，已跳过").to_string()));
                    } else {
                        cancelled = true;
                        break;
                    }
                }
                Err(e) => {
                    if !dest_existed && item.dest.is_dir() {
                        let _ = std::fs::remove_dir_all(&item.dest);
                    }
                    println!(
                        "{}",
                        redact::log_line(&crate::trf!("批量解压跳过：{e}"), Some(&item.archive))
                    );
                    let reason = match e {
                        UnzipError::PasswordRequired | UnzipError::WrongPassword => {
                            crate::i18n::tr("密码不正确，已跳过").to_string()
                        }
                        UnzipError::RarEncrypted => {
                            crate::i18n::tr("加密的 RAR 需要先安装 UnRAR 模块，可在提示里一键下载")
                                .to_string()
                        }
                        UnzipError::Conflict(_) => crate::i18n::tr("有同名文件未处理").to_string(),
                        other => other.to_string(),
                    };
                    fail_items.push((name, reason));
                }
            }
        }

        let handled = ok_items.len() + fail_items.len();
        let remaining = total.saturating_sub(handled);
        let open_dir =
            common_parent_dir(&items).or_else(|| items.first().map(|it| it.dest.clone()));
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_busy(false);

            let ok_n = ok_items.len();
            let fail_n = fail_items.len();
            let files_total: usize = ok_items.iter().map(|(_, n)| *n).sum();

            let mut msg = String::new();
            let title = if cancelled {
                msg.push_str(&crate::trf!(
                    "已取消批量解压：成功 {} 个，失败 {} 个",
                    ok_n,
                    fail_n
                ));
                if remaining > 0 {
                    msg.push_str(&crate::trf!("，还有 {} 个未处理。", remaining));
                } else {
                    msg.push('.');
                }
                if fail_n > 0 {
                    push_fail_list(&mut msg, &fail_items);
                }
                ui.set_status_text(crate::trf!("已取消批量解压：完成 {ok_n} 个").into());
                crate::i18n::tr("已取消批量解压")
            } else if fail_n == 0 {
                msg.push_str(&crate::trf!("已成功解压 {} 个压缩包，共写入 {} 个文件。\n\n每个压缩包都放在各自的同名文件夹里。",
                    ok_n, files_total
                ));
                // 显示共同的保存位置（同一目录下的多个压缩包）
                if let Some(root) = common_parent_dir(&items) {
                    msg.push_str(&crate::trf!("\n\n保存位置：\n{}", root.display()));
                }
                ui.set_status_text(
                    crate::trf!("批量解压完成：成功 {ok_n} 个，共写入 {files_total} 个文件").into(),
                );
                crate::i18n::tr("批量解压完成")
            } else {
                msg.push_str(&crate::trf!(
                    "成功 {} 个，失败 {} 个（成功写入 {} 个文件）。",
                    ok_n,
                    fail_n,
                    files_total
                ));
                push_fail_list(&mut msg, &fail_items);
                if ok_n > 0 {
                    msg.push_str(crate::i18n::tr(
                        "\n\n成功的压缩包已放在各自的同名文件夹里。",
                    ));
                }
                ui.set_status_text(
                    crate::trf!("批量解压完成：成功 {ok_n} 个，失败 {fail_n} 个").into(),
                );
                crate::i18n::tr("批量解压完成")
            };
            if !cancelled && fail_n == 0 {
                ui.set_progress(1.0);
            } else if cancelled {
                ui.set_progress(0.0);
            } else {
                ui.set_progress(1.0);
            }
            if let Some(dir) = open_dir.as_deref() {
                show_info_with_folder(&ui, &state_ui, title, &msg, dir);
            } else {
                show_info(&ui, title, &msg);
            }
        });
    });
}

/// 批量汇总里最多列出 4 个失败原因，避免提示弹窗装不下。
pub(crate) fn push_fail_list(msg: &mut String, fail_items: &[(String, String)]) {
    msg.push_str(crate::i18n::tr("\n\n失败的项目："));
    for (name, reason) in fail_items.iter().take(4) {
        msg.push_str(&format!("\n{name}：{reason}"));
    }
    if fail_items.len() > 4 {
        msg.push_str(&crate::trf!("\n…另有 {} 个失败", fail_items.len() - 4));
    }
}

/// 若所有压缩包的目标目录都位于同一父目录下（单独文件夹模式），返回这个父目录。
pub(crate) fn common_parent_dir(items: &[BatchItem]) -> Option<PathBuf> {
    let mut dirs = items
        .iter()
        .filter_map(|it| it.dest.parent().map(Path::to_path_buf));
    let first = dirs.next()?;
    if dirs.all(|d| d == first) {
        Some(first)
    } else {
        None
    }
}

/// 给一组压缩包选目标文件夹，每个解到它下面的同名子文件夹。
pub(crate) fn choose_and_batch_extract_paths(
    ui: &AppWindow,
    state: &AppState,
    archives: Vec<PathBuf>,
    empty_msg: &str,
) {
    let archives: Vec<PathBuf> = archives
        .into_iter()
        .filter(|p| p.is_file() && is_archive_file(p))
        .collect();
    if archives.is_empty() {
        ui.set_status_text(empty_msg.into());
        return;
    }
    let parent = if let Ok(dir) = std::env::var("UNZIPLITE_SELFTEST_DEST_DIR") {
        PathBuf::from(dir)
    } else {
        let mut dlg = rfd::FileDialog::new().set_title(crate::i18n::tr("选择解压到的位置"));
        if let Some(last) = state.last_extract_dir.lock().unwrap().clone() {
            if last.is_dir() {
                dlg = dlg.set_directory(last);
            }
        }
        let Some(dir) = dlg.pick_folder() else {
            return;
        };
        dir
    };
    *state.last_extract_dir.lock().unwrap() = Some(parent.clone());
    save_settings_file(state);
    let items: Vec<BatchItem> = archives
        .into_iter()
        .map(|archive| {
            let dest = parent.join(archive_stem(&archive));
            BatchItem { archive, dest }
        })
        .collect();
    start_batch_extract(ui, state, items);
}

/// 软件内“批量解压所选…”：选一个目标文件夹，每个压缩包解到它下面的同名子文件夹。
pub(crate) fn choose_and_batch_extract(ui: &AppWindow, state: &AppState) {
    let selected = state.multi_selected.lock().unwrap().clone();
    let archives: Vec<PathBuf> = selected.iter().map(PathBuf::from).collect();
    choose_and_batch_extract_paths(
        ui,
        state,
        archives,
        crate::i18n::tr("请先选中要解压的压缩包"),
    );
}

pub(crate) fn state_cancel(state: &AppState) -> Arc<AtomicBool> {
    let existing = state.cancel.lock().unwrap().clone();
    if let Some(c) = existing {
        c
    } else {
        let c = Arc::new(AtomicBool::new(false));
        *state.cancel.lock().unwrap() = Some(c.clone());
        c
    }
}
