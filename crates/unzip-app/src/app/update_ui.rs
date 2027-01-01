use super::*;

/// 刷新「关于」窗口里的程序更新状态与提示。
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AboutUpdateView {
    pub(crate) status: String,
    pub(crate) message: String,
    pub(crate) button: String,
}

/// 构造「关于」窗口里“发现新版本”时的状态、说明和按钮文案。
pub(crate) fn about_pending_update_view(
    info: &update::UpdateInfo,
    installed: bool,
    portable_writable: bool,
) -> AboutUpdateView {
    let status = crate::trf!(
        "发现新版本 {}（当前 {}）",
        info.version,
        update::CURRENT_VERSION
    );
    let mut msg = update::notes_summary(info, crate::i18n::is_english());
    if !msg.is_empty() {
        msg.push_str("\n\n");
    }
    let button = if installed {
        msg.push_str(crate::i18n::tr(
            "点击「立即更新」将下载并校验安装包，然后启动安装程序原位升级；语言、设置和密码库会保留。",
        ));
        crate::i18n::tr("立即更新").to_string()
    } else if portable_writable {
        msg.push_str(crate::i18n::tr(
            "当前为便携版，不会自动替换程序。点击「打开发布页」下载新的便携包并覆盖旧文件即可。",
        ));
        crate::i18n::tr("打开发布页").to_string()
    } else {
        msg.push_str(crate::i18n::tr(
            "当前便携版所在目录不可写入（例如 Program Files 等受保护位置），无法就地替换。点击「打开发布页」下载新的便携包，解压到有写入权限的文件夹后再使用；设置和密码库会保留。",
        ));
        crate::i18n::tr("打开发布页").to_string()
    };
    AboutUpdateView {
        status,
        message: msg,
        button,
    }
}

pub(crate) fn refresh_about_app_ui(ui: &AppWindow, state: &AppState) {
    ui.set_about_startup_check(*state.update_check.lock().unwrap());
    let pending = state.pending_update.lock().unwrap().clone();
    ui.set_about_update_available(pending.is_some());
    let busy = state.update_busy.load(Ordering::SeqCst);
    ui.set_about_app_busy(busy);
    if busy {
        return;
    }
    if let Some(info) = pending {
        let view = about_pending_update_view(
            &info,
            update::is_installed_build(),
            update::portable_dir_writable(),
        );
        ui.set_about_app_status(view.status.into());
        ui.set_about_app_button(view.button.into());
        ui.set_about_app_message(view.message.into());
        return;
    }
    let latest = state.update_latest.lock().unwrap().clone();
    if let Some(latest) = latest {
        if update::is_newer(update::CURRENT_VERSION, &latest) {
            ui.set_about_app_status(
                crate::trf!(
                    "当前版本高于线上正式版（当前 {}，线上 {}）",
                    update::CURRENT_VERSION,
                    latest
                )
                .into(),
            );
            ui.set_about_app_message(
                crate::i18n::tr("当前运行的是较新的开发或预发布版本，无需更新。").into(),
            );
        } else {
            ui.set_about_app_status(crate::trf!("已是最新版本（{}）", latest).into());
            ui.set_about_app_message(crate::i18n::tr("当前已是最新正式版，无需更新。").into());
        }
    } else {
        ui.set_about_app_status(crate::trf!("当前版本 {}", update::CURRENT_VERSION).into());
        ui.set_about_app_message(
            crate::i18n::tr(
                "点击「检查更新」从 GitHub Releases 获取最新正式版。安装版在校验安装包后会启动安装程序原位升级；便携版会打开发布页。",
            )
            .into(),
        );
    }
    ui.set_about_app_button(crate::i18n::tr("检查更新").into());
}

/// 刷新「关于」窗口里的 UnRAR 状态与提示。
pub(crate) fn update_about_ui(ui: &AppWindow, state: &AppState, extra_message: &str) {
    ui.set_about_version(
        crate::trf!(
            "版本 {} · GPL-3.0-only · 只解压，不创建压缩包",
            env!("CARGO_PKG_VERSION")
        )
        .into(),
    );
    ui.set_about_unrar_busy(false);
    match unrar::installed_path() {
        Some(_) => {
            let status = match unrar::installed_version() {
                Some(ver) => crate::trf!("UnRAR 可选模块：已安装 {}，可解压加密 RAR", ver),
                None => crate::i18n::tr("UnRAR 可选模块：已安装，可解压加密 RAR").to_string(),
            };
            ui.set_about_unrar_status(status.into());
            ui.set_about_unrar_button(crate::i18n::tr("检查 UnRAR 更新").into());
            ui.set_about_unrar_message(extra_message.into());
        }
        None => {
            ui.set_about_unrar_status(crate::i18n::tr("UnRAR 可选模块：未安装").into());
            ui.set_about_unrar_button(crate::i18n::tr("下载 UnRAR").into());
            ui.set_about_unrar_message(
                if extra_message.is_empty() {
                    crate::i18n::tr("加密的 RAR 需要这个可选模块。点击下方按钮从 RARLAB 官网下载并安装；不安装时程序不会调用它，普通压缩包照常使用。")
                } else {
                    extra_message
                }
                .into(),
            );
        }
    }
    refresh_about_app_ui(ui, state);
}

/// 从 RARLAB 官网下载并安装/更新 UnRAR 可选模块。
/// 「关于」窗口按钮和加密 RAR 提示里的「一键下载 UnRAR」共用这一流程。
pub(crate) fn start_unrar_download(ui: &AppWindow, state: &AppState) {
    if ui.get_about_unrar_busy() {
        return;
    }
    let already_installed = unrar::installed_path().is_some();
    ui.set_about_unrar_busy(true);
    if already_installed {
        ui.set_about_unrar_button(crate::i18n::tr("正在检查…").into());
        ui.set_about_unrar_message(
            crate::i18n::tr("正在从 RARLAB 官网检查并比对 UnRAR 版本…").into(),
        );
        ui.set_status_text(crate::i18n::tr("正在检查 UnRAR 更新…").into());
    } else {
        ui.set_about_unrar_button(crate::i18n::tr("正在下载…").into());
        ui.set_about_unrar_message(
            crate::i18n::tr("正在从 RARLAB 官网下载并解包 UnRAR，请稍候…").into(),
        );
        ui.set_status_text(crate::i18n::tr("正在下载 UnRAR 可选模块…").into());
    }
    let weak2 = ui.as_weak();
    let state = state.clone();
    std::thread::spawn(move || {
        let res = unrar::check_and_update_official();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak2.upgrade() else { return };
            match res {
                Ok(unrar::UnrarUpdate::UpToDate { version }) => {
                    update_about_ui(
                        &ui,
                        &state,
                        &crate::trf!("已是最新版本（UnRAR {}），无需更新。", version),
                    );
                    ui.set_status_text(crate::i18n::tr("UnRAR 已是最新版本").into());
                }
                Ok(unrar::UnrarUpdate::Updated { from, to }) => {
                    let msg = if from.is_empty() {
                        crate::trf!("已从 RARLAB 官网升级到 UnRAR {}。", to)
                    } else {
                        crate::trf!("已从 RARLAB 官网升级 UnRAR：{} → {}。", from, to)
                    };
                    update_about_ui(&ui, &state, &msg);
                    ui.set_status_text(crate::i18n::tr("UnRAR 已升级").into());
                }
                Ok(unrar::UnrarUpdate::Installed { version }) => {
                    let msg = if version.is_empty() {
                        crate::i18n::tr("UnRAR 安装完成，现在可以解压加密 RAR 了。").to_string()
                    } else {
                        crate::trf!("UnRAR {} 安装完成，现在可以解压加密 RAR 了。", version)
                    };
                    update_about_ui(&ui, &state, &msg);
                    ui.set_status_text(crate::i18n::tr("UnRAR 可选模块已安装").into());
                }
                Err(e) => {
                    let installed = unrar::installed_path().is_some();
                    let msg = if installed {
                        crate::trf!("检查更新失败：{e}")
                    } else {
                        crate::trf!("安装失败：{e}")
                    };
                    update_about_ui(&ui, &state, &msg);
                    ui.set_status_text(
                        if installed {
                            crate::i18n::tr("UnRAR 更新失败")
                        } else {
                            crate::i18n::tr("UnRAR 下载失败")
                        }
                        .into(),
                    );
                }
            }
        });
    });
}

pub(crate) fn open_about_dialog(ui: &AppWindow, state: &AppState) {
    update_about_ui(ui, state, "");
    ui.set_info_visible(false);
    ui.set_password_visible(false);
    set_window_ime(ui, true);
    ui.set_conflict_visible(false);
    ui.set_vault_visible(false);
    ui.set_about_visible(true);
}

/// 检查程序自身更新：manual=true 为「关于」窗口按钮；false 为启动时静默检查，只提示不安装。
pub(crate) fn trigger_update_check(ui: &AppWindow, state: &AppState, manual: bool) {
    if state.update_busy.swap(true, Ordering::SeqCst) {
        return;
    }
    if manual {
        *state.pending_update.lock().unwrap() = None;
        *state.update_latest.lock().unwrap() = None;
        ui.set_about_app_busy(true);
        ui.set_about_app_status(crate::i18n::tr("正在检查更新…").into());
        ui.set_about_app_message(crate::i18n::tr("正在从 GitHub Releases 获取最新正式版…").into());
        ui.set_about_app_button(crate::i18n::tr("正在检查…").into());
    }
    let weak = ui.as_weak();
    let st = state.clone();
    std::thread::spawn(move || {
        let res = update::check_latest();
        let _ = slint::invoke_from_event_loop(move || {
            st.update_busy.store(false, Ordering::SeqCst);
            let Some(ui) = weak.upgrade() else { return };
            match res {
                Ok((_latest, Some(info))) => {
                    let ver = info.version.clone();
                    *st.pending_update.lock().unwrap() = Some(info);
                    *st.update_latest.lock().unwrap() = None;
                    if manual || ui.get_about_visible() {
                        refresh_about_app_ui(&ui, &st);
                        if manual {
                            ui.set_status_text(crate::trf!("发现新版本 {}", ver).into());
                        }
                    }
                    if !manual {
                        let modal = ui.get_info_visible()
                            || ui.get_welcome_visible()
                            || ui.get_password_visible()
                            || ui.get_vault_visible()
                            || ui.get_today_visible()
                            || ui.get_about_visible()
                            || ui.get_conflict_visible()
                            || ui.get_test_visible();
                        if !modal && !ui.get_busy() {
                            show_info(
                                &ui,
                                crate::i18n::tr("发现新版本"),
                                &crate::trf!(
                                    "发现新版本 {}（当前 {}）。\n\n可到「帮助 → 关于 UnzipLite」查看更新说明并升级。",
                                    ver,
                                    update::CURRENT_VERSION
                                ),
                            );
                            ui.set_info_extra_label(crate::i18n::tr("查看更新").into());
                            ui.set_info_extra_visible(true);
                        }
                    }
                }
                Ok((latest, None)) => {
                    *st.pending_update.lock().unwrap() = None;
                    *st.update_latest.lock().unwrap() = Some(latest.clone());
                    if manual || ui.get_about_visible() {
                        refresh_about_app_ui(&ui, &st);
                    }
                    if manual {
                        ui.set_status_text(crate::trf!("已是最新版本（{}）", latest).into());
                    }
                }
                Err(e) => {
                    if manual {
                        ui.set_about_app_busy(false);
                        ui.set_about_app_status(crate::i18n::tr("检查更新失败").into());
                        ui.set_about_app_message(crate::trf!("检查更新失败：{e}").into());
                        ui.set_about_app_button(crate::i18n::tr("检查更新").into());
                        ui.set_status_text(crate::i18n::tr("检查更新失败").into());
                    }
                }
            }
        });
    });
}
