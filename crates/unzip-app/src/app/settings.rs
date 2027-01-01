use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowGeometry {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) w: u32,
    pub(crate) h: u32,
}

pub(crate) struct LoadedSettings {
    pub(crate) subfolder: bool,
    pub(crate) detail_view: bool,
    pub(crate) conflict_default: String,
    pub(crate) auto_open_folder: bool,
    pub(crate) av_scan_enabled: bool,
    pub(crate) update_check: bool,
    pub(crate) welcome_seen: bool,
    pub(crate) last_extract_dir: Option<PathBuf>,
    pub(crate) last_open_dir: Option<PathBuf>,
    pub(crate) window_geometry: Option<WindowGeometry>,
    pub(crate) recent_opened: Vec<RecentArchive>,
    pub(crate) hidden_today: Vec<String>,
}

/// 本机简易设置：%APPDATA%\UnzipLite\settings.ini
pub(crate) fn settings_file_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|d| d.join("UnzipLite").join("settings.ini"))
}

pub(crate) fn load_settings_file() -> LoadedSettings {
    let mut out = LoadedSettings {
        subfolder: true,
        detail_view: false,
        conflict_default: "ask".to_string(),
        auto_open_folder: false,
        av_scan_enabled: false,
        update_check: true,
        welcome_seen: false,
        last_extract_dir: None,
        last_open_dir: None,
        window_geometry: None,
        recent_opened: Vec::new(),
        hidden_today: Vec::new(),
    };
    let mut wx: Option<i32> = None;
    let mut wy: Option<i32> = None;
    let mut ww: Option<u32> = None;
    let mut wh: Option<u32> = None;
    // 旧版本的窗口尺寸记的是物理像素，x/y 也是旧版的偏左上位置；
    // 没有 v2 标记时不沿用旧几何，首次启动按新默认尺寸居中一次，之后正常记忆。
    let mut geom_v2 = false;
    if let Some(path) = settings_file_path() {
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines() {
                if let Some(v) = line.strip_prefix("extract_subfolder=") {
                    out.subfolder = v.trim() != "0";
                } else if let Some(v) = line.strip_prefix("detail_view=") {
                    out.detail_view = v.trim() == "1";
                } else if let Some(v) = line.strip_prefix("conflict_policy=") {
                    let v = v.trim();
                    if v == "rename" || v == "skip" || v == "ask" || v == "keepnewer" {
                        out.conflict_default = v.to_string();
                    }
                } else if let Some(v) = line.strip_prefix("auto_open_folder=") {
                    out.auto_open_folder = v.trim() == "1";
                } else if let Some(v) = line.strip_prefix("av_scan_enabled=") {
                    out.av_scan_enabled = v.trim() == "1";
                } else if let Some(v) = line.strip_prefix("update_check=") {
                    out.update_check = v.trim() != "0";
                } else if let Some(v) = line.strip_prefix("welcome_seen=") {
                    out.welcome_seen = v.trim() == "1";
                } else if let Some(v) = line.strip_prefix("last_extract_dir=") {
                    let v = v.trim();
                    if !v.is_empty() {
                        out.last_extract_dir = Some(PathBuf::from(v));
                    }
                } else if let Some(v) = line.strip_prefix("last_open_dir=") {
                    let v = v.trim();
                    if !v.is_empty() {
                        out.last_open_dir = Some(PathBuf::from(v));
                    }
                } else if let Some(v) = line.strip_prefix("window_geom_v2=") {
                    geom_v2 = v.trim() == "1";
                } else if let Some(v) = line.strip_prefix("window_x=") {
                    wx = v.trim().parse::<i32>().ok();
                } else if let Some(v) = line.strip_prefix("window_y=") {
                    wy = v.trim().parse::<i32>().ok();
                } else if let Some(v) = line.strip_prefix("window_w=") {
                    ww = v.trim().parse::<u32>().ok();
                } else if let Some(v) = line.strip_prefix("window_h=") {
                    wh = v.trim().parse::<u32>().ok();
                } else if let Some(v) = line.strip_prefix("recent_opened=") {
                    if out.recent_opened.len() < MAX_RECENT_ARCHIVES {
                        if let Some((ts, p)) = v.split_once('\t') {
                            if let (Ok(opened_at), true) =
                                (ts.trim().parse::<u64>(), !p.trim().is_empty())
                            {
                                out.recent_opened.push(RecentArchive {
                                    path: PathBuf::from(p.trim()),
                                    opened_at,
                                });
                            }
                        }
                    }
                } else if let Some(v) = line.strip_prefix("hidden_today=") {
                    let p = v.trim();
                    if !p.is_empty() && out.hidden_today.len() < 200 {
                        out.hidden_today.push(p.to_lowercase());
                    }
                }
            }
        }
    }
    if geom_v2 {
        if let (Some(x), Some(y), Some(w), Some(h)) = (wx, wy, ww, wh) {
            if w >= 520 && h >= 380 && w <= 10000 && h <= 10000 {
                out.window_geometry = Some(WindowGeometry { x, y, w, h });
            }
        }
    }
    out
}

pub(crate) fn clean_setting_path(p: &Option<PathBuf>) -> String {
    p.as_ref()
        .map(|p| p.to_string_lossy().replace(['\r', '\n'], ""))
        .unwrap_or_default()
}

pub(crate) fn save_settings_file(state: &AppState) {
    let Some(path) = settings_file_path() else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let sub = *state.extract_subfolder.lock().unwrap();
    let detail = *state.detail_view.lock().unwrap();
    let conflict_default = state.conflict_default.lock().unwrap().clone();
    let auto_open = *state.auto_open_folder.lock().unwrap();
    let av_scan = *state.av_scan_enabled.lock().unwrap();
    let update_check = *state.update_check.lock().unwrap();
    let welcome_seen = *state.welcome_seen.lock().unwrap();
    let last = clean_setting_path(&state.last_extract_dir.lock().unwrap());
    let last_open = clean_setting_path(&state.last_open_dir.lock().unwrap());
    let geom = *state.window_geometry.lock().unwrap();
    let mut text = format!(
        "extract_subfolder={}\ndetail_view={}\nconflict_policy={}\nauto_open_folder={}\nav_scan_enabled={}\nupdate_check={}\nwelcome_seen={}\nlast_extract_dir={}\nlast_open_dir={}\n",
        if sub { 1 } else { 0 },
        if detail { 1 } else { 0 },
        conflict_default,
        if auto_open { 1 } else { 0 },
        if av_scan { 1 } else { 0 },
        if update_check { 1 } else { 0 },
        if welcome_seen { 1 } else { 0 },
        last,
        last_open
    );
    if let Some(g) = geom {
        text.push_str(&format!(
            "window_geom_v2=1\nwindow_x={}\nwindow_y={}\nwindow_w={}\nwindow_h={}\n",
            g.x, g.y, g.w, g.h
        ));
    }
    for entry in state.recent_opened.lock().unwrap().iter() {
        let p = entry
            .path
            .to_string_lossy()
            .replace(['\r', '\n', '\t'], " ");
        text.push_str(&format!("recent_opened={}\t{}\n", entry.opened_at, p));
    }
    for p in state.hidden_today.lock().unwrap().iter() {
        let clean = p.replace(['\r', '\n', '\t'], " ");
        text.push_str(&format!("hidden_today={}\n", clean));
    }
    // 先写同目录临时文件再改名，避免写入过程中崩溃/断电时把设置文件截断成空文件。
    let tmp = path.with_extension("ini.tmp");
    if std::fs::write(&tmp, &text).is_ok() {
        if std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            let _ = std::fs::write(&path, text);
        }
    } else {
        let _ = std::fs::write(&path, text);
    }
}

impl AppState {
    pub(crate) fn new() -> Self {
        let loaded = load_settings_file();
        let subfolder = loaded.subfolder;
        let detail_view = loaded.detail_view;
        let conflict_default = loaded.conflict_default;
        let auto_open_folder = loaded.auto_open_folder;
        let av_scan_enabled = loaded.av_scan_enabled;
        let update_check = loaded.update_check;
        let welcome_seen = loaded.welcome_seen;
        let last_dir = loaded.last_extract_dir;
        let last_open_dir = loaded.last_open_dir;
        let window_geometry = loaded.window_geometry;
        let recent_opened = loaded.recent_opened;
        let hidden_today = loaded.hidden_today;
        Self {
            archive: Arc::new(Mutex::new(None)),
            pending: Arc::new(Mutex::new(None)),
            password: Arc::new(Mutex::new(None)),
            password_remember: Arc::new(Mutex::new(false)),
            used_passwords: Arc::new(Mutex::new(Vec::new())),
            saved_passwords: Arc::new(Mutex::new(vault::load())),
            cancel: Arc::new(Mutex::new(None)),
            auto_dest: Arc::new(Mutex::new(None)),
            entries_all: Arc::new(Mutex::new(Arc::new(Vec::new()))),
            current_dir: Arc::new(Mutex::new(String::new())),
            search: Arc::new(Mutex::new(String::new())),
            local_mode: Arc::new(Mutex::new(true)),
            local_dir: Arc::new(Mutex::new(None)),
            local_tree_expanded: Arc::new(Mutex::new(HashSet::new())),
            selected: Arc::new(Mutex::new(None)),
            multi_selected: Arc::new(Mutex::new(Vec::new())),
            sel_anchor: Arc::new(Mutex::new(None)),
            back_stack: Arc::new(Mutex::new(Vec::new())),
            forward_stack: Arc::new(Mutex::new(Vec::new())),
            pending_archive_dir: Arc::new(Mutex::new(None)),
            ctx_target: Arc::new(Mutex::new(None)),
            pending_delete: Arc::new(Mutex::new(Vec::new())),
            conflict_reply: Arc::new(Mutex::new(None)),
            conflict_remember: Arc::new(Mutex::new(None)),
            pending_extract: Arc::new(Mutex::new(None)),
            batch_password_reply: Arc::new(Mutex::new(None)),
            info_folder: Arc::new(Mutex::new(None)),
            welcome_seen: Arc::new(Mutex::new(welcome_seen)),
            name_encoding: Arc::new(Mutex::new(None)),
            sort_key: Arc::new(Mutex::new("name".to_string())),
            sort_desc: Arc::new(Mutex::new(false)),
            extract_subfolder: Arc::new(Mutex::new(subfolder)),
            detail_view: Arc::new(Mutex::new(detail_view)),
            conflict_default: Arc::new(Mutex::new(conflict_default)),
            auto_open_folder: Arc::new(Mutex::new(auto_open_folder)),
            av_scan_enabled: Arc::new(Mutex::new(av_scan_enabled)),
            update_check: Arc::new(Mutex::new(update_check)),
            update_busy: Arc::new(AtomicBool::new(false)),
            pending_update: Arc::new(Mutex::new(None)),
            update_latest: Arc::new(Mutex::new(None)),
            preview_seq: Arc::new(AtomicU64::new(0)),
            preview_temp_file: Arc::new(Mutex::new(None)),
            last_extract_dir: Arc::new(Mutex::new(last_dir)),
            last_open_dir: Arc::new(Mutex::new(last_open_dir)),
            window_geometry: Arc::new(Mutex::new(window_geometry)),
            recent_opened: Arc::new(Mutex::new(recent_opened)),
            hidden_today: Arc::new(Mutex::new(hidden_today.into_iter().collect())),
            tabs: Arc::new(Mutex::new(Vec::new())),
            open_seq: Arc::new(AtomicU64::new(0)),
        }
    }
}

/// 压缩包显示名（用于密码库里的来源说明）。
pub(crate) fn archive_label(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| crate::i18n::tr("压缩包").to_string())
}

/// 记录一个已经验证正确的密码到“本次用过的密码”（只在内存里，自动去重）。
pub(crate) fn record_used_password(state: &AppState, archive: &Path, pw: &str) {
    if pw.is_empty() {
        return;
    }
    let source = crate::trf!("来自 {}", archive_label(archive));
    let mut list = state.used_passwords.lock().unwrap();
    list.retain(|e| e.password != pw);
    list.insert(
        0,
        vault::VaultEntry {
            password: pw.to_string(),
            source,
        },
    );
    list.truncate(20);
}

/// 保存一个密码到密码库（用户明确勾选“保存到密码库”且验证成功后调用）。
pub(crate) fn save_password(state: &AppState, archive: &Path, pw: &str) {
    if pw.is_empty() {
        return;
    }
    let source = crate::trf!("来自 {}", archive_label(archive));
    let snapshot = {
        let mut list = state.saved_passwords.lock().unwrap();
        if let Some(existing) = list.iter_mut().find(|e| e.password == pw) {
            existing.source = source;
        } else {
            list.insert(
                0,
                vault::VaultEntry {
                    password: pw.to_string(),
                    source,
                },
            );
        }
        list.truncate(200);
        list.clone()
    };
    if let Err(e) = vault::save(&snapshot) {
        println!(
            "{}",
            redact::log_line(&crate::trf!("密码库保存失败：{e}"), None)
        );
    }
}

/// 从“用过/已保存”两个列表里取出自动尝试的密码候选（去重，用过的最新优先，其次已保存）。
pub(crate) fn merge_vault_candidates(
    used: &[vault::VaultEntry],
    saved: &[vault::VaultEntry],
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for e in used.iter().chain(saved.iter()) {
        if !e.password.is_empty() && seen.insert(e.password.clone()) {
            out.push(e.password.clone());
        }
    }
    out
}

/// 当前密码库里可以自动尝试的密码快照。
pub(crate) fn vault_candidates(state: &AppState) -> Vec<String> {
    let used = state.used_passwords.lock().unwrap().clone();
    let saved = state.saved_passwords.lock().unwrap().clone();
    merge_vault_candidates(&used, &saved)
}

/// 把当前内存/磁盘里的密码数据刷新到密码库弹窗的列表模型。
pub(crate) fn refresh_vault_ui(ui: &AppWindow, state: &AppState) {
    let used: Vec<VaultRow> = state
        .used_passwords
        .lock()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, e)| VaultRow {
            id: i as i32,
            password: e.password.clone().into(),
            source: e.source.clone().into(),
        })
        .collect();
    let saved: Vec<VaultRow> = state
        .saved_passwords
        .lock()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, e)| VaultRow {
            id: i as i32,
            password: e.password.clone().into(),
            source: e.source.clone().into(),
        })
        .collect();
    ui.set_vault_used(ModelRc::new(VecModel::from(used)));
    ui.set_vault_saved(ModelRc::new(VecModel::from(saved)));
}
