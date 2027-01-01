use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreviewKind {
    Image,
    Text,
    DocumentThumbnail,
}

pub(crate) fn preview_kind_for(name: &str) -> Option<PreviewKind> {
    let lower = name.to_ascii_lowercase();
    let file = lower.rsplit('/').next().unwrap_or(lower.as_str());
    let Some((_, ext)) = file.rsplit_once('.') else {
        return if file == "readme" {
            Some(PreviewKind::Text)
        } else {
            None
        };
    };
    match ext {
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "ico" => Some(PreviewKind::Image),
        "txt" | "log" | "md" | "json" | "xml" | "csv" | "ini" | "cfg" | "yaml" | "yml" | "toml"
        | "nfo" => Some(PreviewKind::Text),
        "pdf" | "doc" | "docx" => Some(PreviewKind::DocumentThumbnail),
        _ => None,
    }
}

/// 关闭预览并清理上一次解出的临时文件。
pub(crate) fn hide_preview(ui: &AppWindow, state: &AppState) {
    state.preview_seq.fetch_add(1, Ordering::SeqCst);
    if let Some(p) = state.preview_temp_file.lock().unwrap().take() {
        if p.starts_with(preview_root()) {
            let _ = std::fs::remove_file(&p);
        }
    }
    ui.set_preview_visible(false);
    ui.set_preview_is_image(false);
    ui.set_preview_text("".into());
    ui.set_preview_title("".into());
}

pub(crate) fn show_preview_message(ui: &AppWindow, state: &AppState, title: &str, message: &str) {
    hide_preview(ui, state);
    ui.set_preview_title(title.into());
    ui.set_preview_text(message.into());
    ui.set_preview_is_image(false);
    ui.set_preview_visible(true);
}

/// 选中压缩包里的图片/文本文件时，只解出这一个条目到临时目录做轻预览。
pub(crate) fn request_preview(ui: &AppWindow, state: &AppState, raw: &str) {
    if *state.local_mode.lock().unwrap() {
        hide_preview(ui, state);
        return;
    }
    let Some(archive) = state.archive.lock().unwrap().clone() else {
        hide_preview(ui, state);
        return;
    };
    let wanted = normalize_entry_name(raw);
    let entry = state
        .entries_all
        .lock()
        .unwrap()
        .iter()
        .find(|e| normalize_entry_name(&e.name) == wanted)
        .cloned();
    let Some(entry) = entry else {
        hide_preview(ui, state);
        return;
    };
    if entry.is_dir {
        hide_preview(ui, state);
        return;
    }
    let name = normalize_entry_name(&entry.name);
    let Some(kind) = preview_kind_for(&name) else {
        hide_preview(ui, state);
        return;
    };
    let short_name = name.rsplit('/').next().unwrap_or(&name).to_string();
    let title = if entry.size_known {
        crate::trf!("预览：{}（{}）", short_name, format_size(entry.size))
    } else {
        crate::trf!("预览：{}", short_name)
    };
    if entry.encrypted {
        show_preview_message(
            ui,
            state,
            &title,
            crate::i18n::tr(
                "加密文件不自动预览。\n\n双击这个文件，输入密码后可以用系统默认程序打开。",
            ),
        );
        return;
    }
    if !entry.size_known {
        show_preview_message(
            ui,
            state,
            &title,
            crate::i18n::tr("这个文件大小未知，不自动预览。\n\n双击这个文件可用系统默认程序打开。"),
        );
        return;
    }
    if entry.size > 10 * 1024 * 1024 {
        show_preview_message(
            ui,
            state,
            &title,
            crate::i18n::tr("文件大于 10 MB，不自动预览。\n\n双击这个文件可用系统默认程序打开。"),
        );
        return;
    }

    hide_preview(ui, state);
    let seq = state.preview_seq.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_preview_title(title.into());
    ui.set_preview_text(crate::i18n::tr("正在准备预览…").into());
    ui.set_preview_is_image(false);
    ui.set_preview_visible(true);

    let weak = ui.as_weak();
    let state2 = state.clone();
    let manual_pw = state.password.lock().unwrap().clone();
    let encoding = *state.name_encoding.lock().unwrap();
    let entries_snapshot = state.entries_all.lock().unwrap().clone();
    let index = entry.index;
    std::thread::spawn(move || {
        let dest = preview_dir_for(&archive);
        let _ = std::fs::create_dir_all(&dest);
        let picked = [index];
        let mut opts = ExtractOptions::new(&dest);
        opts.overwrite = OverwritePolicy::Overwrite;
        opts.password = manual_pw.as_deref();
        opts.selected = Some(&picked);
        opts.name_encoding = encoding;
        let result = extract_archive_auto(&archive, &opts, &entries_snapshot, None);
        let target = dest.join(&name);
        let mut text = String::new();
        let mut image: Option<PathBuf> = None;
        match result {
            Ok(_) => match kind {
                PreviewKind::Image => {
                    if target.is_file() {
                        image = Some(target.clone());
                    } else {
                        text = crate::i18n::tr("找不到预览文件，双击可用系统默认程序打开。")
                            .to_string();
                    }
                }
                PreviewKind::DocumentThumbnail => {
                    if target.is_file() {
                        let thumb = dest.join(format!("thumb_{index}.png"));
                        match doc_thumb::make_document_thumbnail_png(&target, &thumb, 640) {
                            Ok(()) => {
                                let _ = std::fs::remove_file(&target);
                                image = Some(thumb);
                            }
                            Err(_) => {
                                let _ = std::fs::remove_file(&target);
                                let _ = std::fs::remove_file(&thumb);
                                text = crate::i18n::tr("这个文档暂时生成不了缩略图（可能是旧版 .doc，或文档内容无法预览）。\n\n双击这个文件可用系统默认程序打开。").to_string();
                            }
                        }
                    } else {
                        text = crate::i18n::tr("找不到预览文件，双击可用系统默认程序打开。")
                            .to_string();
                    }
                }
                PreviewKind::Text => {
                    let raw_bytes = std::fs::read(&target).unwrap_or_default();
                    let _ = std::fs::remove_file(&target);
                    let slice = if raw_bytes.len() > 64 * 1024 {
                        &raw_bytes[..64 * 1024]
                    } else {
                        &raw_bytes[..]
                    };
                    let content = match std::str::from_utf8(slice) {
                        Ok(s) => s.trim_start_matches('\u{FEFF}').to_string(),
                        Err(e) if e.error_len().is_none() => String::from_utf8_lossy(slice)
                            .trim_start_matches('\u{FEFF}')
                            .to_string(),
                        Err(_) => encoding_rs::GBK
                            .decode(slice)
                            .0
                            .trim_start_matches('\u{FEFF}')
                            .to_string(),
                    };
                    if content.contains('\0') {
                        text = crate::i18n::tr("这个文件看起来不是纯文本，双击可打开查看。")
                            .to_string();
                    } else {
                        let preview = content
                            .lines()
                            .take(20)
                            .map(|line| {
                                let line = line.trim_end_matches('\r');
                                let mut out = String::new();
                                for (i, ch) in line.chars().enumerate() {
                                    if i >= 200 {
                                        out.push('…');
                                        break;
                                    }
                                    out.push(ch);
                                }
                                out
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        text = if preview.trim().is_empty() {
                            crate::i18n::tr("（空文件）").to_string()
                        } else {
                            preview
                        };
                    }
                }
            },
            Err(e) => {
                text = crate::trf!("无法预览：{e}\n\n双击这个文件可用系统默认程序打开。");
            }
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                if let Some(p) = image {
                    if p.starts_with(preview_root()) {
                        let _ = std::fs::remove_file(&p);
                    }
                }
                return;
            };
            if state2.preview_seq.load(Ordering::SeqCst) != seq {
                if let Some(p) = image {
                    if p.starts_with(preview_root()) {
                        let _ = std::fs::remove_file(&p);
                    }
                }
                return;
            }
            if let Some(p) = image {
                match slint::Image::load_from_path(&p) {
                    Ok(img) => {
                        *state2.preview_temp_file.lock().unwrap() = Some(p);
                        ui.set_preview_image(img);
                        ui.set_preview_is_image(true);
                        ui.set_preview_text("".into());
                    }
                    Err(_) => {
                        if p.starts_with(preview_root()) {
                            let _ = std::fs::remove_file(&p);
                        }
                        ui.set_preview_is_image(false);
                        ui.set_preview_text(
                            crate::i18n::tr("这个图片格式暂时不能预览，双击可用系统默认程序打开。")
                                .into(),
                        );
                    }
                }
            } else {
                ui.set_preview_is_image(false);
                ui.set_preview_text(text.into());
            }
        });
    });
}

/// 双击压缩包里的普通文件：解压该条目到临时目录，再用系统默认程序打开。
pub(crate) fn start_open_archive_entry(
    ui: &AppWindow,
    state: &AppState,
    archive: PathBuf,
    entry_name: String,
) {
    let index = {
        let entries = state.entries_all.lock().unwrap();
        entries
            .iter()
            .find(|e| normalize_entry_name(&e.name) == entry_name)
            .map(|e| e.index)
    };
    let Some(index) = index else {
        ui.set_status_text(crate::i18n::tr("找不到要打开的文件").into());
        return;
    };
    let dest = preview_dir_for(&archive);
    if let Err(e) = std::fs::create_dir_all(&dest) {
        show_info(
            ui,
            crate::i18n::tr("打不开文件"),
            &crate::trf!("无法创建临时目录：{e}"),
        );
        return;
    }
    ui.set_busy(true);
    ui.set_busy_label(crate::i18n::tr("取消打开").into());
    ui.set_progress(0.0);
    ui.set_status_text(crate::trf!("正在打开：{entry_name}").into());

    let weak = ui.as_weak();
    let state2 = state.clone();
    let manual_pw = state.password.lock().unwrap().clone();
    let remember_pw = *state.password_remember.lock().unwrap();
    *state.password_remember.lock().unwrap() = false;
    let candidates = vault_candidates(state);
    let encoding = *state.name_encoding.lock().unwrap();
    let entries_snapshot = state.entries_all.lock().unwrap().clone();
    std::thread::spawn(move || {
        let mut tries: Vec<(Option<String>, bool)> = vec![(manual_pw.clone(), manual_pw.is_some())];
        for cand in candidates {
            if manual_pw.as_deref() != Some(cand.as_str()) && !cand.is_empty() {
                tries.push((Some(cand), false));
            }
        }
        let mut result: Result<formats::ExtractSummary, UnzipError> = Err(UnzipError::Cancelled);
        let mut used_pw: Option<String> = None;
        let mut from_manual = false;
        let picked = [index];
        for (i, (cand, is_manual)) in tries.iter().enumerate() {
            let mut opts = ExtractOptions::new(&dest);
            opts.overwrite = OverwritePolicy::Overwrite;
            opts.password = cand.as_deref();
            opts.selected = Some(&picked);
            opts.name_encoding = encoding;
            match extract_archive_auto(&archive, &opts, &entries_snapshot, None) {
                Ok(s) => {
                    result = Ok(s);
                    used_pw = cand.clone();
                    from_manual = *is_manual;
                    break;
                }
                Err(e @ UnzipError::PasswordRequired | e @ UnzipError::WrongPassword) => {
                    used_pw = None;
                    if i + 1 == tries.len() {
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
                    used_pw = None;
                    result = Err(e);
                    break;
                }
            }
        }
        if let (Ok(_), Some(pw)) = (&result, &used_pw) {
            if !pw.is_empty() {
                record_used_password(&state2, &archive, pw);
                if from_manual && remember_pw {
                    save_password(&state2, &archive, pw);
                }
            }
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_busy(false);
            match result {
                Ok(_) => {
                    ui.set_status_text(crate::trf!("已打开：{entry_name}").into());
                    let target = dest.join(&entry_name);
                    if let Err(e) = shell_open(&target) {
                        show_info(
                            &ui,
                            crate::i18n::tr("打不开文件"),
                            &crate::trf!(
                                "文件已解到临时目录，但系统无法用默认程序打开：\n{}\n\n{e}",
                                target.display()
                            ),
                        );
                    }
                }
                Err(UnzipError::PasswordRequired) => {
                    *state2.password.lock().unwrap() = None;
                    ui.set_status_text(crate::i18n::tr("这个文件需要密码").into());
                    show_password_dialog(
                        &ui,
                        &state2,
                        Pending::OpenEntry {
                            archive,
                            entry: entry_name,
                        },
                        crate::i18n::tr("这个文件需要密码"),
                        "",
                        "",
                    );
                }
                Err(UnzipError::WrongPassword) => {
                    let prefill = state2.password.lock().unwrap().take().unwrap_or_default();
                    ui.set_status_text(crate::i18n::tr("密码不对，请重新输入").into());
                    show_password_dialog(
                        &ui,
                        &state2,
                        Pending::OpenEntry {
                            archive,
                            entry: entry_name,
                        },
                        crate::i18n::tr("这个文件需要密码"),
                        crate::i18n::tr("密码不对，请重新输入"),
                        &prefill,
                    );
                }
                Err(e) => {
                    ui.set_status_text(crate::trf!("打不开文件：{e}").into());
                    show_info(&ui, crate::i18n::tr("打不开文件"), &format!("{e}"));
                }
            }
        });
    });
}

/// 返回上一级（工具栏、←、Backspace 共用）。
pub(crate) fn go_up_action(ui: &AppWindow, state: &AppState) {
    if *state.local_mode.lock().unwrap() {
        let cur = state.local_dir.lock().unwrap().clone();
        if let Some(d) = cur {
            record_location(state);
            let parent = d.parent().map(|p| p.to_path_buf());
            *state.local_dir.lock().unwrap() = parent;
            *state.search.lock().unwrap() = String::new();
            clear_selected(state);
            ui.set_search_text("".into());
            refresh_local_view(ui, state);
        }
        return;
    }
    let cur = state.current_dir.lock().unwrap().clone();
    if cur.is_empty() {
        return;
    }
    record_location(state);
    let parent = match cur.rfind('/') {
        Some(p) => cur[..p].to_string(),
        None => String::new(),
    };
    *state.current_dir.lock().unwrap() = parent;
    *state.search.lock().unwrap() = String::new();
    clear_selected(state);
    ui.set_search_text("".into());
    refresh_view(ui, state);
}

/// 刷新当前目录/压缩包（保留选中）。
pub(crate) fn refresh_action(ui: &AppWindow, state: &AppState) {
    if *state.local_mode.lock().unwrap() {
        refresh_local_view(ui, state);
    } else {
        refresh_view(ui, state);
    }
}
/// 当前浏览位置（供后退/前进历史使用）。
pub(crate) fn current_location(state: &AppState) -> Location {
    if *state.local_mode.lock().unwrap() {
        Location::Local(state.local_dir.lock().unwrap().clone())
    } else if let Some(a) = state.archive.lock().unwrap().clone() {
        Location::Archive(a, state.current_dir.lock().unwrap().clone())
    } else {
        Location::Local(None)
    }
}

/// 记录当前所在位置，准备前往新位置（清空前进栈）。
pub(crate) fn record_location(state: &AppState) {
    let loc = current_location(state);
    *state.forward_stack.lock().unwrap() = Vec::new();
    let mut back = state.back_stack.lock().unwrap();
    if back.last() != Some(&loc) {
        back.push(loc);
        if back.len() > 100 {
            back.remove(0);
        }
    }
}

/// 跳到历史里的某个位置（不记录新历史）。
pub(crate) fn apply_location(ui: &AppWindow, state: &AppState, loc: Location) {
    match loc {
        Location::Local(dir) => {
            if let Some(d) = &dir {
                expand_ancestors(&mut state.local_tree_expanded.lock().unwrap(), d);
            }
            *state.local_mode.lock().unwrap() = true;
            *state.local_dir.lock().unwrap() = dir;
            *state.archive.lock().unwrap() = None;
            *state.search.lock().unwrap() = String::new();
            clear_selected(state);
            ui.set_search_text("".into());
            refresh_local_view(ui, state);
        }
        Location::Archive(arc, dir) => {
            let same = !*state.local_mode.lock().unwrap()
                && state.archive.lock().unwrap().as_ref() == Some(&arc);
            if same {
                *state.current_dir.lock().unwrap() = dir;
                *state.search.lock().unwrap() = String::new();
                clear_selected(state);
                ui.set_search_text("".into());
                refresh_view(ui, state);
            } else {
                *state.local_mode.lock().unwrap() = false;
                *state.password.lock().unwrap() = None;
                *state.auto_dest.lock().unwrap() = None;
                *state.pending_archive_dir.lock().unwrap() = Some(dir);
                *state.archive.lock().unwrap() = Some(arc.clone());
                open_archive(ui, state, arc);
            }
        }
    }
}

/// 后退（鼠标侧键 / Alt+←）。
pub(crate) fn go_back_action(ui: &AppWindow, state: &AppState) {
    let prev = state.back_stack.lock().unwrap().pop();
    let Some(prev) = prev else {
        ui.set_status_text(crate::i18n::tr("没有可后退的位置").into());
        return;
    };
    let cur = current_location(state);
    state.forward_stack.lock().unwrap().push(cur);
    apply_location(ui, state, prev);
}

/// 前进（鼠标侧键 / Alt+→）。
pub(crate) fn go_forward_action(ui: &AppWindow, state: &AppState) {
    let next = state.forward_stack.lock().unwrap().pop();
    let Some(next) = next else {
        ui.set_status_text(crate::i18n::tr("没有可前进的位置").into());
        return;
    };
    let cur = current_location(state);
    let mut back = state.back_stack.lock().unwrap();
    back.push(cur);
    if back.len() > 100 {
        back.remove(0);
    }
    drop(back);
    apply_location(ui, state, next);
}
