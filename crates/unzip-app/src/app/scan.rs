use super::*;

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
