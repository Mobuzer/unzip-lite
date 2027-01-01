use super::*;

/// 清空所有选中状态（主选中项、多选集合、连选起点）。
pub(crate) fn clear_selected(state: &AppState) {
    *state.selected.lock().unwrap() = None;
    state.multi_selected.lock().unwrap().clear();
    *state.sel_anchor.lock().unwrap() = None;
}

/// 弹出“移到回收站”确认弹窗（只接受本机可删除的具体文件/文件夹）。
pub(crate) fn prompt_delete_local_paths(ui: &AppWindow, state: &AppState, paths: Vec<PathBuf>) {
    let mut targets: Vec<PathBuf> = Vec::new();
    for p in paths {
        if !is_deletable_local_path(&p) {
            continue;
        }
        if !targets.iter().any(|q| q == &p) {
            targets.push(p);
        }
    }
    if targets.is_empty() {
        ui.set_status_text(crate::i18n::tr("没有可删除的项目").into());
        return;
    }
    let total = targets.len();
    let entries: Vec<String> = targets
        .iter()
        .map(|p| {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string());
            let kind = if p.is_dir() {
                crate::i18n::tr("文件夹")
            } else {
                crate::i18n::tr("文件")
            };
            format!("· {name}（{kind}）")
        })
        .collect();
    let mut shown: Vec<String> = entries.iter().take(4).cloned().collect();
    if total > 4 {
        shown.push(crate::trf!("… 等共 {total} 项"));
    }
    let message = crate::trf!(
        "以下 {total} 个项目将移到回收站，之后可以从回收站还原：\n\n{}",
        shown.join("\n")
    );
    *state.pending_delete.lock().unwrap() = targets;
    ui.set_delete_message(message.into());
    ui.set_delete_visible(true);
}

/// Delete 键：删除当前本机列表选中的条目；压缩包内条目和磁盘根目录不处理。
pub(crate) fn request_delete_selection(ui: &AppWindow, state: &AppState) {
    if modal_blocking(ui) {
        return;
    }
    if !*state.local_mode.lock().unwrap() {
        if state.selected.lock().unwrap().is_some() {
            ui.set_status_text(crate::i18n::tr("压缩包里的内容不能直接删除").into());
        }
        return;
    }
    if state.local_dir.lock().unwrap().is_none() {
        if state.selected.lock().unwrap().is_some() {
            ui.set_status_text(crate::i18n::tr("不能删除磁盘").into());
        }
        return;
    }
    let targets: Vec<String> = {
        let multi = state.multi_selected.lock().unwrap().clone();
        if !multi.is_empty() {
            multi
        } else {
            state.selected.lock().unwrap().clone().into_iter().collect()
        }
    };
    if targets.is_empty() {
        return;
    }
    prompt_delete_local_paths(ui, state, targets.into_iter().map(PathBuf::from).collect());
}

/// 取消删除确认。
pub(crate) fn cancel_pending_delete(ui: &AppWindow, state: &AppState) {
    state.pending_delete.lock().unwrap().clear();
    ui.set_delete_visible(false);
    ui.set_delete_message("".into());
}

/// 确认删除：调用系统回收站接口；失败时不改用永久删除，只提示错误。
pub(crate) fn confirm_pending_delete(ui: &AppWindow, state: &AppState) {
    let targets = std::mem::take(&mut *state.pending_delete.lock().unwrap());
    ui.set_delete_visible(false);
    ui.set_delete_message("".into());
    if targets.is_empty() {
        return;
    }
    let total = targets.len();
    match recycle_paths(&targets) {
        Ok(()) => {
            let mut moved_up = false;
            {
                let mut cur = state.local_dir.lock().unwrap();
                if let Some(c) = cur.clone() {
                    if let Some(hit) = targets.iter().find(|p| c == **p || c.starts_with(p)) {
                        *cur = hit.parent().map(|x| x.to_path_buf());
                        moved_up = true;
                    }
                }
            }
            if moved_up {
                *state.search.lock().unwrap() = String::new();
                ui.set_search_text("".into());
            }
            {
                let mut expanded = state.local_tree_expanded.lock().unwrap();
                expanded.retain(|e| !targets.iter().any(|p| e == p || e.starts_with(p)));
            }
            clear_selected(state);
            ui.set_selected_path("".into());
            refresh_local_view(ui, state);
            ui.set_status_text(crate::trf!("已移到回收站：{total} 项").into());
        }
        Err(e) => {
            show_info(
                ui,
                crate::i18n::tr("移到回收站失败"),
                &crate::trf!(
                    "没有删除任何内容：{e}。\n如果这个位置不支持回收站，请在资源管理器中手动处理。"
                ),
            );
        }
    }
}

/// 单选：把某个条目设为唯一选中项。
pub(crate) fn set_single_selected(state: &AppState, path: &str) {
    *state.selected.lock().unwrap() = Some(path.to_string());
    *state.multi_selected.lock().unwrap() = vec![path.to_string()];
    *state.sel_anchor.lock().unwrap() = Some(path.to_string());
}

/// 全选当前列表里显示的条目（Ctrl+A 或右键「全选」）。
pub(crate) fn select_all_action(ui: &AppWindow, state: &AppState) {
    let rows = visible_rows(state);
    if rows.is_empty() {
        return;
    }
    let local = *state.local_mode.lock().unwrap();
    // 本机模式优先把选中的压缩包作为主选中项，方便直接点「全部解压」或「解压到这里」。
    let primary_idx = rows
        .iter()
        .position(|r| {
            let p = Path::new(r.path.as_str());
            if local {
                !r.is_dir && p.is_file() && is_archive_file(p)
            } else {
                !r.is_dir
            }
        })
        .unwrap_or(0);
    let primary = rows[primary_idx].clone();
    let paths: Vec<String> = rows.iter().map(|r| r.path.to_string()).collect();
    let count = paths.len();
    *state.multi_selected.lock().unwrap() = paths;
    *state.selected.lock().unwrap() = Some(primary.path.to_string());
    *state.sel_anchor.lock().unwrap() = Some(primary.path.to_string());
    ui.set_selected_path(primary.path.clone());
    let is_arc = local && {
        let p = Path::new(primary.path.as_str());
        p.is_file() && is_archive_file(p)
    };
    ui.set_can_extract((local && is_arc) || !local);
    sync_selection_visual(ui, state);
    ui.set_status_text(
        selection_status_text(state, primary.path.as_str(), primary.is_dir, is_arc, count).into(),
    );
}

/// 在已显示的列表模型上原地更新选中高亮，不重建列表、不丢滚动位置。
pub(crate) fn sync_selection_visual(ui: &AppWindow, state: &AppState) {
    let multi = state.multi_selected.lock().unwrap().clone();
    let model = ui.get_entries();
    if let Some(vec) = model.as_any().downcast_ref::<VecModel<EntryRow>>() {
        for i in 0..vec.row_count() {
            if let Some(mut row) = vec.row_data(i) {
                let want = multi.iter().any(|p| p == row.path.as_str());
                if row.selected != want {
                    row.selected = want;
                    vec.set_row_data(i, row);
                }
            }
        }
    }
}

/// 把右侧列表选中的条目路径换算成压缩包条目序号（选中文件夹时自动包含其下全部内容）。
pub(crate) fn entry_indices_for_selection(
    entries: &[formats::EntryInfo],
    selected: &[String],
) -> Vec<usize> {
    let mut indices: Vec<usize> = entries
        .iter()
        .filter(|e| {
            let name = normalize_entry_name(&e.name);
            selected.iter().any(|p| {
                let p = p.trim_matches('/');
                !p.is_empty()
                    && (name == p
                        || name
                            .strip_prefix(p)
                            .map(|rest| rest.starts_with('/'))
                            .unwrap_or(false))
            })
        })
        .map(|e| e.index)
        .collect();
    indices.sort_unstable();
    indices.dedup();
    indices
}

/// 本机磁盘浏览模式下的界面刷新：左侧盘符列表 + 右侧当前目录内容。
pub(crate) fn refresh_local_view(ui: &AppWindow, state: &AppState) {
    hide_preview(ui, state);
    refresh_destination_menu(ui, state);
    let dir = state.local_dir.lock().unwrap().clone();
    let query = state.search.lock().unwrap().trim().to_string();
    let expanded = state.local_tree_expanded.lock().unwrap().clone();
    let sel = state.selected.lock().unwrap().clone();
    let multi = state.multi_selected.lock().unwrap().clone();
    ui.set_selected_path(sel.clone().unwrap_or_default().into());
    ui.set_selected_index(-1);
    let tree = local_tree_rows(dir.as_deref(), &expanded);
    let crumb = local_breadcrumb(dir.as_deref());
    ui.set_tree(ModelRc::new(VecModel::from(tree)));
    ui.set_crumbs(ModelRc::new(VecModel::from(local_crumbs(dir.as_deref()))));
    ui.set_breadcrumb(crumb.clone().into());
    ui.set_can_go_up(dir.is_some());
    ui.set_has_archive(false);
    let can_extract = sel
        .as_deref()
        .map(|s| {
            let p = Path::new(s);
            p.is_file() && is_archive_file(p)
        })
        .unwrap_or(false);
    ui.set_can_extract(can_extract);

    let mut rows = local_rows(dir.as_deref());
    sort_rows_with_state(&mut rows, state);
    for r in &mut rows {
        r.selected = multi.iter().any(|p| p == r.path.as_str());
    }
    if !query.is_empty() {
        let q = query.to_lowercase();
        rows.retain(|r| r.name.trim_end_matches('/').to_lowercase().contains(&q));
        let count = rows.len();
        ui.set_empty_text(crate::i18n::tr("没有找到匹配的文件").into());
        ui.set_entries(ModelRc::new(VecModel::from(rows)));
        ui.set_status_text(crate::trf!("搜索「{query}」：找到 {count} 项").into());
    } else {
        let count = rows.len();
        ui.set_empty_text(crate::i18n::tr("这个文件夹是空的").into());
        ui.set_entries(ModelRc::new(VecModel::from(rows)));
        ui.set_status_text(
            crate::trf!("{crumb}：{count} 项 · 单击选中，双击打开 · ↑↓ 选择 → 打开 ← 返回").into(),
        );
    }
}

/// 按当前文件夹/搜索词刷新目录树、面包屑和文件列表。
pub(crate) fn refresh_view(ui: &AppWindow, state: &AppState) {
    hide_preview(ui, state);
    refresh_destination_menu(ui, state);
    let entries = state.entries_all.lock().unwrap().clone();
    let dir = state.current_dir.lock().unwrap().clone();
    let query = state.search.lock().unwrap().trim().to_string();
    let sel = state.selected.lock().unwrap().clone();
    let multi = state.multi_selected.lock().unwrap().clone();
    ui.set_selected_path(sel.clone().unwrap_or_default().into());
    ui.set_selected_index(-1);

    ui.set_tree(ModelRc::new(VecModel::from(build_tree_rows(
        &entries, &dir,
    ))));
    ui.set_crumbs(ModelRc::new(VecModel::from(archive_crumbs(&dir))));
    ui.set_breadcrumb(breadcrumb_for(&dir).into());
    ui.set_can_go_up(!dir.is_empty());
    ui.set_can_extract(true);

    let mut rows = if query.is_empty() {
        rows_for_dir(&entries, &dir)
    } else {
        rows_for_search(&entries, &query)
    };
    sort_rows_with_state(&mut rows, state);
    for r in &mut rows {
        r.selected = multi.iter().any(|p| p == r.path.as_str());
    }
    if query.is_empty() {
        let count = rows.len();
        ui.set_empty_text(crate::i18n::tr("这个文件夹是空的").into());
        ui.set_entries(ModelRc::new(VecModel::from(rows)));
        ui.set_status_text(
            crate::trf!(
                "{}：{count} 项 · 单击选中，双击打开 · ↑↓ 选择 → 打开 ← 返回",
                breadcrumb_for(&dir)
            )
            .into(),
        );
    } else {
        let count = rows.len();
        ui.set_empty_text(crate::i18n::tr("没有找到匹配的文件").into());
        ui.set_entries(ModelRc::new(VecModel::from(rows)));
        ui.set_status_text(crate::trf!("搜索「{query}」：找到 {count} 项").into());
    }
}
