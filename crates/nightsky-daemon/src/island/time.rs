//! The clock and the calendar, in the words each surface shows them.

use std::time::Instant;

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

fn local() -> SYSTEMTIME {
    // SAFETY: no arguments.
    unsafe { GetLocalTime() }
}

fn day_name(t: &SYSTEMTIME) -> &'static str {
    DAYS[t.wDayOfWeek as usize % 7]
}

/// A month's name, from its number (January is 1).
pub(super) fn month_name(month: u16) -> &'static str {
    MONTHS[(month as usize).saturating_sub(1) % 12]
}

/// How many days a month has.
fn month_days(year: i32, month: i32) -> i32 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Seconds as "1:04", or "1:02:03" past an hour.
pub(crate) fn fmt_time(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// Whole seconds until `until`, rounded up so it never shows 0 while running.
pub(super) fn seconds_left(until: Instant, now: Instant) -> u64 {
    until.saturating_duration_since(now).as_secs_f64().ceil() as u64
}

/// The time left, small enough for the bubble.
pub(super) fn short_time(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..6000 => format!("{}m", seconds.div_ceil(60)),
        _ => format!("{}h", seconds.div_ceil(3600)),
    }
}

/// The clock when `seconds` from now arrives.
pub(crate) fn ends_at(seconds: u64) -> String {
    let t = local();
    let minutes = (t.wHour as u64 * 60 + t.wMinute as u64 + seconds.div_ceil(60)) % (24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Today, short: "Wed 4 Nov".
pub(super) fn short_date() -> String {
    let t = local();
    format!("{} {} {}", &day_name(&t)[..3], t.wDay, &month_name(t.wMonth)[..3])
}

/// Local time "14:32" and date "Monday, 2 November".
pub(super) fn clock() -> (String, String) {
    let t = local();
    let date = format!("{}, {} {}", day_name(&t), t.wDay, month_name(t.wMonth));
    (format!("{:02}:{:02}", t.wHour, t.wMinute), date)
}

/// Milliseconds until the clock next shows a new minute.
pub(super) fn until_next_minute() -> u32 {
    let t = local();
    next_minute(t.wSecond, t.wMilliseconds)
}

fn next_minute(second: u16, millisecond: u16) -> u32 {
    // A moment past it, so that it's there to see.
    60_000 - (u32::from(second) * 1000 + u32::from(millisecond)).min(59_999) + 5
}

/// The taskbar's clock: "14:32", "04 NOV", and minutes since midnight.
pub(super) fn minute_now() -> (String, String, u32) {
    let t = local();
    let date = format!("{:02} {}", t.wDay, month_name(t.wMonth)[..3].to_uppercase());
    (format!("{:02}:{:02}", t.wHour, t.wMinute), date, t.wHour as u32 * 60 + t.wMinute as u32)
}

/// This week Monday to Sunday as (letter, day of month), and today's place in it.
pub(super) fn week() -> ([(&'static str, u16); 7], usize) {
    let t = local();
    let index = (t.wDayOfWeek as usize + 6) % 7;
    let (year, month) = (t.wYear as i32, t.wMonth as i32);
    let this = month_days(year, month);
    let before = if month == 1 { 31 } else { month_days(year, month - 1) };
    const LETTERS: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
    let mut days = [("", 0u16); 7];
    for (i, slot) in days.iter_mut().enumerate() {
        let mut day = t.wDay as i32 - index as i32 + i as i32;
        if day < 1 {
            day += before;
        } else if day > this {
            day -= this;
        }
        *slot = (LETTERS[i], day as u16);
    }
    (days, index)
}

/// Today: (year, month, day).
pub(super) fn today() -> (i32, u32, u32) {
    let t = local();
    (t.wYear as i32, t.wMonth as u32, t.wDay as u32)
}

/// Today in words: "Tuesday, 17 November".
pub(super) fn long_date() -> String {
    let t = local();
    format!("{}, {} {}", day_name(&t), t.wDay, month_name(t.wMonth))
}

/// The day of the week, Monday 0 to Sunday 6 (Sakamoto's method).
pub(super) fn weekday(year: i32, month: u32, day: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let sunday = (y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + T[(month as usize + 11) % 12] + day as i32).rem_euclid(7);
    ((sunday + 6) % 7) as u32
}

/// The month `by` months on from (year, month).
pub(super) fn add_months(year: i32, month: u32, by: i32) -> (i32, u32) {
    let at = year * 12 + month as i32 - 1 + by;
    (at.div_euclid(12), (at.rem_euclid(12) + 1) as u32)
}

/// The first day of the week your region uses, Monday 0 to Sunday 6.
pub(super) fn week_start() -> u32 {
    nightsky_win::registry::text(r"Control Panel\International", "iFirstDayOfWeek").and_then(|t| t.trim().parse::<u32>().ok()).filter(|d| *d < 7).unwrap_or(0)
}

/// A month's six weeks from the week's first day, with the days of the
/// months either side: (year, month, day, in this month).
pub(super) fn weeks(year: i32, month: u32, start: u32) -> Vec<(i32, u32, u32, bool)> {
    let lead = (weekday(year, month, 1) + 7 - start) % 7;
    let (py, pm) = add_months(year, month, -1);
    let (ny, nm) = add_months(year, month, 1);
    let before = month_days(py, pm as i32) as u32;
    let this = month_days(year, month as i32) as u32;
    (0..42u32)
        .map(|i| {
            if i < lead {
                (py, pm, before - lead + 1 + i, false)
            } else if i - lead < this {
                (year, month, i - lead + 1, true)
            } else {
                (ny, nm, i - lead - this + 1, false)
            }
        })
        .collect()
}

/// The week's day letters, from its first day.
pub(super) fn day_letters(start: u32) -> [&'static str; 7] {
    const LETTERS: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
    std::array::from_fn(|i| LETTERS[(start as usize + i) % 7])
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_next_minute_is_never_further_than_one_away() {
        assert_eq!(next_minute(0, 0), 60_005);
        assert_eq!(next_minute(59, 999), 6);
        assert_eq!(next_minute(30, 0), 30_005);
        // A leap second doesn't go below zero.
        assert_eq!(next_minute(60, 500), 6);
    }

    #[test]
    fn the_time_left_fits_the_bubble() {
        assert_eq!(short_time(45), "45s");
        assert_eq!(short_time(60), "1m");
        assert_eq!(short_time(61), "2m");
        assert_eq!(short_time(5940), "99m");
        assert_eq!(short_time(7200), "2h");
        let now = Instant::now();
        assert_eq!(seconds_left(now + Duration::from_millis(1500), now), 2);
    }

    #[test]
    fn a_month_lays_out_from_the_regions_first_day() {
        // 1 November 2026 is a Sunday.
        assert_eq!(weekday(2026, 11, 1), 6);
        assert_eq!(weekday(2024, 2, 29), 3);
        let monday = weeks(2026, 11, 0);
        assert_eq!(monday[6], (2026, 11, 1, true));
        assert_eq!(monday[0], (2026, 10, 26, false));
        assert_eq!(monday[35], (2026, 11, 30, true));
        assert_eq!(monday[36], (2026, 12, 1, false));
        let sunday = weeks(2026, 11, 6);
        assert_eq!(sunday[0], (2026, 11, 1, true));
        assert_eq!(day_letters(6), ["S", "M", "T", "W", "T", "F", "S"]);
        assert_eq!(add_months(2026, 12, 1), (2027, 1));
        assert_eq!(add_months(2026, 1, -1), (2025, 12));
        assert_eq!(add_months(2026, 5, -17), (2024, 12));
    }

    #[test]
    fn short_names_are_the_long_ones_cut() {
        assert_eq!(MONTHS.map(|m| &m[..3]), ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]);
        assert_eq!(DAYS.map(|d| &d[..3]), ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]);
    }

    #[test]
    fn february_has_its_leap_day() {
        assert_eq!(month_days(2024, 2), 29);
        assert_eq!(month_days(2100, 2), 28);
        assert_eq!(month_days(2000, 2), 29);
        assert_eq!(month_days(2026, 11), 30);
    }
}
