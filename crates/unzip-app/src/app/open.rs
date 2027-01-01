use super::*;

/// 打开一个压缩包：后台线程读列表，完成后回主线程刷新界面；需要密码时弹窗并重试。
pub(crate) fn open_archive(ui: &AppWindow, state: &AppState, path: PathBuf) {
    // 每次打开分配一个递增序号；后台读取完成时如果已有更新的打开请求，就丢弃旧结果。
    let seq = state.open_seq.fetch_add(1, Ordering::SeqCst) + 1;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let parent = parent.to_path_buf();
            let changed = {
                let mut guard = state.last_open_dir.lock().unwrap();
                if guard.as_ref() != Some(&parent) {
                    *guard = Some(parent);
                    true
                } else {
                    false
                }
            };
            if changed {
                save_settings_file(state);
            }
        }
    }
    *state.local_mode.lock().unwrap() = false;
    let file_name = redact::file_label(&path);
    ui.set_archive_name(file_name.clone().into());
    ui.set_archive_meta(crate::i18n::tr("正在读取…").into());
    ui.set_status_text(crate::trf!("正在读取 {file_name}…").into());
    ui.set_has_archive(true);
    ui.set_busy(true);
    ui.set_busy_label(crate::i18n::tr("取消读取").into());
    ui.set_can_extract(false);
    ui.set_zip_encoding_visible(is_zip_path(&path));
    refresh_encoding_label(ui, state);
    ui.set_entries(ModelRc::new(VecModel::from(Vec::new())));
    ui.set_tree(ModelRc::new(VecModel::from(Vec::new())));
    ui.set_breadcrumb(crate::i18n::tr("正在读取…").into());
    ui.set_crumbs(ModelRc::new(VecModel::from(Vec::<Crumb>::new())));
    ui.set_empty_text(crate::i18n::tr("正在读取压缩包…").into());
    hide_preview(ui, state);
    clear_selected(state);
    ui.set_selected_path("".into());
    ui.set_can_go_up(false);
    ui.set_search_text("".into());
    *state.entries_all.lock().unwrap() = Arc::new(Vec::new());
    let restore_dir = state
        .pending_archive_dir
        .lock()
        .unwrap()
        .take()
        .unwrap_or_default();
    *state.current_dir.lock().unwrap() = String::new();
    *state.search.lock().unwrap() = String::new();

    let weak = ui.as_weak();
    let state2 = state.clone();
    let manual_pw = state.password.lock().unwrap().clone();
    let remember = *state.password_remember.lock().unwrap();
    *state.password_remember.lock().unwrap() = false;
    let candidates = vault_candidates(state);
    let manual_encoding = *state.name_encoding.lock().unwrap();
    println!(
        "{}",
        redact::log_line(crate::i18n::tr("正在读取"), Some(&path))
    );
    std::thread::spawn(move || {
        let mut used_pw = manual_pw.clone();
        let mut from_manual = manual_pw.is_some();
        let mut result = list_archive_auto(&path, manual_pw.as_deref(), manual_encoding);
        // 需要密码 / 密码不对时，先把密码库里的密码自动试一遍
        if matches!(
            result,
            Err(UnzipError::PasswordRequired) | Err(UnzipError::WrongPassword)
        ) {
            let w = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = w.upgrade() {
                    ui.set_status_text(crate::i18n::tr("正在用密码库里的密码自动尝试…").into());
                }
            });
            let mut still_password_error = true;
            for cand in candidates {
                if manual_pw.as_deref() == Some(cand.as_str()) {
                    continue;
                }
                match list_archive_auto(&path, Some(&cand), manual_encoding) {
                    Ok(entries) => {
                        result = Ok(entries);
                        used_pw = Some(cand);
                        from_manual = false;
                        still_password_error = false;
                        break;
                    }
                    Err(UnzipError::PasswordRequired) | Err(UnzipError::WrongPassword) => {
                        continue;
                    }
                    Err(e) => {
                        result = Err(e);
                        still_password_error = false;
                        break;
                    }
                }
            }
            if still_password_error {
                // 密码库全部不匹配：没手动输过就提示“需要密码”，输过错误密码则提示“密码不对”
                if manual_pw.is_none() {
                    result = Err(UnzipError::PasswordRequired);
                }
                used_pw = None;
            }
        }
        if result.is_err() {
            used_pw = None;
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            if state2.open_seq.load(Ordering::SeqCst) != seq {
                return;
            }
            ui.set_busy(false);
            match result {
                Ok(entries) => {
                    // 用密码成功打开后，记入“本次用过的密码”；手动输入且勾选保存的写进密码库
                    if let Some(ref pw_used) = used_pw {
                        if !pw_used.is_empty() {
                            record_used_password(&state2, &path, pw_used);
                            if from_manual && remember {
                                save_password(&state2, &path, pw_used);
                            }
                        }
                    }
                    let meta = archive_summary_meta(&path, &entries);
                    ui.set_archive_meta(meta.into());
                    let entry_count = entries.len();
                    *state2.entries_all.lock().unwrap() = Arc::new(entries);
                    *state2.current_dir.lock().unwrap() = restore_dir;
                    *state2.search.lock().unwrap() = String::new();
                    ui.set_search_text("".into());
                    refresh_view(&ui, &state2);
                    ui.set_status_text(
                        crate::trf!("已打开 {file_name}，共 {} 个条目", entry_count).into(),
                    );
                    println!(
                        "{}",
                        redact::log_line(crate::i18n::tr("已打开"), Some(&path))
                    );
                    // 多标签页：新压缩包加入标签列表，重复打开同一个文件不新增标签。
                    {
                        let mut tabs = state2.tabs.lock().unwrap();
                        if !tabs.iter().any(|p| same_tab_path(p, &path)) {
                            tabs.push(path.clone());
                            if tabs.len() > MAX_OPEN_TABS {
                                tabs.remove(0);
                            }
                        }
                    }
                    refresh_tabs(&ui, &state2);
                    // 右键菜单启动：列表读好后自动解压到预设位置
                    let auto = state2.auto_dest.lock().unwrap().take();
                    if auto.is_none() {
                        record_recent_archive(&state2, &path);
                    }
                    if let Some(dest) = auto {
                        start_extract(&ui, &state2, path, dest, None);
                    }
                }
                Err(e) => {
                    handle_open_error(&ui, &state2, path, e);
                }
            }
        });
    });
}

/// 打开压缩包失败或取消输入密码时，回到本机浏览界面，避免停在没有压缩包、
/// 也没有目录列表的空白页。保留密码/编码/自动解压目标，便于密码重试或右键自动解压。
pub(crate) fn restore_local_after_open_failure(ui: &AppWindow, state: &AppState) {
    *state.local_mode.lock().unwrap() = true;
    *state.entries_all.lock().unwrap() = Arc::new(Vec::new());
    *state.current_dir.lock().unwrap() = String::new();
    *state.search.lock().unwrap() = String::new();
    clear_selected(state);
    ui.set_search_text("".into());
    ui.set_has_archive(false);
    ui.set_archive_name("".into());
    ui.set_archive_meta("".into());
    ui.set_zip_encoding_visible(false);
    refresh_tabs(ui, state);
    refresh_local_view(ui, state);
}

pub(crate) fn handle_open_error(ui: &AppWindow, state: &AppState, path: PathBuf, e: UnzipError) {
    restore_local_after_open_failure(ui, state);
    match e {
        UnzipError::PasswordRequired => {
            *state.password.lock().unwrap() = None;
            ui.set_status_text(crate::i18n::tr("这个压缩包需要密码").into());
            show_password_dialog(
                ui,
                state,
                Pending::Open { path },
                crate::i18n::tr("这个压缩包需要密码"),
                "",
                "",
            );
        }
        UnzipError::WrongPassword => {
            // 保留刚才手动输入的密码，弹窗会全选，方便直接修改
            let prefill = state.password.lock().unwrap().clone().unwrap_or_default();
            ui.set_status_text(crate::i18n::tr("密码不对，请重新输入").into());
            show_password_dialog(
                ui,
                state,
                Pending::Open { path },
                crate::i18n::tr("这个压缩包需要密码"),
                crate::i18n::tr("密码不对，请重新输入"),
                &prefill,
            );
        }
        UnzipError::RarEncrypted => {
            *state.archive.lock().unwrap() = None;
            *state.password.lock().unwrap() = None;
            *state.name_encoding.lock().unwrap() = None;
            *state.auto_dest.lock().unwrap() = None;
            ui.set_status_text(crate::i18n::tr("无法打开：这个 RAR 有密码").into());
            show_unrar_needed(ui, crate::i18n::tr("无法打开加密的 RAR"));
        }
        other => {
            *state.archive.lock().unwrap() = None;
            *state.password.lock().unwrap() = None;
            *state.name_encoding.lock().unwrap() = None;
            *state.auto_dest.lock().unwrap() = None;
            ui.set_status_text(crate::trf!("打开失败：{other}").into());
            show_info(ui, crate::i18n::tr("打开失败"), &format!("{other}"));
        }
    }
}

/// 把选中的压缩包条目解到临时目录，供拖出/复制到资源管理器使用。
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn extract_archive_entries_for_shell(
    ui: &AppWindow,
    state: &AppState,
    archive: &Path,
    indices: &[usize],
    dest: &Path,
    busy_text: &str,
    fail_title: &str,
    pwd_hint: &str,
) -> bool {
    if let Err(e) = std::fs::create_dir_all(dest) {
        show_info(ui, fail_title, &crate::trf!("无法创建临时目录：{e}"));
        return false;
    }
    let entries = state.entries_all.lock().unwrap().clone();
    let encoding = *state.name_encoding.lock().unwrap();
    let manual = state.password.lock().unwrap().clone();
    let mut candidates = vault_candidates(state);
    if let Some(pw) = manual.clone() {
        if !pw.is_empty() {
            candidates.retain(|c| c != &pw);
            candidates.insert(0, pw);
        }
    }
    if candidates.is_empty() {
        candidates.push(String::new());
    }
    ui.set_busy(true);
    ui.set_busy_label(crate::i18n::tr("取消解压").into());
    ui.set_status_text(busy_text.into());
    let mut extracted = false;
    let mut last_err: Option<UnzipError> = None;
    for cand in &candidates {
        let mut opts = ExtractOptions::new(dest);
        opts.overwrite = OverwritePolicy::Overwrite;
        opts.selected = Some(indices);
        opts.password = if cand.is_empty() {
            None
        } else {
            Some(cand.as_str())
        };
        opts.name_encoding = encoding;
        match extract_archive_auto(archive, &opts, &entries, None) {
            Ok(_) => {
                extracted = true;
                break;
            }
            Err(e @ UnzipError::PasswordRequired) | Err(e @ UnzipError::WrongPassword) => {
                last_err = Some(e);
            }
            Err(e) => {
                last_err = Some(e);
                break;
            }
        }
    }
    ui.set_busy(false);
    ui.set_progress(0.0);
    if !extracted {
        ui.set_status_text(fail_title.into());
        match last_err {
            Some(UnzipError::PasswordRequired) | Some(UnzipError::WrongPassword) => {
                show_info(ui, crate::i18n::tr("这个文件需要密码"), pwd_hint);
            }
            Some(e) => show_info(ui, fail_title, &crate::trf!("准备文件失败：{e}")),
            None => {}
        }
        return false;
    }
    true
}

/// 把列表中的文件作为 CF_HDROP 拖到资源管理器。
#[cfg(windows)]
pub(crate) fn handle_row_drag(ui: &AppWindow, state: &AppState, path: &str) {
    if *state.local_mode.lock().unwrap() {
        let multi = state.multi_selected.lock().unwrap().clone();
        let row_selected = multi.iter().any(|s| s == path);
        let mut paths: Vec<PathBuf> = if row_selected {
            multi
                .into_iter()
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .collect()
        } else {
            vec![PathBuf::from(path)]
        };
        paths.retain(|p| p.exists());
        if paths.is_empty() {
            return;
        }
        if let Err(e) = win_drag::start_drag(&paths) {
            ui.set_status_text(crate::trf!("拖动失败：{e}").into());
            show_info(ui, crate::i18n::tr("拖动失败"), &e);
        }
        return;
    }

    let Some(archive) = state.archive.lock().unwrap().clone() else {
        return;
    };
    let multi = state.multi_selected.lock().unwrap().clone();
    let selected_names: Vec<String> = state.selected.lock().unwrap().clone().into_iter().collect();
    let entries = state.entries_all.lock().unwrap().clone();
    let row_is_selected =
        selected_names.iter().any(|s| s == path) || multi.iter().any(|s| s == path);
    let mut names: Vec<String> = if row_is_selected {
        let mut list = multi;
        if let Some(primary) = state.selected.lock().unwrap().clone() {
            if !list.contains(&primary) {
                list.push(primary);
            }
        }
        list
    } else {
        vec![path.to_string()]
    };
    names.retain(|n| {
        entries
            .iter()
            .any(|e| !e.is_dir && normalize_entry_name(&e.name) == *n)
    });
    if names.is_empty() {
        return;
    }
    let indices: Vec<usize> = entries
        .iter()
        .filter(|e| !e.is_dir && names.iter().any(|n| normalize_entry_name(&e.name) == *n))
        .map(|e| e.index)
        .collect();
    if indices.is_empty() {
        return;
    }

    let dest = preview_dir_for(&archive);
    if !extract_archive_entries_for_shell(
        ui,
        state,
        &archive,
        &indices,
        &dest,
        crate::i18n::tr("正在准备拖出的文件…"),
        crate::i18n::tr("拖动失败"),
        crate::i18n::tr("请先双击这个文件并输入一次正确密码，再把它拖到资源管理器。"),
    ) {
        return;
    }
    let paths: Vec<PathBuf> = names.iter().map(|n| dest.join(n)).collect();
    ui.set_status_text(crate::i18n::tr("松开鼠标即可放到资源管理器").into());
    if let Err(e) = win_drag::start_drag(&paths) {
        ui.set_status_text(crate::trf!("拖动失败：{e}").into());
        show_info(ui, crate::i18n::tr("拖动失败"), &e);
    } else {
        ui.set_status_text(crate::i18n::tr("已拖出文件").into());
    }
}

/// 把一组文件/文件夹以 CF_HDROP 放进 Windows 剪贴板，资源管理器里可以直接粘贴。
#[cfg(windows)]
pub(crate) fn copy_files_to_clipboard(paths: &[PathBuf]) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
    };
    if paths.is_empty() {
        return false;
    }
    // DROPFILES 头 20 字节 + 以 UTF-16 NUL 分隔的路径列表 + 末尾额外 NUL。
    let mut data: Vec<u8> = Vec::new();
    data.extend_from_slice(&20u32.to_le_bytes());
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&1i32.to_le_bytes());
    for p in paths {
        for unit in p.as_os_str().encode_wide() {
            data.extend_from_slice(&unit.to_le_bytes());
        }
        data.extend_from_slice(&0u16.to_le_bytes());
    }
    data.extend_from_slice(&0u16.to_le_bytes());
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        let _ = EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len());
        if h.is_null() {
            CloseClipboard();
            return false;
        }
        let p = GlobalLock(h);
        if p.is_null() {
            GlobalUnlock(h);
            CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p as *mut u8, data.len());
        GlobalUnlock(h);
        // 15 = CF_HDROP
        let ok = !SetClipboardData(15, h).is_null();
        CloseClipboard();
        ok
    }
}

/// Ctrl+C：本机模式复制选中文件/文件夹；压缩包内模式先把选中条目解到临时目录再复制。
#[cfg(windows)]
pub(crate) fn copy_selected_files_action(ui: &AppWindow, state: &AppState) {
    let local = *state.local_mode.lock().unwrap();
    if local {
        let mut paths: Vec<PathBuf> = state
            .multi_selected
            .lock()
            .unwrap()
            .iter()
            .map(PathBuf::from)
            .collect();
        if paths.is_empty() {
            if let Some(sel) = state.selected.lock().unwrap().clone() {
                paths.push(PathBuf::from(sel));
            }
        }
        paths.retain(|p| p.exists());
        if paths.is_empty() {
            ui.set_status_text(crate::i18n::tr("请先选中要复制的文件").into());
            return;
        }
        if copy_files_to_clipboard(&paths) {
            ui.set_status_text(crate::trf!("已复制 {} 个项目到剪贴板", paths.len()).into());
        } else {
            ui.set_status_text(crate::i18n::tr("复制失败").into());
            show_info(
                ui,
                crate::i18n::tr("复制失败"),
                crate::i18n::tr("无法写入 Windows 剪贴板。"),
            );
        }
        return;
    }

    let Some(archive) = state.archive.lock().unwrap().clone() else {
        return;
    };
    let entries = state.entries_all.lock().unwrap().clone();
    let multi = state.multi_selected.lock().unwrap().clone();
    let mut names: Vec<String> = if !multi.is_empty() {
        multi
    } else {
        state.selected.lock().unwrap().iter().cloned().collect()
    };
    if let Some(primary) = state.selected.lock().unwrap().clone() {
        if !primary.is_empty() && !names.contains(&primary) {
            names.push(primary);
        }
    }
    names.retain(|n| {
        entries
            .iter()
            .any(|e| !e.is_dir && normalize_entry_name(&e.name) == *n)
    });
    if names.is_empty() {
        ui.set_status_text(crate::i18n::tr("请先选中要复制的文件").into());
        return;
    }
    let indices: Vec<usize> = entries
        .iter()
        .filter(|e| !e.is_dir && names.iter().any(|n| normalize_entry_name(&e.name) == *n))
        .map(|e| e.index)
        .collect();
    if indices.is_empty() {
        return;
    }
    let dest = preview_dir_for(&archive);
    if !extract_archive_entries_for_shell(
        ui,
        state,
        &archive,
        &indices,
        &dest,
        crate::i18n::tr("正在准备复制的文件…"),
        crate::i18n::tr("复制失败"),
        crate::i18n::tr("请先双击这个文件并输入一次正确密码，再复制它。"),
    ) {
        return;
    }
    let paths: Vec<PathBuf> = names.iter().map(|n| dest.join(n)).collect();
    let existing: Vec<PathBuf> = paths.into_iter().filter(|p| p.exists()).collect();
    if existing.is_empty() {
        ui.set_status_text(crate::i18n::tr("没有可复制的文件").into());
        return;
    }
    if copy_files_to_clipboard(&existing) {
        ui.set_status_text(crate::trf!("已复制 {} 个文件到剪贴板", existing.len()).into());
    } else {
        ui.set_status_text(crate::i18n::tr("复制失败").into());
        show_info(
            ui,
            crate::i18n::tr("复制失败"),
            crate::i18n::tr("无法写入 Windows 剪贴板。"),
        );
    }
}

#[cfg(not(windows))]
pub(crate) fn copy_selected_files_action(_ui: &AppWindow, _state: &AppState) {}
