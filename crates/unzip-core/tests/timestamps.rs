//! 集成测试：解压后应恢复压缩包内文件的原始修改时间。

use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use unzip_core::formats::{extract, ExtractOptions, OverwritePolicy};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "unzip_lite_ts_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn tar_restores_original_mtime() {
    let dir = temp_dir("tar");
    let tar_path = dir.join("ts.tar");
    let mtime: u64 = 1_600_000_123; // 2020-09-13 12:28:43 UTC
    {
        let f = std::fs::File::create(&tar_path).unwrap();
        let mut builder = tar::Builder::new(f);
        let data = b"hello timestamp";
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(mtime);
        builder
            .append_data(&mut header, "ts.txt", &data[..])
            .unwrap();
        builder.finish().unwrap();
    }

    let dest = dir.join("out");
    let mut opts = ExtractOptions::new(&dest);
    opts.overwrite = OverwritePolicy::Overwrite;
    extract(&tar_path, &opts, None).unwrap();

    let modified = std::fs::metadata(dest.join("ts.txt"))
        .unwrap()
        .modified()
        .unwrap();
    let expected = UNIX_EPOCH + Duration::from_secs(mtime);
    assert_eq!(modified, expected, "TAR 解压后应保留原修改时间");

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
fn windows_local_to_system_time(
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
) -> SystemTime {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime,
    };

    let local = SYSTEMTIME {
        wYear: year,
        wMonth: month,
        wDayOfWeek: 0,
        wDay: day,
        wHour: hour,
        wMinute: minute,
        wSecond: second,
        wMilliseconds: 0,
    };
    let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
    let mut ft = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    unsafe {
        assert_ne!(
            TzSpecificLocalTimeToSystemTime(std::ptr::null(), &local, &mut utc),
            0
        );
        assert_ne!(SystemTimeToFileTime(&utc, &mut ft), 0);
    }
    let raw = ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
    const DIFF: u64 = 11_644_473_600 * 10_000_000;
    let d = raw - DIFF;
    UNIX_EPOCH + Duration::new(d / 10_000_000, ((d % 10_000_000) * 100) as u32)
}

#[test]
fn zip_restores_dos_local_mtime() {
    let dir = temp_dir("zip");
    let zip_path = dir.join("ts.zip");
    {
        let f = std::fs::File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(
                zip::DateTime::from_date_and_time(2021, 6, 15, 12, 30, 44).unwrap(),
            );
        zw.start_file("ts.txt", opts).unwrap();
        zw.write_all(b"hello timestamp").unwrap();
        zw.finish().unwrap();
    }

    let dest = dir.join("out");
    let mut opts = ExtractOptions::new(&dest);
    opts.overwrite = OverwritePolicy::Overwrite;
    extract(&zip_path, &opts, None).unwrap();

    let modified = std::fs::metadata(dest.join("ts.txt"))
        .unwrap()
        .modified()
        .unwrap();
    #[cfg(windows)]
    let expected = windows_local_to_system_time(2021, 6, 15, 12, 30, 44);
    #[cfg(not(windows))]
    let expected = UNIX_EPOCH + Duration::from_secs(1_623_760_244);
    // ZIP 的 DOS 时间只有 2 秒精度，这里秒数为偶数，允许有 1 秒内的舍入误差
    let diff = modified
        .duration_since(expected)
        .or_else(|e| Ok::<_, std::convert::Infallible>(e.duration()))
        .unwrap();
    assert!(diff <= Duration::from_secs(1), "ZIP 解压后修改时间偏差过大：{diff:?}");
    assert!(
        modified > UNIX_EPOCH + Duration::from_secs(1_600_000_000),
        "不应保持为解压时的当前时间"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
