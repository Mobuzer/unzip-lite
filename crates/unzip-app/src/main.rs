#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, ModelRc, VecModel};

use i18n::set_english;
use unzip_core::formats::{self, ConflictChoice};
use unzip_core::redact;
use unzip_core::NameEncoding;

mod doc_thumb;
mod i18n;
mod single_instance;
mod unrar;
mod update;
mod vault;
#[cfg(windows)]
mod win_drag;
#[cfg(windows)]
mod win_drop;

mod app;
mod cli;
mod helpers;

use app::*;
use cli::*;
use helpers::*;

fn main() -> Result<(), slint::PlatformError> {
    let start_mode = parse_args();
    // 双击程序图标（无参数）时保持单实例：已有窗口就恢复到前台，不再开第二个窗口。
    let _single_instance = match &start_mode {
        StartMode::Normal => match single_instance::acquire() {
            single_instance::Acquire::Primary(guard) => Some(guard),
            single_instance::Acquire::AlreadyRunning => {
                single_instance::focus_existing();
                return Ok(());
            }
            single_instance::Acquire::Unavailable => None,
        },
        _ => None,
    };
    let english = detect_english();
    set_english(english);
    // 图形界面冒烟测试用：把实际生效的语言写入指定文件，便于自动断言安装语言优先级。
    if let Ok(report) = std::env::var("UNZIPLITE_SELFTEST_REPORT") {
        let _ = std::fs::write(report, format!("english={english}\n"));
    }
    let ui = AppWindow::new()?;
    ui.global::<Lang>().set_english(english);
    let state = AppState::new();
    cleanup_old_previews();
    ui.set_extract_subfolder(*state.extract_subfolder.lock().unwrap());
    ui.set_detail_view(*state.detail_view.lock().unwrap());
    ui.set_av_scan_enabled(*state.av_scan_enabled.lock().unwrap());
    refresh_destination_menu(&ui, &state);
    refresh_tabs(&ui, &state);
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_subfolder_toggled(move |v| {
            *state.extract_subfolder.lock().unwrap() = v;
            save_settings_file(&state);
            if let Some(ui) = ui_weak.upgrade() {
                refresh_destination_menu(&ui, &state);
            }
        });
    }
    // 「全部解压」下拉菜单：常用位置、同名文件默认处理、完成后打开文件夹
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_dest_action_requested(move |action| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let action = action.to_string();
            match action.as_str() {
                "policy-ask" | "policy-rename" | "policy-skip" | "policy-keepnewer" => {
                    let key = action.trim_start_matches("policy-");
                    *state.conflict_default.lock().unwrap() = key.to_string();
                    save_settings_file(&state);
                    refresh_destination_menu(&ui, &state);
                    let label = match key {
                        "rename" => crate::i18n::tr("自动保留两份"),
                        "skip" => crate::i18n::tr("自动跳过同名文件"),
                        "keepnewer" => crate::i18n::tr("保留较新文件"),
                        _ => crate::i18n::tr("每次询问"),
                    };
                    ui.set_status_text(crate::trf!("同名文件默认处理：{label}").into());
                }
                "toggle-autoopen" => {
                    let next = {
                        let mut guard = state.auto_open_folder.lock().unwrap();
                        *guard = !*guard;
                        *guard
                    };
                    save_settings_file(&state);
                    refresh_destination_menu(&ui, &state);
                    ui.set_status_text(
                        if next {
                            crate::i18n::tr("解压完成后会自动打开文件夹")
                        } else {
                            crate::i18n::tr("解压完成后不再自动打开文件夹")
                        }
                        .into(),
                    );
                }
                "pick" => {
                    let sub = *state.extract_subfolder.lock().unwrap();
                    choose_and_extract(&ui, &state, sub);
                }
                "desktop" | "downloads" | "documents" | "last" | "archive" => {
                    let Some(archive) = current_archive(&state) else {
                        return;
                    };
                    let Some(base) = resolve_dest_base(action.as_str(), &state, &archive) else {
                        ui.set_status_text(
                            crate::i18n::tr("这个位置现在不可用，请选择其他位置").into(),
                        );
                        refresh_destination_menu(&ui, &state);
                        return;
                    };
                    *state.last_extract_dir.lock().unwrap() = Some(base.clone());
                    save_settings_file(&state);
                    let sub = *state.extract_subfolder.lock().unwrap();
                    let dest = dest_with_subfolder(&base, &archive, sub);
                    start_extract(&ui, &state, archive, dest, None);
                }
                _ => {}
            }
        });
    }
    // 「解压到这里」下拉菜单：按当前设置 / 智能解压
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_here_action_requested(move |action| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let Some(path) = current_archive(&state) else {
                return;
            };
            match action.as_str() {
                "here-normal" => {
                    let dest = extract_here_dest(&path, ui.get_extract_subfolder());
                    start_extract(&ui, &state, path, dest, None);
                }
                "here-smart" => {
                    let entries = state.entries_all.lock().unwrap().clone();
                    let dest = smart_extract_here_dest(&path, &entries);
                    start_extract(&ui, &state, path, dest, None);
                }
                _ => {}
            }
        });
    }
    // 关闭压缩包内图片/文本轻预览
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_preview_close_requested(move || {
            if let Some(ui) = ui_weak.upgrade() {
                hide_preview(&ui, &state);
            }
        });
    }
    {
        let state = state.clone();
        ui.on_detail_view_toggled(move |v| {
            *state.detail_view.lock().unwrap() = v;
            save_settings_file(&state);
        });
    }
    // 帮助菜单：启用/关闭本机安全中心扫描入口（默认关闭，只在本机执行，不联网上传文件）
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_av_scan_toggle_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let next = {
                let mut guard = state.av_scan_enabled.lock().unwrap();
                *guard = !*guard;
                *guard
            };
            save_settings_file(&state);
            ui.set_av_scan_enabled(next);
            ui.set_status_text(
                if next {
                    crate::i18n::tr(
                        "已启用本机杀毒扫描：本机文件/文件夹右键菜单会显示「用安全中心扫描」",
                    )
                } else {
                    crate::i18n::tr("已关闭本机杀毒扫描入口")
                }
                .into(),
            );
        });
    }

    // 打开压缩包（文件选择框）
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_open_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let mut dlg = rfd::FileDialog::new()
                .set_title(crate::i18n::tr("选择压缩包"))
                .add_filter(
                    crate::i18n::tr("压缩包"),
                    &[
                        "zip", "z01", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz2", "tbz", "xz",
                        "txz", "zst", "tzst", "001",
                    ],
                );
            if let Some(dir) = state.last_open_dir.lock().unwrap().clone() {
                if dir.is_dir() {
                    dlg = dlg.set_directory(dir);
                }
            }
            if let Some(path) = dlg.pick_file() {
                record_location(&state);
                *state.password.lock().unwrap() = None;
                *state.auto_dest.lock().unwrap() = None;
                *state.archive.lock().unwrap() = Some(path.clone());
                open_archive(&ui, &state, path);
            }
        });
    }
    // 最近压缩包：包含「最近打开」和「今日新增」两个页签
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_today_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let recent_empty = recent_archive_rows(&state.recent_opened.lock().unwrap()).is_empty();
            let has_visible_today = {
                let hidden = state.hidden_today.lock().unwrap();
                collect_today_archives()
                    .iter()
                    .any(|(_, _, path, _)| !hidden.contains(&today_path_key(path)))
            };
            let tab = if recent_empty && has_visible_today {
                1
            } else {
                0
            };
            show_today_tab(&ui, &state, tab);
            ui.set_info_visible(false);
            ui.set_password_visible(false);
            ui.set_conflict_visible(false);
            ui.set_about_visible(false);
            ui.set_vault_visible(false);
            ui.set_vault_confirm_clear(false);
            ui.set_today_visible(true);
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_today_tab_requested(move |tab| {
            if let Some(ui) = ui_weak.upgrade() {
                show_today_tab(&ui, &state, tab);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_today_refresh_requested(move || {
            if let Some(ui) = ui_weak.upgrade() {
                show_today_tab(&ui, &state, ui.get_today_tab());
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_today_open_requested(move |path| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let p = PathBuf::from(path.as_str());
            ui.set_today_visible(false);
            if !p.is_file() {
                show_today_tab(&ui, &state, ui.get_today_tab());
                show_info(
                    &ui,
                    crate::i18n::tr("文件不存在"),
                    crate::i18n::tr(
                        "这个压缩包已经不在原来的位置了，请回到「最近压缩包」刷新后再试。",
                    ),
                );
                return;
            }
            record_location(&state);
            *state.password.lock().unwrap() = None;
            *state.auto_dest.lock().unwrap() = None;
            *state.archive.lock().unwrap() = Some(p.clone());
            open_archive(&ui, &state, p);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_today_open_folder_requested(move |path| {
            let Some(_ui) = ui_weak.upgrade() else { return };
            let p = PathBuf::from(path.as_str());
            if p.is_file() {
                reveal_in_explorer(&p);
            } else if let Some(parent) = p.parent() {
                open_folder_in_explorer(parent);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_today_closed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_today_ctx_open(false);
                ui.set_today_clear_armed(false);
                ui.set_today_visible(false);
            }
        });
    }
    // 最近压缩包右键菜单与「清空」按钮：只改记录/隐藏显示，不删除磁盘上的文件
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_today_remove_requested(move |path| {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_today_ctx_open(false);
            ui.set_today_clear_armed(false);
            let target = PathBuf::from(path.as_str());
            if ui.get_today_tab() == 0 {
                let mut list = state.recent_opened.lock().unwrap();
                let before = list.len();
                list.retain(|e| e.path != target);
                let removed = before != list.len();
                drop(list);
                if removed {
                    save_settings_file(&state);
                }
                refresh_recent_rows(&ui, &state);
                ui.set_status_text(
                    if removed {
                        crate::i18n::tr("已移除这条最近打开记录（不会删除压缩包文件）")
                    } else {
                        crate::i18n::tr("这条记录已经不存在")
                    }
                    .into(),
                );
            } else {
                let key = today_path_key(&target);
                let inserted = state.hidden_today.lock().unwrap().insert(key);
                if inserted {
                    save_settings_file(&state);
                }
                refresh_today_rows(&ui, &state);
                ui.set_status_text(
                    if inserted {
                        crate::i18n::tr("已从今日新增中隐藏（不会删除压缩包文件）")
                    } else {
                        crate::i18n::tr("这条记录已经不存在")
                    }
                    .into(),
                );
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_today_clear_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_today_ctx_open(false);
            ui.set_today_clear_armed(false);
            if ui.get_today_tab() == 0 {
                let had = {
                    let mut list = state.recent_opened.lock().unwrap();
                    let had = !list.is_empty();
                    list.clear();
                    had
                };
                if had {
                    save_settings_file(&state);
                }
                refresh_recent_rows(&ui, &state);
                ui.set_status_text(
                    if had {
                        crate::i18n::tr("已清空最近打开记录（不会删除压缩包文件）")
                    } else {
                        crate::i18n::tr("最近打开记录已经是空的")
                    }
                    .into(),
                );
            } else {
                // 「今日新增」清空：隐藏当前列表里的全部条目，文件本身不动
                let paths = collect_today_archives();
                let mut hidden = state.hidden_today.lock().unwrap();
                let mut added = 0usize;
                for (_, _, path, _) in &paths {
                    if hidden.insert(today_path_key(path)) {
                        added += 1;
                    }
                }
                drop(hidden);
                if added > 0 {
                    save_settings_file(&state);
                }
                refresh_today_rows(&ui, &state);
                ui.set_status_text(
                    if added > 0 {
                        crate::i18n::tr("已清空今日新增列表（不会删除压缩包文件）")
                    } else {
                        crate::i18n::tr("今日新增列表已经是空的")
                    }
                    .into(),
                );
            }
        });
    }
    // 全部解压
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_extract_requested(move |subfolder| {
            let Some(ui) = ui_weak.upgrade() else { return };
            choose_and_extract(&ui, &state, subfolder);
        });
    }
    // 取消解压
    {
        let state = state.clone();
        ui.on_cancel_requested(move || {
            state_cancel(&state).store(true, Ordering::Relaxed);
        });
    }
    // 密码弹窗确认 / 取消
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_password_confirmed(move |pw| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let pw = pw.to_string();
            let remember = ui.get_password_remember();
            confirm_password(&ui, &state, &pw, remember);
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_password_ime_lock(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if ui.get_password_visible() || ui.get_vault_visible() {
                set_window_ime(&ui, false);
            }
        });
        let ui_weak = ui.as_weak();
        ui.on_password_cancelled(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_password_visible(false);
            set_window_ime(&ui, true);
            // 批量解压时点取消：只跳过当前这个压缩包
            if let Some(tx) = state.batch_password_reply.lock().unwrap().take() {
                let _ = tx.send(None);
                return;
            }
            *state.password.lock().unwrap() = None;
            let pending = state.pending.lock().unwrap().take();
            if matches!(pending, Some(Pending::Open { .. })) {
                *state.archive.lock().unwrap() = None;
                *state.name_encoding.lock().unwrap() = None;
                *state.auto_dest.lock().unwrap() = None;
                restore_local_after_open_failure(&ui, &state);
            }
            if matches!(pending, Some(Pending::Test { .. })) {
                ui.set_status_text(crate::i18n::tr("已取消测试").into());
            } else {
                ui.set_status_text(crate::i18n::tr("已取消输入密码").into());
            }
        });
    }
    // 提示弹窗关闭
    // 删除到回收站确认弹窗
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_delete_confirmed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                confirm_pending_delete(&ui, &state);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_delete_cancelled(move || {
            if let Some(ui) = ui_weak.upgrade() {
                cancel_pending_delete(&ui, &state);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_info_closed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_info_visible(false);
                ui.set_info_open_folder_visible(false);
                ui.set_info_extra_visible(false);
                ui.set_info_extra_download_unrar(false);
                ui.set_info_tall(false);
            }
        });
    }
    // 提示弹窗附加按钮：加密 RAR 提示里一键打开「关于」并直接下载 UnRAR；更新提示里查看更新
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_info_extra(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let download_unrar = ui.get_info_extra_download_unrar();
            ui.set_info_visible(false);
            ui.set_info_extra_visible(false);
            ui.set_info_extra_download_unrar(false);
            open_about_dialog(&ui, &state);
            if download_unrar {
                start_unrar_download(&ui, &state);
            }
        });
    }
    // 首次启动提示：只解压不打包 + 早期版本请备份；勾选「不再提示」后写入设置
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_welcome_confirmed(move |dont_show| {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_welcome_visible(false);
            if dont_show {
                *state.welcome_seen.lock().unwrap() = true;
                save_settings_file(&state);
            }
        });
    }
    // 解压完成弹窗里的「打开文件夹」
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_info_open_folder(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let dir = state.info_folder.lock().unwrap().clone();
            if let Some(dir) = dir {
                open_folder_in_explorer(&dir);
                ui.set_info_visible(false);
                ui.set_info_open_folder_visible(false);
            }
        });
    }
    // 同名文件冲突弹窗：覆盖 / 跳过 / 保留两份 / 取消
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_conflict_choice(move |action, remember| {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_conflict_visible(false);
            let choice = match action.as_str() {
                "overwrite" => ConflictChoice::Overwrite,
                "skip" => ConflictChoice::Skip,
                "rename" => ConflictChoice::Rename,
                "keepnewer" => ConflictChoice::KeepNewer,
                _ => ConflictChoice::Cancel,
            };
            if remember && choice != ConflictChoice::Cancel {
                *state.conflict_remember.lock().unwrap() = Some(choice);
            }
            if let Some(tx) = state.conflict_reply.lock().unwrap().take() {
                let _ = tx.send(choice);
            }
        });
    }
    // 解压前风险提示：取消则丢弃挂起任务，继续则执行刚被拦下的单包或批量解压
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_risk_choice(move |proceed| {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_risk_visible(false);
            let action = state.pending_extract.lock().unwrap().take();
            if !proceed {
                if action.is_some() {
                    ui.set_status_text(crate::i18n::tr("已取消解压").into());
                }
                return;
            }
            match action {
                Some(PendingExtractAction::Single {
                    archive,
                    dest,
                    selected,
                }) => {
                    start_extract_now(&ui, &state, archive, dest, selected);
                }
                Some(PendingExtractAction::Batch(items)) => {
                    start_batch_extract_now(&ui, &state, items);
                }
                None => {}
            }
        });
    }
    // 密码库：打开弹窗、关闭、删除已保存的密码、复制密码、清空本次用过的密码
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_vault_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            refresh_vault_ui(&ui, &state);
            ui.set_vault_new_password("".into());
            ui.set_vault_confirm_clear(false);
            ui.set_info_visible(false);
            ui.set_password_visible(false);
            set_window_ime(&ui, true);
            ui.set_conflict_visible(false);
            ui.set_about_visible(false);
            ui.set_vault_visible(true);
            set_window_ime(&ui, false);
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_vault_add_manual(move |pw| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let pw = pw.to_string();
            if pw.is_empty() {
                ui.set_status_text(crate::i18n::tr("请输入要保存的密码").into());
                return;
            }
            let snapshot = {
                let mut list = state.saved_passwords.lock().unwrap();
                if list.iter().any(|e| e.password == pw) {
                    ui.set_status_text(crate::i18n::tr("这个密码已经在密码库里").into());
                    return;
                }
                list.push(vault::VaultEntry {
                    password: pw.clone(),
                    source: crate::i18n::tr("手动添加").to_string(),
                });
                list.clone()
            };
            match vault::save(&snapshot) {
                Ok(()) => {
                    refresh_vault_ui(&ui, &state);
                    ui.set_vault_new_password("".into());
                    ui.set_vault_confirm_clear(false);
                    ui.set_status_text(crate::i18n::tr("已添加到密码库").into());
                }
                Err(e) => {
                    state.saved_passwords.lock().unwrap().pop();
                    refresh_vault_ui(&ui, &state);
                    ui.set_status_text(crate::trf!("密码库保存失败：{e}").into());
                }
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_vault_closed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_vault_confirm_clear(false);
                ui.set_vault_visible(false);
                set_window_ime(&ui, true);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_vault_delete_saved(move |idx| {
            let Some(ui) = ui_weak.upgrade() else { return };
            if idx >= 0 {
                let snapshot = {
                    let mut list = state.saved_passwords.lock().unwrap();
                    if (idx as usize) < list.len() {
                        list.remove(idx as usize);
                    }
                    list.clone()
                };
                if let Err(e) = vault::save(&snapshot) {
                    println!(
                        "{}",
                        redact::log_line(&crate::trf!("密码库保存失败：{e}"), None)
                    );
                }
            }
            ui.set_vault_confirm_clear(false);
            refresh_vault_ui(&ui, &state);
        });
    }
    // 彻底清空已保存密码：先确认，确认后删除密码库文件并清空内存列表
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_vault_clear_saved(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            match vault::save(&[]) {
                Ok(()) => {
                    state.saved_passwords.lock().unwrap().clear();
                    ui.set_status_text(crate::i18n::tr("已清空密码库").into());
                }
                Err(e) => {
                    ui.set_status_text(crate::trf!("清空密码库失败：{e}").into());
                }
            }
            refresh_vault_ui(&ui, &state);
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_vault_clear_used(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            state.used_passwords.lock().unwrap().clear();
            ui.set_vault_confirm_clear(false);
            refresh_vault_ui(&ui, &state);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_vault_copy_password(move |pw| {
            let Some(ui) = ui_weak.upgrade() else { return };
            if copy_to_clipboard(pw.as_str()) {
                ui.set_status_text(crate::i18n::tr("已复制密码").into());
            } else {
                ui.set_status_text(crate::i18n::tr("复制密码失败").into());
            }
        });
    }
    // 进入文件夹 / 打开本机压缩包（左侧目录树或右侧行）
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_enter_folder(move |path| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let raw = path.to_string();
            if *state.local_mode.lock().unwrap() {
                let p = PathBuf::from(&raw);
                if p.is_dir() {
                    open_entry(&ui, &state, &raw, true);
                } else if is_archive_file(&p) {
                    open_entry(&ui, &state, &raw, false);
                }
                return;
            }
            open_entry(&ui, &state, &raw, true);
        });
    } // 点击路径栏中的某一段，直接跳到那一级
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_crumb_clicked(move |path| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let raw = path.to_string();
            record_location(&state);
            *state.search.lock().unwrap() = String::new();
            clear_selected(&state);
            ui.set_search_text("".into());
            if *state.local_mode.lock().unwrap() {
                let dir = if raw.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(&raw))
                };
                if let Some(d) = &dir {
                    expand_ancestors(&mut state.local_tree_expanded.lock().unwrap(), d);
                }
                *state.local_dir.lock().unwrap() = dir;
                refresh_local_view(&ui, &state);
            } else {
                *state.current_dir.lock().unwrap() = raw;
                refresh_view(&ui, &state);
            }
        });
    }
    // 左侧目录树：点箭头展开/折叠文件夹
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_toggle_tree(move |path| {
            let Some(ui) = ui_weak.upgrade() else { return };
            if !*state.local_mode.lock().unwrap() {
                return;
            }
            let p = PathBuf::from(path.to_string());
            {
                let mut expanded = state.local_tree_expanded.lock().unwrap();
                if !expanded.remove(&p) {
                    expanded.insert(p);
                }
            }
            refresh_local_view(&ui, &state);
        });
    }
    // 右侧列表：单击选中一行；Ctrl 切换单项，Shift 连选一段
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_select_row(move |path, ctrl, shift| {
            let Some(ui) = ui_weak.upgrade() else { return };
            selection_click(&ui, &state, path.as_str(), ctrl, shift);
        });
    }
    // 点击列表空白处：取消选中
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_clear_selection(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if modal_blocking(&ui) {
                return;
            }
            clear_selected(&state);
            refresh_action(&ui, &state);
        });
    } // 右侧列表：双击打开文件夹/压缩包
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_open_row(move |path, is_dir| {
            let Some(ui) = ui_weak.upgrade() else { return };
            if modal_blocking(&ui) {
                return;
            }
            open_entry(&ui, &state, path.as_str(), is_dir);
        });
    }
    // 从列表把文件拖到资源管理器：本机文件直接拖；压缩包内条目先解到临时目录再拖
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_row_drag_requested(move |path| {
            let Some(ui) = ui_weak.upgrade() else { return };
            if modal_blocking(&ui) {
                return;
            }
            #[cfg(windows)]
            handle_row_drag(&ui, &state, path.as_str());
            #[cfg(not(windows))]
            {
                let _ = (&ui, &state, path);
            }
        });
    }
    // 右键菜单：点中条目/空白处时组装并显示
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_ctx_menu_requested(move |path, is_dir, x, y| {
            let Some(ui) = ui_weak.upgrade() else { return };
            if modal_blocking(&ui) {
                return;
            }
            let raw = path.to_string();
            let local = *state.local_mode.lock().unwrap();
            let mut items: Vec<CtxItem> = Vec::new();
            if raw.is_empty() {
                *state.ctx_target.lock().unwrap() = None;
                items.push(ctx_row(crate::i18n::tr("刷新"), "refresh", true));
                let can_up = if local {
                    state.local_dir.lock().unwrap().is_some()
                } else {
                    true
                };
                items.push(ctx_row(crate::i18n::tr("返回上一级"), "go-up", can_up));
                items.push(ctx_row(
                    crate::i18n::tr("全选"),
                    "select-all",
                    !visible_rows(&state).is_empty(),
                ));
                items.push(ctx_sep());
                let has_target = current_target_path(&state).is_some();
                items.push(ctx_row(
                    crate::i18n::tr("打开位置"),
                    "open-location",
                    has_target,
                ));
                items.push(ctx_row(
                    crate::i18n::tr("复制路径"),
                    "copy-path",
                    has_target,
                ));
                items.push(ctx_sep());
                items.push(ctx_row(crate::i18n::tr("信息"), "info", true));
            } else {
                // 右键点在已选中的多选项上时保留多选；点在未选中项上时改为单选该项
                let already = state
                    .multi_selected
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|p| p == &raw);
                let p = PathBuf::from(&raw);
                let archive_here = local && p.is_file() && is_archive_file(&p);
                if !already {
                    set_single_selected(&state, &raw);
                    ui.set_selected_path(raw.clone().into());
                    ui.set_can_extract((local && archive_here) || !local);
                    sync_selection_visual(&ui, &state);
                }
                *state.ctx_target.lock().unwrap() = Some((raw.clone(), is_dir, false));
                let can_extract = current_archive(&state).is_some();
                let can_extract_selected =
                    !local && can_extract && !state.multi_selected.lock().unwrap().is_empty();
                let local_archives_selected = if local {
                    state
                        .multi_selected
                        .lock()
                        .unwrap()
                        .iter()
                        .filter(|s| {
                            let p = PathBuf::from(s.as_str());
                            p.is_file() && is_archive_file(&p)
                        })
                        .count()
                } else {
                    0
                };
                items.push(ctx_row(
                    crate::i18n::tr("打开"),
                    "open",
                    is_dir || archive_here,
                ));
                items.push(ctx_sep());
                if local_archives_selected >= 2 {
                    items.push(ctx_row(
                        crate::i18n::tr("批量解压所选…"),
                        "batch-extract",
                        true,
                    ));
                    items.push(ctx_row(crate::i18n::tr("批量测试所选"), "batch-test", true));
                }
                if !local {
                    items.push(ctx_row(
                        crate::i18n::tr("解压所选…"),
                        "extract-selected",
                        can_extract_selected,
                    ));
                }
                items.push(ctx_row(
                    crate::i18n::tr("解压到这里"),
                    "extract-here",
                    can_extract,
                ));
                items.push(ctx_row(
                    crate::i18n::tr("全部解压…"),
                    "extract-all",
                    can_extract,
                ));
                if local && archive_here && local_archives_selected <= 1 {
                    items.push(ctx_row(crate::i18n::tr("测试压缩包"), "test", true));
                }
                items.push(ctx_sep());
                items.push(ctx_row(crate::i18n::tr("复制文件"), "copy-files", true));
                items.push(ctx_row(crate::i18n::tr("复制路径"), "copy-path", true));
                if local {
                    items.push(ctx_row(crate::i18n::tr("打开位置"), "open-location", true));
                }
                items.push(ctx_row(crate::i18n::tr("信息"), "info", true));
                if local {
                    if *state.av_scan_enabled.lock().unwrap() {
                        items.push(ctx_row(crate::i18n::tr("用安全中心扫描"), "av-scan", true));
                    }
                    items.push(ctx_sep());
                    items.push(ctx_row(crate::i18n::tr("删除到回收站"), "delete", true));
                }
            }
            let n = items.len() as f32;
            ui.set_ctx_items(ModelRc::new(VecModel::from(items)));
            let h = 8.0 + n * 26.0;
            let ws = ui.window().size();
            let scale = ui.window().scale_factor().max(0.5);
            let nx = x.max(0.0).min(((ws.width as f32 / scale) - 196.0).max(0.0));
            let ny = y.max(0.0).min(((ws.height as f32 / scale) - h).max(0.0));
            ui.set_ctx_x(nx);
            ui.set_ctx_y(ny);
            ui.set_ctx_open(true);
        });
    }
    // 左侧目录树右键菜单：本机文件夹给“打开/打开位置/复制路径/刷新”，压缩包内文件夹给“打开/解压/刷新”
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_ctx_tree_menu_requested(move |path, x, y| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let raw = path.to_string();
            let local = *state.local_mode.lock().unwrap();
            *state.ctx_target.lock().unwrap() = Some((raw.clone(), true, true));
            let mut items: Vec<CtxItem> = Vec::new();
            items.push(ctx_row(crate::i18n::tr("打开"), "open", true));
            if !local {
                items.push(ctx_sep());
                items.push(ctx_row(crate::i18n::tr("解压到这里"), "extract-here", true));
                items.push(ctx_row(crate::i18n::tr("全部解压…"), "extract-all", true));
            }
            items.push(ctx_sep());
            if local {
                items.push(ctx_row(crate::i18n::tr("打开位置"), "open-location", true));
                items.push(ctx_row(crate::i18n::tr("复制路径"), "copy-path", true));
                if *state.av_scan_enabled.lock().unwrap() {
                    items.push(ctx_row(crate::i18n::tr("用安全中心扫描"), "av-scan", true));
                }
            }
            items.push(ctx_row(crate::i18n::tr("刷新"), "refresh", true));
            if local && Path::new(&raw).parent().is_some() {
                items.push(ctx_sep());
                items.push(ctx_row(crate::i18n::tr("删除到回收站"), "delete", true));
            }
            let n = items.len() as f32;
            ui.set_ctx_items(ModelRc::new(VecModel::from(items)));
            let h = 8.0 + n * 26.0;
            let ws = ui.window().size();
            let scale = ui.window().scale_factor().max(0.5);
            let nx = x.max(0.0).min(((ws.width as f32 / scale) - 196.0).max(0.0));
            let ny = y.max(0.0).min(((ws.height as f32 / scale) - h).max(0.0));
            ui.set_ctx_x(nx);
            ui.set_ctx_y(ny);
            ui.set_ctx_open(true);
        });
    }
    // 右键菜单动作：复用现有工具栏/菜单回调
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_ctx_action(move |action| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let tgt = state.ctx_target.lock().unwrap().clone();
            match action.as_str() {
                "open" => {
                    if let Some((p, is_dir, is_tree)) = tgt {
                        if is_tree {
                            open_entry(&ui, &state, &p, true);
                        } else {
                            open_entry(&ui, &state, &p, is_dir);
                        }
                    }
                }
                "extract-here" => ui.invoke_extract_here_requested(),
                "batch-extract" => choose_and_batch_extract(&ui, &state),
                "batch-test" => {
                    let archives = local_selected_archives(&state);
                    start_test_batch(&ui, &state, archives);
                }
                "extract-selected" => {
                    let sub = ui.get_extract_subfolder();
                    choose_and_extract_selected(&ui, &state, sub);
                }
                "extract-all" => {
                    let sub = ui.get_extract_subfolder();
                    ui.invoke_extract_requested(sub);
                }
                "test" => {
                    if let Some((p, is_dir, is_tree)) = tgt {
                        if !is_tree
                            && !is_dir
                            && *state.local_mode.lock().unwrap()
                            && is_archive_file(Path::new(&p))
                        {
                            start_test_archive(&ui, &state, PathBuf::from(p));
                        }
                    }
                }
                "copy-files" => copy_selected_files_action(&ui, &state),
                "av-scan" => {
                    if let Some((p, _, _)) = tgt {
                        let mut paths: Vec<PathBuf> = Vec::new();
                        let multi = state.multi_selected.lock().unwrap().clone();
                        if multi.iter().any(|m| m == &p) {
                            for m in multi {
                                let pb = PathBuf::from(m);
                                if !paths.contains(&pb) {
                                    paths.push(pb);
                                }
                            }
                        } else {
                            paths.push(PathBuf::from(p));
                        }
                        start_local_av_scan(&ui, &state, paths);
                    }
                }
                "delete" => {
                    if !*state.local_mode.lock().unwrap() {
                        return;
                    }
                    if let Some((p, _, is_tree)) = tgt {
                        if is_tree {
                            prompt_delete_local_paths(&ui, &state, vec![PathBuf::from(p)]);
                        } else {
                            let multi = state.multi_selected.lock().unwrap().clone();
                            let paths: Vec<PathBuf> = if multi.iter().any(|m| m == &p) {
                                multi.into_iter().map(PathBuf::from).collect()
                            } else {
                                vec![PathBuf::from(p)]
                            };
                            prompt_delete_local_paths(&ui, &state, paths);
                        }
                    }
                }
                "copy-path" => {
                    if let Some((p, _, true)) = tgt {
                        if copy_to_clipboard(&p) {
                            ui.set_status_text(crate::trf!("已复制路径：{p}").into());
                        } else {
                            ui.set_status_text(crate::i18n::tr("复制路径失败").into());
                        }
                    } else {
                        ui.invoke_copy_path_requested();
                    }
                }
                "open-location" => {
                    if let Some((p, _, true)) = tgt {
                        let _ = std::process::Command::new("explorer").arg(&p).spawn();
                    } else {
                        ui.invoke_open_location_requested();
                    }
                }
                "info" => ui.invoke_info_requested(),
                "refresh" => ui.invoke_refresh_requested(),
                "go-up" => ui.invoke_go_up(),
                "select-all" => select_all_action(&ui, &state),
                _ => {}
            }
        });
    }
    // 返回上一级
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_go_up(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            go_up_action(&ui, &state);
        });
    } // 搜索框输入变化
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_search_changed(move |text| {
            let Some(ui) = ui_weak.upgrade() else { return };
            *state.search.lock().unwrap() = text.to_string();
            clear_selected(&state);
            if *state.local_mode.lock().unwrap() {
                refresh_local_view(&ui, &state);
            } else {
                refresh_view(&ui, &state);
            }
        });
    }

    // 菜单：退出
    {
        ui.on_quit_requested(move || {
            std::process::exit(0);
        });
    }
    // 菜单：刷新当前目录/压缩包
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_refresh_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            refresh_action(&ui, &state);
        });
    }
    // 键盘导航：↑↓ 选择、→/Enter 打开、←/Backspace 上一级、F5 刷新、Esc 取消选中/退出搜索
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_nav_key(move |key| {
            let Some(ui) = ui_weak.upgrade() else { return };
            if modal_blocking(&ui) {
                return;
            }
            let key = key.to_string();
            match key.as_str() {
                "up" | "down" => {
                    let rows = visible_rows(&state);
                    if rows.is_empty() {
                        return;
                    }
                    let cur = state.selected.lock().unwrap().clone();
                    let cur_idx = cur.and_then(|s| rows.iter().position(|r| r.path == s));
                    let next = if key == "down" {
                        match cur_idx {
                            Some(i) => (i + 1).min(rows.len() - 1),
                            None => 0,
                        }
                    } else {
                        match cur_idx {
                            Some(i) => i.saturating_sub(1),
                            None => rows.len() - 1,
                        }
                    };
                    let row = &rows[next];
                    select_index(&ui, &state, row.path.as_str(), row.is_dir, next as i32);
                }
                "right" | "enter" => {
                    let rows = visible_rows(&state);
                    let cur = state.selected.lock().unwrap().clone();
                    let Some(row) = cur.and_then(|s| rows.into_iter().find(|r| r.path == s)) else {
                        return;
                    };
                    open_entry(&ui, &state, row.path.as_str(), row.is_dir);
                }
                "left" => {
                    // 搜索状态下，←/Backspace 先退出搜索，再按一次才返回上一级
                    if !state.search.lock().unwrap().trim().is_empty() {
                        *state.search.lock().unwrap() = String::new();
                        clear_selected(&state);
                        ui.set_search_text("".into());
                        refresh_action(&ui, &state);
                    } else {
                        go_up_action(&ui, &state);
                    }
                }
                "back" | "alt-left" => go_back_action(&ui, &state),
                "forward" | "alt-right" => go_forward_action(&ui, &state),
                "refresh" => refresh_action(&ui, &state),
                "select-all" => select_all_action(&ui, &state),
                "copy-files" => copy_selected_files_action(&ui, &state),
                "delete" => request_delete_selection(&ui, &state),
                "escape" => {
                    if !state.search.lock().unwrap().trim().is_empty() {
                        *state.search.lock().unwrap() = String::new();
                        ui.set_search_text("".into());
                    }
                    clear_selected(&state);
                    refresh_action(&ui, &state);
                }
                _ => {}
            }
        });
    }
    // 解压到当前文件夹（不弹选择框，直接解到压缩包所在的目录）
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_extract_here_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let Some(path) = current_archive(&state) else {
                return;
            };
            // 与“全部解压”保持一致：勾选“解压到单独的文件夹”时，就在压缩包旁边新建同名文件夹；
            // 取消勾选才直接把文件散放到压缩包所在目录。
            let dest = extract_here_dest(&path, ui.get_extract_subfolder());
            start_extract(&ui, &state, path, dest, None);
        });
    }
    // 工具栏「测试压缩包」：只校验完整性，不写出文件
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_test_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if *state.local_mode.lock().unwrap() {
                let archives = local_selected_archives(&state);
                if archives.len() >= 2 {
                    start_test_batch(&ui, &state, archives);
                    return;
                }
                if archives.len() == 1 && current_archive(&state).is_none() {
                    start_test_archive(&ui, &state, archives[0].clone());
                    return;
                }
            }
            let Some(path) = current_archive(&state) else {
                return;
            };
            start_test_archive(&ui, &state, path);
        });
    }
    // 测试弹窗右下角按钮：进行中是「取消」，结束后是「关闭」
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_test_dismiss_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if ui.get_test_busy() {
                state_cancel(&state).store(true, Ordering::Relaxed);
                ui.set_test_status(crate::i18n::tr("正在取消测试…").into());
                ui.set_status_text(crate::i18n::tr("正在取消测试…").into());
            } else {
                ui.set_test_visible(false);
            }
        });
    }
    // 列表表头点击排序：再次点击同一列切换升序/降序
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_sort_requested(move |key| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let key = key.to_string();
            let (new_key, new_desc) = {
                let mut k = state.sort_key.lock().unwrap();
                let mut d = state.sort_desc.lock().unwrap();
                if *k == key {
                    *d = !*d;
                } else {
                    *k = key;
                    *d = false;
                }
                (k.clone(), *d)
            };
            ui.set_sort_key(new_key.into());
            ui.set_sort_desc(new_desc);
            refresh_action(&ui, &state);
        });
    }
    // 工具栏「关闭压缩包」：回到本机浏览
    // 多标签页：点击标签切换、点击 × 关闭
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_tab_clicked(move |path| {
            let Some(ui) = ui_weak.upgrade() else { return };
            if modal_blocking(&ui) || ui.get_busy() {
                return;
            }
            let target = PathBuf::from(path.as_str());
            let current = state.archive.lock().unwrap().clone();
            if current
                .as_ref()
                .map(|c| same_tab_path(c, &target))
                .unwrap_or(false)
                && !*state.local_mode.lock().unwrap()
            {
                return;
            }
            switch_to_open_tab(&ui, &state, target);
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_tab_close_requested(move |path| {
            let Some(ui) = ui_weak.upgrade() else { return };
            if ui.get_busy() {
                return;
            }
            let target = PathBuf::from(path.as_str());
            close_tab_action(&ui, &state, &target);
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_close_archive_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            close_archive_action(&ui, &state);
        });
    }
    // 工具栏“复制路径”：把当前压缩包/选中项/当前文件夹路径复制到剪贴板
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_copy_path_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if let Some(p) = current_target_path(&state) {
                let s = p.to_string_lossy().into_owned();
                if copy_to_clipboard(&s) {
                    ui.set_status_text(crate::trf!("已复制路径：{s}").into());
                } else {
                    ui.set_status_text(crate::i18n::tr("复制路径失败").into());
                }
            } else {
                ui.set_status_text(crate::i18n::tr("没有可复制的路径").into());
            }
        });
    }
    // 工具栏“打开位置”：在资源管理器里打开所在文件夹并选中该文件
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_open_location_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if let Some(p) = current_target_path(&state) {
                if p.is_dir() {
                    let _ = std::process::Command::new("explorer").arg(&p).spawn();
                } else {
                    reveal_in_explorer(&p);
                }
            } else {
                ui.set_status_text(crate::i18n::tr("没有可打开的位置").into());
            }
        });
    }
    // 工具栏“信息”：显示压缩包或选中项的信息
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_info_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if let Some(path) = current_archive(&state) {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let mut msg = crate::trf!("名称：{name}\n位置：{}", path.display());
                if let Some((total, parts)) = z01_split_total_size(&path) {
                    msg.push_str(&crate::trf!(
                        "\n大小：{}（{parts} 个分卷合计）",
                        format_size(total)
                    ));
                } else if let Ok(md) = std::fs::metadata(&path) {
                    msg.push_str(&crate::trf!("\n大小：{}", format_size(md.len())));
                }
                let fmt = formats::detect_format(&path)
                    .map(|f| f.label())
                    .unwrap_or(crate::i18n::tr("未知"));
                msg.push_str(&crate::trf!("\n格式：{fmt}"));
                if !*state.local_mode.lock().unwrap() {
                    let entries = state.entries_all.lock().unwrap();
                    let files = entries.iter().filter(|e| !e.is_dir).count();
                    let dirs = archive_dir_count(&entries);
                    let enc = entries.iter().filter(|e| !e.is_dir && e.encrypted).count();
                    msg.push_str(&crate::trf!(
                        "\n文件：{} 个（{} 个加密）\n文件夹：{} 个",
                        files,
                        enc,
                        dirs
                    ));
                }
                show_info(&ui, crate::i18n::tr("压缩包信息"), &msg);
                return;
            }
            let sel = state.selected.lock().unwrap().clone();
            if let Some(sel) = sel {
                let p = PathBuf::from(&sel);
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| sel.clone());
                let kind = if p.is_dir() {
                    crate::i18n::tr("文件夹")
                } else if is_archive_file(&p) {
                    crate::i18n::tr("压缩包")
                } else {
                    crate::i18n::tr("文件")
                };
                let mut msg = crate::trf!("名称：{name}\n位置：{sel}\n类型：{kind}");
                if let Ok(md) = std::fs::metadata(&p) {
                    if !p.is_dir() {
                        msg.push_str(&crate::trf!("\n大小：{}", format_size(md.len())));
                    }
                }
                show_info(&ui, crate::i18n::tr("所选项目信息"), &msg);
                return;
            }
            open_about_dialog(&ui, &state);
        });
    }
    // ZIP 文件名编码手动切换：自动 → GBK → UTF-8 → 原始字节 → 自动
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_encoding_cycle_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if *state.local_mode.lock().unwrap() {
                return;
            }
            {
                let mut enc = state.name_encoding.lock().unwrap();
                *enc = match *enc {
                    None => Some(NameEncoding::Gbk),
                    Some(NameEncoding::Gbk) => Some(NameEncoding::Utf8),
                    Some(NameEncoding::Utf8) => Some(NameEncoding::Raw),
                    Some(NameEncoding::Raw) => None,
                };
            }
            refresh_encoding_label(&ui, &state);
            if let Some(archive) = state.archive.lock().unwrap().clone() {
                open_archive(&ui, &state, archive);
            }
        });
    }
    // 菜单：使用说明
    {
        let ui_weak = ui.as_weak();
        ui.on_help_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            show_info(
                &ui,
                crate::i18n::tr("UnzipLite 使用说明"),
                &format!(
                    "{}\n{}",
                    crate::i18n::tr("1. 启动后默认显示本机磁盘，单击选中、双击打开文件夹或压缩包；本机隐藏/系统文件默认不显示。\n\
                 2. 顶部路径栏的每一段都可以点击，直接跳到那一级；工具栏可「打开位置」「复制路径」。\n\
                 3. 双击压缩包后可浏览目录、搜索文件名，点「全部解压」选择保存位置，或点「解压到这里」直接解到压缩包旁边。\n\
                 4. 双击压缩包里的普通文件，会先解到临时目录再用系统默认程序打开；本机普通文件同样双击即可打开。\n\
                 5. 只想解压其中几个：列表里按住 Ctrl 点选多个，或按住 Shift 连选一段，右键选「解压所选…」；Ctrl+A 可全选。\n\
                 6. 默认解压到单独的文件夹；需要放在当前目录时取消勾选即可。解压完成弹窗可点「打开文件夹」。\n\
                 7. ZIP 文件名如果是中文乱码，可点击压缩包信息栏里的「文件名编码」按钮切换自动 / GBK / UTF-8 / 原始。\n\
                 8. 批量解压：在资源管理器里选中多个压缩包，右键「发送到」→「解压到单独文件夹 (UnzipLite)」；也可以在程序里选中多个压缩包后右键「批量解压所选…」。\n\
                 9. 加密 RAR：点右上角「帮助」→「关于 UnzipLite」→「下载 UnRAR」安装可选模块后即可解压；不安装时程序不会调用它。\n\
                 10. 密码库：工具栏点「密码库」可查看本次用过的密码（关闭程序后清空）和已保存的密码；密码框里可勾选「显示密码」「保存到密码库」。\n\
                 11. 拖出/复制文件：压缩包里的条目或本机列表里的文件可以直接拖到资源管理器；选中后按 Ctrl+C（或右键「复制文件」）可复制到剪贴板再粘贴。点击表头「文件名」「大小」可切换排序。本机列表里的文件或文件夹可按 Delete（或右键「删除到回收站」）移到回收站。\n\
                 12. 分卷压缩包：支持 .zip.001 / .7z.001 / .rar.001 / .tar.001 等连续分卷，也支持 .z01/.z02/.../.zip 分卷（打开最后的 .zip 或 .z01 都可以）；压缩包界面点「关闭压缩包」可返回本机浏览。\n\
                 13. 最近压缩包：工具栏点「最近压缩包」可查看最近打开的记录，以及今天新进入电脑的压缩包（桌面、下载、文档等），支持打开、所在位置和刷新。\n\
                 14. 测试压缩包：工具栏点「测试压缩包」（或右键本机选中的压缩包选「测试压缩包」）可检查压缩包是否损坏、密码是否正确，只校验不写出文件，支持取消；结果会显示剩余时间、压缩率和错误数。本机多选 2 个及以上压缩包时，可右键「批量测试所选」或直接点工具栏「测试压缩包」一次检查多个。"),
                    crate::i18n::tr("15. 快捷键：Ctrl+O 打开压缩包，F5 刷新当前列表或最近压缩包，Esc 关闭弹窗或取消选中；最近压缩包里右键记录可移除单条或清空全部记录，不会删除压缩包文件。")
                ),
            );
            ui.set_info_tall(true);
        });
    }
    // 菜单：关于 UnzipLite（含 UnRAR 可选模块与程序自身更新）
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_about_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            open_about_dialog(&ui, &state);
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_about_closed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_about_visible(false);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_about_download_unrar(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            start_unrar_download(&ui, &state);
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_about_check_app_update(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            trigger_update_check(&ui, &state, true);
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_about_app_action(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if state.update_busy.load(Ordering::SeqCst) {
                return;
            }
            let info = state.pending_update.lock().unwrap().clone();
            let Some(info) = info else {
                trigger_update_check(&ui, &state, true);
                return;
            };
            if !update::is_installed_build() {
                let writable = update::portable_dir_writable();
                match update::open_url(&info.release_url) {
                    Ok(()) => {
                        ui.set_about_app_status(crate::i18n::tr("已打开发布页").into());
                        ui.set_about_app_message(
                            if writable {
                                crate::i18n::tr(
                                    "当前为便携版，不会自动替换程序。请在发布页下载新的便携包，解压后覆盖旧文件；设置和密码库会保留。",
                                )
                            } else {
                                crate::i18n::tr(
                                    "当前便携版所在目录不可写入，无法就地替换。请在发布页下载新的便携包，解压到有写入权限的文件夹后使用；设置和密码库会保留。",
                                )
                            }
                            .into(),
                        );
                    }
                    Err(e) => {
                        ui.set_about_app_message(crate::trf!("无法打开发布页：{e}").into());
                    }
                }
                return;
            }
            if state.update_busy.swap(true, Ordering::SeqCst) {
                return;
            }
            ui.set_about_app_busy(true);
            ui.set_about_app_status(crate::i18n::tr("正在下载并校验安装包…").into());
            ui.set_about_app_message(
                crate::i18n::tr("正在下载新版本安装包并校验 SHA-256，请稍候…").into(),
            );
            ui.set_about_app_button(crate::i18n::tr("正在下载…").into());
            ui.set_status_text(crate::i18n::tr("正在下载程序更新…").into());
            let weak2 = ui.as_weak();
            let state2 = state.clone();
            std::thread::spawn(move || {
                let english = crate::i18n::is_english();
                let res = update::download_update(&info).and_then(|path| {
                    update::launch_installer(&path, english).map(|_| path)
                });
                match res {
                    Ok(_) => {
                        // 给安装程序一点启动时间，然后关闭当前程序，由安装程序原位升级。
                        std::thread::sleep(Duration::from_millis(700));
                        std::process::exit(0);
                    }
                    Err(e) => {
                        state2.update_busy.store(false, Ordering::SeqCst);
                        let _ = slint::invoke_from_event_loop(move || {
                            let Some(ui) = weak2.upgrade() else { return };
                            ui.set_about_app_busy(false);
                            ui.set_about_app_status(crate::i18n::tr("更新失败").into());
                            ui.set_about_app_message(crate::trf!("更新失败：{e}").into());
                            ui.set_about_app_button(crate::i18n::tr("立即更新").into());
                            ui.set_status_text(crate::i18n::tr("程序更新失败").into());
                        });
                    }
                }
            });
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_about_startup_check_toggled(move |v| {
            *state.update_check.lock().unwrap() = v;
            save_settings_file(&state);
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_status_text(
                    if v {
                        crate::i18n::tr("已开启启动时自动检查更新")
                    } else {
                        crate::i18n::tr("已关闭启动时自动检查更新")
                    }
                    .into(),
                );
            }
        });
    }

    // 启动默认进入本机磁盘浏览（此电脑：C盘、D盘…）
    ui.set_sort_key("name".into());
    ui.set_sort_desc(false);
    ui.set_welcome_version(format!("v{}", env!("CARGO_PKG_VERSION")).into());
    ui.set_welcome_dont_show(true);
    if !*state.welcome_seen.lock().unwrap() {
        ui.set_welcome_visible(true);
    }
    refresh_local_view(&ui, &state);

    ui.show()?;

    // 恢复上次窗口位置和大小（宽度/高度按逻辑像素保存，乘以当前 DPI 缩放得到物理像素）；
    // 首次启动没有记录时按主屏可用区域居中，并采用更合适的大屏默认尺寸。
    // 先等首帧创建完成、拿到窗口真实 DPI 后再设置位置和大小，避免高 DPI 下内容被裁切。
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        slint::Timer::single_shot(Duration::from_millis(120), move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let scale = win_drop::window_scale_factor(ui.window())
                .unwrap_or_else(|| ui.window().scale_factor())
                .max(0.5);
            let (x, y, w, h) = if let Some(g) = *state.window_geometry.lock().unwrap() {
                let phys_w = (g.w as f32 * scale).round().max(640.0) as u32;
                let phys_h = (g.h as f32 * scale).round().max(480.0) as u32;
                win_drop::clamp_window_rect(g.x, g.y, phys_w, phys_h)
            } else {
                let want_w = (1180.0 * scale).round().max(640.0) as u32;
                let want_h = (800.0 * scale).round().max(480.0) as u32;
                win_drop::centered_window_rect(want_w, want_h)
            };
            ui.window().set_size(slint::PhysicalSize::new(w, h));
            ui.window().set_position(slint::PhysicalPosition::new(x, y));
        });
    }

    // 启动后延迟检查程序更新（可在「关于」里关闭）；只提示，不自动下载/安装。
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if !*state.update_check.lock().unwrap() {
                return;
            }
            trigger_update_check(&ui, &state, false);
        });
    }

    // 定时记住窗口位置和大小（窗口被最小化/尺寸异常时跳过）
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(700),
            move || {
                let Some(ui) = ui_weak.upgrade() else { return };
                let pos = ui.window().position();
                let sz = ui.window().size();
                let scale = win_drop::window_scale_factor(ui.window())
                    .unwrap_or_else(|| ui.window().scale_factor())
                    .max(0.5);
                if sz.width < 520
                    || sz.height < 380
                    || sz.width > 10000
                    || sz.height > 10000
                    || pos.x < -10000
                    || pos.y < -10000
                {
                    return;
                }
                let geom = WindowGeometry {
                    x: pos.x,
                    y: pos.y,
                    // 记逻辑尺寸，换到不同 DPI 缩放的显示器或重启后保持同样的界面大小
                    w: ((sz.width as f32 / scale).round() as u32).max(520),
                    h: ((sz.height as f32 / scale).round() as u32).max(380),
                };
                let mut guard = state.window_geometry.lock().unwrap();
                if *guard != Some(geom) {
                    *guard = Some(geom);
                    drop(guard);
                    save_settings_file(&state);
                }
            },
        );
        std::mem::forget(timer);
    }

    // ---------- 系统文件拖放（Win32 WM_DROPFILES） ----------
    // Slint 1.19 的 winit 后端不处理资源管理器的文件拖放，这里对 HWND 安装 WM_DROPFILES 钩子。
    let (drop_tx, drop_rx): (mpsc::Sender<Vec<String>>, Receiver<Vec<String>>) = mpsc::channel();
    let (nav_tx, nav_rx): (mpsc::Sender<String>, Receiver<String>) = mpsc::channel();
    #[cfg(windows)]
    {
        let ui_weak = ui.as_weak();
        let install_tx = drop_tx.clone();
        win_drop::set_nav_channel(nav_tx);
        slint::Timer::single_shot(Duration::from_millis(150), move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            match win_drop::hwnd_of(ui.window()) {
                Some(hwnd) => {
                    win_drop::install(hwnd, install_tx);
                    win_drop::set_window_icon(hwnd);
                    println!("{}", crate::i18n::tr("[UnzipLite] 拖放钩子已安装"));
                    // 自测：通过环境变量模拟一次资源管理器拖放；多个路径用 | 分隔
                    if let Ok(raw) = std::env::var("UNZIPLITE_SELFTEST_DROP") {
                        let items: Vec<String> = raw
                            .split('|')
                            .filter(|s| !s.trim().is_empty())
                            .map(|s| s.to_string())
                            .collect();
                        if items.len() > 1 {
                            win_drop::simulate_drop_many(hwnd, &items);
                        } else if let Some(first) = items.first() {
                            win_drop::simulate_drop(hwnd, first);
                        }
                    }
                }
                None => println!(
                    "{}",
                    crate::i18n::tr("[UnzipLite] 未取得 HWND，拖放钩子未安装")
                ),
            }
        });
    }

    // 定时轮询拖放通道 → 打开压缩包
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(80),
            move || {
                while let Ok(paths) = drop_rx.try_recv() {
                    let files: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
                    let file_set: HashSet<PathBuf> = files.iter().cloned().collect();
                    let archives: Vec<PathBuf> = files
                        .iter()
                        .filter(|p| p.is_file() && is_archive_file(p))
                        .filter(|p| {
                            // 同时拖入同名分卷 .z01 和 .zip 时只保留主压缩包，避免当成两个包重复解压。
                            let ext = p
                                .extension()
                                .and_then(|e| e.to_str())
                                .map(|e| e.to_ascii_lowercase())
                                .unwrap_or_default();
                            if ext == "z01" {
                                if let (Some(parent), Some(stem)) = (p.parent(), p.file_stem()) {
                                    let main =
                                        parent.join(format!("{}.zip", stem.to_string_lossy()));
                                    if file_set.contains(&main) {
                                        return false;
                                    }
                                }
                            }
                            true
                        })
                        .cloned()
                        .collect();
                    if archives.len() >= 2 {
                        if let Some(ui) = ui_weak.upgrade() {
                            println!(
                                "{}",
                                redact::log_line(
                                    crate::i18n::tr("收到批量拖放压缩包"),
                                    Some(&archives[0])
                                )
                            );
                            choose_and_batch_extract_paths(
                                &ui,
                                &state,
                                archives,
                                crate::i18n::tr("拖入的文件里没有可解压的压缩包"),
                            );
                        }
                        continue;
                    }
                    if let Some(first) = paths.first() {
                        let path = PathBuf::from(first);
                        println!(
                            "{}",
                            redact::log_line(crate::i18n::tr("收到拖放文件"), Some(&path))
                        );
                        if let Some(ui) = ui_weak.upgrade() {
                            record_location(&state);
                            *state.password.lock().unwrap() = None;
                            *state.auto_dest.lock().unwrap() = None;
                            *state.archive.lock().unwrap() = Some(path.clone());
                            open_archive(&ui, &state, path);
                        }
                    }
                }
                while let Ok(dir) = nav_rx.try_recv() {
                    if let Some(ui) = ui_weak.upgrade() {
                        match dir.as_str() {
                            "back" => go_back_action(&ui, &state),
                            "forward" => go_forward_action(&ui, &state),
                            _ => {}
                        }
                    }
                }
            },
        );
        // 定时器需要一直存活到程序退出
        std::mem::forget(timer);
    }

    // ---------- 命令行 / 右键菜单启动 ----------
    match start_mode {
        StartMode::Normal => {}
        StartMode::Open { archive } => {
            let ui_weak = ui.as_weak();
            let state = state.clone();
            slint::Timer::single_shot(Duration::from_millis(200), move || {
                let Some(ui) = ui_weak.upgrade() else { return };
                *state.password.lock().unwrap() = None;
                *state.auto_dest.lock().unwrap() = None;
                *state.archive.lock().unwrap() = Some(archive.clone());
                open_archive(&ui, &state, archive);
            });
        }
        StartMode::AutoExtract { archive, dest } => {
            let ui_weak = ui.as_weak();
            let state = state.clone();
            slint::Timer::single_shot(Duration::from_millis(250), move || {
                let Some(ui) = ui_weak.upgrade() else { return };
                *state.password.lock().unwrap() = None;
                *state.archive.lock().unwrap() = Some(archive.clone());
                *state.auto_dest.lock().unwrap() = Some(dest);
                open_archive(&ui, &state, archive);
            });
        }
        StartMode::BatchExtract { items } => {
            let ui_weak = ui.as_weak();
            let state = state.clone();
            slint::Timer::single_shot(Duration::from_millis(300), move || {
                let Some(ui) = ui_weak.upgrade() else { return };
                start_batch_extract(&ui, &state, items);
            });
        }
    }

    // ---------- 自动化自测入口（仅环境变量开启时生效） ----------
    // 打开并自动解压到指定目录（用于验证密码弹窗流程）
    if let (Ok(open), Ok(dest_dir)) = (
        std::env::var("UNZIPLITE_SELFTEST_OPEN"),
        std::env::var("UNZIPLITE_SELFTEST_DEST_DIR"),
    ) {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        slint::Timer::single_shot(Duration::from_millis(400), move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let path = PathBuf::from(open);
            *state.password.lock().unwrap() = None;
            *state.archive.lock().unwrap() = Some(path.clone());
            open_archive(&ui, &state, path);
            selftest_poll_extract_start(ui_weak.clone(), state.clone(), dest_dir.clone(), 0);
        });
    }

    // 性能自测：5000 条目列表
    if std::env::var("UNZIPLITE_PERF_TEST").is_ok() {
        let ui_weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(600), move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let mut rows = Vec::with_capacity(5000);
            for i in 0..5000 {
                rows.push(EntryRow {
                    name: crate::trf!(
                        "测试目录_{:02}/很长的中文文件名_测试文件_{:05}.bin",
                        i % 20,
                        i
                    )
                    .into(),
                    size_text: format_size((i as u64 + 1) * 1024).into(),
                    note: if i % 97 == 0 {
                        crate::i18n::tr("已加密").into()
                    } else {
                        "".into()
                    },
                    encrypted: i % 97 == 0,
                    path: crate::trf!(
                        "测试目录_{:02}/很长的中文文件名_测试文件_{:05}.bin",
                        i % 20,
                        i
                    )
                    .into(),
                    is_dir: false,
                    clickable: false,
                    selected: false,
                    packed_text: format_size((i as u64 + 1) * 512).into(),
                    modified_text: "2026-12-29 12:00".into(),
                    crc_text: format!("{:08X}", (i as u32).wrapping_mul(2654435761)).into(),
                    method_text: "Deflate".into(),
                    encrypted_text: if i % 97 == 0 {
                        crate::i18n::tr("是").into()
                    } else {
                        crate::i18n::tr("否").into()
                    },
                    note_detail: "".into(),
                });
            }
            let t0 = Instant::now();
            ui.set_entries(ModelRc::new(VecModel::from(rows)));
            ui.set_archive_name(crate::i18n::tr("性能测试_5000个条目.zip").into());
            ui.set_archive_meta(crate::i18n::tr("5000 个条目（性能预测试数据）").into());
            ui.set_has_archive(true);
            ui.set_status_text(crate::i18n::tr("5000 条目列表性能测试：设置模型完成").into());
            println!("PERF: set_entries(5000) = {:?}", t0.elapsed());
            slint::Timer::single_shot(Duration::from_millis(2500), move || {
                println!("{}", crate::i18n::tr("PERF: 列表渲染 2.5 秒无崩溃，退出"));
                std::process::exit(0);
            });
        });
    }

    // 自测：指定毫秒后正常退出（让控制台输出完整刷新）
    if let Ok(ms) = std::env::var("UNZIPLITE_SELFTEST_EXIT_MS") {
        if let Ok(ms) = ms.parse::<u64>() {
            slint::Timer::single_shot(Duration::from_millis(ms), move || {
                println!("{}", crate::i18n::tr("[UnzipLite] 自测结束，退出"));
                std::process::exit(0);
            });
        }
    }

    let result = ui.run();
    if let Some(p) = state.preview_temp_file.lock().unwrap().take() {
        if p.starts_with(preview_root()) {
            let _ = std::fs::remove_file(&p);
        }
    }
    result
}

/// 自测入口：等后台读完压缩包列表后立即开始解压（兼容 TAR.BZ2 等列目录较慢的格式）。
fn selftest_poll_extract_start(
    ui_weak: slint::Weak<AppWindow>,
    state: AppState,
    dest_dir: String,
    attempts: u32,
) {
    let Some(ui) = ui_weak.upgrade() else {
        return;
    };
    if !ui.get_busy() && !ui.get_password_visible() && !ui.get_info_visible() {
        let archive = state.archive.lock().unwrap().clone();
        let ready = archive.is_some() && !state.entries_all.lock().unwrap().is_empty();
        if ready {
            let archive = archive.unwrap();
            let stem = archive_stem(&archive);
            let dest = PathBuf::from(&dest_dir).join(stem);
            start_extract(&ui, &state, archive, dest, None);
            return;
        }
    }
    if attempts >= 1200 {
        return;
    }
    let weak = ui_weak.clone();
    let state = state.clone();
    slint::Timer::single_shot(Duration::from_millis(50), move || {
        selftest_poll_extract_start(weak, state, dest_dir, attempts + 1);
    });
}

#[cfg(test)]
mod tests;
