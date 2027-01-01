use super::*;

pub(crate) fn is_rar_path(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    name.ends_with(".rar") || name.ends_with(".rar.001")
}

/// 列出压缩包：RAR 且用户已安装可选 UnRAR 时走 UnRAR（支持加密 RAR），否则走内置引擎。
pub(crate) fn list_archive_auto(
    path: &Path,
    password: Option<&str>,
    encoding: Option<NameEncoding>,
) -> Result<Vec<formats::EntryInfo>, UnzipError> {
    if is_rar_path(path) {
        if let Some(exe) = unrar::installed_path() {
            return unrar::list_archive(&exe, path, password);
        }
    }
    formats::list_with_encoding(path, password, encoding)
}

/// 解压压缩包：RAR 且用户已安装可选 UnRAR 时走 UnRAR，否则走内置引擎。
pub(crate) fn extract_archive_auto(
    path: &Path,
    opts: &ExtractOptions,
    entries: &[formats::EntryInfo],
    progress: Option<&mut dyn FnMut(&formats::Progress) -> bool>,
) -> Result<formats::ExtractSummary, UnzipError> {
    if is_rar_path(path) {
        if let Some(exe) = unrar::installed_path() {
            return unrar::extract_archive(
                &exe,
                path,
                opts.dest,
                opts.password,
                opts.overwrite,
                opts.conflict_resolver,
                opts.selected,
                entries,
                progress,
            );
        }
    }
    formats::extract(path, opts, progress)
}

pub(crate) fn is_zip_path(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    name.ends_with(".zip") || name.ends_with(".zip.001") || name.ends_with(".z01")
}

pub(crate) fn refresh_encoding_label(ui: &AppWindow, state: &AppState) {
    let label = match *state.name_encoding.lock().unwrap() {
        None => crate::i18n::tr("文件名编码：自动"),
        Some(NameEncoding::Gbk) => crate::i18n::tr("文件名编码：GBK"),
        Some(NameEncoding::Utf8) => crate::i18n::tr("文件名编码：UTF-8"),
        Some(NameEncoding::Raw) => crate::i18n::tr("文件名编码：原始"),
    };
    ui.set_zip_encoding_label(label.into());
}

pub(crate) fn show_info(ui: &AppWindow, title: &str, message: &str) {
    ui.set_info_title(title.into());
    ui.set_info_message(message.into());
    ui.set_info_open_folder_visible(false);
    ui.set_info_extra_visible(false);
    ui.set_info_extra_label("".into());
    ui.set_info_extra_download_unrar(false);
    ui.set_info_tall(false);
    ui.set_info_summary(false);
    ui.set_info_visible(true);
    ui.set_password_visible(false);
    ui.set_vault_visible(false);
    ui.set_today_visible(false);
    ui.set_about_visible(false);
    ui.set_welcome_visible(false);
}

/// 提示需要安装可选 UnRAR 模块，并提供「一键下载 UnRAR」按钮。
pub(crate) fn show_unrar_needed(ui: &AppWindow, title: &str) {
    show_info(
        ui,
        title,
        crate::i18n::tr("当前无法解压加密的 RAR 压缩包。\n\n加密 RAR 需要可选的 UnRAR 模块：点「一键下载 UnRAR」会直接从 RARLAB 官网下载并安装到本机，安装完成后即可解压加密 RAR；不安装时程序不会调用它。"),
    );
    ui.set_info_extra_label(crate::i18n::tr("一键下载 UnRAR").into());
    ui.set_info_extra_download_unrar(true);
    ui.set_info_extra_visible(true);
}

pub(crate) fn show_info_with_folder(
    ui: &AppWindow,
    state: &AppState,
    title: &str,
    message: &str,
    folder: &Path,
) {
    *state.info_folder.lock().unwrap() = Some(folder.to_path_buf());
    show_info(ui, title, message);
    ui.set_info_open_folder_visible(true);
}

#[cfg(windows)]
pub(crate) fn set_window_ime(ui: &AppWindow, enabled: bool) {
    use std::ffi::c_void;
    #[link(name = "imm32")]
    extern "system" {
        fn ImmAssociateContextEx(hwnd: *mut c_void, himc: *mut c_void, flags: u32) -> i32;
    }
    if let Some(hwnd) = win_drop::hwnd_of(ui.window()) {
        // IACE_CHILDREN=1：只保留子窗口的输入法，主窗口停用输入法（密码框直接收键）
        // IACE_DEFAULT=0x10：恢复默认输入法关联
        let flags = if enabled { 0x0010 } else { 0x0001 };
        unsafe {
            ImmAssociateContextEx(hwnd as *mut c_void, std::ptr::null_mut(), flags);
        }
    }
}

#[cfg(not(windows))]
pub(crate) fn set_window_ime(_ui: &AppWindow, _enabled: bool) {}

pub(crate) fn show_password_dialog(
    ui: &AppWindow,
    state: &AppState,
    pending: Pending,
    title: &str,
    error: &str,
    prefill: &str,
) {
    *state.pending.lock().unwrap() = Some(pending);
    ui.set_password_title(title.into());
    ui.set_password_error(error.into());
    ui.set_password_input(prefill.into());
    ui.set_password_show(false);
    // 保存密码默认不勾选，避免不熟悉的人在不知情时把密码写入本机；勾选时会显示加密保存说明。
    ui.set_password_remember(false);
    ui.set_password_visible(true);
    set_window_ime(ui, false);
    ui.set_info_visible(false);
    ui.set_vault_visible(false);
    ui.set_vault_confirm_clear(false);
    ui.set_about_visible(false);
    // 密码输错后保留原输入并全选，用户可直接改写，也可以看清水印后重新输入
    if !prefill.is_empty() {
        let next = ui.get_password_select_token().wrapping_add(1);
        ui.set_password_select_token(next);
    }

    // 自动化自测：环境变量提供密码时直接代填，等价于用户输入后点“确定”。
    if let Ok(pw) = std::env::var("UNZIPLITE_SELFTEST_PASSWORD") {
        if !pw.is_empty() {
            confirm_password(ui, state, &pw, false);
        }
    }
}

pub(crate) fn confirm_password(ui: &AppWindow, state: &AppState, pw: &str, remember: bool) {
    if pw.is_empty() {
        ui.set_password_error(crate::i18n::tr("请输入密码").into());
        return;
    }
    // 批量解压的密码请求：把密码（以及是否保存）交回后台线程重试，不走单文件解压流程
    if let Some(tx) = state.batch_password_reply.lock().unwrap().take() {
        ui.set_password_visible(false);
        set_window_ime(ui, true);
        let _ = tx.send(Some(PasswordReply {
            password: pw.to_string(),
            remember,
        }));
        return;
    }
    ui.set_password_visible(false);
    set_window_ime(ui, true);
    *state.password.lock().unwrap() = Some(pw.to_string());
    *state.password_remember.lock().unwrap() = remember;
    let Some(pending) = state.pending.lock().unwrap().clone() else {
        return;
    };
    match pending {
        Pending::Open { path } => open_archive(ui, state, path),
        Pending::Extract {
            path,
            dest,
            selected,
        } => start_extract(ui, state, path, dest, selected),
        Pending::OpenEntry { archive, entry } => {
            start_open_archive_entry(ui, state, archive, entry)
        }
        Pending::Test { path } => start_test_archive(ui, state, path),
    }
}

/// 压缩包格式短标签（ZIP、7Z、TAR.GZ…），用于信息条展示。
pub(crate) fn archive_kind_label(path: &Path) -> String {
    if let Ok(f) = formats::detect_format(path) {
        return f.label().to_string();
    }
    // 分卷首卷：xxx.zip.001
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if let Some(base) = name.strip_suffix(".001") {
        if let Ok(f) = formats::detect_format(Path::new(base)) {
            return f.label().to_string();
        }
    }
    crate::i18n::tr("压缩包").to_string()
}

/// 计算压缩包内文件夹总数；部分 ZIP 不单独记录文件夹条目，会按路径前缀把隐式目录一并算上。
pub(crate) fn archive_dir_count(entries: &[formats::EntryInfo]) -> usize {
    let mut dir_set: HashSet<String> = HashSet::new();
    for e in entries {
        let n = normalize_entry_name(&e.name);
        if n.is_empty() {
            continue;
        }
        let parts: Vec<&str> = n.split('/').filter(|s| !s.is_empty()).collect();
        let limit = if e.is_dir {
            parts.len()
        } else {
            parts.len().saturating_sub(1)
        };
        for i in 1..=limit {
            dir_set.insert(parts[..i].join("/"));
        }
    }
    dir_set.len()
}

/// 生成压缩包信息条：格式 · 文件数 · 文件夹数 · 加密数 · 解压后 · 压缩后 · 压缩率。
pub(crate) fn archive_summary_meta(path: &Path, entries: &[formats::EntryInfo]) -> String {
    let files: Vec<&formats::EntryInfo> = entries.iter().filter(|e| !e.is_dir).collect();
    let dirs = archive_dir_count(entries);
    let encrypted = files.iter().filter(|e| e.encrypted).count();
    let file_len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let unpacked: u64 = files
        .iter()
        .filter(|e| e.size_known)
        .map(|e| e.size)
        .fold(0u64, u64::saturating_add);
    let any_unknown = files.iter().any(|e| !e.size_known);
    let unpacked_text = if files.is_empty() {
        "0 B".to_string()
    } else if any_unknown && unpacked == 0 {
        if file_len > 0 {
            crate::trf!("未知（压缩包 {}）", format_size(file_len))
        } else {
            crate::i18n::tr("未知").to_string()
        }
    } else if any_unknown {
        format!("≥ {}", format_size(unpacked))
    } else {
        format_size(unpacked)
    };

    let packed = packed_bytes_from_entries(path, entries);
    let packed_text = if packed > 0 {
        format_size(packed)
    } else if file_len > 0 {
        // 单文件流（如 .gz）可能拿不到条目级压缩后大小，用压缩包实际字节数兜底，避免显示成 0 B。
        format_size(file_len)
    } else if files.is_empty() && file_len == 0 {
        "—".to_string()
    } else {
        crate::i18n::tr("未知").to_string()
    };
    let ratio_text = if !files.is_empty() && !any_unknown && unpacked > 0 && packed > 0 {
        format!("{:.1}%", packed as f64 * 100.0 / unpacked as f64)
    } else {
        "—".to_string()
    };

    crate::trf!(
        "{} · {} 个文件 · {} 个文件夹 · 加密 {} · 解压后 {} · 压缩后 {} · 压缩率 {}",
        archive_kind_label(path),
        files.len(),
        dirs,
        encrypted,
        unpacked_text,
        packed_text,
        ratio_text
    )
}
