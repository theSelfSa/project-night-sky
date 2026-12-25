//! Turning a calendar's local date and time into a moment, with Windows' own
//! idea of this PC's time zone and its daylight saving.

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};

/// Seconds since 1970 (UTC) for a date and time in this PC's time zone.
pub fn local_to_unix(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> Option<i64> {
    let local = SYSTEMTIME { wYear: year as u16, wMonth: month as u16, wDay: day as u16, wHour: hour as u16, wMinute: minute as u16, wSecond: second as u16, ..Default::default() };
    let mut utc = SYSTEMTIME::default();
    let mut file = FILETIME::default();
    // SAFETY: plain conversions between structs on the stack.
    unsafe {
        TzSpecificLocalTimeToSystemTime(None, &local, &mut utc).ok()?;
        SystemTimeToFileTime(&utc, &mut file).ok()?;
    }
    let ticks = ((file.dwHighDateTime as i64) << 32) | file.dwLowDateTime as i64;
    // From 1601 in 100 ns steps, to 1970 in seconds.
    Some(ticks / 10_000_000 - 11_644_473_600)
}

/// Seconds since 1970 (UTC) for a date and time given in UTC.
pub fn utc_to_unix(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> i64 {
    // Days from 1970 by the civil calendar (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year } as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + hour as i64 * 3600 + minute as i64 * 60 + second as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_utc_moment_counts_from_1970() {
        assert_eq!(utc_to_unix(1970, 1, 1, 0, 0, 0), 0);
        assert_eq!(utc_to_unix(2026, 11, 17, 15, 0, 0), 1_794_927_600);
        assert!(local_to_unix(2026, 11, 17, 15, 0, 0).is_some());
    }
}
