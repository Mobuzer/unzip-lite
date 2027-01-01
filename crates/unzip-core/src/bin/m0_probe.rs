//! M0 技术验证探针：对 m0_fixtures 里的样本逐个列表 / 解压 / 校验 / 错误路径测试。
//!
//! 用法：cargo run -p unzip-core --bin m0_probe -- <fixtures目录> <输出目录>

use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use unzip_core::formats::{self, ExtractOptions, ExtractSummary, OverwritePolicy};
use unzip_core::UnzipError;

struct Report {
    rows: Vec<(String, String, String)>,
}

impl Report {
    fn new() -> Self {
        Self { rows: Vec::new() }
    }

    fn case(&mut self, name: &str, f: impl FnOnce() -> Result<String, String>) {
        let r = catch_unwind(AssertUnwindSafe(f));
        let (status, detail) = match r {
            Ok(Ok(d)) => ("通过", d),
            Ok(Err(e)) => ("失败", e),
            Err(_) => ("崩溃(PANIC)", "发生 panic".to_string()),
        };
        println!("[{status}] {name}: {detail}");
        self.rows
            .push((name.to_string(), status.to_string(), detail));
    }

    fn failed(&self) -> usize {
        self.rows.iter().filter(|(_, s, _)| s != "通过").count()
    }
}

fn classify(e: &UnzipError) -> &'static str {
    match e {
        UnzipError::Io(_) => "Io",
        UnzipError::UnsupportedFormat => "UnsupportedFormat",
        UnzipError::Corrupt(_) => "Corrupt",
        UnzipError::ChecksumMismatch(_) => "ChecksumMismatch",
        UnzipError::Truncated(_) => "Truncated",
        UnzipError::MissingVolume(_) => "MissingVolume",
        UnzipError::PasswordRequired => "PasswordRequired",
        UnzipError::WrongPassword => "WrongPassword",
        UnzipError::RarEncrypted => "RarEncrypted",
        UnzipError::UnsafePath(_) => "UnsafePath",
        UnzipError::Conflict(_) => "Conflict",
        UnzipError::Cancelled => "Cancelled",
        UnzipError::Other(_) => "Other",
    }
}

fn expect_err(file: &Path, dest: &Path, pw: Option<&str>, want: &str) -> Result<String, String> {
    let _ = fs::remove_dir_all(dest);
    let mut opts = ExtractOptions::new(dest);
    opts.password = pw;
    opts.overwrite = OverwritePolicy::Overwrite;
    match formats::extract(file, &opts, None) {
        Ok(s) => Err(format!("预期失败但成功了：{:?}", s)),
        Err(e) => {
            let cat = classify(&e);
            if cat == want {
                Ok(format!("按预期拒绝：[{cat}] {e}"))
            } else {
                Err(format!("错误类型不符：预期 {want}，实际 [{cat}] {e}"))
            }
        }
    }
}

fn expect_list_err(file: &Path, pw: Option<&str>, want: &str) -> Result<String, String> {
    match formats::list(file, pw) {
        Ok(v) => Err(format!("预期列表失败但成功了：{} 条", v.len())),
        Err(e) => {
            let cat = classify(&e);
            if cat == want {
                Ok(format!("按预期拒绝：[{cat}] {e}"))
            } else {
                Err(format!("错误类型不符：预期 {want}，实际 [{cat}] {e}"))
            }
        }
    }
}

fn verify_tree(dest: &Path, src: &Path) -> Result<(), String> {
    for rel in ["hello.txt", "中文资料/说明.txt", "数据/data.bin"] {
        let a = fs::read(src.join(rel)).map_err(|e| format!("读源文件 {rel} 失败：{e}"))?;
        let b = fs::read(dest.join(rel)).map_err(|e| format!("缺少解压文件 {rel}：{e}"))?;
        if a != b {
            return Err(format!("内容不一致：{rel}"));
        }
    }
    Ok(())
}

fn extract_ok(
    file: &Path,
    dest: &Path,
    src: Option<&Path>,
    pw: Option<&str>,
) -> Result<String, String> {
    let _ = fs::remove_dir_all(dest);
    let mut opts = ExtractOptions::new(dest);
    opts.password = pw;
    opts.overwrite = OverwritePolicy::Overwrite;
    let s: ExtractSummary = formats::extract(file, &opts, None).map_err(|e| format!("{e}"))?;
    if let Some(src) = src {
        verify_tree(dest, src)?;
    }
    Ok(format!(
        "写入 {} 个文件，跳过 {} 个，共 {} 字节，内容校验通过",
        s.files_written, s.files_skipped, s.bytes_written
    ))
}

fn list_ok(file: &Path, pw: Option<&str>) -> Result<String, String> {
    let entries = formats::list(file, pw).map_err(|e| format!("{e}"))?;
    Ok(format!(
        "{} 个条目，首个：{}（{} 字节）",
        entries.len(),
        entries.first().map(|e| e.name.as_str()).unwrap_or("-"),
        entries.first().map(|e| e.size).unwrap_or(0)
    ))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let fixtures = PathBuf::from(args.get(1).expect("缺少 fixtures 目录"));
    let out = PathBuf::from(args.get(2).expect("缺少输出目录"));
    let fx = fixtures.as_path();
    let src = fx.join("src");
    let dest_root = out.join("extracted");
    fs::create_dir_all(&dest_root).expect("创建解压输出目录失败");
    let mut r = Report::new();

    // ---------- 列表 ----------
    for (case, file, pw) in [
        ("列表：zip_plain", "zip_plain.zip", None),
        ("列表：zip_gbk", "zip_gbk.zip", None),
        ("列表：zip_zipcrypto", "zip_zipcrypto.zip", None),
        ("列表：zip_aes256", "zip_aes256.zip", None),
        ("列表：sevenz_plain", "sevenz_plain.7z", None),
        ("列表：sevenz_aes", "sevenz_aes.7z", None),
        (
            "列表：sevenz_aes_hdr（带密码）",
            "sevenz_aes_hdr.7z",
            Some("123456"),
        ),
        ("列表：tar_plain", "tar_plain.tar", None),
        ("列表：tar_gz", "tar_gz.tar.gz", None),
        ("列表：tar_bz2", "tar_bz2.tar.bz2", None),
        ("列表：tar_xz", "tar_xz.tar.xz", None),
        ("列表：tar_zst", "tar_zst.tar.zst", None),
        ("列表：single_gz", "single_hello.txt.gz", None),
        ("列表：single_bz2", "single_hello.txt.bz2", None),
        ("列表：single_xz", "single_hello.txt.xz", None),
        ("列表：single_zst", "single_hello.txt.zst", None),
        ("列表：rar4_normal", "rar4_normal.rar", None),
        ("列表：rar4_unicode", "rar4_unicode.rar", None),
        ("列表：rar5_stored", "rar5_stored.rar", None),
        ("列表：rar5_compressed", "rar5_compressed.rar", None),
        ("列表：rar5_multiple_files", "rar5_multiple_files.rar", None),
    ] {
        let file = fx.join(file);
        r.case(case, move || list_ok(&file, pw));
    }

    // ---------- 解压 + 内容校验 ----------
    for (case, file, pw) in [
        ("解压：zip_plain", "zip_plain.zip", None),
        (
            "解压：zip_zipcrypto（密码 123456）",
            "zip_zipcrypto.zip",
            Some("123456"),
        ),
        (
            "解压：zip_aes256（密码 123456）",
            "zip_aes256.zip",
            Some("123456"),
        ),
        ("解压：sevenz_plain", "sevenz_plain.7z", None),
        (
            "解压：sevenz_aes（密码 123456）",
            "sevenz_aes.7z",
            Some("123456"),
        ),
        (
            "解压：sevenz_aes_hdr（密码 123456）",
            "sevenz_aes_hdr.7z",
            Some("123456"),
        ),
        ("解压：tar_plain", "tar_plain.tar", None),
        ("解压：tar_gz", "tar_gz.tar.gz", None),
        ("解压：tar_bz2", "tar_bz2.tar.bz2", None),
        ("解压：tar_xz", "tar_xz.tar.xz", None),
        ("解压：tar_zst", "tar_zst.tar.zst", None),
    ] {
        let file = fx.join(file);
        let dest = dest_root.join(
            file.file_name()
                .unwrap()
                .to_string_lossy()
                .replace('.', "_"),
        );
        let src = src.clone();
        r.case(case, move || extract_ok(&file, &dest, Some(&src), pw));
    }

    // 单文件流：解压出来的 hello.txt 必须和源文件逐字节一致
    for (case, file) in [
        ("解压：single_gz", "single_hello.txt.gz"),
        ("解压：single_bz2", "single_hello.txt.bz2"),
        ("解压：single_xz", "single_hello.txt.xz"),
        ("解压：single_zst", "single_hello.txt.zst"),
    ] {
        let file = fx.join(file);
        let dest = dest_root.join(
            file.file_name()
                .unwrap()
                .to_string_lossy()
                .replace('.', "_"),
        );
        let hello = src.join("hello.txt");
        r.case(case, move || {
            let _ = fs::remove_dir_all(&dest);
            let mut opts = ExtractOptions::new(&dest);
            opts.overwrite = OverwritePolicy::Overwrite;
            let s = formats::extract(&file, &opts, None).map_err(|e| format!("{e}"))?;
            let expect = fs::read(&hello).map_err(|e| e.to_string())?;
            // single_hello.txt.gz 去掉压缩后缀后得到 single_hello.txt
            let got = fs::read(dest.join("single_hello.txt"))
                .map_err(|e| format!("未生成 single_hello.txt：{e}"))?;
            if expect != got {
                return Err("解压内容与源文件不一致".to_string());
            }
            Ok(format!("单文件解压一致（{} 字节）", s.bytes_written))
        });
    }

    // GBK 文件名
    r.case("解压：zip_gbk 中文文件名", || {
        let file = fx.join("zip_gbk.zip");
        let dest = dest_root.join("zip_gbk");
        let _ = fs::remove_dir_all(&dest);
        let mut opts = ExtractOptions::new(&dest);
        opts.overwrite = OverwritePolicy::Overwrite;
        formats::extract(&file, &opts, None).map_err(|e| format!("{e}"))?;
        let a =
            fs::read(dest.join("中文文件.txt")).map_err(|e| format!("缺少 中文文件.txt：{e}"))?;
        let b = fs::read(dest.join("目录").join("子文件.txt"))
            .map_err(|e| format!("缺少 目录/子文件.txt：{e}"))?;
        if a != "GBK 文件名测试\n".as_bytes() || b != "子目录里的中文文件\n".as_bytes()
        {
            return Err("GBK 文件名解压内容不一致".to_string());
        }
        let entries = formats::list(&file, None).map_err(|e| format!("{e}"))?;
        let notes: Vec<String> = entries
            .iter()
            .map(|e| format!("{}←{}", e.name, e.note.clone().unwrap_or_default()))
            .collect();
        Ok(format!("中文名解码正确：{}", notes.join("；")))
    });

    // ---------- 密码相关错误 ----------
    r.case("错误：zip_zipcrypto 无密码", || {
        expect_err(
            &fx.join("zip_zipcrypto.zip"),
            &dest_root.join("err"),
            None,
            "PasswordRequired",
        )
    });
    r.case("错误：zip_zipcrypto 密码错误", || {
        expect_err(
            &fx.join("zip_zipcrypto.zip"),
            &dest_root.join("err"),
            Some("000000"),
            "WrongPassword",
        )
    });
    r.case("错误：zip_aes256 无密码", || {
        expect_err(
            &fx.join("zip_aes256.zip"),
            &dest_root.join("err"),
            None,
            "PasswordRequired",
        )
    });
    r.case("错误：zip_aes256 密码错误", || {
        expect_err(
            &fx.join("zip_aes256.zip"),
            &dest_root.join("err"),
            Some("000000"),
            "WrongPassword",
        )
    });
    r.case("错误：sevenz_aes 无密码", || {
        expect_err(
            &fx.join("sevenz_aes.7z"),
            &dest_root.join("err"),
            None,
            "PasswordRequired",
        )
    });
    r.case("错误：sevenz_aes 密码错误", || {
        expect_err(
            &fx.join("sevenz_aes.7z"),
            &dest_root.join("err"),
            Some("000000"),
            "WrongPassword",
        )
    });
    r.case("错误：sevenz_aes_hdr 无密码列表", || {
        expect_list_err(&fx.join("sevenz_aes_hdr.7z"), None, "PasswordRequired")
    });
    r.case("错误：sevenz_aes_hdr 无密码解压", || {
        expect_err(
            &fx.join("sevenz_aes_hdr.7z"),
            &dest_root.join("err"),
            None,
            "PasswordRequired",
        )
    });
    r.case("错误：sevenz_aes_hdr 密码错误", || {
        expect_err(
            &fx.join("sevenz_aes_hdr.7z"),
            &dest_root.join("err"),
            Some("000000"),
            "WrongPassword",
        )
    });

    // ---------- RAR ----------
    for (case, file) in [
        ("解压：rar4_normal", "rar4_normal.rar"),
        ("解压：rar4_unicode", "rar4_unicode.rar"),
        ("解压：rar5_stored", "rar5_stored.rar"),
        ("解压：rar5_compressed", "rar5_compressed.rar"),
        ("解压：rar5_multiple_files", "rar5_multiple_files.rar"),
    ] {
        let file = fx.join(file);
        let dest = dest_root.join(
            file.file_name()
                .unwrap()
                .to_string_lossy()
                .replace('.', "_"),
        );
        r.case(case, move || extract_ok(&file, &dest, None, None));
    }
    r.case("错误：rar4_encrypted（普通样本）", || {
        expect_err(
            &fx.join("rar4_encrypted.rar"),
            &dest_root.join("err"),
            None,
            "RarEncrypted",
        )
    });
    r.case("错误：rar5_encrypted（普通样本）", || {
        expect_err(
            &fx.join("rar5_encrypted.rar"),
            &dest_root.join("err"),
            None,
            "RarEncrypted",
        )
    });
    r.case("错误：rar5_encrypted_names 列表", || {
        expect_list_err(&fx.join("rar5_encrypted_names.rar"), None, "RarEncrypted")
    });

    // ---------- 安全与健壮性 ----------
    r.case("安全：zip 路径穿越必须拦截", || {
        let dest = dest_root.join("evil");
        let _ = fs::remove_dir_all(&dest);
        fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
        let mut opts = ExtractOptions::new(&dest);
        opts.overwrite = OverwritePolicy::Overwrite;
        let res = formats::extract(&fx.join("evil_traversal.zip"), &opts, None);
        let outside = dest.parent().unwrap().join("evil.txt");
        let outside2 = dest.parent().unwrap().parent().unwrap().join("evil2.txt");
        match res {
            Err(UnzipError::UnsafePath(p)) => {
                if outside.exists() || outside2.exists() {
                    return Err("拦截了但仍写出了越界文件！".to_string());
                }
                Ok(format!("已拦截越界路径 {p}，未写出任何越界文件"))
            }
            Err(e) => Err(format!("错误类型不符：{}", e)),
            Ok(s) => Err(format!("危险：竟然解压成功 {:?}", s)),
        }
    });
    r.case("健壮性：corrupt.zip 不崩溃", || {
        let dest = dest_root.join("corrupt");
        let _ = fs::remove_dir_all(&dest);
        match formats::extract(&fx.join("corrupt.zip"), &ExtractOptions::new(&dest), None) {
            Ok(_) => Err("伪造包竟然解压成功".to_string()),
            Err(e) => Ok(format!("已报错且未崩溃：[{}] {e}", classify(&e))),
        }
    });
    r.case("健壮性：取消解压", || {
        let dest = dest_root.join("cancel");
        let _ = fs::remove_dir_all(&dest);
        let mut opts = ExtractOptions::new(&dest);
        opts.overwrite = OverwritePolicy::Overwrite;
        let mut calls = 0;
        let mut cb = |_p: &formats::Progress| {
            calls += 1;
            false
        };
        match formats::extract(&fx.join("zip_plain.zip"), &opts, Some(&mut cb)) {
            Err(UnzipError::Cancelled) => {
                Ok(format!("第一次进度回调即取消成功（回调 {calls} 次）"))
            }
            other => Err(format!("未按预期取消：{other:?}")),
        }
    });
    r.case("覆盖策略：Ask 遇同名返回 Conflict", || {
        let dest = dest_root.join("zip_plain_zip");
        // 复用前面解压好的目录
        let mut opts = ExtractOptions::new(&dest);
        opts.overwrite = OverwritePolicy::Ask;
        match formats::extract(&fx.join("zip_plain.zip"), &opts, None) {
            Err(UnzipError::Conflict(p)) => Ok(format!("按预期冲突：{p}")),
            other => Err(format!("未按预期冲突：{other:?}")),
        }
    });
    r.case("覆盖策略：Rename 生成新文件名", || {
        let dest = dest_root.join("zip_plain_zip");
        let mut opts = ExtractOptions::new(&dest);
        opts.overwrite = OverwritePolicy::Rename;
        formats::extract(&fx.join("zip_plain.zip"), &opts, None).map_err(|e| format!("{e}"))?;
        if dest.join("hello (1).txt").exists() {
            Ok("同名文件改名为 hello (1).txt".to_string())
        } else {
            Err("未生成 hello (1).txt".to_string())
        }
    });

    // ---------- 输出 Markdown ----------
    let mut md = String::from("| 用例 | 结果 | 详情 |\n|---|---|---|\n");
    for (name, status, detail) in &r.rows {
        md.push_str(&format!(
            "| {name} | {status} | {} |\n",
            detail.replace('|', "\\|")
        ));
    }
    fs::write(out.join("m0_results.md"), md).expect("写入结果失败");
    println!(
        "\n共 {} 项，失败/崩溃 {} 项。结果已写入 {}",
        r.rows.len(),
        r.failed(),
        out.join("m0_results.md").display()
    );
    if r.failed() > 0 {
        std::process::exit(1);
    }
}
