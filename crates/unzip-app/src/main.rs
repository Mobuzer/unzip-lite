#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::{ModelRc, VecModel};

use unzip_core::formats::{self, ExtractOptions, OverwritePolicy};
use unzip_core::redact;
use unzip_core::UnzipError;

#[cfg(windows)]
mod win_drop;

fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} {}", bytes, UNITS[i])
    } else {
        format!("{:.1} {}", v, UNITS[i])
    }
}

/// 从压缩包文件名得到“单独文件夹”的名字（去掉常见压缩后缀）。
fn archive_stem(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    const SUFFIXES: [&str; 14] = [
        ".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz", ".tbz2", ".tbz", ".txz", ".tzst",
        ".tar", ".zip", ".7z", ".rar", ".gz",
    ];
    for suf in SUFFIXES {
        if lower.ends_with(suf) && name.len() > suf.len() {
            return name[..name.len() - suf.len()].to_string();
        }
    }
    for suf in [".bz2", ".xz", ".zst"] {
        if lower.ends_with(suf) && name.len() > suf.len() {
            return name[..name.len() - suf.len()].to_string();
        }
    }
    if name.is_empty() {
        "解压文件".to_string()
    } else {
        name
    }
}

fn entry_rows(entries: &[formats::EntryInfo]) -> Vec<EntryRow> {
    entries
        .iter()
        .map(|e| EntryRow {
            name: e.name.clone().into(),
            size_text: if e.is_dir {
                "文件夹".into()
            } else {
                format_size(e.size).into()
            },
            note: match (e.encrypted, &e.note) {
                (true, Some(n)) => format!("已加密 · {n}").into(),
                (true, None) => "已加密".into(),
                (false, Some(n)) => n.clone().into(),
                (false, None) => "".into(),
            },
            encrypted: e.encrypted,
        })
        .collect()
}

/// 正在等待用户输入密码之后要做的事。
#[derive(Clone)]
enum Pending {
    Open { path: PathBuf },
    Extract { path: PathBuf, dest: PathBuf },
}

#[derive(Clone)]
struct AppState {
    archive: Arc<Mutex<Option<PathBuf>>>,
    pending: Arc<Mutex<Option<Pending>>>,
    /// 密码只保存在内存里，打开新压缩包时清空；不写日志、不落盘。
    password: Arc<Mutex<Option<String>>>,
    cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    /// 右键菜单启动时预设的解压目标；列表读取成功后自动开始解压并清空。
    auto_dest: Arc<Mutex<Option<PathBuf>>>,
}

impl AppState {
    fn new() -> Self {
        Self {
            archive: Arc::new(Mutex::new(None)),
            pending: Arc::new(Mutex::new(None)),
            password: Arc::new(Mutex::new(None)),
            cancel: Arc::new(Mutex::new(None)),
            auto_dest: Arc::new(Mutex::new(None)),
        }
    }
}

fn show_info(ui: &AppWindow, title: &str, message: &str) {
    ui.set_info_title(title.into());
    ui.set_info_message(message.into());
    ui.set_info_visible(true);
    ui.set_password_visible(false);
}

fn show_password_dialog(
    ui: &AppWindow,
    state: &AppState,
    pending: Pending,
    title: &str,
    error: &str,
) {
    *state.pending.lock().unwrap() = Some(pending);
    ui.set_password_title(title.into());
    ui.set_password_error(error.into());
    ui.set_password_input("".into());
    ui.set_password_visible(true);
    ui.set_info_visible(false);

    // 自动化自测：环境变量提供密码时直接代填，等价于用户输入后点“确定”。
    if let Ok(pw) = std::env::var("UNZIPLITE_SELFTEST_PASSWORD") {
        if !pw.is_empty() {
            confirm_password(ui, state, &pw);
        }
    }
}

fn confirm_password(ui: &AppWindow, state: &AppState, pw: &str) {
    if pw.is_empty() {
        ui.set_password_error("请输入密码".into());
        return;
    }
    ui.set_password_visible(false);
    *state.password.lock().unwrap() = Some(pw.to_string());
    let Some(pending) = state.pending.lock().unwrap().clone() else {
        return;
    };
    match pending {
        Pending::Open { path } => open_archive(ui, state, path),
        Pending::Extract { path, dest } => start_extract(ui, state, path, dest),
    }
}

/// 打开一个压缩包：后台线程读列表，完成后回主线程刷新界面；需要密码时弹窗并重试。
fn open_archive(ui: &AppWindow, state: &AppState, path: PathBuf) {
    let file_name = redact::file_label(&path);
    ui.set_archive_name(file_name.clone().into());
    ui.set_archive_meta("正在读取…".into());
    ui.set_status_text(format!("正在读取 {file_name}…").into());
    ui.set_has_archive(true);
    ui.set_busy(true);
    ui.set_entries(ModelRc::new(VecModel::from(Vec::new())));

    let weak = ui.as_weak();
    let state2 = state.clone();
    let pw = state.password.lock().unwrap().clone();
    println!("{}", redact::log_line("正在读取", Some(&path)));
    std::thread::spawn(move || {
        let result = formats::list(&path, pw.as_deref());
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_busy(false);
            match result {
                Ok(entries) => {
                    let encrypted = entries.iter().filter(|e| e.encrypted).count();
                    let dirs = entries.iter().filter(|e| e.is_dir).count();
                    let meta = format!(
                        "{} 个条目（{} 个文件，{} 个文件夹，{} 个加密）",
                        entries.len(),
                        entries.len() - dirs,
                        dirs,
                        encrypted
                    );
                    ui.set_archive_meta(meta.into());
                    ui.set_entries(ModelRc::new(VecModel::from(entry_rows(&entries))));
                    ui.set_status_text(
                        format!("已打开 {file_name}，共 {} 个条目", entries.len()).into(),
                    );
                    println!("{}", redact::log_line("已打开", Some(&path)));
                    // 右键菜单启动：列表读好后自动解压到预设位置
                    let auto = state2.auto_dest.lock().unwrap().take();
                    if let Some(dest) = auto {
                        start_extract(&ui, &state2, path, dest);
                    }
                }
                Err(e) => {
                    handle_open_error(&ui, &state2, path, e);
                }
            }
        });
    });
}

fn handle_open_error(ui: &AppWindow, state: &AppState, path: PathBuf, e: UnzipError) {
    match e {
        UnzipError::PasswordRequired => {
            ui.set_has_archive(false);
            ui.set_status_text("这个压缩包需要密码".into());
            show_password_dialog(ui, state, Pending::Open { path }, "这个压缩包需要密码", "");
        }
        UnzipError::WrongPassword => {
            ui.set_has_archive(false);
            ui.set_status_text("密码不对，请重新输入".into());
            show_password_dialog(
                ui,
                state,
                Pending::Open { path },
                "这个压缩包需要密码",
                "密码不对，请重新输入",
            );
        }
        UnzipError::RarEncrypted => {
            ui.set_has_archive(false);
            ui.set_status_text("无法打开：这个 RAR 有密码".into());
            show_info(
                ui,
                "无法打开加密的 RAR",
                "当前版本的内置开源引擎还不能解加密的 RAR 压缩包。\n\n可以先用其他解压软件解压它，后续版本会提供可选的 RAR 支持。",
            );
        }
        other => {
            ui.set_has_archive(false);
            ui.set_status_text(format!("打开失败：{other}").into());
            show_info(ui, "打开失败", &format!("{other}"));
        }
    }
}

/// 点“全部解压”：选位置（默认放进与压缩包同名的单独文件夹），然后开始解压。
fn choose_and_extract(ui: &AppWindow, state: &AppState, subfolder: bool) {
    let Some(path) = state.archive.lock().unwrap().clone() else {
        return;
    };
    // 自动化自测时可跳过系统文件夹选择框
    let parent = if let Ok(dir) = std::env::var("UNZIPLITE_SELFTEST_DEST_DIR") {
        PathBuf::from(dir)
    } else {
        let Some(dir) = rfd::FileDialog::new()
            .set_title("选择解压到的位置")
            .pick_folder()
        else {
            return;
        };
        dir
    };
    let dest = if subfolder {
        parent.join(archive_stem(&path))
    } else {
        parent
    };
    start_extract(ui, state, path, dest);
}

fn start_extract(ui: &AppWindow, state: &AppState, archive: PathBuf, dest: PathBuf) {
    ui.set_busy(true);
    ui.set_progress(0.0);
    ui.set_status_text("正在解压…".into());

    let weak = ui.as_weak();
    let state2 = state.clone();
    let cancel = state_cancel(state);
    cancel.store(false, Ordering::Relaxed);
    let pw = state.password.lock().unwrap().clone();
    println!("{}", redact::log_line("开始解压", Some(&archive)));

    std::thread::spawn(move || {
        let mut opts = ExtractOptions::new(&dest);
        opts.overwrite = OverwritePolicy::Rename;
        opts.password = pw.as_deref();
        let mut last_update = Instant::now() - Duration::from_secs(1);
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
                let w = weak_progress.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = w.upgrade() {
                        ui.set_progress(frac);
                        ui.set_status_text(format!("正在解压：{name}").into());
                    }
                });
            }
            true
        };
        let result = formats::extract(&archive, &opts, Some(&mut cb));
        match &result {
            Ok(s) => println!(
                "{}",
                redact::log_line(&format!("解压完成，写入 {} 个文件", s.files_written), None)
            ),
            Err(e) => println!(
                "{}",
                redact::log_line(&format!("解压失败：{e}"), Some(&archive))
            ),
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_busy(false);
            handle_extract_result(&ui, &state2, archive, dest, result);
        });
    });
}

fn handle_extract_result(
    ui: &AppWindow,
    state: &AppState,
    path: PathBuf,
    dest: PathBuf,
    result: Result<formats::ExtractSummary, UnzipError>,
) {
    match result {
        Ok(s) => {
            ui.set_progress(1.0);
            ui.set_status_text(
                format!(
                    "解压完成：写入 {} 个文件（{}），跳过 {} 个 → {}",
                    s.files_written,
                    format_size(s.bytes_written),
                    s.files_skipped,
                    dest.display()
                )
                .into(),
            );
            let mut msg = format!(
                "已解压 {} 个文件，共 {}。\n\n保存位置：\n{}",
                s.files_written,
                format_size(s.bytes_written),
                dest.display()
            );
            if s.files_skipped > 0 {
                msg.push_str(&format!("\n\n另有 {} 个条目被跳过。", s.files_skipped));
            }
            show_info(ui, "解压完成", &msg);
        }
        Err(UnzipError::PasswordRequired) => {
            *state.password.lock().unwrap() = None;
            ui.set_progress(0.0);
            ui.set_status_text("这个压缩包需要密码".into());
            show_password_dialog(
                ui,
                state,
                Pending::Extract { path, dest },
                "这个压缩包需要密码",
                "",
            );
        }
        Err(UnzipError::WrongPassword) => {
            *state.password.lock().unwrap() = None;
            ui.set_progress(0.0);
            ui.set_status_text("密码不对，请重新输入".into());
            show_password_dialog(
                ui,
                state,
                Pending::Extract { path, dest },
                "这个压缩包需要密码",
                "密码不对，请重新输入",
            );
        }
        Err(UnzipError::RarEncrypted) => {
            ui.set_status_text("无法解压：这个 RAR 有密码".into());
            show_info(
                ui,
                "无法解压加密的 RAR",
                "当前版本的内置开源引擎还不能解加密的 RAR 压缩包。\n\n可以先用其他解压软件解压它，后续版本会提供可选的 RAR 支持。",
            );
        }
        Err(UnzipError::Cancelled) => {
            ui.set_progress(0.0);
            ui.set_status_text("已取消解压".into());
        }
        Err(other) => {
            ui.set_status_text(format!("解压失败：{other}").into());
            show_info(ui, "解压失败", &format!("{other}"));
        }
    }
}

fn state_cancel(state: &AppState) -> Arc<AtomicBool> {
    let existing = state.cancel.lock().unwrap().clone();
    if let Some(c) = existing {
        c
    } else {
        let c = Arc::new(AtomicBool::new(false));
        *state.cancel.lock().unwrap() = Some(c.clone());
        c
    }
}

/// 启动方式：普通打开界面、直接打开某个压缩包、或右键菜单触发“自动解压到指定位置”。
enum StartMode {
    Normal,
    Open { archive: PathBuf },
    AutoExtract { archive: PathBuf, dest: PathBuf },
}

fn parse_args() -> StartMode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--extract-here" | "--extract-folder" => {
                let Some(p) = args.get(i + 1) else {
                    return StartMode::Normal;
                };
                let archive = PathBuf::from(p);
                let parent = archive
                    .parent()
                    .filter(|x| !x.as_os_str().is_empty())
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| PathBuf::from("."));
                let dest = if args[i] == "--extract-here" {
                    parent
                } else {
                    parent.join(archive_stem(&archive))
                };
                return StartMode::AutoExtract { archive, dest };
            }
            other if other.starts_with("--") => {
                i += 1;
            }
            _ => {
                // 单个普通参数（例如“打开方式”传入的文件路径）：直接在界面里打开
                return StartMode::Open {
                    archive: PathBuf::from(&args[i]),
                };
            }
        }
    }
    StartMode::Normal
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    let state = AppState::new();
    let start_mode = parse_args();

    // 打开压缩包（文件选择框）
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_open_requested(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if let Some(path) = rfd::FileDialog::new()
                .set_title("选择压缩包")
                .add_filter(
                    "压缩包",
                    &[
                        "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz2", "tbz", "xz", "txz",
                        "zst", "tzst",
                    ],
                )
                .pick_file()
            {
                *state.password.lock().unwrap() = None;
                *state.auto_dest.lock().unwrap() = None;
                *state.archive.lock().unwrap() = Some(path.clone());
                open_archive(&ui, &state, path);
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
            confirm_password(&ui, &state, &pw);
        });
    }
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_password_cancelled(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_password_visible(false);
            *state.password.lock().unwrap() = None;
            *state.pending.lock().unwrap() = None;
            ui.set_status_text("已取消输入密码".into());
        });
    }
    // 提示弹窗关闭
    {
        let ui_weak = ui.as_weak();
        ui.on_info_closed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_info_visible(false);
            }
        });
    }

    ui.show()?;

    // ---------- 系统文件拖放（Win32 WM_DROPFILES） ----------
    // Slint 1.19 的 winit 后端不处理资源管理器的文件拖放，这里对 HWND 安装 WM_DROPFILES 钩子。
    let (drop_tx, drop_rx): (mpsc::Sender<Vec<String>>, Receiver<Vec<String>>) = mpsc::channel();
    #[cfg(windows)]
    {
        let ui_weak = ui.as_weak();
        let install_tx = drop_tx.clone();
        slint::Timer::single_shot(Duration::from_millis(150), move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            match win_drop::hwnd_of(&ui.window()) {
                Some(hwnd) => {
                    win_drop::install(hwnd, install_tx);
                    println!("[UnzipLite] 拖放钩子已安装");
                    // 自测：通过环境变量模拟一次资源管理器拖放
                    if let Ok(path) = std::env::var("UNZIPLITE_SELFTEST_DROP") {
                        win_drop::simulate_drop(hwnd, &path);
                    }
                }
                None => println!("[UnzipLite] 未取得 HWND，拖放钩子未安装"),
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
                    if let Some(first) = paths.first() {
                        let path = PathBuf::from(first);
                        println!("{}", redact::log_line("收到拖放文件", Some(&path)));
                        if let Some(ui) = ui_weak.upgrade() {
                            *state.password.lock().unwrap() = None;
                            *state.auto_dest.lock().unwrap() = None;
                            *state.archive.lock().unwrap() = Some(path.clone());
                            open_archive(&ui, &state, path);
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
            let ui_weak2 = ui_weak.clone();
            let state2 = state.clone();
            let dest_dir = dest_dir.clone();
            slint::Timer::single_shot(Duration::from_millis(1500), move || {
                let Some(ui2) = ui_weak2.upgrade() else {
                    return;
                };
                if !ui2.get_busy() && !ui2.get_password_visible() && !ui2.get_info_visible() {
                    let stem =
                        archive_stem(&state2.archive.lock().unwrap().clone().unwrap_or_default());
                    let dest = PathBuf::from(dest_dir).join(stem);
                    let p = state2.archive.lock().unwrap().clone();
                    if let Some(p) = p {
                        start_extract(&ui2, &state2, p, dest);
                    }
                }
            });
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
                    name: format!(
                        "测试目录_{:02}/很长的中文文件名_测试文件_{:05}.bin",
                        i % 20,
                        i
                    )
                    .into(),
                    size_text: format_size((i as u64 + 1) * 1024).into(),
                    note: if i % 97 == 0 {
                        "已加密".into()
                    } else {
                        "".into()
                    },
                    encrypted: i % 97 == 0,
                });
            }
            let t0 = Instant::now();
            ui.set_entries(ModelRc::new(VecModel::from(rows)));
            ui.set_archive_name("性能测试_5000个条目.zip".into());
            ui.set_archive_meta("5000 个条目（性能预测试数据）".into());
            ui.set_has_archive(true);
            ui.set_status_text("5000 条目列表性能测试：设置模型完成".into());
            println!("PERF: set_entries(5000) = {:?}", t0.elapsed());
            slint::Timer::single_shot(Duration::from_millis(2500), move || {
                println!("PERF: 列表渲染 2.5 秒无崩溃，退出");
                std::process::exit(0);
            });
        });
    }

    // 自测：指定毫秒后正常退出（让控制台输出完整刷新）
    if let Ok(ms) = std::env::var("UNZIPLITE_SELFTEST_EXIT_MS") {
        if let Ok(ms) = ms.parse::<u64>() {
            slint::Timer::single_shot(Duration::from_millis(ms), move || {
                println!("[UnzipLite] 自测结束，退出");
                std::process::exit(0);
            });
        }
    }

    ui.run()
}
