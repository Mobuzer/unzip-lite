use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("RC") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(kits)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    versions.reverse();
    for v in versions {
        let rc = v.join(r"x64\rc.exe");
        if rc.is_file() {
            return Some(rc);
        }
    }
    None
}

fn main() {
    slint_build::compile("ui/app.slint").expect("Slint 界面编译失败");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/app.rc");

    #[cfg(target_os = "windows")]
    {
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            if let Some(rc) = find_rc() {
                let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("unzip-lite.res");
                let status = Command::new(&rc)
                    .arg("/nologo")
                    .arg("/fo")
                    .arg(&out)
                    .arg("assets/app.rc")
                    .status();
                match status {
                    Ok(s) if s.success() => {
                        println!("cargo:rustc-link-arg-bins={}", out.display());
                    }
                    Ok(s) => panic!("rc.exe 编译图标资源失败（退出码 {s}）"),
                    Err(e) => panic!("无法启动 rc.exe：{e}"),
                }
            } else {
                println!("cargo:warning=未找到 rc.exe，生成的程序不含图标与版本信息");
            }
        }
    }
}
