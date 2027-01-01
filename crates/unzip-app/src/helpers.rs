use std::collections::{hash_map::DefaultHasher, BTreeMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use slint::{ModelRc, VecModel};

use unzip_core::formats;
use unzip_core::NameEncoding;

use crate::*;

/// 用 Windows 默认关联程序打开文件（本地文件或已解压到临时目录的压缩包条目）。
pub(crate) fn shell_open(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
        let op = wide("open");
        let file: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let ret = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if ret as isize > 32 {
            Ok(())
        } else {
            Err(crate::i18n::tr("系统没有为这种文件关联默认程序，或文件无法打开").to_string())
        }
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// 在资源管理器里打开一个文件夹。
pub(crate) fn open_folder_in_explorer(path: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

/// 在资源管理器里定位并选中一个文件。
/// 注意：explorer 不认被 Rust 转义成 \" 的引号，必须把 /select,"路径" 原样传进去。
pub(crate) fn reveal_in_explorer(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn();
    }
    #[cfg(not(windows))]
    {
        if let Some(parent) = path.parent() {
            open_folder_in_explorer(parent);
        }
    }
}

/// 把本机文件/文件夹移到 Windows 回收站（不直接永久删除）。
#[cfg(windows)]
pub(crate) fn recycle_paths(paths: &[PathBuf]) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_WANTNUKEWARNING,
        FO_DELETE, SHFILEOPSTRUCTW,
    };
    if paths.is_empty() {
        return Ok(());
    }
    let mut from: Vec<u16> = Vec::new();
    for p in paths {
        from.extend(p.as_os_str().encode_wide());
        from.push(0);
    }
    from.push(0);
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_WANTNUKEWARNING) as u16;
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 {
        return Err(crate::trf!("系统返回错误码 {rc}"));
    }
    if op.fAnyOperationsAborted != 0 {
        return Err(crate::i18n::tr("操作已取消").into());
    }
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn recycle_paths(_paths: &[PathBuf]) -> Result<(), String> {
    Err(crate::i18n::tr("当前系统不支持回收站").into())
}

/// 只允许删除本机绝对路径下的具体条目，拒绝盘符根目录等危险目标。
pub(crate) fn is_deletable_local_path(path: &Path) -> bool {
    path.is_absolute() && path.parent().is_some() && std::fs::symlink_metadata(path).is_ok()
}

#[derive(Clone, Copy)]
pub(crate) struct LocalDateTime {
    pub(crate) year: u16,
    pub(crate) month: u16,
    pub(crate) day: u16,
    pub(crate) hour: u16,
    pub(crate) minute: u16,
}

#[cfg(windows)]
pub(crate) fn local_datetime(t: SystemTime) -> Option<LocalDateTime> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    use windows_sys::Win32::System::Time::FileTimeToSystemTime;
    let dur = t.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    let ticks = dur
        .as_secs()
        .checked_add(11_644_473_600)?
        .checked_mul(10_000_000)?
        .saturating_add((dur.subsec_nanos() as u64) / 100);
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut local = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    if unsafe { FileTimeToLocalFileTime(&ft, &mut local) } == 0 {
        return None;
    }
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    if unsafe { FileTimeToSystemTime(&local, &mut st) } == 0 {
        return None;
    }
    Some(LocalDateTime {
        year: st.wYear,
        month: st.wMonth,
        day: st.wDay,
        hour: st.wHour,
        minute: st.wMinute,
    })
}

#[cfg(not(windows))]
pub(crate) fn local_datetime(_t: SystemTime) -> Option<LocalDateTime> {
    None
}

/// 把 `SystemTime` 格式化成列表里的“YYYY-MM-DD HH:mm”（本机时区）。
pub(crate) fn format_local_datetime(t: SystemTime) -> String {
    match local_datetime(t) {
        Some(d) => format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            d.year, d.month, d.day, d.hour, d.minute
        ),
        None => "—".to_string(),
    }
}

/// 把压缩包记录的 UNIX 秒（UTC）转成本机时区的展示文本。
pub(crate) fn format_unix_local(secs: i64) -> String {
    if secs < 0 {
        return "—".to_string();
    }
    format_local_datetime(SystemTime::UNIX_EPOCH + Duration::from_secs(secs as u64))
}

#[cfg(windows)]
pub(crate) fn local_today() -> Option<(u16, u16, u16)> {
    let mut now: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe {
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut now);
    }
    Some((now.wYear, now.wMonth, now.wDay))
}

#[cfg(not(windows))]
pub(crate) fn local_today() -> Option<(u16, u16, u16)> {
    None
}

#[cfg(windows)]
pub(crate) fn known_folder_path(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
    unsafe {
        let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
        let hr = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p);
        if hr < 0 || p.is_null() {
            return None;
        }
        let mut len = 0usize;
        while *p.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
        CoTaskMemFree(p as *const std::ffi::c_void);
        Some(PathBuf::from(s))
    }
}

#[cfg(not(windows))]
pub(crate) fn known_folder_path(_id: &()) -> Option<PathBuf> {
    None
}

pub(crate) fn today_scan_roots() -> Vec<(PathBuf, &'static str)> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads,
        };
        let mut out = Vec::new();
        if let Some(p) = known_folder_path(&FOLDERID_Desktop) {
            out.push((p, crate::i18n::tr("桌面")));
        }
        if let Some(p) = known_folder_path(&FOLDERID_Downloads) {
            out.push((p, crate::i18n::tr("下载")));
        }
        if let Some(p) = known_folder_path(&FOLDERID_Documents) {
            out.push((p, crate::i18n::tr("文档")));
        }
        if out.is_empty() {
            if let Some(profile) = std::env::var_os("USERPROFILE") {
                let base = PathBuf::from(profile);
                out.push((base.join("Desktop"), crate::i18n::tr("桌面")));
                out.push((base.join("Downloads"), crate::i18n::tr("下载")));
                out.push((base.join("Documents"), crate::i18n::tr("文档")));
            }
        }
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

pub(crate) fn is_archive_file_name(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "zip"
            | "7z"
            | "rar"
            | "tar"
            | "gz"
            | "tgz"
            | "bz2"
            | "tbz2"
            | "tbz"
            | "xz"
            | "txz"
            | "zst"
            | "tzst"
            | "001"
    )
}

pub(crate) fn scan_today_dir(
    dir: &Path,
    label: &str,
    depth: u8,
    today: (u16, u16, u16),
    seen: &mut HashSet<String>,
    out: &mut Vec<(String, String, PathBuf, SystemTime)>,
) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let name_os = entry.file_name();
        let name = name_os.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            if depth == 0 && !ft.is_symlink() {
                let sub_label = format!("{label}\\{name}");
                scan_today_dir(&entry.path(), &sub_label, depth + 1, today, seen, out);
            }
            continue;
        }
        if !ft.is_file() || !is_archive_file_name(&name) {
            continue;
        }
        let path = entry.path();
        let key = path.to_string_lossy().to_lowercase();
        if !seen.insert(key) {
            continue;
        }
        let Ok(md) = entry.metadata() else {
            continue;
        };
        // “今天进入电脑”按创建时间算；个别文件系统没有创建时间时退回修改时间
        let created = md.created().or_else(|_| md.modified()).ok();
        let Some(created) = created else {
            continue;
        };
        let Some(dt) = local_datetime(created) else {
            continue;
        };
        if (dt.year, dt.month, dt.day) != today {
            continue;
        }
        let detail = format!(
            "{:02}:{:02} · {} · {}",
            dt.hour,
            dt.minute,
            format_size(md.len()),
            label
        );
        out.push((name.into_owned(), detail, path, created));
    }
}

pub(crate) fn collect_today_archives() -> Vec<(String, String, PathBuf, SystemTime)> {
    let Some(today) = local_today() else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (dir, label) in today_scan_roots() {
        scan_today_dir(&dir, label, 0, today, &mut seen, &mut out);
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.3));
    out
}

pub(crate) fn today_path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

pub(crate) fn refresh_today_rows(ui: &AppWindow, state: &AppState) {
    let hidden = state.hidden_today.lock().unwrap().clone();
    let rows: Vec<TodayRow> = collect_today_archives()
        .into_iter()
        .filter(|(_, _, path, _)| !hidden.contains(&today_path_key(path)))
        .map(|(name, detail, path, _)| {
            let modified = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .map(format_archive_modified_time)
                .unwrap_or_default();
            TodayRow {
                name: name.into(),
                detail: detail.into(),
                modified: modified.into(),
                path: path.to_string_lossy().into_owned().into(),
            }
        })
        .collect();
    let count = rows.len();
    ui.set_today_rows(ModelRc::new(VecModel::from(rows)));
    ui.set_today_summary(
        crate::trf!("今天进入电脑的压缩包（桌面、下载、文档及下一层子文件夹，共 {count} 个）")
            .into(),
    );
    ui.set_today_empty_text(
        crate::i18n::tr("今天还没有新进入电脑的压缩包。\n把压缩包下载或复制到桌面、下载、文档后，点「刷新」即可看到。")
            .into(),
    );
}

/// 把一条记录插到最前，去重（Windows 路径不区分大小写）并限制总条数。
pub(crate) fn push_recent_archive(list: &mut Vec<RecentArchive>, path: &Path, opened_at: u64) {
    let key = path.to_string_lossy().to_lowercase();
    list.retain(|e| e.path.to_string_lossy().to_lowercase() != key);
    list.insert(
        0,
        RecentArchive {
            path: path.to_path_buf(),
            opened_at,
        },
    );
    list.truncate(MAX_RECENT_ARCHIVES);
}

/// 成功打开压缩包后记入最近打开记录，并写入本机设置文件。
pub(crate) fn record_recent_archive(state: &AppState, path: &Path) {
    let opened_at = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    {
        let mut list = state.recent_opened.lock().unwrap();
        push_recent_archive(&mut list, path, opened_at);
    }
    save_settings_file(state);
}

pub(crate) fn format_recent_opened_at(secs: u64) -> String {
    let Some(dt) = local_datetime(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)) else {
        return "—".to_string();
    };
    let today = local_today();
    if today == Some((dt.year, dt.month, dt.day)) {
        crate::trf!("今天 {:02}:{:02}", dt.hour, dt.minute)
    } else if today.map(|(y, _, _)| y == dt.year).unwrap_or(false) {
        format!(
            "{:02}-{:02} {:02}:{:02}",
            dt.month, dt.day, dt.hour, dt.minute
        )
    } else {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            dt.year, dt.month, dt.day, dt.hour, dt.minute
        )
    }
}

pub(crate) fn format_modified_with_year(dt: LocalDateTime, current_year: Option<u16>) -> String {
    if current_year == Some(dt.year) {
        format!(
            "{:02}-{:02} {:02}:{:02}",
            dt.month, dt.day, dt.hour, dt.minute
        )
    } else {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            dt.year, dt.month, dt.day, dt.hour, dt.minute
        )
    }
}

pub(crate) fn format_archive_modified_time(t: SystemTime) -> String {
    let Some(dt) = local_datetime(t) else {
        return "—".to_string();
    };
    format_modified_with_year(dt, local_today().map(|(y, _, _)| y))
}

/// 查询某个路径所在磁盘对当前用户可用的空闲空间（字节）；路径尚不存在时向上找最近的已存在目录。
#[cfg(windows)]
pub(crate) fn available_space_at(path: &Path) -> Option<u64> {
    // 仅用于图形界面冒烟测试注入“磁盘空间不足”场景，避免真的写满测试机磁盘。
    if let Ok(raw) = std::env::var("UNZIPLITE_SELFTEST_FREE_BYTES") {
        if let Ok(fake) = raw.trim().parse::<u64>() {
            return Some(fake);
        }
    }
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut probe: Option<&Path> = Some(path);
    let existing = loop {
        let cur = probe?;
        if cur.exists() {
            break if cur.is_dir() { cur } else { cur.parent()? };
        }
        probe = cur.parent();
    };
    let wide: Vec<u16> = existing
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut avail: u64 = 0;
    let mut total: u64 = 0;
    let mut free: u64 = 0;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
    (ok != 0).then_some(avail)
}

#[cfg(not(windows))]
pub(crate) fn available_space_at(_path: &Path) -> Option<u64> {
    None
}

/// 解压前检查结果：用来决定是否弹出“解压前请确认”。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PrecheckRisk {
    DiskLow {
        need: u64,
        free: u64,
    },
    HighRatio {
        unpacked: u64,
        packed: u64,
        ratio: u64,
    },
    Both {
        need: u64,
        free: u64,
        unpacked: u64,
        packed: u64,
        ratio: u64,
    },
}

pub(crate) const HIGH_RATIO_MIN_UNPACKED: u64 = 1024 * 1024 * 1024;
pub(crate) const HIGH_RATIO_THRESHOLD: u64 = 100;

/// 判断已知的解压后总大小与压缩前总大小是否存在风险：
/// 1) 已知需要的大小超过目标盘可用空间；
/// 2) 解压后至少 1 GiB 且压缩比达到 100 倍（压缩炸弹常见特征）。
pub(crate) fn evaluate_extract_risk(
    unpacked: u64,
    packed: u64,
    free: Option<u64>,
) -> Option<PrecheckRisk> {
    let disk = free.and_then(|f| (unpacked > f).then_some((unpacked, f)));
    let ratio = if unpacked >= HIGH_RATIO_MIN_UNPACKED && packed > 0 {
        let r = unpacked / packed;
        (r >= HIGH_RATIO_THRESHOLD).then_some((unpacked, packed, r))
    } else {
        None
    };
    match (disk, ratio) {
        (Some((need, free)), Some((unpacked, packed, ratio))) => Some(PrecheckRisk::Both {
            need,
            free,
            unpacked,
            packed,
            ratio,
        }),
        (Some((need, free)), None) => Some(PrecheckRisk::DiskLow { need, free }),
        (None, Some((unpacked, packed, ratio))) => Some(PrecheckRisk::HighRatio {
            unpacked,
            packed,
            ratio,
        }),
        (None, None) => None,
    }
}

/// 把解压前检查结果拼成提示正文（每段单独翻译，避免中英文混排）。
pub(crate) fn precheck_risk_message(risk: &PrecheckRisk, dest: &Path) -> String {
    match risk {
        PrecheckRisk::DiskLow { need, free } => crate::trf!(
            "目标位置所在磁盘可用空间不足：解压至少需要 {need_size}，当前可用 {free_size}。\n目标位置：{dest}\n\n磁盘写满可能导致解压中途失败，是否仍要继续？",
            need_size = format_size(*need),
            free_size = format_size(*free),
            dest = dest.display().to_string()
        ),
        PrecheckRisk::HighRatio { unpacked, packed, ratio } => crate::trf!(
            "压缩包的压缩比异常高（约 {ratio} 倍，压缩前 {packed_size}，解压后约 {unpacked_size}），可能是压缩炸弹或包含大量重复数据。\n\n请确认压缩包来源可信后再继续解压。",
            ratio = ratio,
            packed_size = format_size(*packed),
            unpacked_size = format_size(*unpacked)
        ),
        PrecheckRisk::Both { need, free, unpacked, packed, ratio } => {
            let a = precheck_risk_message(&PrecheckRisk::DiskLow { need: *need, free: *free }, dest);
            let b = precheck_risk_message(
                &PrecheckRisk::HighRatio { unpacked: *unpacked, packed: *packed, ratio: *ratio },
                dest,
            );
            format!("{a}\n\n{b}")
        }
    }
}

pub(crate) fn recent_archive_rows(entries: &[RecentArchive]) -> Vec<TodayRow> {
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    for entry in entries {
        let key = entry.path.to_string_lossy().to_lowercase();
        if !seen.insert(key) {
            continue;
        }
        let Ok(md) = std::fs::metadata(&entry.path) else {
            continue;
        };
        if !md.is_file() {
            continue;
        }
        let name = entry
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| entry.path.display().to_string());
        let parent_label = entry
            .path
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .or_else(|| {
                entry
                    .path
                    .parent()
                    .map(|p| p.display().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_default();
        let detail = format!(
            "{} · {} · {}",
            format_recent_opened_at(entry.opened_at),
            format_size(md.len()),
            parent_label
        );
        let modified = md
            .modified()
            .ok()
            .map(format_archive_modified_time)
            .unwrap_or_default();
        rows.push(TodayRow {
            name: name.into(),
            detail: detail.into(),
            modified: modified.into(),
            path: entry.path.to_string_lossy().into_owned().into(),
        });
    }
    rows
}

pub(crate) fn refresh_recent_rows(ui: &AppWindow, state: &AppState) {
    let entries = state.recent_opened.lock().unwrap().clone();
    let rows = recent_archive_rows(&entries);
    let count = rows.len();
    ui.set_today_rows(ModelRc::new(VecModel::from(rows)));
    ui.set_today_summary(
        crate::trf!("最近打开过的压缩包（共 {count} 个，最多保留 {MAX_RECENT_ARCHIVES} 个）")
            .into(),
    );
    ui.set_today_empty_text(
        crate::i18n::tr("还没有打开过压缩包。\n从工具栏「打开」或双击压缩包打开后，会记在这里，下次启动也能看到。")
            .into(),
    );
}

pub(crate) fn show_today_tab(ui: &AppWindow, state: &AppState, tab: i32) {
    ui.set_today_tab(tab);
    ui.set_today_clear_armed(false);
    if tab == 1 {
        refresh_today_rows(ui, state);
    } else {
        refresh_recent_rows(ui, state);
    }
}

/// 压缩包内文件预览用的临时根目录。
pub(crate) fn preview_root() -> PathBuf {
    std::env::temp_dir().join("UnzipLite").join("preview")
}

/// 压缩包内文件预览用的临时目录：按压缩包路径稳定散列，避免每次换目录。
pub(crate) fn preview_dir_for(archive: &Path) -> PathBuf {
    let mut h = DefaultHasher::new();
    archive.hash(&mut h);
    preview_root().join(format!("{:016x}", h.finish()))
}

pub(crate) fn newest_modified(path: &Path) -> Option<SystemTime> {
    let mut newest = std::fs::metadata(path).ok()?.modified().ok()?;
    if path.is_dir() {
        if let Ok(rd) = std::fs::read_dir(path) {
            for entry in rd.flatten() {
                if let Some(t) = newest_modified(&entry.path()) {
                    if t > newest {
                        newest = t;
                    }
                }
            }
        }
    }
    Some(newest)
}

/// 启动时清理超过 7 天未使用的预览临时文件，以及上次异常退出留下的 .z01 转换临时文件。
pub(crate) fn cleanup_old_previews() {
    let max_age = Duration::from_secs(7 * 24 * 60 * 60);
    let cutoff = SystemTime::now()
        .checked_sub(max_age)
        .unwrap_or(SystemTime::UNIX_EPOCH);
    if let Ok(rd) = std::fs::read_dir(preview_root()) {
        for entry in rd.flatten() {
            let path = entry.path();
            let old = newest_modified(&path).map(|t| t < cutoff).unwrap_or(false);
            if old {
                if path.is_dir() {
                    let _ = std::fs::remove_dir_all(&path);
                } else {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
    let tmp = std::env::temp_dir();
    if let Ok(rd) = std::fs::read_dir(&tmp) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !name.starts_with("unziplite_z01_") {
                continue;
            }
            let path = entry.path();
            if newest_modified(&path).map(|t| t < cutoff).unwrap_or(false) {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

pub(crate) fn format_duration(seconds: f64) -> String {
    let s = seconds.ceil().max(1.0);
    if s < 60.0 {
        crate::trf!("{} 秒", s as u64)
    } else if s < 3600.0 {
        crate::trf!("{} 分 {} 秒", (s / 60.0) as u64, (s % 60.0) as u64)
    } else {
        crate::trf!(
            "{} 小时 {} 分",
            (s / 3600.0) as u64,
            ((s % 3600.0) / 60.0) as u64
        )
    }
}

/// 测试弹窗用的短耗时文本：短任务保留一位小数，避免显示成 1 秒。
pub(crate) fn format_elapsed_short(seconds: f64) -> String {
    let s = seconds.max(0.0);
    if s < 60.0 {
        crate::trf!("{s:.1} 秒")
    } else if s < 3600.0 {
        crate::trf!("{} 分 {} 秒", (s / 60.0) as u64, (s % 60.0) as u64)
    } else {
        crate::trf!(
            "{} 小时 {} 分",
            (s / 3600.0) as u64,
            ((s % 3600.0) / 60.0) as u64
        )
    }
}

pub(crate) fn format_speed_text(bytes_done: u64, elapsed_secs: f64) -> String {
    if elapsed_secs < 0.2 || bytes_done == 0 {
        return "—".to_string();
    }
    let speed = bytes_done as f64 / elapsed_secs;
    if !speed.is_finite() || speed <= 0.0 {
        return "—".to_string();
    }
    format!("{} /s", format_size(speed as u64))
}

pub(crate) fn test_progress_fraction(p: &formats::Progress) -> f32 {
    if p.bytes_total > 0 {
        (p.bytes_done as f32 / p.bytes_total as f32).clamp(0.0, 1.0)
    } else if p.files_total > 0 {
        (p.files_done as f32 / p.files_total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

pub(crate) fn test_files_text(p: &formats::Progress) -> String {
    if p.files_total > 0 {
        crate::trf!("已检查：{} / {} 个文件", p.files_done, p.files_total)
    } else {
        crate::trf!("已检查：{} 个文件", p.files_done)
    }
}

pub(crate) fn test_bytes_text(p: &formats::Progress) -> String {
    if p.bytes_total > 0 {
        crate::trf!(
            "已处理：{} / {}",
            format_size(p.bytes_done),
            format_size(p.bytes_total)
        )
    } else {
        crate::trf!("已处理：{}", format_size(p.bytes_done))
    }
}

/// 压缩包在磁盘上占用的总大小（分卷 .z01 会把同组 .z02/.../.zip 一起算上）。
pub(crate) fn archive_on_disk_size(path: &Path) -> u64 {
    if let Some((total, _)) = z01_split_total_size(path) {
        return total;
    }
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// 压缩包记录的压缩后总大小：全部文件都有压缩后大小时用条目记录之和，
/// 否则退回磁盘文件大小（分卷按整组算），避免把文件头等额外字节算成“压缩后大小”。
pub(crate) fn packed_bytes_from_entries(path: &Path, entries: &[formats::EntryInfo]) -> u64 {
    let files: Vec<&formats::EntryInfo> = entries.iter().filter(|e| !e.is_dir).collect();
    let packed_sum: u64 = files
        .iter()
        .filter_map(|e| e.compressed_size)
        .fold(0u64, u64::saturating_add);
    let all_packed = !files.is_empty() && files.iter().all(|e| e.compressed_size.is_some());
    if all_packed && packed_sum > 0 {
        packed_sum
    } else {
        let disk = archive_on_disk_size(path);
        if disk > 0 {
            disk
        } else if all_packed {
            packed_sum
        } else {
            0
        }
    }
}

/// 读取压缩包元数据计算压缩后大小；读不到（例如加密头需要密码）时退回磁盘大小。
pub(crate) fn archive_packed_bytes(
    path: &Path,
    password: Option<&str>,
    encoding: Option<NameEncoding>,
) -> u64 {
    formats::list_with_encoding(path, password, encoding)
        .map(|entries| packed_bytes_from_entries(path, &entries))
        .unwrap_or_else(|_| archive_on_disk_size(path))
}

/// 测试弹窗里的压缩率文本（压缩后 / 解压后），未知时不乱算。
pub(crate) fn test_ratio_text(packed: u64, unpacked: u64) -> String {
    if packed > 0 && unpacked > 0 {
        crate::trf!("压缩率：{:.1}%", packed as f64 * 100.0 / unpacked as f64)
    } else {
        crate::i18n::tr("压缩率：—").to_string()
    }
}

/// 测试弹窗里的预计剩余时间文本；刚开始或总大小未知时显示“—”。
pub(crate) fn test_eta_text(p: &formats::Progress, elapsed_secs: f64) -> String {
    if elapsed_secs < 0.5 || p.bytes_done == 0 || p.bytes_total == 0 {
        return crate::i18n::tr("剩余：—").to_string();
    }
    if p.bytes_done >= p.bytes_total {
        return crate::i18n::tr("剩余：0 秒").to_string();
    }
    let speed = p.bytes_done as f64 / elapsed_secs;
    if !speed.is_finite() || speed <= 0.0 {
        return crate::i18n::tr("剩余：—").to_string();
    }
    let eta = (p.bytes_total - p.bytes_done) as f64 / speed;
    if !eta.is_finite() || eta < 0.0 {
        crate::i18n::tr("剩余：—").to_string()
    } else {
        crate::trf!("剩余：约 {}", format_duration(eta))
    }
}

/// 批量测试的详情文本：只展示前几条，剩余数量用一行概括，避免弹窗被撑爆。
pub(crate) fn batch_error_details(failed: &[String], skipped: &[String]) -> String {
    const MAX_FAILED: usize = 5;
    const MAX_SKIPPED: usize = 3;
    let mut parts: Vec<String> = Vec::new();
    if !failed.is_empty() {
        parts.push(crate::trf!("未通过（{} 个）：", failed.len()));
        for line in failed.iter().take(MAX_FAILED) {
            parts.push(format!("· {line}"));
        }
        if failed.len() > MAX_FAILED {
            parts.push(crate::trf!("… 还有 {} 个未通过", failed.len() - MAX_FAILED));
        }
    }
    if !skipped.is_empty() {
        if !parts.is_empty() {
            parts.push(String::new());
        }
        parts.push(crate::trf!("跳过（{} 个）：", skipped.len()));
        for line in skipped.iter().take(MAX_SKIPPED) {
            parts.push(format!("· {line}"));
        }
        if skipped.len() > MAX_SKIPPED {
            parts.push(crate::trf!("… 还有 {} 个跳过", skipped.len() - MAX_SKIPPED));
        }
    }
    parts.join("\n")
}

/// 测试弹窗高度：批次测试时按错误详情实际折行数收紧，避免只列一两条时红框大段留白。
pub(crate) fn test_dialog_height(error: &str, batch: bool) -> f32 {
    if error.is_empty() {
        return 332.0;
    }
    if !batch {
        return 390.0;
    }
    let mut lines = 0usize;
    for line in error.lines() {
        if line.is_empty() {
            lines += 1;
            continue;
        }
        let units: usize = line
            .chars()
            .map(|c| if (c as u32) < 128 { 1 } else { 2 })
            .sum();
        // 弹窗红框一行约能放 72 个半角单位，按保守值估算折行。
        lines += units.div_ceil(72).max(1);
    }
    (344 + 18 * lines.max(1)).clamp(380, 520) as f32
}

/// 解压速度与预计剩余时间；刚开始或总大小未知时返回空串，不显示不靠谱的估算。
pub(crate) fn format_bytes_eta(bytes_done: u64, bytes_total: u64, elapsed_secs: f64) -> String {
    if elapsed_secs < 0.5 || bytes_done == 0 {
        return String::new();
    }
    let speed = bytes_done as f64 / elapsed_secs;
    if !speed.is_finite() || speed <= 0.0 {
        return String::new();
    }
    let mut out = format!("{} /s", format_size(speed as u64));
    if bytes_total > bytes_done {
        let eta = (bytes_total - bytes_done) as f64 / speed;
        out.push_str(&crate::trf!("，约剩 {}", format_duration(eta)));
    }
    out
}

pub(crate) fn format_progress_eta(p: &formats::Progress, elapsed_secs: f64) -> String {
    let size = if p.bytes_total > 0 {
        crate::trf!(
            "已解压 {} / {}",
            format_size(p.bytes_done),
            format_size(p.bytes_total)
        )
    } else {
        crate::trf!("已解压 {}", format_size(p.bytes_done))
    };
    let speed = format_bytes_eta(p.bytes_done, p.bytes_total, elapsed_secs);
    if speed.is_empty() {
        size
    } else {
        format!("{size} · {speed}")
    }
}

pub(crate) fn format_size(bytes: u64) -> String {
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

/// `.z01/.z02/.../.zip` 分卷 ZIP 的总大小与分卷数；不是分卷或分卷不全时返回 None。
pub(crate) fn z01_split_total_size(path: &Path) -> Option<(u64, usize)> {
    let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    if !name.ends_with(".z01") {
        return None;
    }
    let stem = &name[..name.len() - 4];
    let parent = path.parent()?;
    let mut total = 0u64;
    let mut parts = 0usize;
    for entry in std::fs::read_dir(parent).ok()?.flatten() {
        let lname = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let is_zpart = lname.len() == stem.len() + 4
            && lname.starts_with(stem)
            && lname.as_bytes().get(stem.len()) == Some(&b'.')
            && lname.as_bytes().get(stem.len() + 1) == Some(&b'z')
            && lname.as_bytes()[stem.len() + 2..]
                .iter()
                .all(u8::is_ascii_digit);
        if (is_zpart || lname == format!("{stem}.zip")) && entry.path().is_file() {
            if let Ok(md) = entry.metadata() {
                total = total.saturating_add(md.len());
                parts += 1;
            }
        }
    }
    if parts > 1 {
        Some((total, parts))
    } else {
        None
    }
}

/// 从压缩包文件名得到“单独文件夹”的名字（去掉常见压缩后缀）。
pub(crate) fn archive_stem(path: &Path) -> String {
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
        crate::i18n::tr("解压文件").to_string()
    } else {
        name
    }
}

/// 把压缩包内条目名统一成 `/` 分隔、无首尾斜杠、无 `./` 前缀的形式。
pub(crate) fn normalize_entry_name(name: &str) -> String {
    let n = name.replace('\\', "/");
    let n = n.trim_start_matches("./");
    let n = n.trim_start_matches('/');
    let n = n.trim_end_matches('/');
    if n == "." {
        String::new()
    } else {
        n.to_string()
    }
}

/// 构造一条没有压缩包元数据的行（文件夹、盘符，或本机文件的基础部分）。
pub(crate) fn simple_row(
    name: String,
    size_text: String,
    note: String,
    path: String,
    is_dir: bool,
) -> EntryRow {
    let note_detail = note.clone();
    EntryRow {
        name: name.into(),
        size_text: size_text.into(),
        note: note.into(),
        encrypted: false,
        path: path.into(),
        is_dir,
        clickable: true,
        selected: false,
        packed_text: "—".into(),
        modified_text: "—".into(),
        crc_text: "—".into(),
        method_text: "—".into(),
        encrypted_text: "—".into(),
        note_detail: note_detail.into(),
    }
}

pub(crate) fn make_row(e: &formats::EntryInfo, display: String, path: String) -> EntryRow {
    EntryRow {
        name: display.into(),
        size_text: if e.is_dir {
            crate::i18n::tr("文件夹").into()
        } else if e.size_known {
            format_size(e.size).into()
        } else {
            crate::i18n::tr("未知").into()
        },
        note: match (e.encrypted, &e.note) {
            (true, Some(n)) => crate::trf!("已加密 · {n}").into(),
            (true, None) => crate::i18n::tr("已加密").into(),
            (false, Some(n)) => unzip_core::i18n::tr(n).into(),
            (false, None) => "".into(),
        },
        encrypted: e.encrypted,
        path: path.into(),
        is_dir: e.is_dir,
        clickable: true,
        selected: false,
        packed_text: if e.is_dir {
            "—".into()
        } else {
            match e.compressed_size {
                Some(v) => format_size(v).into(),
                None => "—".into(),
            }
        },
        modified_text: e
            .modified
            .map(format_unix_local)
            .unwrap_or_else(|| "—".into())
            .into(),
        crc_text: e
            .crc32
            .map(|c| format!("{c:08X}"))
            .unwrap_or_else(|| "—".into())
            .into(),
        method_text: if e.is_dir {
            "—".into()
        } else {
            e.method.clone().unwrap_or_else(|| "—".into()).into()
        },
        encrypted_text: if e.is_dir {
            "—".into()
        } else if e.encrypted {
            crate::i18n::tr("是").into()
        } else {
            crate::i18n::tr("否").into()
        },
        note_detail: e.note.clone().unwrap_or_default().into(),
    }
}

/// 目录树节点（仅用于把文件夹路径整理成有序的层级结构）。
#[derive(Default)]
pub(crate) struct FolderNode {
    pub(crate) children: BTreeMap<String, FolderNode>,
}

/// 生成左侧目录树：根节点“全部文件” + 所有文件夹（按名称排序、按层级缩进）。
pub(crate) fn build_tree_rows(entries: &[formats::EntryInfo], current_dir: &str) -> Vec<TreeRow> {
    let mut root = FolderNode::default();
    for e in entries {
        let name = normalize_entry_name(&e.name);
        if name.is_empty() {
            continue;
        }
        let mut parts: Vec<&str> = name.split('/').filter(|s| !s.is_empty()).collect();
        if !e.is_dir {
            parts.pop();
        }
        let mut node = &mut root;
        for p in parts {
            node = node.children.entry(p.to_string()).or_default();
        }
    }

    pub(crate) fn walk(
        node: &FolderNode,
        prefix: &str,
        depth: usize,
        current: &str,
        out: &mut Vec<TreeRow>,
    ) {
        for (name, child) in &node.children {
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let label = format!("{}{}", "  ".repeat(depth), name);
            out.push(TreeRow {
                path: path.clone().into(),
                label: label.into(),
                active: path == current,
                has_children: false,
                expanded: true,
            });
            walk(child, &path, depth + 1, current, out);
        }
    }

    let mut out = vec![TreeRow {
        path: "".into(),
        label: crate::i18n::tr("全部文件").into(),
        active: current_dir.is_empty(),
        has_children: false,
        expanded: true,
    }];
    walk(&root, "", 1, current_dir, &mut out);
    out
}

/// 当前文件夹里直接可见的子项：子文件夹（排在前面）+ 文件。
pub(crate) fn rows_for_dir(entries: &[formats::EntryInfo], dir: &str) -> Vec<EntryRow> {
    let prefix = if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    };
    let mut dirs: BTreeMap<String, usize> = BTreeMap::new();
    let mut files: Vec<&formats::EntryInfo> = Vec::new();
    for e in entries {
        let n = normalize_entry_name(&e.name);
        if n.is_empty() {
            continue;
        }
        let Some(rest) = n.strip_prefix(&prefix) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        match rest.find('/') {
            Some(pos) => {
                let seg = &rest[..pos];
                if !seg.is_empty() {
                    dirs.entry(seg.to_string()).or_insert(0);
                }
            }
            None => {
                if e.is_dir {
                    dirs.entry(rest.to_string()).or_insert(0);
                } else {
                    files.push(e);
                }
            }
        }
    }
    let mut out: Vec<EntryRow> = Vec::new();
    for seg in dirs.keys() {
        let path = format!("{prefix}{seg}");
        out.push(simple_row(
            seg.clone(),
            crate::i18n::tr("文件夹").into(),
            "".into(),
            path,
            true,
        ));
    }
    files.sort_by_cached_key(|e| normalize_entry_name(&e.name));
    for e in files {
        let n = normalize_entry_name(&e.name);
        let display = n.strip_prefix(&prefix).unwrap_or(&n).to_string();
        out.push(make_row(e, display, n));
    }
    out
}

/// 按文件名搜索整个压缩包：忽略大小写，结果显示完整路径。
pub(crate) fn rows_for_search(entries: &[formats::EntryInfo], query: &str) -> Vec<EntryRow> {
    let q = query.to_lowercase();
    entries
        .iter()
        .filter_map(|e| {
            let n = normalize_entry_name(&e.name);
            if n.is_empty() || !n.to_lowercase().contains(&q) {
                return None;
            }
            let display = n.clone();
            Some(make_row(e, display, n))
        })
        .collect()
}

pub(crate) fn breadcrumb_for(dir: &str) -> String {
    if dir.is_empty() {
        return crate::i18n::tr("全部文件").into();
    }
    let mut s = String::from(crate::i18n::tr("全部文件"));
    for p in dir.split('/').filter(|x| !x.is_empty()) {
        s.push_str(" / ");
        s.push_str(p);
    }
    s
}

/// 判断一个本地文件是否是支持的压缩包（用于本机浏览时点击直接打开）。
pub(crate) fn is_archive_file(p: &Path) -> bool {
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    // 常见连续分卷：xxx.zip.001 / xxx.7z.001 / xxx.rar.001 等
    if let Some(base) = name.strip_suffix(".001") {
        const SPLIT_BASE: [&str; 17] = [
            ".zip", ".7z", ".rar", ".tar", ".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz",
            ".gz", ".bz2", ".xz", ".zst", ".tbz2", ".tbz", ".txz", ".tzst",
        ];
        return SPLIT_BASE.iter().any(|s| base.ends_with(s));
    }
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "zip"
            | "z01"
            | "7z"
            | "rar"
            | "tar"
            | "gz"
            | "tgz"
            | "bz2"
            | "tbz2"
            | "tbz"
            | "xz"
            | "txz"
            | "zst"
            | "tzst"
    )
}

/// 列出本机存在的盘符，例如 [(‘C’, “C盘”), (‘D’, “D盘”)]。
pub(crate) fn available_drives() -> Vec<(char, String)> {
    ('A'..='Z')
        .filter_map(|c| {
            let root = format!("{c}:\\");
            if Path::new(&root).exists() {
                Some((c, crate::trf!("{c}盘")))
            } else {
                None
            }
        })
        .collect()
}

pub(crate) fn local_breadcrumb(dir: Option<&Path>) -> String {
    let Some(dir) = dir else {
        return crate::i18n::tr("此电脑").into();
    };
    let s = dir.to_string_lossy();
    let mut parts = s.split(['\\', '/']).filter(|x| !x.is_empty());
    let root = parts.next().unwrap_or("");
    let letter = root.trim_end_matches(':').to_ascii_uppercase();
    let mut out = if letter.len() == 1 {
        crate::trf!("{letter}盘")
    } else {
        root.to_string()
    };
    for p in parts {
        out.push_str(" / ");
        out.push_str(p);
    }
    out
}

/// 文件名是否以点开头（类 Unix 习惯的隐藏文件）。
pub(crate) fn is_hidden_name(name: &str) -> bool {
    name.starts_with('.')
}

#[cfg(windows)]
pub(crate) fn has_hidden_or_system_attr(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
    meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
}

#[cfg(not(windows))]
pub(crate) fn has_hidden_or_system_attr(_meta: &std::fs::Metadata) -> bool {
    false
}

/// 本机文件浏览是否应跳过该项：Windows 隐藏/系统属性文件，以及点开头的隐藏项。
pub(crate) fn is_hidden_entry(path: &Path, name: &str) -> bool {
    if is_hidden_name(name) {
        return true;
    }
    std::fs::symlink_metadata(path)
        .map(|m| has_hidden_or_system_attr(&m))
        .unwrap_or(false)
}

/// 本机浏览：`dir` 为 None 时显示磁盘列表（此电脑），否则显示该文件夹内容。
pub(crate) fn local_rows(dir: Option<&Path>) -> Vec<EntryRow> {
    let Some(dir) = dir else {
        return available_drives()
            .into_iter()
            .map(|(c, label)| {
                simple_row(
                    label,
                    crate::i18n::tr("磁盘").into(),
                    "".into(),
                    format!("{c}:\\"),
                    true,
                )
            })
            .collect();
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<(String, PathBuf)> = Vec::new();
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for e in rd.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if is_hidden_entry(&path, &name) {
            continue;
        }
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir {
            dirs.push((name, path));
        } else {
            files.push((name, path));
        }
    }
    dirs.sort_by_cached_key(|a| a.0.to_lowercase());
    files.sort_by_cached_key(|a| a.0.to_lowercase());
    let mut out: Vec<EntryRow> = Vec::new();
    for (name, path) in dirs {
        let mut row = simple_row(
            name,
            crate::i18n::tr("文件夹").into(),
            "".into(),
            path.to_string_lossy().into_owned(),
            true,
        );
        row.modified_text = std::fs::metadata(&path)
            .ok()
            .and_then(|m| m.modified().ok())
            .map(format_local_datetime)
            .unwrap_or_else(|| "—".into())
            .into();
        out.push(row);
    }
    for (name, path) in files {
        let md = std::fs::metadata(&path).ok();
        let size = md.as_ref().map(|m| m.len()).unwrap_or(0);
        let modified_text = md
            .as_ref()
            .and_then(|m| m.modified().ok())
            .map(format_local_datetime)
            .unwrap_or_else(|| "—".into());
        let arc = is_archive_file(&path);
        let note = if arc {
            crate::i18n::tr("压缩包 · 双击打开").to_string()
        } else {
            String::new()
        };
        let mut row = simple_row(
            name,
            format_size(size),
            note,
            path.to_string_lossy().into_owned(),
            false,
        );
        row.modified_text = modified_text.into();
        row.encrypted_text = crate::i18n::tr("否").into();
        out.push(row);
    }
    out
}

/// 目录下是否存在子文件夹（用于决定左侧树节点是否显示展开箭头）。
pub(crate) fn dir_has_subdir(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten().any(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let path = e.path();
                !is_hidden_entry(&path, &name) && e.file_type().map(|t| t.is_dir()).unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

/// 本机目录树的子节点（按名称排序、按深度缩进）。
pub(crate) fn walk_local_tree(
    dir: &Path,
    depth: usize,
    current: Option<&Path>,
    expanded: &HashSet<PathBuf>,
    out: &mut Vec<TreeRow>,
) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut subs: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|(name, path)| !is_hidden_entry(path, name))
        .collect();
    subs.sort_by_cached_key(|a| a.0.to_lowercase());
    for (name, path) in subs {
        let has = dir_has_subdir(&path);
        let is_exp = expanded.contains(&path);
        out.push(TreeRow {
            path: path.to_string_lossy().into_owned().into(),
            label: format!("{}{name}", "  ".repeat(depth)).into(),
            active: current == Some(path.as_path()),
            has_children: has,
            expanded: is_exp,
        });
        if has && is_exp {
            walk_local_tree(&path, depth + 1, current, expanded, out);
        }
    }
}

/// 本机模式的左侧目录树：盘符 + 已展开的文件夹层级。
pub(crate) fn local_tree_rows(current: Option<&Path>, expanded: &HashSet<PathBuf>) -> Vec<TreeRow> {
    let mut out = Vec::new();
    for (c, label) in available_drives() {
        let root = PathBuf::from(format!("{c}:\\"));
        let has = dir_has_subdir(&root);
        let is_exp = expanded.contains(&root);
        out.push(TreeRow {
            path: root.to_string_lossy().into_owned().into(),
            label: label.into(),
            active: current == Some(root.as_path()),
            has_children: has,
            expanded: is_exp,
        });
        if has && is_exp {
            walk_local_tree(&root, 1, current, expanded, &mut out);
        }
    }
    out
}

/// 把当前目录的所有上级路径加入展开集合，保证树里能看到当前位置。
pub(crate) fn expand_ancestors(expanded: &mut HashSet<PathBuf>, dir: &Path) {
    expanded.insert(dir.to_path_buf());
    for anc in dir.ancestors().skip(1) {
        if anc.parent().is_some() {
            expanded.insert(anc.to_path_buf());
        }
    }
}

/// 本机模式的面包屑：此电脑 › C盘 › 文件夹 › …
pub(crate) fn local_crumbs(dir: Option<&Path>) -> Vec<Crumb> {
    let mut out = vec![Crumb {
        label: crate::i18n::tr("此电脑").into(),
        path: "".into(),
        clickable: dir.is_some(),
        sep: false,
    }];
    let Some(dir) = dir else {
        return out;
    };
    let mut prefix = PathBuf::new();
    let mut drive_label = String::new();
    for comp in dir.components() {
        match comp {
            std::path::Component::Prefix(p) => {
                let s = p.as_os_str().to_string_lossy().into_owned();
                drive_label = crate::trf!(
                    "{}盘",
                    s.trim_end_matches([':', '\\', '/']).to_ascii_uppercase()
                );
                prefix.push(p.as_os_str());
            }
            std::path::Component::RootDir => {
                prefix.push("\\");
                if !drive_label.is_empty() {
                    out.push(Crumb {
                        label: drive_label.clone().into(),
                        path: prefix.to_string_lossy().into_owned().into(),
                        clickable: true,
                        sep: true,
                    });
                }
            }
            std::path::Component::Normal(n) => {
                prefix.push(n);
                out.push(Crumb {
                    label: n.to_string_lossy().into_owned().into(),
                    path: prefix.to_string_lossy().into_owned().into(),
                    clickable: true,
                    sep: true,
                });
            }
            _ => {}
        }
    }
    if let Some(last) = out.last_mut() {
        last.clickable = false;
    }
    out
}
/// 压缩包模式的面包屑：全部文件 › a › b
pub(crate) fn archive_crumbs(dir: &str) -> Vec<Crumb> {
    let mut out = vec![Crumb {
        label: crate::i18n::tr("全部文件").into(),
        path: "".into(),
        clickable: !dir.is_empty(),
        sep: false,
    }];
    let parts: Vec<&str> = dir.split('/').filter(|x| !x.is_empty()).collect();
    let mut acc = String::new();
    for (i, p) in parts.iter().enumerate() {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(p);
        out.push(Crumb {
            label: (*p).into(),
            path: acc.clone().into(),
            clickable: i + 1 < parts.len(),
            sep: true,
        });
    }
    out
}
