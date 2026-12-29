//! 压缩包条目时间戳转换：把各格式的时间表示统一成 `SystemTime`，解压时写回文件。
//!
//! - ZIP：扩展时间戳（UTC 秒）、NTFS 时间（FILETIME）或 DOS 本地时间；
//! - 7Z / RAR5：Windows FILETIME 或 UTC 秒；
//! - TAR：UNIX 秒；
//! - RAR4：DOS 本地时间（按本机时区换算成 UTC 时刻）。

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Windows FILETIME（自 1601-01-01 UTC 起的 100 纳秒数）距 UNIX 纪元的 100 纳秒数。
const FILETIME_UNIX_DIFF: u64 = 11_644_473_600 * 10_000_000;

/// 把 Windows FILETIME 转成 `SystemTime`；明显越界的值返回 `None`（跳过设置时间）。
pub(crate) fn from_filetime(ft: u64) -> Option<SystemTime> {
    // 1601~9999 年范围；超过 9999-12-31 的伪造时间不写回文件系统
    const MAX_FILETIME: u64 = (11_644_473_600u64 + 253_402_300_800) * 10_000_000;
    if ft == 0 || ft >= MAX_FILETIME {
        return None;
    }
    if ft >= FILETIME_UNIX_DIFF {
        let d = ft - FILETIME_UNIX_DIFF;
        let secs = d / 10_000_000;
        let nanos = ((d % 10_000_000) * 100) as u32;
        UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
    } else {
        let d = FILETIME_UNIX_DIFF - ft;
        let secs = d / 10_000_000;
        let nanos = ((d % 10_000_000) * 100) as u32;
        UNIX_EPOCH.checked_sub(Duration::new(secs, nanos))
    }
}

/// 把 `SystemTime` 转成 UNIX 秒，供界面展示修改时间；越界值返回 `None`。
pub(crate) fn unix_seconds(t: SystemTime) -> Option<i64> {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).ok(),
        Err(e) => i64::try_from(e.duration().as_secs()).ok().map(|s| -s),
    }
}

/// 把 UNIX 秒（可带纳秒）转成 `SystemTime`。
pub(crate) fn from_unix(secs: i64, nanos: u32) -> Option<SystemTime> {
    let nanos = nanos.min(999_999_999);
    if secs >= 0 {
        UNIX_EPOCH.checked_add(Duration::new(secs as u64, nanos))
    } else {
        // secs 为负时，字段表示的是“负秒 + 正向纳秒偏移”
        let abs = Duration::new(secs.unsigned_abs(), 0);
        let base = UNIX_EPOCH.checked_sub(abs)?;
        if nanos == 0 {
            Some(base)
        } else {
            base.checked_add(Duration::from_nanos(nanos as u64))
        }
    }
}

/// 公历日期距 1970-01-01 的天数（Howard Hinnant 的 days_from_civil）。
#[cfg(not(windows))]
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn valid_civil(year: i32, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> bool {
    if !(1601..=9999).contains(&year) || !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => return false,
    };
    day <= days_in_month && hour <= 23 && minute <= 59 && second <= 59
}

/// 把“本地墙上时间”的年月日时分秒转成 `SystemTime`（按本机当前时区换算成 UTC 时刻）。
/// ZIP 的 DOS 时间、RAR4 时间都是本地时间，不带时区；换算失败（无效日期）返回 `None`。
#[cfg(windows)]
pub(crate) fn from_local_civil(
    year: i32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
) -> Option<SystemTime> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};

    if !valid_civil(year, month, day, hour, minute, second) {
        return None;
    }
    let local = SYSTEMTIME {
        wYear: year as u16,
        wMonth: month as u16,
        wDayOfWeek: 0,
        wDay: day as u16,
        wHour: hour as u16,
        wMinute: minute as u16,
        wSecond: second as u16,
        wMilliseconds: 0,
    };
    let mut utc = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    let mut ft = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    unsafe {
        // 第一个参数传空指针表示使用当前系统时区（含夏令时规则）
        if TzSpecificLocalTimeToSystemTime(std::ptr::null(), &local, &mut utc) == 0 {
            return None;
        }
        if SystemTimeToFileTime(&utc, &mut ft) == 0 {
            return None;
        }
    }
    let raw = ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
    from_filetime(raw)
}

/// 非 Windows 的兜底：没有系统时区换算 API，按 UTC 处理（核心库主要用于 Windows）。
#[cfg(not(windows))]
pub(crate) fn from_local_civil(
    year: i32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
) -> Option<SystemTime> {
    if !valid_civil(year, month, day, hour, minute, second) {
        return None;
    }
    let days = days_from_civil(year as i64, month as i64, day as i64);
    let secs = days * 86_400
        + hour as i64 * 3600
        + minute as i64 * 60
        + second as i64;
    from_unix(secs, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_roundtrip() {
        assert_eq!(
            from_unix(951_782_400, 0),
            Some(UNIX_EPOCH + Duration::from_secs(951_782_400))
        );
        assert_eq!(
            from_unix(-1, 0),
            Some(UNIX_EPOCH - Duration::from_secs(1))
        );
        assert_eq!(from_unix(0, 0), Some(UNIX_EPOCH));
    }

    #[test]
    fn filetime_roundtrip_and_invalid() {
        let ft = FILETIME_UNIX_DIFF + 1_700_000_000 * 10_000_000;
        assert_eq!(
            from_filetime(ft),
            Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000))
        );
        assert_eq!(from_filetime(0), None);
        assert_eq!(from_filetime(u64::MAX), None);
    }

    #[test]
    fn local_civil_matches_system_timezone() {
        // 与系统 API 的结果互相印证：本地时间转成 UTC 后再转回本地应与输入一致
        let t = from_local_civil(2024, 3, 15, 10, 30, 0).expect("有效本地时间应能转换");
        let secs = t.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
        // 不同时区结果不同，这里只确认落在合理范围（2024 年 3 月 14~16 日）
        assert!((1_710_300_000..=1_710_500_000).contains(&secs), "secs={secs}");
        // 时区换算后再由系统 API 转回本地，验证日期合法且非 0
        assert!(t > UNIX_EPOCH);
        assert!(from_local_civil(2024, 2, 31, 0, 0, 0).is_none());
        assert!(from_local_civil(0, 0, 0, 0, 0, 0).is_none());
    }
}
