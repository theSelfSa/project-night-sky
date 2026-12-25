//! The time and date as the user's own locale writes them: weekday and
//! month names, the month-and-day order, AM and PM, and whether the clock
//! is 12 or 24 hours, all from Windows, never English-only.

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{DATE_MONTHDAY, DATE_SHORTDATE, ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, LOCALE_STIMEFORMAT, TIME_FORMAT_FLAGS};
use windows::core::{HSTRING, PCWSTR};

/// A moment in local time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Local {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    /// 0 is Sunday.
    pub weekday: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub ms: u16,
}

impl Local {
    fn system(&self) -> SYSTEMTIME {
        SYSTEMTIME {
            wYear: self.year,
            wMonth: self.month,
            wDayOfWeek: self.weekday,
            wDay: self.day,
            wHour: self.hour,
            wMinute: self.minute,
            wSecond: self.second,
            wMilliseconds: self.ms,
        }
    }

    /// Milliseconds until the next whole minute (or second).
    pub fn ms_to_next(&self, seconds: bool) -> u32 {
        if seconds { 1000 - u32::from(self.ms.min(999)) } else { (59 - u32::from(self.second.min(59))) * 1000 + 1000 - u32::from(self.ms.min(999)) }
    }
}

/// Now, in local time.
pub fn now() -> Local {
    // SAFETY: fills a local struct.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    Local { year: t.wYear, month: t.wMonth, day: t.wDay, weekday: t.wDayOfWeek, hour: t.wHour, minute: t.wMinute, second: t.wSecond, ms: t.wMilliseconds }
}

/// Seconds since 1970 as Windows writes a time in UTC; none out of range.
pub(crate) fn utc(secs: i64) -> Option<SYSTEMTIME> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Time::FileTimeToSystemTime;
    let ticks = u64::try_from(secs.checked_add(11_644_473_600)?.checked_mul(10_000_000)?).ok()?;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut utc = SYSTEMTIME::default();
    // SAFETY: fills a local struct.
    unsafe { FileTimeToSystemTime(&ft, &mut utc).ok()? };
    Some(utc)
}

/// A time in seconds since 1970 as local time here; none out of range.
pub fn from_unix(secs: i64) -> Option<Local> {
    use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
    let (utc, mut t) = (utc(secs)?, SYSTEMTIME::default());
    // SAFETY: fills a local struct; none for the zone is the current one.
    unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut t).ok()? };
    Some(Local { year: t.wYear, month: t.wMonth, day: t.wDay, weekday: t.wDayOfWeek, hour: t.wHour, minute: t.wMinute, second: t.wSecond, ms: t.wMilliseconds })
}

/// The day a week starts on in the user's locale, 0 for Sunday.
pub fn first_weekday() -> u16 {
    use windows::Win32::Globalization::LOCALE_IFIRSTDAYOFWEEK;
    let mut buf = [0u16; 8];
    // SAFETY: the buffer outlives the call; the default locale.
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut buf)) };
    // Windows counts from Monday (0) to Sunday (6).
    String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1).min(buf.len())]).trim().parse::<u16>().map_or(1, |d| (d + 1) % 7)
}

/// How many days `month` (1 to 12) of `year` has.
pub fn days_in(year: u16, month: u16) -> u16 {
    match month {
        2 if (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The user's locale writes times with a 24-hour clock.
pub fn hour24() -> bool {
    let mut buf = [0u16; 80];
    // SAFETY: the buffer outlives the call; the default locale.
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_STIMEFORMAT, Some(&mut buf)) };
    let f = String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1).min(buf.len())]);
    uses_24(&f)
}

/// A time picture (`HH:mm:ss`, `h:mm tt`) counts hours to 24 when it has
/// an `H` outside quotes.
pub fn uses_24(picture: &str) -> bool {
    let mut quoted = false;
    for c in picture.chars() {
        match c {
            '\'' => quoted = !quoted,
            'H' if !quoted => return true,
            _ => {}
        }
    }
    false
}

fn date(t: &Local, picture: Option<&str>, flags: ENUM_DATE_FORMATS_FLAGS) -> String {
    let st = t.system();
    let mut buf = [0u16; 128];
    let pic = picture.map(HSTRING::from);
    let pic = pic.as_ref().map_or(PCWSTR::null(), |p| PCWSTR(p.as_ptr()));
    // SAFETY: the buffer, picture and time outlive the call; the user's locale.
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), flags, Some(&st), pic, Some(&mut buf), PCWSTR::null()) };
    String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1).min(buf.len())])
}

/// The weekday's name ("Tuesday"), or its short name ("Tue").
pub fn weekday(t: &Local, short: bool) -> String {
    date(t, Some(if short { "ddd" } else { "dddd" }), ENUM_DATE_FORMATS_FLAGS(0))
}

/// The month's name ("March"), or its short name.
pub fn month(t: &Local, short: bool) -> String {
    date(t, Some(if short { "MMM" } else { "MMMM" }), ENUM_DATE_FORMATS_FLAGS(0))
}

/// The month and day in the locale's order ("March 5", "5 March", "3月5日").
pub fn month_day(t: &Local) -> String {
    let s = date(t, None, DATE_MONTHDAY);
    if s.is_empty() { date(t, Some("d MMMM"), ENUM_DATE_FORMATS_FLAGS(0)) } else { s }
}

/// The date in figures, as the locale writes it ("24/12/2026").
pub fn in_figures(t: &Local) -> String {
    date(t, None, DATE_SHORTDATE)
}

/// The locale's AM or PM for `t`'s hour ("AM", "午後"); empty where it has none.
pub fn am_pm(t: &Local) -> String {
    let st = t.system();
    let mut buf = [0u16; 32];
    let pic = HSTRING::from("tt");
    // SAFETY: the buffer, picture and time outlive the call; the user's locale.
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_FORMAT_FLAGS(0), Some(&st), &pic, Some(&mut buf)) };
    String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1).min(buf.len())])
}

/// The hour as the clock shows it: 0–23, or 1–12.
pub fn shown_hour(hour: u16, h24: bool) -> u16 {
    if h24 {
        hour
    } else {
        match hour % 12 {
            0 => 12,
            h => h,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_or_twenty_four_hours_from_the_picture() {
        assert!(uses_24("HH:mm:ss"));
        assert!(!uses_24("h:mm:ss tt"));
        assert!(!uses_24("h 'Hours' mm"), "quoted text doesn't count");
        assert_eq!((shown_hour(0, false), shown_hour(12, false), shown_hour(13, false), shown_hour(13, true)), (12, 12, 1, 13));
    }

    #[test]
    fn months_and_unix_times() {
        assert_eq!((days_in(2024, 2), days_in(2026, 2), days_in(1900, 2), days_in(2000, 2), days_in(2026, 12), days_in(2026, 11)), (29, 28, 28, 29, 31, 30));
        assert!(first_weekday() < 7);
        // Local time differs by zone; the date is within a day either way.
        let t = from_unix(1_797_379_200).expect("2026-12-16 00:00 UTC");
        assert_eq!((t.year, t.month), (2026, 12));
        assert!((15..=16).contains(&t.day), "{t:?}");
        assert!(from_unix(-20_000_000_000).is_none());
    }

    #[test]
    fn the_next_edge() {
        let t = Local { second: 59, ms: 500, ..Default::default() };
        assert_eq!((t.ms_to_next(false), t.ms_to_next(true)), (500, 500));
        let t = Local { second: 0, ms: 0, ..Default::default() };
        assert_eq!((t.ms_to_next(false), t.ms_to_next(true)), (60_000, 1000));
    }

    #[test]
    fn names_come_from_windows() {
        let t = Local { year: 2026, month: 3, day: 5, weekday: 4, hour: 15, ..Default::default() };
        assert!(!weekday(&t, false).is_empty() && !month(&t, false).is_empty());
        assert!(month_day(&t).contains('5'));
    }
}
