use super::*;

/// 关闭当前压缩包，返回本机浏览（并保留打开压缩包前所在的文件夹）。
pub(crate) const MAX_OPEN_TABS: usize = 6;

pub(crate) fn same_tab_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy()),
    }
}

/// 根据当前打开的压缩包，刷新顶部多标签栏。
pub(crate) fn refresh_tabs(ui: &AppWindow, state: &AppState) {
    let active = state.archive.lock().unwrap().clone();
    let tabs = state.tabs.lock().unwrap().clone();
    let rows: Vec<TabRow> = tabs
        .iter()
        .map(|p| {
            let label = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.to_string_lossy().into_owned());
            TabRow {
                path: p.to_string_lossy().into_owned().into(),
                label: label.into(),
                active: active
                    .as_ref()
                    .map(|a| same_tab_path(a, p))
                    .unwrap_or(false),
            }
        })
        .collect();
    ui.set_tabs(ModelRc::new(VecModel::from(rows)));
}

pub(crate) fn reset_local_after_all_tabs_closed(ui: &AppWindow, state: &AppState) {
    record_location(state);
    *state.archive.lock().unwrap() = None;
    *state.auto_dest.lock().unwrap() = None;
    *state.password.lock().unwrap() = None;
    *state.name_encoding.lock().unwrap() = None;
    *state.entries_all.lock().unwrap() = Arc::new(Vec::new());
    *state.current_dir.lock().unwrap() = String::new();
    *state.search.lock().unwrap() = String::new();
    clear_selected(state);
    *state.local_mode.lock().unwrap() = true;
    ui.set_search_text("".into());
    ui.set_has_archive(false);
    ui.set_archive_name("".into());
    ui.set_archive_meta("".into());
    ui.set_zip_encoding_visible(false);
    refresh_tabs(ui, state);
    refresh_local_view(ui, state);
    ui.set_status_text(crate::i18n::tr("已关闭压缩包，返回本机浏览").into());
}

/// 点击标签页：若同一个压缩包已经打开则直接切换读取；不重复新增标签。
pub(crate) fn switch_to_open_tab(ui: &AppWindow, state: &AppState, path: PathBuf) {
    if !path.is_file() {
        let name = archive_label(&path);
        state
            .tabs
            .lock()
            .unwrap()
            .retain(|p| !same_tab_path(p, &path));
        refresh_tabs(ui, state);
        ui.set_status_text(crate::trf!("压缩包已不存在：{name}").into());
        return;
    }
    record_location(state);
    *state.password.lock().unwrap() = None;
    *state.auto_dest.lock().unwrap() = None;
    *state.name_encoding.lock().unwrap() = None;
    *state.archive.lock().unwrap() = Some(path.clone());
    refresh_tabs(ui, state);
    open_archive(ui, state, path);
}

/// 关闭指定标签（工具栏关闭按钮作用于当前标签）。
pub(crate) fn close_tab_action(ui: &AppWindow, state: &AppState, target: &Path) {
    let current = state.archive.lock().unwrap().clone();
    let is_active = current
        .as_ref()
        .map(|c| same_tab_path(c, target))
        .unwrap_or(false);
    let next = {
        let mut tabs = state.tabs.lock().unwrap();
        let removed_idx = tabs.iter().position(|p| same_tab_path(p, target));
        if let Some(pos) = removed_idx {
            tabs.remove(pos);
            if is_active {
                let idx = pos.min(tabs.len().saturating_sub(1));
                tabs.get(idx).cloned()
            } else {
                None
            }
        } else {
            None
        }
    };
    if is_active {
        if let Some(next_path) = next {
            // 先刷新一次列表，让关闭的标签立即消失；切换成功后刷新完整内容。
            refresh_tabs(ui, state);
            switch_to_open_tab(ui, state, next_path);
        } else {
            reset_local_after_all_tabs_closed(ui, state);
        }
    } else {
        refresh_tabs(ui, state);
        let name = archive_label(target);
        ui.set_status_text(crate::trf!("已关闭标签：{name}").into());
    }
}

pub(crate) fn close_archive_action(ui: &AppWindow, state: &AppState) {
    if *state.local_mode.lock().unwrap() {
        return;
    }
    let active = state.archive.lock().unwrap().clone();
    if let Some(active) = active {
        close_tab_action(ui, state, &active);
    } else {
        reset_local_after_all_tabs_closed(ui, state);
    }
}

/// 把文本放进 Windows 剪贴板。
#[cfg(windows)]
pub(crate) fn copy_to_clipboard(text: &str) -> bool {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
    };
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        let _ = EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
        if h.is_null() {
            CloseClipboard();
            return false;
        }
        let p = GlobalLock(h) as *mut u16;
        if p.is_null() {
            CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
        GlobalUnlock(h);
        // 13 = CF_UNICODETEXT
        let ok = !SetClipboardData(13, h).is_null();
        CloseClipboard();
        ok
    }
}

#[cfg(not(windows))]
pub(crate) fn copy_to_clipboard(_text: &str) -> bool {
    false
}

/// 当前操作的路径：已打开的压缩包、选中的条目，或本地当前文件夹。
pub(crate) fn current_target_path(state: &AppState) -> Option<PathBuf> {
    if !*state.local_mode.lock().unwrap() {
        return state.archive.lock().unwrap().clone();
    }
    if let Some(sel) = state.selected.lock().unwrap().clone() {
        return Some(PathBuf::from(sel));
    }
    state.local_dir.lock().unwrap().clone()
}

/// 当前要操作的压缩包：已打开的压缩包，或本机列表中选中的压缩包文件。
pub(crate) fn current_archive(state: &AppState) -> Option<PathBuf> {
    if !*state.local_mode.lock().unwrap() {
        return state.archive.lock().unwrap().clone();
    }
    let sel = state.selected.lock().unwrap().clone()?;
    let p = PathBuf::from(sel);
    if p.is_file() && is_archive_file(&p) {
        Some(p)
    } else {
        None
    }
}

/// 本机列表里当前多选中的压缩包（按选择顺序，过滤掉文件夹和普通文件）。
pub(crate) fn local_selected_archives(state: &AppState) -> Vec<PathBuf> {
    let multi = state.multi_selected.lock().unwrap().clone();
    let mut out: Vec<PathBuf> = Vec::new();
    for s in multi {
        let p = PathBuf::from(s);
        if p.is_file() && is_archive_file(&p) && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// 当前界面显示的列表条目（本机或压缩包，含搜索过滤）。
pub(crate) fn ctx_row(label: &str, action: &str, enabled: bool) -> CtxItem {
    CtxItem {
        label: label.into(),
        action: action.into(),
        enabled,
        sep: false,
    }
}

pub(crate) fn ctx_sep() -> CtxItem {
    CtxItem {
        label: "".into(),
        action: "".into(),
        enabled: false,
        sep: true,
    }
}

pub(crate) fn parse_size_text(text: &str) -> f64 {
    let t = text.trim();
    let Some((num, unit)) = t.split_once(' ') else {
        return 0.0;
    };
    let Ok(v) = num.trim().parse::<f64>() else {
        return 0.0;
    };
    let factor = match unit.trim().to_ascii_uppercase().as_str() {
        "B" => 1.0,
        "KB" => 1024.0,
        "MB" => 1024.0 * 1024.0,
        "GB" => 1024.0 * 1024.0 * 1024.0,
        "TB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => 0.0,
    };
    v * factor
}

/// 列表排序：文件夹始终排在前面，同组内按名称或大小排，可切换升降序。
pub(crate) fn sort_rows(rows: &mut [EntryRow], key: &str, desc: bool) {
    rows.sort_by(|a, b| {
        let group = b.is_dir.cmp(&a.is_dir);
        if group != std::cmp::Ordering::Equal {
            return group;
        }
        let ord = if key == "size" {
            parse_size_text(a.size_text.as_str())
                .partial_cmp(&parse_size_text(b.size_text.as_str()))
                .unwrap_or(std::cmp::Ordering::Equal)
        } else {
            a.name
                .as_str()
                .to_lowercase()
                .cmp(&b.name.as_str().to_lowercase())
        };
        let ord = if desc { ord.reverse() } else { ord };
        ord.then_with(|| {
            a.name
                .as_str()
                .to_lowercase()
                .cmp(&b.name.as_str().to_lowercase())
        })
    });
}

pub(crate) fn sort_rows_with_state(rows: &mut [EntryRow], state: &AppState) {
    let key = state.sort_key.lock().unwrap().clone();
    let desc = *state.sort_desc.lock().unwrap();
    sort_rows(rows, &key, desc);
}

pub(crate) fn visible_rows(state: &AppState) -> Vec<EntryRow> {
    let query = state.search.lock().unwrap().trim().to_string();
    let mut rows = if *state.local_mode.lock().unwrap() {
        let dir = state.local_dir.lock().unwrap().clone();
        let mut rows = local_rows(dir.as_deref());
        if !query.is_empty() {
            let q = query.to_lowercase();
            rows.retain(|r| r.name.trim_end_matches('/').to_lowercase().contains(&q));
        }
        rows
    } else {
        let entries = state.entries_all.lock().unwrap().clone();
        let dir = state.current_dir.lock().unwrap().clone();
        if query.is_empty() {
            rows_for_dir(&entries, &dir)
        } else {
            rows_for_search(&entries, &query)
        }
    };
    sort_rows_with_state(&mut rows, state);
    rows
}

/// 设置当前选中行（界面即时高亮 + 状态栏提示 + 是否可解压）。
pub(crate) fn select_index(ui: &AppWindow, state: &AppState, path: &str, is_dir: bool, index: i32) {
    let local = *state.local_mode.lock().unwrap();
    let p = Path::new(path);
    let is_arc = local && p.is_file() && is_archive_file(p);
    set_single_selected(state, path);
    ui.set_selected_path(path.into());
    ui.set_selected_index(index);
    ui.set_can_extract((local && is_arc) || !local);
    sync_selection_visual(ui, state);
    ui.set_status_text(selection_status_text(state, path, is_dir, is_arc, 1).into());
}

/// 选中状态栏提示：单选沿用原来的操作提示，多选时提示数量与右键解压。
pub(crate) fn selection_status_text(
    state: &AppState,
    path: &str,
    is_dir: bool,
    is_arc: bool,
    count: usize,
) -> String {
    if count > 1 {
        if *state.local_mode.lock().unwrap() {
            return crate::trf!("已选中 {count} 项");
        }
        return crate::trf!("已选中 {count} 项 · 右键可「解压所选…」");
    }
    let trimmed = path.trim_end_matches(['\\', '/']);
    let name = if trimmed.len() == 2 && trimmed.ends_with(':') {
        crate::trf!(
            "{}盘",
            trimmed.chars().next().unwrap_or('?').to_ascii_uppercase()
        )
    } else {
        trimmed
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(trimmed)
            .to_string()
    };
    let hint = if is_dir {
        crate::i18n::tr("双击或按 → 打开")
    } else if is_arc {
        crate::i18n::tr("双击或按 → 打开 / 解压")
    } else if *state.local_mode.lock().unwrap() {
        crate::i18n::tr("可点「信息」「复制路径」「打开位置」")
    } else {
        crate::i18n::tr("Ctrl / Shift 可多选 · 右键可「解压所选…」")
    };
    crate::trf!("已选中：{name} · {hint}")
}

/// 有弹窗打开时，忽略从弹窗区域漏到后面列表的鼠标事件（输入框点选也会触发）。
pub(crate) fn modal_blocking(ui: &AppWindow) -> bool {
    ui.get_password_visible()
        || ui.get_info_visible()
        || ui.get_conflict_visible()
        || ui.get_vault_visible()
        || ui.get_about_visible()
        || ui.get_today_visible()
        || ui.get_delete_visible()
        || ui.get_test_visible()
}

/// 右侧列表单击：普通点击单选；Ctrl 切换单项；Shift 连选一段。
pub(crate) fn selection_click(
    ui: &AppWindow,
    state: &AppState,
    path: &str,
    ctrl: bool,
    shift: bool,
) {
    if modal_blocking(ui) {
        return;
    }
    let rows = visible_rows(state);
    let Some(idx) = rows.iter().position(|r| r.path == path) else {
        return;
    };
    let is_dir = rows[idx].is_dir;
    if shift {
        let anchor = state.sel_anchor.lock().unwrap().clone();
        let a = anchor
            .as_deref()
            .and_then(|p| rows.iter().position(|r| r.path == p));
        if a.is_none() {
            *state.sel_anchor.lock().unwrap() = Some(rows[idx].path.to_string());
        }
        let a = a.unwrap_or(idx);
        let (lo, hi) = if a <= idx { (a, idx) } else { (idx, a) };
        *state.multi_selected.lock().unwrap() =
            rows[lo..=hi].iter().map(|r| r.path.to_string()).collect();
    } else if ctrl {
        let mut multi = state.multi_selected.lock().unwrap();
        if let Some(pos) = multi.iter().position(|p| p == path) {
            multi.remove(pos);
        } else {
            multi.push(path.to_string());
        }
        *state.sel_anchor.lock().unwrap() = Some(path.to_string());
    } else {
        set_single_selected(state, path);
    }
    let multi = state.multi_selected.lock().unwrap().clone();
    let primary = if multi.iter().any(|p| p == path) {
        Some(path.to_string())
    } else {
        multi.last().cloned()
    };
    *state.selected.lock().unwrap() = primary.clone();
    ui.set_selected_path(primary.clone().unwrap_or_default().into());

    let local = *state.local_mode.lock().unwrap();
    let primary_path = primary.as_deref().unwrap_or("");
    let p = Path::new(primary_path);
    let is_arc = local && p.is_file() && is_archive_file(p);
    ui.set_can_extract((local && is_arc) || !local);
    sync_selection_visual(ui, state);
    let primary_is_dir = rows
        .iter()
        .find(|r| r.path == primary_path)
        .map(|r| r.is_dir)
        .unwrap_or(is_dir);
    if multi.is_empty() {
        ui.set_status_text(crate::i18n::tr("已取消选中").into());
    } else {
        ui.set_status_text(
            selection_status_text(state, primary_path, primary_is_dir, is_arc, multi.len()).into(),
        );
    }
    refresh_destination_menu(ui, state);
    if local || multi.len() != 1 || primary_is_dir {
        hide_preview(ui, state);
    } else if let Some(p) = primary.as_deref() {
        request_preview(ui, state, p);
    }
}

/// 进入文件夹/打开压缩包（双击、按 →/Enter 共用）。
pub(crate) fn open_entry(ui: &AppWindow, state: &AppState, raw: &str, is_dir: bool) {
    if *state.local_mode.lock().unwrap() {
        let p = PathBuf::from(raw);
        if is_dir && p.is_dir() {
            record_location(state);
            *state.local_dir.lock().unwrap() = Some(p.clone());
            expand_ancestors(&mut state.local_tree_expanded.lock().unwrap(), &p);
            *state.search.lock().unwrap() = String::new();
            clear_selected(state);
            ui.set_search_text("".into());
            refresh_local_view(ui, state);
        } else if !is_dir && is_archive_file(&p) {
            record_location(state);
            *state.password.lock().unwrap() = None;
            *state.auto_dest.lock().unwrap() = None;
            *state.name_encoding.lock().unwrap() = None;
            *state.archive.lock().unwrap() = Some(p.clone());
            open_archive(ui, state, p);
        } else if !is_dir && p.is_file() {
            // 本机普通文件：用系统默认程序打开
            match shell_open(&p) {
                Ok(()) => {
                    ui.set_status_text(
                        crate::trf!("已用默认程序打开：{}", redact::file_label(&p)).into(),
                    );
                }
                Err(e) => {
                    ui.set_status_text(crate::i18n::tr("打不开这个文件").into());
                    show_info(
                        ui,
                        crate::i18n::tr("打不开文件"),
                        &format!("{}\n\n{e}", p.display()),
                    );
                }
            }
        }
        return;
    }
    // 压缩包模式：文件解压到临时目录后用默认程序打开；文件夹进入浏览
    if !is_dir {
        let Some(archive) = state.archive.lock().unwrap().clone() else {
            return;
        };
        start_open_archive_entry(ui, state, archive, normalize_entry_name(raw));
        return;
    }
    if *state.current_dir.lock().unwrap() == raw {
        return;
    }
    record_location(state);
    *state.current_dir.lock().unwrap() = raw.to_string();
    *state.search.lock().unwrap() = String::new();
    clear_selected(state);
    ui.set_search_text("".into());
    refresh_view(ui, state);
}
