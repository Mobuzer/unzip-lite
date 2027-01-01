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
    pub(crate) entries_all: Arc<Mutex<Arc<Vec<formats::EntryInfo>>>>,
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

mod archive;
mod batch;
mod browse;
mod extract;
mod open;
mod preview;
mod scan;
mod selection;
mod settings;
mod test_archive;
mod update_ui;

pub(crate) use archive::*;
pub(crate) use batch::*;
pub(crate) use browse::*;
pub(crate) use extract::*;
pub(crate) use open::*;
pub(crate) use preview::*;
pub(crate) use scan::*;
pub(crate) use selection::*;
pub(crate) use settings::*;
pub(crate) use test_archive::*;
pub(crate) use update_ui::*;
