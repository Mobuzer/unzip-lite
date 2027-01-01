use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use unzip_core::formats::{self, ConflictChoice, ExtractOptions, OverwritePolicy};
use unzip_core::redact;
use unzip_core::{NameEncoding, UnzipError};

use crate::helpers::*;
use crate::*;

/// 浏览位置（用于鼠标后退/前进历史）。
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Location {
    Local(Option<PathBuf>),
    Archive(PathBuf, String),
}

/// 正在等待用户输入密码之后要做的事。
#[derive(Clone)]
pub(crate) enum Pending {
    Open {
        path: PathBuf,
    },
    Extract {
        path: PathBuf,
        dest: PathBuf,
        selected: Option<Vec<usize>>,
    },
    OpenEntry {
        archive: PathBuf,
        entry: String,
    },
    Test {
        path: PathBuf,
    },
}

/// 批量解压时密码弹窗回传的内容：密码 + 是否勾选了“保存到密码库”。
#[derive(Clone)]
pub(crate) struct PasswordReply {
    pub(crate) password: String,
    pub(crate) remember: bool,
}

/// 最近打开过的压缩包（按打开时间倒序，最多保留 12 条）。
#[derive(Clone, Debug)]
pub(crate) struct RecentArchive {
    pub(crate) path: PathBuf,
    pub(crate) opened_at: u64,
}

pub(crate) const MAX_RECENT_ARCHIVES: usize = 12;

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) archive: Arc<Mutex<Option<PathBuf>>>,
    pub(crate) pending: Arc<Mutex<Option<Pending>>>,
    /// 密码只保存在内存里，打开新压缩包时清空；不写日志、不落盘。
    pub(crate) password: Arc<Mutex<Option<String>>>,
    /// 用户在密码框里是否勾选了“保存到密码库”；密码验证成功后才会真正保存。
    pub(crate) password_remember: Arc<Mutex<bool>>,
    /// 本次运行中用过的正确密码（只在内存里，关闭程序清空）。
    pub(crate) used_passwords: Arc<Mutex<Vec<vault::VaultEntry>>>,
    /// 用户明确勾选保存的密码（DPAPI 加密存放在本机）。
    pub(crate) saved_passwords: Arc<Mutex<Vec<vault::VaultEntry>>>,
    pub(crate) cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    /// 右键菜单启动时预设的解压目标；列表读取成功后自动开始解压并清空。
    pub(crate) auto_dest: Arc<Mutex<Option<PathBuf>>>,
    /// 当前压缩包的全部条目（用于目录浏览与搜索）。
    pub(crate) entries_all: Arc<Mutex<Vec<formats::EntryInfo>>>,
    /// 当前浏览的文件夹路径（为空表示压缩包根目录）。
    pub(crate) current_dir: Arc<Mutex<String>>,
    /// 当前搜索关键词（为空表示普通目录浏览）。
    pub(crate) search: Arc<Mutex<String>>,
    /// true = 本机磁盘浏览模式（未打开压缩包时默认）；false = 压缩包浏览模式。
    pub(crate) local_mode: Arc<Mutex<bool>>,
    /// 本机浏览的当前目录；None 表示“此电脑”（显示磁盘列表）。
    pub(crate) local_dir: Arc<Mutex<Option<PathBuf>>>,
    /// 本机目录树里已展开的文件夹（路径集合）。
    pub(crate) local_tree_expanded: Arc<Mutex<HashSet<PathBuf>>>,
    /// 当前在右侧列表中选中的主条目路径（最后一次点击/键盘焦点）。
    pub(crate) selected: Arc<Mutex<Option<String>>>,
    /// 多选中的全部条目路径（至少包含主条目；普通单选时只有一项）。
    pub(crate) multi_selected: Arc<Mutex<Vec<String>>>,
    /// Shift 连选时的起点条目路径。
    pub(crate) sel_anchor: Arc<Mutex<Option<String>>>,
    /// 后退/前进历史栈（鼠标侧键）。
    pub(crate) back_stack: Arc<Mutex<Vec<Location>>>,
    pub(crate) forward_stack: Arc<Mutex<Vec<Location>>>,
    /// 从历史恢复压缩包位置时，等压缩包加载完要进入的内部文件夹。
    pub(crate) pending_archive_dir: Arc<Mutex<Option<String>>>,
    /// 右键菜单当前针对的目标：(路径, 是否文件夹, 是否来自左侧目录树)。
    pub(crate) ctx_target: Arc<Mutex<Option<(String, bool, bool)>>>,
    /// 等待用户确认移到回收站的本机文件/文件夹。
    pub(crate) pending_delete: Arc<Mutex<Vec<PathBuf>>>,
    /// 同名冲突弹窗的选择回传通道（解压线程阻塞等待用户选择）。
    pub(crate) conflict_reply: Arc<Mutex<Option<mpsc::Sender<ConflictChoice>>>>,
    /// 本次解压中用户勾选“后面都这样处理”后记住的策略；每次解压开始时清空。
    pub(crate) conflict_remember: Arc<Mutex<Option<ConflictChoice>>>,
    /// 解压前风险提示弹窗确认后要继续执行的解压任务。
    pub(crate) pending_extract: Arc<Mutex<Option<PendingExtractAction>>>,
    /// 批量解压时密码弹窗的回传通道（后台线程阻塞等待用户输入或取消）。
    pub(crate) batch_password_reply: Arc<Mutex<Option<mpsc::Sender<Option<PasswordReply>>>>>,
    /// 提示弹窗里「打开文件夹」按钮对应的目录。
    pub(crate) info_folder: Arc<Mutex<Option<PathBuf>>>,
    /// 是否已经看过首次启动的「只解压不打包 / 早期版本请备份」提示。
    pub(crate) welcome_seen: Arc<Mutex<bool>>,
    /// ZIP 文件名编码手动选择；None 表示自动识别。
    pub(crate) name_encoding: Arc<Mutex<Option<NameEncoding>>>,
    /// 当前列表排序字段（"name" / "size"）与是否降序。
    pub(crate) sort_key: Arc<Mutex<String>>,
    pub(crate) sort_desc: Arc<Mutex<bool>>,
    /// 是否记住「解压到单独的文件夹」勾选状态（保存在本机设置文件）。
    pub(crate) extract_subfolder: Arc<Mutex<bool>>,
    /// 列表是否使用详细信息视图（保存在本机设置文件）。
    pub(crate) detail_view: Arc<Mutex<bool>>,
    /// 默认同名文件处理策略："ask"（每次询问）/ "rename"（自动保留两份）/ "skip"（自动跳过）。
    pub(crate) conflict_default: Arc<Mutex<String>>,
    /// 解压完成后是否自动打开目标文件夹。
    pub(crate) auto_open_folder: Arc<Mutex<bool>>,
    /// 是否在右键菜单显示本机安全中心扫描入口（默认关闭）。
    pub(crate) av_scan_enabled: Arc<Mutex<bool>>,
    /// 启动时是否自动检查程序更新（只提示，不自动安装；默认开启）。
    pub(crate) update_check: Arc<Mutex<bool>>,
    /// 程序更新检查/下载是否正在进行。
    pub(crate) update_busy: Arc<AtomicBool>,
    /// 已检查到的新版本信息（「关于」窗口与启动提示共用）。
    pub(crate) pending_update: Arc<Mutex<Option<update::UpdateInfo>>>,
    /// 最近一次检查确认「已是最新」的版本号。
    pub(crate) update_latest: Arc<Mutex<Option<String>>>,
    /// 压缩包内文件预览的请求序号：快速切换选中项时丢弃迟到的预览结果。
    pub(crate) preview_seq: Arc<AtomicU64>,
    /// 当前预览解出的临时文件，切换预览或关闭时及时清理。
    pub(crate) preview_temp_file: Arc<Mutex<Option<PathBuf>>>,
    /// 上一次选择解压位置的父目录，下次打开文件夹选择框时从这里开始。
    pub(crate) last_extract_dir: Arc<Mutex<Option<PathBuf>>>,
    /// 上一次打开压缩包所在目录，下次「打开」对话框从这里开始。
    pub(crate) last_open_dir: Arc<Mutex<Option<PathBuf>>>,
    /// 上次关闭时的窗口位置和大小，下次启动恢复。
    pub(crate) window_geometry: Arc<Mutex<Option<WindowGeometry>>>,
    /// 最近打开过的压缩包（保存到本机设置文件）。
    pub(crate) recent_opened: Arc<Mutex<Vec<RecentArchive>>>,
    /// 用户在「今日新增」里手动隐藏的文件路径（小写，持久化到设置文件，不会删除文件）。
    pub(crate) hidden_today: Arc<Mutex<HashSet<String>>>,
    /// 已打开的压缩包标签（按打开顺序，最多 MAX_OPEN_TABS 个）。
    pub(crate) tabs: Arc<Mutex<Vec<PathBuf>>>,
    /// 打开压缩包的序号：连续快速打开多个压缩包时，忽略先前那个迟到的读取结果。
    pub(crate) open_seq: Arc<AtomicU64>,
}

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
            entries_all: Arc::new(Mutex::new(Vec::new())),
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
    state.entries_all.lock().unwrap().clear();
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
                    *state2.entries_all.lock().unwrap() = entries.clone();
                    *state2.current_dir.lock().unwrap() = restore_dir;
                    *state2.search.lock().unwrap() = String::new();
                    ui.set_search_text("".into());
                    refresh_view(&ui, &state2);
                    ui.set_status_text(
                        crate::trf!("已打开 {file_name}，共 {} 个条目", entries.len()).into(),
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
    state.entries_all.lock().unwrap().clear();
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
    state.entries_all.lock().unwrap().clear();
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
/// 选解压目标位置：默认放进与压缩包同名的单独文件夹，取消勾选则直接放在所选目录。
pub(crate) fn pick_extract_dest(state: &AppState, path: &Path, subfolder: bool) -> Option<PathBuf> {
    // 自动化自测时可跳过系统文件夹选择框
    let parent = if let Ok(dir) = std::env::var("UNZIPLITE_SELFTEST_DEST_DIR") {
        PathBuf::from(dir)
    } else {
        let mut dlg = rfd::FileDialog::new().set_title(crate::i18n::tr("选择解压到的位置"));
        if let Some(last) = state.last_extract_dir.lock().unwrap().clone() {
            if last.is_dir() {
                dlg = dlg.set_directory(last);
            }
        }
        dlg.pick_folder()?
    };
    *state.last_extract_dir.lock().unwrap() = Some(parent.clone());
    save_settings_file(state);
    Some(if subfolder {
        parent.join(archive_stem(path))
    } else {
        parent
    })
}

/// 压缩包所在目录；没有父目录时退回当前目录。
pub(crate) fn archive_parent_dir(path: &Path) -> PathBuf {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// “解压到这里”的目标目录：勾选“单独的文件夹”时放在压缩包旁边的同名文件夹，
/// 未勾选时才直接放到压缩包所在目录。
pub(crate) fn extract_here_dest(path: &Path, subfolder: bool) -> PathBuf {
    let parent = archive_parent_dir(path);
    if subfolder {
        parent.join(archive_stem(path))
    } else {
        parent
    }
}

/// 给定目标父目录，按“解压到单独的文件夹”勾选状态得到最终解压目录。
pub(crate) fn dest_with_subfolder(base: &Path, archive: &Path, subfolder: bool) -> PathBuf {
    if subfolder {
        base.join(archive_stem(archive))
    } else {
        base.to_path_buf()
    }
}

/// 常见文件夹（桌面/下载/文档）的路径。
pub(crate) fn shell_folder_path(label: &str, fallback_name: &str) -> Option<PathBuf> {
    if let Some((p, _)) = today_scan_roots().into_iter().find(|(_, l)| *l == label) {
        return Some(p);
    }
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|base| base.join(fallback_name))
        .filter(|p| p.is_dir())
}

/// 解析「全部解压」菜单里的常用目标文件夹；不可用时返回 None。
pub(crate) fn resolve_dest_base(action: &str, state: &AppState, archive: &Path) -> Option<PathBuf> {
    match action {
        "desktop" => shell_folder_path(crate::i18n::tr("桌面"), "Desktop"),
        "downloads" => shell_folder_path(crate::i18n::tr("下载"), "Downloads"),
        "documents" => shell_folder_path(crate::i18n::tr("文档"), "Documents"),
        "last" => state
            .last_extract_dir
            .lock()
            .unwrap()
            .clone()
            .filter(|p| p.is_dir()),
        "archive" => {
            let parent = archive_parent_dir(archive);
            if parent.is_dir() {
                Some(parent)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// 智能解压到此处：只有一个顶层文件夹时直接解到当前目录，避免多套一层；
/// 多个顶层文件/文件夹或单文件时，自动建同名文件夹。
pub(crate) fn smart_extract_here_dest(path: &Path, entries: &[formats::EntryInfo]) -> PathBuf {
    let parent = archive_parent_dir(path);
    let mut roots: HashSet<String> = HashSet::new();
    let mut root_file = false;
    let mut has_nested = false;
    for e in entries {
        let n = normalize_entry_name(&e.name);
        if n.is_empty() {
            continue;
        }
        let mut parts = n.split('/').filter(|s| !s.is_empty());
        let Some(first) = parts.next() else { continue };
        roots.insert(first.to_string());
        if parts.next().is_some() {
            has_nested = true;
        } else if !e.is_dir {
            root_file = true;
        }
    }
    if roots.len() == 1 && !root_file {
        let only = roots.into_iter().next().unwrap_or_default();
        let explicit_dir = entries
            .iter()
            .any(|e| e.is_dir && normalize_entry_name(&e.name).as_str() == only.as_str());
        if explicit_dir || has_nested {
            return parent;
        }
    }
    parent.join(archive_stem(path))
}

/// 从设置里读取同名文件默认处理策略。
pub(crate) fn conflict_policy_from_state(state: &AppState) -> OverwritePolicy {
    match state.conflict_default.lock().unwrap().as_str() {
        "rename" => OverwritePolicy::Rename,
        "skip" => OverwritePolicy::Skip,
        "keepnewer" => OverwritePolicy::KeepNewer,
        _ => OverwritePolicy::Ask,
    }
}

/// 刷新工具栏「全部解压」「解压到这里」的下拉菜单和复选框旁的结果提示。
pub(crate) fn refresh_destination_menu(ui: &AppWindow, state: &AppState) {
    let archive = current_archive(state);
    let subfolder = *state.extract_subfolder.lock().unwrap();
    let mut items: Vec<ActionItem> = Vec::new();
    if let Some(ref archive) = archive {
        let destinations: [(&str, &str); 5] = [
            ("desktop", crate::i18n::tr("桌面")),
            ("downloads", crate::i18n::tr("下载")),
            ("documents", crate::i18n::tr("文档")),
            ("last", crate::i18n::tr("上次解压位置")),
            ("archive", crate::i18n::tr("压缩包所在文件夹")),
        ];
        for (action, label) in destinations {
            if let Some(base) = resolve_dest_base(action, state, archive) {
                let target = dest_with_subfolder(&base, archive, subfolder);
                items.push(ActionItem {
                    label: label.into(),
                    detail: format!("→ {}", target.display()).into(),
                    action: action.into(),
                    checked: false,
                    sep: false,
                });
            }
        }
        items.push(ActionItem {
            label: crate::i18n::tr("选择其他位置…").into(),
            detail: crate::i18n::tr("打开文件夹选择窗口，自己选位置").into(),
            action: "pick".into(),
            checked: false,
            sep: false,
        });
        items.push(ActionItem {
            label: "".into(),
            detail: "".into(),
            action: "".into(),
            checked: false,
            sep: true,
        });
        let policy = state.conflict_default.lock().unwrap().clone();
        for (action, label, key) in [
            (
                "policy-ask",
                crate::i18n::tr("同名文件：每次询问（推荐）"),
                "ask",
            ),
            (
                "policy-keepnewer",
                crate::i18n::tr("同名文件：保留较新文件（按修改时间）"),
                "keepnewer",
            ),
            (
                "policy-rename",
                crate::i18n::tr("同名文件：自动保留两份"),
                "rename",
            ),
            ("policy-skip", crate::i18n::tr("同名文件：自动跳过"), "skip"),
        ] {
            items.push(ActionItem {
                label: label.into(),
                detail: "".into(),
                action: action.into(),
                checked: policy == key,
                sep: false,
            });
        }
        items.push(ActionItem {
            label: "".into(),
            detail: "".into(),
            action: "".into(),
            checked: false,
            sep: true,
        });
        let auto_open = *state.auto_open_folder.lock().unwrap();
        items.push(ActionItem {
            label: crate::i18n::tr("解压完成后打开文件夹").into(),
            detail: "".into(),
            action: "toggle-autoopen".into(),
            checked: auto_open,
            sep: false,
        });

        let here_dest = extract_here_dest(archive, subfolder);
        let here_hint = if subfolder {
            crate::trf!("「解压到这里」→ 当前文件夹\\{}\\", archive_stem(archive))
        } else {
            crate::i18n::tr("「解压到这里」→ 直接放在当前文件夹").to_string()
        };
        ui.set_extract_here_hint(here_hint.into());
        ui.set_here_items(ModelRc::new(VecModel::from(vec![
            ActionItem {
                label: crate::i18n::tr("按当前设置解压到这里").into(),
                detail: format!("→ {}", here_dest.display()).into(),
                action: "here-normal".into(),
                checked: false,
                sep: false,
            },
            ActionItem {
                label: crate::i18n::tr("智能解压到此处").into(),
                detail: crate::i18n::tr("只有一个顶层文件夹时直接展开，多文件自动建同名文件夹")
                    .into(),
                action: "here-smart".into(),
                checked: false,
                sep: false,
            },
        ])));
    } else {
        ui.set_extract_here_hint("".into());
        ui.set_here_items(ModelRc::new(VecModel::from(Vec::<ActionItem>::new())));
    }
    let height: f32 = items
        .iter()
        .map(|it| {
            if it.sep {
                9.0
            } else if !it.detail.is_empty() {
                42.0
            } else {
                28.0
            }
        })
        .sum::<f32>()
        + 6.0;
    ui.set_dest_menu_height(height.max(12.0));
    ui.set_dest_items(ModelRc::new(VecModel::from(items)));
}

/// 点“全部解压”：选位置（默认放进与压缩包同名的单独文件夹），然后开始解压。
pub(crate) fn choose_and_extract(ui: &AppWindow, state: &AppState, subfolder: bool) {
    let Some(path) = current_archive(state) else {
        return;
    };
    let Some(dest) = pick_extract_dest(state, &path, subfolder) else {
        return;
    };
    start_extract(ui, state, path, dest, None);
}

/// 右键“解压所选…”：只解压右侧列表里选中的一个或多个条目（选中文件夹时包含里面全部内容）。
pub(crate) fn choose_and_extract_selected(ui: &AppWindow, state: &AppState, subfolder: bool) {
    let Some(path) = current_archive(state) else {
        return;
    };
    let selected = state.multi_selected.lock().unwrap().clone();
    let indices = {
        let entries = state.entries_all.lock().unwrap();
        entry_indices_for_selection(&entries, &selected)
    };
    if indices.is_empty() {
        ui.set_status_text(crate::i18n::tr("请先选中要解压的文件或文件夹").into());
        return;
    }
    let Some(dest) = pick_extract_dest(state, &path, subfolder) else {
        return;
    };
    start_extract(ui, state, path, dest, Some(indices));
}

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

/// 解压前检查：磁盘空间不足或压缩比异常高时先弹确认框，确认后再继续；否则直接开始。
pub(crate) fn start_extract(
    ui: &AppWindow,
    state: &AppState,
    archive: PathBuf,
    dest: PathBuf,
    selected: Option<Vec<usize>>,
) {
    let (unpacked, packed) = {
        let entries = state.entries_all.lock().unwrap().clone();
        let is_current = current_archive(state)
            .map(|p| same_archive_path(&p, &archive))
            .unwrap_or(false);
        let entries = if is_current {
            entries
        } else {
            let enc = *state.name_encoding.lock().unwrap();
            list_archive_auto(&archive, None, enc).unwrap_or_default()
        };
        footprint_for_entries(&entries, selected.as_deref(), &archive)
    };
    let free = available_space_at(&dest);
    if let Some(risk) = evaluate_extract_risk(unpacked, packed, free) {
        let message = precheck_risk_message(&risk, &dest);
        *state.pending_extract.lock().unwrap() = Some(PendingExtractAction::Single {
            archive,
            dest,
            selected,
        });
        ui.set_risk_title(crate::i18n::tr("解压前请确认").into());
        ui.set_risk_message(message.into());
        ui.set_risk_visible(true);
        ui.set_info_visible(false);
        ui.set_conflict_visible(false);
        return;
    }
    start_extract_now(ui, state, archive, dest, selected);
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

/// 构造同名冲突解析器：把提示发到界面线程并阻塞等待用户选择；
/// 勾选“后面都这样处理”后，本次解压剩余冲突直接复用该选择。
pub(crate) fn make_conflict_resolver(
    weak: slint::Weak<AppWindow>,
    reply_slot: Arc<Mutex<Option<mpsc::Sender<ConflictChoice>>>>,
    remembered_slot: Arc<Mutex<Option<ConflictChoice>>>,
    waited_ms: Arc<AtomicU64>,
) -> impl Fn(&str) -> ConflictChoice + Send + 'static {
    move |shown: &str| -> ConflictChoice {
        if let Some(choice) = *remembered_slot.lock().unwrap() {
            return choice;
        }
        let (tx, rx) = mpsc::channel::<ConflictChoice>();
        let w = weak.clone();
        let slot = reply_slot.clone();
        let name = shown.to_string();
        let wait_started = Instant::now();
        let posted = slint::invoke_from_event_loop(move || {
            if let Some(ui) = w.upgrade() {
                *slot.lock().unwrap() = Some(tx);
                ui.set_conflict_name(name.into());
                ui.set_conflict_remember(false);
                ui.set_conflict_visible(true);
                ui.set_info_visible(false);
                ui.set_password_visible(false);
                set_window_ime(&ui, true);
            }
        });
        if posted.is_err() {
            return ConflictChoice::Cancel;
        }
        let choice = rx.recv().unwrap_or(ConflictChoice::Cancel);
        // 用户看弹窗、思考、点击的时间不算进解压耗时
        waited_ms.fetch_add(wait_started.elapsed().as_millis() as u64, Ordering::Relaxed);
        choice
    }
}

pub(crate) fn start_extract_now(
    ui: &AppWindow,
    state: &AppState,
    archive: PathBuf,
    dest: PathBuf,
    selected: Option<Vec<usize>>,
) {
    ui.set_busy(true);
    ui.set_busy_label(crate::i18n::tr("取消解压").into());
    ui.set_progress(0.0);
    ui.set_status_text(crate::i18n::tr("正在解压…").into());

    let weak = ui.as_weak();
    let state2 = state.clone();
    let cancel = state_cancel(state);
    cancel.store(false, Ordering::Relaxed);
    *state.conflict_reply.lock().unwrap() = None;
    *state.batch_password_reply.lock().unwrap() = None;
    ui.set_conflict_visible(false);
    let manual_pw = state.password.lock().unwrap().clone();
    let remember_pw = *state.password_remember.lock().unwrap();
    *state.password_remember.lock().unwrap() = false;
    let candidates = vault_candidates(state);
    let encoding = *state.name_encoding.lock().unwrap();
    let entries_snapshot = state.entries_all.lock().unwrap().clone();
    let default_policy = conflict_policy_from_state(state);
    let dest_existed = dest.exists();
    println!(
        "{}",
        redact::log_line(crate::i18n::tr("开始解压"), Some(&archive))
    );

    let conflict_waited_ms = Arc::new(AtomicU64::new(0));
    let conflict_waited_for_thread = conflict_waited_ms.clone();
    std::thread::spawn(move || {
        let attempt_clock = Instant::now();
        let conflict_resolver = make_conflict_resolver(
            weak.clone(),
            state2.conflict_reply.clone(),
            state2.conflict_remember.clone(),
            conflict_waited_for_thread,
        );
        // 第一次尝试：用户手动输入的密码（或空密码）；若报密码错误，再依次自动尝试密码库里的密码
        let mut tries: Vec<(Option<String>, bool)> = vec![(manual_pw.clone(), manual_pw.is_some())];
        for cand in candidates {
            if manual_pw.as_deref() != Some(cand.as_str()) && !cand.is_empty() {
                tries.push((Some(cand), false));
            }
        }
        let mut used_pw: Option<String> = None;
        let mut from_manual = false;
        let mut auto_notified = false;
        let mut result: Result<formats::ExtractSummary, UnzipError> = Err(UnzipError::Cancelled);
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
                    }
                });
            }
            let mut opts = ExtractOptions::new(&dest);
            opts.overwrite = default_policy;
            opts.password = cand.as_deref();
            opts.conflict_resolver = if default_policy == OverwritePolicy::Ask {
                Some(&conflict_resolver)
            } else {
                None
            };
            opts.name_encoding = encoding;
            if let Some(sel) = selected.as_deref() {
                opts.selected = Some(sel);
            }
            let mut last_update = Instant::now() - Duration::from_secs(1);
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
                        (p.bytes_done as f32 / p.bytes_total as f32).clamp(0.0, 1.0)
                    } else if p.files_total > 0 {
                        (p.files_done as f32 / p.files_total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let name = p.current_name.clone();
                    let pct = (frac * 100.0).round() as u32;
                    let active_elapsed =
                        attempt_started
                            .elapsed()
                            .saturating_sub(Duration::from_millis(
                                conflict_waited_ms.load(Ordering::Relaxed),
                            ));
                    let detail = format_progress_eta(p, active_elapsed.as_secs_f64());
                    let w = weak_progress.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = w.upgrade() {
                            ui.set_progress(frac);
                            let text = if detail.is_empty() {
                                crate::trf!("正在解压：{name}（{pct}%）")
                            } else {
                                crate::trf!("正在解压：{name}（{pct}% · {detail}）")
                            };
                            ui.set_status_text(text.into());
                        }
                    });
                }
                true
            };
            let r = extract_archive_auto(&archive, &opts, &entries_snapshot, Some(&mut cb));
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
                        // 没手动输过密码就回到“需要密码”的干净提示，不让用户误以为自己输错了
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
        // 解压中途取消或失败：如果目标位置是本次新建的，整个删掉，不留半截文件或空目录
        if result.is_err() && !dest_existed && dest.is_dir() {
            let _ = std::fs::remove_dir_all(&dest);
        }
        match &result {
            Ok(s) => {
                // 解压成功说明密码正确：记入用过的密码；手动输入且勾选保存的才写入已保存密码库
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
                        &crate::trf!("解压完成，写入 {} 个文件", s.files_written),
                        None
                    )
                );
            }
            Err(e) => println!(
                "{}",
                redact::log_line(&crate::trf!("解压失败：{e}"), Some(&archive))
            ),
        }
        let waited = Duration::from_millis(conflict_waited_ms.load(Ordering::Relaxed));
        let elapsed_secs = attempt_clock.elapsed().saturating_sub(waited).as_secs_f64();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_busy(false);
            // 密码错误时把刚才手动输入的错误密码放回状态，供密码框预填并全选
            if matches!(&result, Err(UnzipError::WrongPassword)) {
                *state2.password.lock().unwrap() = manual_pw.clone();
            }
            handle_extract_result(&ui, &state2, archive, dest, selected, result, elapsed_secs);
        });
    });
}

/// 测试压缩包完整性：只读取并校验数据，不往磁盘写解压文件；支持进度、取消和密码库自动尝试。
/// 进行中与结果都显示在测试弹窗里，给出文件数、大小、速度、用时和出错详情（参考 7-Zip 的测试界面）。
/// 查找本机 Windows 安全中心的命令行扫描程序（只走本机，不联网上传文件）。
#[cfg(windows)]
pub(crate) fn find_windows_defender() -> Option<PathBuf> {
    if let Ok(pd) = std::env::var("ProgramData") {
        let root = PathBuf::from(pd)
            .join("Microsoft")
            .join("Windows Defender")
            .join("Platform");
        if let Ok(rd) = std::fs::read_dir(root) {
            let mut dirs: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && p.file_name()
                            .and_then(|n| n.to_str())
                            .map(|n| {
                                n.chars()
                                    .next()
                                    .map(|c| c.is_ascii_digit())
                                    .unwrap_or(false)
                            })
                            .unwrap_or(false)
                })
                .collect();
            dirs.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
            for d in dirs {
                let exe = d.join("MpCmdRun.exe");
                if exe.is_file() {
                    return Some(exe);
                }
            }
        }
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        let exe = PathBuf::from(pf)
            .join("Windows Defender")
            .join("MpCmdRun.exe");
        if exe.is_file() {
            return Some(exe);
        }
    }
    None
}

/// 用 Windows 安全中心命令行扫描一个本机路径，返回退出码和输出摘要。
/// 使用 -DisableRemediation 只扫描报告，不自动删除或隔离文件。
#[cfg(windows)]
pub(crate) fn scan_path_with_defender(
    exe: &Path,
    path: &Path,
    cancel: &AtomicBool,
) -> Result<(i32, String), String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut child = Command::new(exe)
        .arg("-Scan")
        .arg("-ScanType")
        .arg("3")
        .arg("-File")
        .arg(path)
        .arg("-DisableRemediation")
        .creation_flags(0x08000000)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(crate::i18n::tr("已取消").to_string());
        }
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => std::thread::sleep(Duration::from_millis(120)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    let code = output.status.code().unwrap_or(-1);
    let raw = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let lines: Vec<&str> = raw
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    let filtered: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| {
            let low = l.to_ascii_lowercase();
            !(low == "scan starting..."
                || low == "scan finished."
                || low == "scan starting"
                || low == "scan finished")
        })
        .collect();
    let start = filtered.len().saturating_sub(2);
    Ok((code, filtered[start..].join("；")))
}

pub(crate) fn start_local_av_scan(ui: &AppWindow, state: &AppState, paths: Vec<PathBuf>) {
    if ui.get_busy() || !*state.av_scan_enabled.lock().unwrap() {
        return;
    }
    let mut items: Vec<PathBuf> = Vec::new();
    for p in paths {
        if p.exists() && !items.contains(&p) {
            items.push(p);
        }
    }
    if items.is_empty() {
        ui.set_status_text(crate::i18n::tr("要扫描的文件或文件夹已经不存在").into());
        return;
    }
    #[cfg(windows)]
    let exe = {
        let Some(exe) = find_windows_defender() else {
            show_info(
                ui,
                crate::i18n::tr("找不到安全中心"),
                crate::i18n::tr("本机没有找到 Windows 安全中心的命令行扫描程序（MpCmdRun.exe）。\n\n这不影响解压功能；需要扫描时请手动打开 Windows 安全中心。"),
            );
            return;
        };
        exe
    };
    #[cfg(not(windows))]
    {
        show_info(
            ui,
            crate::i18n::tr("当前系统不支持"),
            crate::i18n::tr("本机杀毒扫描入口目前只支持 Windows 安全中心。"),
        );
        return;
    }

    let total = items.len();
    ui.set_busy(true);
    ui.set_busy_label(crate::i18n::tr("取消扫描").into());
    ui.set_progress(0.0);
    ui.set_status_text(crate::i18n::tr("正在用 Windows 安全中心扫描…").into());
    let cancel = state_cancel(state);
    cancel.store(false, Ordering::Relaxed);
    let weak = ui.as_weak();
    let started = Instant::now();
    std::thread::spawn(move || {
        let mut lines: Vec<String> = Vec::new();
        let mut threats = 0usize;
        let mut failed = 0usize;
        let mut cancelled = false;
        for (i, p) in items.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string());
            {
                let w = weak.clone();
                let msg = crate::trf!(
                    "正在用 Windows 安全中心扫描（{} / {}）：{name}",
                    i + 1,
                    total
                );
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = w.upgrade() {
                        ui.set_status_text(msg.into());
                    }
                });
            }
            #[cfg(windows)]
            match scan_path_with_defender(&exe, p, &cancel) {
                Ok((0, _)) => lines.push(crate::trf!("· {name}：未发现威胁")),
                Ok((2, detail)) => {
                    threats += 1;
                    lines.push(crate::trf!(
                        "· {name}：发现威胁（只报告，没有自动删除或隔离）"
                    ));
                    if !detail.is_empty() {
                        lines.push(format!("  {detail}"));
                    }
                }
                Ok((code, detail)) => {
                    if cancel.load(Ordering::Relaxed) {
                        cancelled = true;
                        break;
                    }
                    failed += 1;
                    lines.push(crate::trf!("· {name}：扫描未完成（退出码 {code}）"));
                    if !detail.is_empty() {
                        lines.push(format!("  {detail}"));
                    }
                }
                Err(e) => {
                    if cancel.load(Ordering::Relaxed) {
                        cancelled = true;
                        break;
                    }
                    failed += 1;
                    lines.push(crate::trf!("· {name}：扫描失败（{e}）"));
                }
            }
        }
        let elapsed = format_elapsed_short(started.elapsed().as_secs_f64());
        let done = total.min(lines.iter().filter(|l| l.starts_with("· ")).count());
        let mut body = String::new();
        if cancelled {
            body.push_str(crate::i18n::tr("已取消扫描。\n\n"));
        }
        body.push_str(&crate::trf!(
            "已扫描 {done} / {total} 项 · 用时 {elapsed}\n\n"
        ));
        body.push_str(&lines.join("\n"));
        if threats > 0 {
            body.push_str(crate::i18n::tr(
                "\n\n发现威胁时本程序不会自动处理，请打开 Windows 安全中心查看并处理。",
            ));
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_busy(false);
            ui.set_progress(0.0);
            if cancelled {
                ui.set_status_text(crate::i18n::tr("已取消安全扫描").into());
                show_info(&ui, crate::i18n::tr("已取消扫描"), &body);
            } else if threats > 0 {
                ui.set_status_text(crate::trf!("安全扫描完成：发现 {threats} 项威胁").into());
                show_info(&ui, crate::i18n::tr("安全扫描：发现威胁"), &body);
            } else if failed > 0 {
                ui.set_status_text(crate::i18n::tr("安全扫描未全部完成").into());
                show_info(&ui, crate::i18n::tr("安全扫描未全部完成"), &body);
            } else {
                ui.set_status_text(
                    crate::trf!("安全扫描完成：已扫描 {done} 项，未发现威胁").into(),
                );
                show_info(&ui, crate::i18n::tr("安全扫描完成"), &body);
            }
        });
    });
}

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

pub(crate) fn handle_extract_result(
    ui: &AppWindow,
    state: &AppState,
    path: PathBuf,
    dest: PathBuf,
    selected: Option<Vec<usize>>,
    result: Result<formats::ExtractSummary, UnzipError>,
    elapsed_secs: f64,
) {
    match result {
        Ok(s) => {
            ui.set_progress(1.0);
            let elapsed_text = format_elapsed_short(elapsed_secs);
            ui.set_status_text(
                crate::trf!(
                    "解压完成：写入 {} 个文件（{}），跳过 {} 个，用时 {} → {}",
                    s.files_written,
                    format_size(s.bytes_written),
                    s.files_skipped,
                    elapsed_text,
                    dest.display()
                )
                .into(),
            );
            let mut msg = crate::trf!(
                "成功写入：{} 个文件（{}）\n跳过：{} 个\n失败：0 个\n用时：{}\n\n保存位置：\n{}",
                s.files_written,
                format_size(s.bytes_written),
                s.files_skipped,
                elapsed_text,
                dest.display()
            );
            if s.files_skipped > 0 {
                msg.push_str("\n\n");
                msg.push_str(&crate::trf!(
                    "提示：有 {} 个同名条目按冲突策略跳过了。",
                    s.files_skipped
                ));
            }
            refresh_destination_menu(ui, state);
            if *state.auto_open_folder.lock().unwrap() {
                open_folder_in_explorer(&dest);
            } else {
                show_info_with_folder(ui, state, crate::i18n::tr("解压完成"), &msg, &dest);
                ui.set_info_summary(true);
            }
        }
        Err(UnzipError::PasswordRequired) => {
            *state.password.lock().unwrap() = None;
            ui.set_progress(0.0);
            ui.set_status_text(crate::i18n::tr("这个压缩包需要密码").into());
            show_password_dialog(
                ui,
                state,
                Pending::Extract {
                    path,
                    dest,
                    selected,
                },
                crate::i18n::tr("这个压缩包需要密码"),
                "",
                "",
            );
        }
        Err(UnzipError::WrongPassword) => {
            let prefill = state.password.lock().unwrap().take().unwrap_or_default();
            ui.set_progress(0.0);
            ui.set_status_text(crate::i18n::tr("密码不对，请重新输入").into());
            show_password_dialog(
                ui,
                state,
                Pending::Extract {
                    path,
                    dest,
                    selected,
                },
                crate::i18n::tr("这个压缩包需要密码"),
                crate::i18n::tr("密码不对，请重新输入"),
                &prefill,
            );
        }
        Err(UnzipError::RarEncrypted) => {
            ui.set_status_text(crate::i18n::tr("无法解压：这个 RAR 有密码").into());
            show_unrar_needed(ui, crate::i18n::tr("无法解压加密的 RAR"));
        }
        Err(UnzipError::Cancelled) => {
            ui.set_progress(0.0);
            ui.set_status_text(crate::i18n::tr("已取消解压").into());
        }
        Err(other) => {
            let (title, hint) = extract_error_presentation(&other);
            let elapsed_text = format_elapsed_short(elapsed_secs);
            ui.set_status_text(crate::trf!("解压失败：{other}").into());
            let msg = crate::trf!(
                "成功写入：0 个（失败后已自动清理本次写入的临时文件）\n用时：{}\n目标位置：\n{}\n\n错误原因：\n{}\n\n{}",
                elapsed_text,
                dest.display(),
                other,
                hint
            );
            show_info(ui, &title, &msg);
            ui.set_info_summary(true);
        }
    }
}

/// 细分错误的标题与处理建议，帮助用户判断是重新下载、补全分卷还是换位置。
pub(crate) fn extract_error_presentation(e: &UnzipError) -> (String, String) {
    match e {
        UnzipError::ChecksumMismatch(_) => (
            crate::i18n::tr("文件校验失败（CRC 不匹配）").to_string(),
            crate::i18n::tr(
                "建议：压缩包可能已损坏或数据被改动，请重新下载或重新获取压缩包后再试。",
            )
            .to_string(),
        ),
        UnzipError::Truncated(_) => (
            crate::i18n::tr("压缩包不完整或已截断").to_string(),
            crate::i18n::tr(
                "建议：文件可能没有下载完整，或分卷压缩包缺少后续分卷，请确认文件完整后重试。",
            )
            .to_string(),
        ),
        UnzipError::MissingVolume(_) => (
            crate::i18n::tr("缺少分卷").to_string(),
            crate::i18n::tr(
                "建议：把该压缩包的所有分卷放在同一个文件夹里，再打开第一卷或主文件重试。",
            )
            .to_string(),
        ),
        UnzipError::UnsafePath(_) => (
            crate::i18n::tr("压缩包包含不安全的路径").to_string(),
            crate::i18n::tr("建议：压缩包可能被恶意构造，已拒绝解压以保护本机文件。").to_string(),
        ),
        _ => (crate::i18n::tr("解压失败").to_string(), String::new()),
    }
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
