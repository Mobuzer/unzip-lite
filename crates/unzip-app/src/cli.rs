use std::path::{Path, PathBuf};

use crate::app::BatchItem;
use crate::*;

/// 启动方式：普通打开界面、直接打开某个压缩包、或右键菜单触发“自动解压到指定位置”。
pub(crate) enum StartMode {
    Normal,
    Open {
        archive: PathBuf,
    },
    AutoExtract {
        archive: PathBuf,
        dest: PathBuf,
    },
    /// 资源管理器“发送到”/命令行传入多个压缩包：依次批量解压。
    BatchExtract {
        items: Vec<BatchItem>,
    },
}

pub(crate) fn parse_args() -> StartMode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--lang" => {
                i += 2;
            }
            "--batch-here" | "--batch-folder" => {
                let subfolder = args[i] == "--batch-folder";
                let items: Vec<BatchItem> = args[i + 1..]
                    .iter()
                    .filter(|a| !a.starts_with("--"))
                    .map(PathBuf::from)
                    .filter(|p| p.is_file())
                    .map(|archive| {
                        let parent = archive
                            .parent()
                            .filter(|x| !x.as_os_str().is_empty())
                            .map(Path::to_path_buf)
                            .unwrap_or_else(|| PathBuf::from("."));
                        let dest = if subfolder {
                            parent.join(archive_stem(&archive))
                        } else {
                            parent
                        };
                        BatchItem { archive, dest }
                    })
                    .collect();
                if items.is_empty() {
                    return StartMode::Normal;
                }
                return StartMode::BatchExtract { items };
            }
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

pub(crate) fn detect_english() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--lang" {
            if let Some(v) = args.get(i + 1) {
                if v.eq_ignore_ascii_case("en") || v.to_ascii_lowercase().starts_with("en") {
                    return true;
                }
                if v.eq_ignore_ascii_case("zh") || v.starts_with("zh") {
                    return false;
                }
            }
            i += 2;
            continue;
        }
        if let Some(v) = args[i].strip_prefix("--lang=") {
            if v.to_ascii_lowercase().starts_with("en") {
                return true;
            }
            if v.starts_with("zh") {
                return false;
            }
        }
        i += 1;
    }
    if let Ok(v) = std::env::var("UNZIPLITE_LANG") {
        if v.to_ascii_lowercase().starts_with("en") {
            return true;
        }
        if v.starts_with("zh") {
            return false;
        }
    }
    // 安装时选择的语言（安装程序写入程序目录的 language.txt）决定界面语言。
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Ok(text) = std::fs::read_to_string(dir.join("language.txt")) {
                let v = text.trim().to_ascii_lowercase();
                if v.starts_with("en") {
                    return true;
                }
                if v.starts_with("zh") {
                    return false;
                }
            }
        }
    }
    false
}
