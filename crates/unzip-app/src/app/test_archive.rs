use super::*;

pub(crate) fn start_test_archive(ui: &AppWindow, state: &AppState, archive: PathBuf) {
    if ui.get_busy() {
        return;
    }
    let archive_name = archive
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| archive.display().to_string());
    ui.set_busy(true);
    ui.set_busy_label(crate::i18n::tr("取消测试").into());
    ui.set_progress(0.0);
    ui.set_status_text(crate::i18n::tr("正在测试压缩包…").into());
    ui.set_test_visible(true);
    ui.set_test_busy(true);
    ui.set_test_dialog_height(332.0);
    ui.set_test_title(crate::i18n::tr("正在测试压缩包").into());
    ui.set_test_status(crate::trf!("正在测试「{archive_name}」…").into());
    ui.set_test_detail(crate::trf!("当前文件：{archive_name}").into());
    ui.set_test_files_text(crate::i18n::tr("已检查：准备中…").into());
    ui.set_test_bytes_text(crate::i18n::tr("已处理：—").into());
    ui.set_test_speed_text(crate::i18n::tr("速度：—").into());
    ui.set_test_time_text(crate::i18n::tr("用时：0.0 秒").into());
    ui.set_test_eta_text(crate::i18n::tr("剩余：—").into());
    ui.set_test_ratio_text(crate::i18n::tr("压缩率：—").into());
    ui.set_test_errors_text(crate::i18n::tr("错误数：0").into());
    ui.set_test_error("".into());
    ui.set_test_error_title(crate::i18n::tr("错误详情").into());
    ui.set_test_progress(0.0);

    let weak = ui.as_weak();
    let state2 = state.clone();
    let cancel = state_cancel(state);
    cancel.store(false, Ordering::Relaxed);
    let manual_pw = state.password.lock().unwrap().clone();
    let remember_pw = *state.password_remember.lock().unwrap();
    *state.password_remember.lock().unwrap() = false;
    let candidates = vault_candidates(state);
    let encoding = *state.name_encoding.lock().unwrap();
    println!(
        "{}",
        redact::log_line(crate::i18n::tr("开始测试压缩包"), Some(&archive))
    );

    std::thread::spawn(move || {
        let mut packed_bytes = archive_packed_bytes(&archive, manual_pw.as_deref(), encoding);
        let mut tries: Vec<(Option<String>, bool)> = vec![(manual_pw.clone(), manual_pw.is_some())];
        for cand in candidates {
            if manual_pw.as_deref() != Some(cand.as_str()) && !cand.is_empty() {
                tries.push((Some(cand), false));
            }
        }
        let mut used_pw: Option<String> = None;
        let mut from_manual = false;
        let mut auto_notified = false;
        let mut result: Result<formats::VerifySummary, UnzipError> = Err(UnzipError::Cancelled);
        let mut last_p = formats::Progress {
            files_done: 0,
            files_total: 0,
            current_name: String::new(),
            bytes_done: 0,
            bytes_total: 0,
        };
        let mut total_elapsed = 0.0f64;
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
                        ui.set_test_status(crate::i18n::tr("正在用密码库里的密码自动尝试…").into());
                    }
                });
            }
            last_p = formats::Progress {
                files_done: 0,
                files_total: 0,
                current_name: String::new(),
                bytes_done: 0,
                bytes_total: 0,
            };
            let attempt_started = Instant::now();
            let mut last_update = Instant::now() - Duration::from_secs(1);
            let weak_progress = weak.clone();
            let cancel_cb = cancel.clone();
            let mut cb = |p: &formats::Progress| -> bool {
                last_p = p.clone();
                if cancel_cb.load(Ordering::Relaxed) {
                    return false;
                }
                if last_update.elapsed() >= Duration::from_millis(100) {
                    last_update = Instant::now();
                    let elapsed = attempt_started.elapsed().as_secs_f64();
                    let frac = test_progress_fraction(p);
                    let name = p.current_name.clone();
                    let eta = format_progress_eta(p, elapsed);
                    // 单文件流等总大小未知时，百分比没有意义，改为显示已检查大小
                    let text = if p.bytes_total == 0 && p.bytes_done > 0 {
                        let mut t =
                            crate::trf!("正在测试：{name}（已检查 {}", format_size(p.bytes_done));
                        if !eta.is_empty() {
                            t.push_str(" · ");
                            t.push_str(&eta);
                        }
                        t.push('）');
                        t
                    } else {
                        let pct = (frac * 100.0).round() as u32;
                        if eta.is_empty() {
                            crate::trf!("正在测试：{name}（{pct}%）")
                        } else {
                            crate::trf!("正在测试：{name}（{pct}% · {eta}）")
                        }
                    };
                    let detail_txt = if name.is_empty() {
                        crate::trf!("当前文件：{archive_name}")
                    } else {
                        crate::trf!("当前文件：{name}")
                    };
                    let files_txt = test_files_text(p);
                    let bytes_txt = test_bytes_text(p);
                    let speed_txt =
                        crate::trf!("速度：{}", format_speed_text(p.bytes_done, elapsed));
                    let time_txt = crate::trf!("用时：{}", format_elapsed_short(elapsed));
                    let eta_txt = test_eta_text(p, elapsed);
                    let ratio_txt = test_ratio_text(packed_bytes, p.bytes_total);
                    let w = weak_progress.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = w.upgrade() {
                            ui.set_progress(frac);
                            ui.set_status_text(text.into());
                            ui.set_test_progress(frac);
                            ui.set_test_detail(detail_txt.into());
                            ui.set_test_files_text(files_txt.into());
                            ui.set_test_bytes_text(bytes_txt.into());
                            ui.set_test_speed_text(speed_txt.into());
                            ui.set_test_time_text(time_txt.into());
                            ui.set_test_eta_text(eta_txt.into());
                            ui.set_test_ratio_text(ratio_txt.into());
                        }
                    });
                }
                true
            };
            let r = formats::verify(&archive, cand.as_deref(), encoding, Some(&mut cb));
            total_elapsed += attempt_started.elapsed().as_secs_f64();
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
        if result.is_ok() {
            if let Ok(entries) = formats::list_with_encoding(&archive, used_pw.as_deref(), encoding)
            {
                packed_bytes = packed_bytes_from_entries(&archive, &entries);
            }
        }
        match &result {
            Ok(s) => {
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
                        &crate::trf!("测试通过，检查 {} 个文件", s.files_checked),
                        Some(&archive)
                    )
                );
            }
            Err(e) => {
                // 取消是用户主动操作，不记为失败
                if matches!(e, UnzipError::Cancelled) {
                    println!(
                        "{}",
                        redact::log_line(crate::i18n::tr("已取消测试"), Some(&archive))
                    );
                } else {
                    println!(
                        "{}",
                        redact::log_line(&crate::trf!("测试未通过：{e}"), Some(&archive))
                    );
                }
            }
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_busy(false);
            if matches!(&result, Err(UnzipError::WrongPassword)) {
                *state2.password.lock().unwrap() = manual_pw.clone();
            }
            handle_test_result(
                &ui,
                &state2,
                archive,
                result,
                last_p,
                total_elapsed,
                packed_bytes,
            );
        });
    });
}

pub(crate) fn handle_test_result(
    ui: &AppWindow,
    state: &AppState,
    path: PathBuf,
    result: Result<formats::VerifySummary, UnzipError>,
    last_p: formats::Progress,
    elapsed_secs: f64,
    packed_bytes: u64,
) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let path_text = crate::trf!("压缩包：{}", path.display());
    let time_txt = crate::trf!("用时：{}", format_elapsed_short(elapsed_secs));
    ui.set_test_error_title(crate::i18n::tr("错误详情").into());
    match result {
        Ok(s) => {
            let total_files = last_p.files_total.max(s.files_checked);
            let total_bytes = last_p.bytes_total.max(s.bytes_checked);
            ui.set_progress(1.0);
            ui.set_test_busy(false);
            ui.set_test_visible(true);
            ui.set_test_title(crate::i18n::tr("测试通过").into());
            ui.set_test_detail(path_text.into());
            ui.set_test_files_text(
                crate::trf!("已检查：{} / {} 个文件", s.files_checked, total_files).into(),
            );
            if total_bytes > 0 {
                ui.set_test_bytes_text(
                    crate::trf!(
                        "已处理：{} / {}",
                        format_size(s.bytes_checked),
                        format_size(total_bytes)
                    )
                    .into(),
                );
            } else {
                ui.set_test_bytes_text(
                    crate::trf!("已处理：{}", format_size(s.bytes_checked)).into(),
                );
            }
            ui.set_test_speed_text(
                crate::trf!("速度：{}", format_speed_text(s.bytes_checked, elapsed_secs)).into(),
            );
            ui.set_test_time_text(time_txt.into());
            ui.set_test_eta_text(crate::i18n::tr("剩余：0 秒").into());
            ui.set_test_ratio_text(test_ratio_text(packed_bytes, total_bytes).into());
            ui.set_test_errors_text(crate::i18n::tr("错误数：0").into());
            ui.set_test_error("".into());
            ui.set_test_dialog_height(332.0);
            ui.set_test_progress(1.0);
            // 本机列表里测试的临时密码用完就清掉，避免带到下一个压缩包
            if *state.local_mode.lock().unwrap() {
                *state.password.lock().unwrap() = None;
            }
            if s.files_checked == 0 {
                ui.set_status_text(crate::trf!("测试通过：「{name}」是空的").into());
                ui.set_test_status(crate::i18n::tr("压缩包是空的，没有文件需要检查。").into());
            } else {
                ui.set_status_text(
                    crate::trf!("测试通过：「{name}」共 {} 个文件均完整", s.files_checked).into(),
                );
                ui.set_test_status(crate::i18n::tr("压缩包完整，没有发现损坏。").into());
            }
        }
        Err(UnzipError::PasswordRequired) => {
            ui.set_test_visible(false);
            ui.set_test_busy(false);
            *state.password.lock().unwrap() = None;
            ui.set_progress(0.0);
            ui.set_status_text(crate::i18n::tr("测试压缩包需要密码").into());
            show_password_dialog(
                ui,
                state,
                Pending::Test { path },
                crate::i18n::tr("这个压缩包需要密码"),
                "",
                "",
            );
        }
        Err(UnzipError::WrongPassword) => {
            ui.set_test_visible(false);
            ui.set_test_busy(false);
            let prefill = state.password.lock().unwrap().take().unwrap_or_default();
            ui.set_progress(0.0);
            ui.set_status_text(crate::i18n::tr("密码不对，请重新输入").into());
            show_password_dialog(
                ui,
                state,
                Pending::Test { path },
                crate::i18n::tr("这个压缩包需要密码"),
                crate::i18n::tr("密码不对，请重新输入"),
                &prefill,
            );
        }
        Err(UnzipError::RarEncrypted) => {
            ui.set_test_visible(false);
            ui.set_test_busy(false);
            ui.set_progress(0.0);
            ui.set_status_text(crate::i18n::tr("无法测试：这个 RAR 有密码").into());
            show_unrar_needed(ui, crate::i18n::tr("无法测试加密的 RAR"));
        }
        Err(UnzipError::Cancelled) => {
            ui.set_progress(0.0);
            ui.set_status_text(crate::i18n::tr("已取消测试").into());
            ui.set_test_busy(false);
            ui.set_test_visible(true);
            ui.set_test_title(crate::i18n::tr("已取消测试").into());
            ui.set_test_status(crate::i18n::tr("已取消测试，没有继续检查剩下的内容。").into());
            ui.set_test_detail(path_text.into());
            ui.set_test_files_text(test_files_text(&last_p).into());
            ui.set_test_bytes_text(test_bytes_text(&last_p).into());
            ui.set_test_speed_text(
                crate::trf!(
                    "速度：{}",
                    format_speed_text(last_p.bytes_done, elapsed_secs)
                )
                .into(),
            );
            ui.set_test_time_text(time_txt.into());
            ui.set_test_eta_text(crate::i18n::tr("剩余：—").into());
            ui.set_test_ratio_text(test_ratio_text(packed_bytes, last_p.bytes_total).into());
            ui.set_test_errors_text(crate::i18n::tr("错误数：0").into());
            ui.set_test_error("".into());
            ui.set_test_dialog_height(332.0);
            ui.set_test_progress(test_progress_fraction(&last_p));
        }
        Err(other) => {
            ui.set_progress(0.0);
            ui.set_status_text(crate::trf!("测试未通过：{other}").into());
            ui.set_test_busy(false);
            ui.set_test_visible(true);
            ui.set_test_title(crate::i18n::tr("测试未通过").into());
            ui.set_test_status(
                crate::i18n::tr("压缩包没有通过完整性校验，可能已损坏或内容不完整。").into(),
            );
            ui.set_test_detail(path_text.into());
            ui.set_test_files_text(test_files_text(&last_p).into());
            ui.set_test_bytes_text(test_bytes_text(&last_p).into());
            ui.set_test_speed_text(
                crate::trf!(
                    "速度：{}",
                    format_speed_text(last_p.bytes_done, elapsed_secs)
                )
                .into(),
            );
            ui.set_test_time_text(time_txt.into());
            ui.set_test_eta_text(crate::i18n::tr("剩余：—").into());
            ui.set_test_ratio_text(test_ratio_text(packed_bytes, last_p.bytes_total).into());
            ui.set_test_errors_text(crate::i18n::tr("错误数：1").into());
            ui.set_test_error(other.to_string().into());
            ui.set_test_dialog_height(390.0);
            ui.set_test_progress(test_progress_fraction(&last_p));
        }
    }
}

/// 批量测试多个本机压缩包：顺序执行，不逐包弹密码框，只尝试密码库里已有的密码。
pub(crate) fn start_test_batch(ui: &AppWindow, state: &AppState, archives: Vec<PathBuf>) {
    if ui.get_busy() {
        return;
    }
    let mut paths: Vec<PathBuf> = Vec::new();
    for p in archives {
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    if paths.is_empty() {
        return;
    }
    if paths.len() == 1 {
        start_test_archive(ui, state, paths.remove(0));
        return;
    }
    let total = paths.len();
    ui.set_busy(true);
    ui.set_busy_label(crate::i18n::tr("取消测试").into());
    ui.set_progress(0.0);
    ui.set_status_text(crate::trf!("正在批量测试 {total} 个压缩包…").into());
    ui.set_test_visible(true);
    ui.set_test_busy(true);
    ui.set_test_dialog_height(332.0);
    ui.set_test_title(crate::i18n::tr("正在批量测试压缩包").into());
    ui.set_test_status(crate::trf!("准备测试 {total} 个压缩包…").into());
    ui.set_test_detail(crate::i18n::tr("当前压缩包：准备中…").into());
    ui.set_test_files_text(crate::i18n::tr("已检查：准备中…").into());
    ui.set_test_bytes_text(crate::i18n::tr("已处理：—").into());
    ui.set_test_speed_text(crate::i18n::tr("速度：—").into());
    ui.set_test_time_text(crate::i18n::tr("用时：0.0 秒").into());
    ui.set_test_eta_text(crate::i18n::tr("剩余：—").into());
    ui.set_test_ratio_text(crate::i18n::tr("压缩率：—").into());
    ui.set_test_errors_text(crate::i18n::tr("错误数：0").into());
    ui.set_test_error("".into());
    ui.set_test_error_title(crate::i18n::tr("错误详情").into());
    ui.set_test_progress(0.0);

    let weak = ui.as_weak();
    let state2 = state.clone();
    let cancel = state_cancel(state);
    cancel.store(false, Ordering::Relaxed);
    let candidates = vault_candidates(state);
    let encoding = *state.name_encoding.lock().unwrap();
    println!(
        "{}",
        redact::log_line(&crate::trf!("开始批量测试压缩包（{total} 个）"), None)
    );

    std::thread::spawn(move || {
        let batch_started = Instant::now();
        let mut passed = 0usize;
        let mut failed = 0usize;
        let mut skipped_password = 0usize;
        let mut skipped_other = 0usize;
        let mut failed_lines: Vec<String> = Vec::new();
        let mut skipped_lines: Vec<String> = Vec::new();
        let mut processed_bytes = 0u64;
        let mut processed_files = 0usize;
        let mut packed_passed = 0u64;
        let mut cancelled = false;

        for (i, archive) in paths.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            let name = archive
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| archive.display().to_string());
            let packed_size = archive_packed_bytes(archive, None, encoding);
            let archive_started = Instant::now();
            let mut last_p = formats::Progress {
                files_done: 0,
                files_total: 0,
                current_name: String::new(),
                bytes_done: 0,
                bytes_total: 0,
            };
            // 通知界面切换到当前压缩包
            {
                let title = crate::trf!("正在批量测试（{} / {}）", i + 1, total);
                let status = crate::trf!("正在测试「{name}」…");
                let detail = crate::trf!("当前压缩包：{}", archive.display());
                let time_txt = crate::trf!(
                    "用时：{}",
                    format_elapsed_short(batch_started.elapsed().as_secs_f64())
                );
                let errors_txt = crate::trf!("错误数：{failed}");
                let overall = i as f32 / total as f32;
                let w = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = w.upgrade() {
                        ui.set_test_title(title.into());
                        ui.set_test_status(status.into());
                        ui.set_test_detail(detail.into());
                        ui.set_test_files_text(crate::i18n::tr("已检查：准备中…").into());
                        ui.set_test_bytes_text(crate::i18n::tr("已处理：—").into());
                        ui.set_test_speed_text(crate::i18n::tr("速度：—").into());
                        ui.set_test_time_text(time_txt.into());
                        ui.set_test_eta_text(crate::i18n::tr("剩余：—").into());
                        ui.set_test_ratio_text(crate::i18n::tr("压缩率：—").into());
                        ui.set_test_errors_text(errors_txt.into());
                        ui.set_test_progress(overall);
                    }
                });
            }

            let mut pw_options: Vec<Option<String>> = vec![None];
            for cand in &candidates {
                if !cand.is_empty() {
                    pw_options.push(Some(cand.clone()));
                }
            }
            let mut archive_result: Result<formats::VerifySummary, UnzipError> =
                Err(UnzipError::PasswordRequired);
            let mut used_pw: Option<String> = None;

            for pw in &pw_options {
                if cancel.load(Ordering::Relaxed) {
                    archive_result = Err(UnzipError::Cancelled);
                    break;
                }
                let mut last_update = Instant::now() - Duration::from_secs(1);
                let weak_progress = weak.clone();
                let cancel_cb = cancel.clone();
                let mut cb = |p: &formats::Progress| -> bool {
                    last_p = p.clone();
                    if cancel_cb.load(Ordering::Relaxed) {
                        return false;
                    }
                    if last_update.elapsed() >= Duration::from_millis(100) {
                        last_update = Instant::now();
                        let elapsed = archive_started.elapsed().as_secs_f64();
                        let total_elapsed = batch_started.elapsed().as_secs_f64();
                        let frac = test_progress_fraction(p);
                        let overall = ((i as f32 + frac) / total as f32).clamp(0.0, 1.0);
                        let detail_txt = if p.current_name.is_empty() {
                            crate::trf!("当前压缩包：{}", archive.display())
                        } else {
                            crate::trf!("当前文件：{}", p.current_name)
                        };
                        let files_txt = test_files_text(p);
                        let bytes_txt = test_bytes_text(p);
                        let speed_txt =
                            crate::trf!("速度：{}", format_speed_text(p.bytes_done, elapsed));
                        let time_txt = crate::trf!("用时：{}", format_elapsed_short(total_elapsed));
                        let eta_txt = test_eta_text(p, elapsed);
                        let ratio_txt = test_ratio_text(packed_size, p.bytes_total);
                        let errors_txt = crate::trf!("错误数：{failed}");
                        let batch_status = crate::trf!("正在批量测试：{name}");
                        let w = weak_progress.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = w.upgrade() {
                                ui.set_progress(overall);
                                ui.set_status_text(batch_status.into());
                                ui.set_test_progress(overall);
                                ui.set_test_detail(detail_txt.into());
                                ui.set_test_files_text(files_txt.into());
                                ui.set_test_bytes_text(bytes_txt.into());
                                ui.set_test_speed_text(speed_txt.into());
                                ui.set_test_time_text(time_txt.into());
                                ui.set_test_eta_text(eta_txt.into());
                                ui.set_test_ratio_text(ratio_txt.into());
                                ui.set_test_errors_text(errors_txt.into());
                            }
                        });
                    }
                    true
                };
                match formats::verify(archive, pw.as_deref(), encoding, Some(&mut cb)) {
                    Ok(s) => {
                        archive_result = Ok(s);
                        used_pw = pw.clone();
                        break;
                    }
                    Err(e @ UnzipError::PasswordRequired) | Err(e @ UnzipError::WrongPassword) => {
                        archive_result = Err(e);
                    }
                    Err(e) => {
                        archive_result = Err(e);
                        break;
                    }
                }
            }
            match archive_result {
                Ok(s) => {
                    passed += 1;
                    processed_bytes = processed_bytes.saturating_add(s.bytes_checked);
                    processed_files += s.files_checked;
                    let packed_for_sum =
                        formats::list_with_encoding(archive, used_pw.as_deref(), encoding)
                            .map(|entries| packed_bytes_from_entries(archive, &entries))
                            .unwrap_or(packed_size);
                    packed_passed = packed_passed.saturating_add(packed_for_sum);
                    if let Some(ref pw) = used_pw {
                        if !pw.is_empty() {
                            record_used_password(&state2, archive, pw);
                        }
                    }
                }
                Err(UnzipError::Cancelled) => {
                    cancelled = true;
                    break;
                }
                Err(UnzipError::PasswordRequired | UnzipError::WrongPassword) => {
                    skipped_password += 1;
                    skipped_lines.push(crate::trf!("{name}（需要密码）"));
                }
                Err(UnzipError::RarEncrypted) => {
                    skipped_other += 1;
                    skipped_lines.push(crate::trf!("{name}（加密 RAR，暂不支持测试）"));
                }
                Err(e) => {
                    failed += 1;
                    failed_lines.push(format!("{name}：{e}"));
                }
            }
        }

        let elapsed = batch_started.elapsed().as_secs_f64();
        let skipped = skipped_password + skipped_other;
        let completed = passed + failed + skipped;
        if *state2.local_mode.lock().unwrap() {
            *state2.password.lock().unwrap() = None;
        }
        let title = if cancelled {
            crate::trf!("已取消批量测试（{completed} / {total}）")
        } else if failed > 0 {
            crate::i18n::tr("批量测试未通过").to_string()
        } else if skipped > 0 {
            crate::i18n::tr("批量测试完成").to_string()
        } else {
            crate::i18n::tr("批量测试通过").to_string()
        };
        let status = if cancelled {
            crate::trf!("已取消：已完成 {completed} / {total} 个（通过 {passed}，未通过 {failed}，跳过 {skipped}）"
            )
        } else {
            crate::trf!("共 {total} 个压缩包：通过 {passed}，未通过 {failed}，跳过 {skipped}")
        };
        let detail = if cancelled {
            crate::trf!(
                "已停止，还有 {} 个压缩包未测试",
                total.saturating_sub(completed)
            )
        } else {
            crate::trf!("已测试 {completed} / {total} 个压缩包")
        };
        let files_txt = crate::trf!("通过：{passed} / {total} 个压缩包");
        let bytes_txt = crate::trf!(
            "已处理：{}（{processed_files} 个文件）",
            format_size(processed_bytes)
        );
        let speed_txt = crate::trf!("速度：{}", format_speed_text(processed_bytes, elapsed));
        let time_txt = crate::trf!("用时：{}", format_elapsed_short(elapsed));
        let eta_txt = if cancelled || failed > 0 || skipped > 0 {
            crate::i18n::tr("剩余：—").to_string()
        } else {
            crate::i18n::tr("剩余：0 秒").to_string()
        };
        let ratio_txt = test_ratio_text(packed_passed, processed_bytes);
        let errors_txt = crate::trf!("错误数：{failed}");
        let detail_error = batch_error_details(&failed_lines, &skipped_lines);
        let error_title = if skipped > 0 && failed > 0 {
            crate::i18n::tr("未通过 / 跳过详情")
        } else if skipped > 0 {
            crate::i18n::tr("跳过详情")
        } else {
            crate::i18n::tr("错误详情")
        };
        let progress = if cancelled {
            (completed as f32 / total as f32).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let status_bar = if cancelled {
            crate::i18n::tr("已取消批量测试").to_string()
        } else if failed > 0 {
            crate::trf!("批量测试未通过：通过 {passed} 个，未通过 {failed} 个，跳过 {skipped} 个")
        } else if skipped > 0 {
            crate::trf!("批量测试完成：通过 {passed} 个，跳过 {skipped} 个")
        } else {
            crate::trf!("批量测试通过：{passed} 个压缩包均完整")
        };
        println!(
            "{}",
            redact::log_line(
                &crate::trf!("批量测试结束：通过 {passed}，未通过 {failed}，跳过 {skipped}"),
                None
            )
        );
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_busy(false);
            ui.set_progress(progress);
            ui.set_status_text(status_bar.into());
            ui.set_test_visible(true);
            ui.set_test_busy(false);
            ui.set_test_title(title.into());
            ui.set_test_status(status.into());
            ui.set_test_detail(detail.into());
            ui.set_test_files_text(files_txt.into());
            ui.set_test_bytes_text(bytes_txt.into());
            ui.set_test_speed_text(speed_txt.into());
            ui.set_test_time_text(time_txt.into());
            ui.set_test_eta_text(eta_txt.into());
            ui.set_test_ratio_text(ratio_txt.into());
            ui.set_test_errors_text(errors_txt.into());
            ui.set_test_error_title(error_title.into());
            ui.set_test_dialog_height(test_dialog_height(&detail_error, true));
            ui.set_test_error(detail_error.into());
            ui.set_test_progress(progress);
        });
    });
}
