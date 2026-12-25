//! Days, weeks and the moon, counted without asking Windows.

/// The days of a month.
pub fn days_in(year: u16, month: u16) -> u16 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => 29,
        2 => 28,
        _ => 31,
    }
}

/// Days since 1 January 1970.
pub fn days_from_civil(y: u16, m: u16, d: u16) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (i64::from(m) + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(d) - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The day so many days after 1 January 1970.
pub fn civil_from_days(z: i64) -> (u16, u16, u16) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((yoe + era * 400 + i64::from(m <= 2)) as u16, m as u16, (doy - (153 * mp + 2) / 5 + 1) as u16)
}

/// 0 for Sunday.
pub fn weekday(y: u16, m: u16, d: u16) -> u16 {
    (days_from_civil(y, m, d) + 4).rem_euclid(7) as u16
}

/// The day of the year from 1, and how many it has.
pub fn day_of_year(y: u16, m: u16, d: u16) -> (u16, u16) {
    let first = days_from_civil(y, 1, 1);
    ((days_from_civil(y, m, d) - first + 1) as u16, (days_from_civil(y + 1, 1, 1) - first) as u16)
}

/// Where the moon is in its month, 0 to 1 from new moon, on the mean month
/// of 29.53 days: right to within about half a day.
pub fn moon(unix_days: f64) -> f32 {
    ((unix_days - 10_962.26) / 29.530_588).rem_euclid(1.0) as f32
}

/// How much of it is lit, 0 to 1.
pub fn lit(phase: f32) -> f32 {
    (1.0 - (phase * std::f32::consts::TAU).cos()) / 2.0
}

pub fn moon_name(phase: f32) -> &'static str {
    let l = lit(phase);
    match (l, phase < 0.5) {
        (l, _) if l > 0.97 => "Full moon",
        (l, _) if l < 0.03 => "New moon",
        (l, true) if l > 0.5 => "Waxing gibbous",
        (_, true) => "Waxing crescent",
        (l, false) if l > 0.5 => "Waning gibbous",
        (_, false) => "Waning crescent",
    }
}

const ONES: [&str; 20] =
    ["twelve", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"];

/// The time as it's said: "Ten", "twenty five".
pub fn in_words(hour: u16, minute: u16) -> (String, String) {
    let word = |n: u16| match (n / 10, n % 10) {
        (0 | 1, _) => ONES[n as usize % 20].to_string(),
        (t, 0) => ["twenty", "thirty", "forty", "fifty"][t as usize - 2].into(),
        (t, o) => format!("{} {}", ["twenty", "thirty", "forty", "fifty"][(t as usize - 2).min(3)], ONES[o as usize]),
    };
    let h = ONES[hour as usize % 12];
    let hour = h[..1].to_uppercase() + &h[1..];
    let m = match minute {
        0 => "o'clock".into(),
        1..=9 => format!("oh {}", word(minute)),
        m => word(m.min(59)),
    };
    (hour, m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_there_and_back() {
        for (y, m, d) in [(1970, 1, 1), (2000, 2, 29), (2026, 12, 24), (2100, 3, 1), (1999, 12, 31)] {
            assert_eq!(civil_from_days(days_from_civil(y, m, d)), (y, m, d));
        }
        assert_eq!(weekday(2026, 12, 24), 4, "a Thursday");
        assert_eq!(day_of_year(2026, 12, 31), (365, 365));
        assert_eq!(day_of_year(2028, 3, 1), (61, 366));
        assert_eq!((days_in(2100, 2), days_in(2028, 2)), (28, 29));
    }

    #[test]
    fn the_moon_was_full_when_almanacs_say() {
        // 3 January 2026, 10:03 UTC, a full moon; 18 January 2026, 19:52, a new one.
        let at = |y, m, d, h: f64| lit(moon(days_from_civil(y, m, d) as f64 + h / 24.0));
        assert!(at(2026, 1, 3, 10.0) > 0.98 && at(2026, 1, 18, 20.0) < 0.02);
    }

    #[test]
    fn the_time_in_words() {
        let say = |h, m| { let (a, b) = in_words(h, m); format!("{a} {b}") };
        assert_eq!(say(0, 0), "Twelve o'clock");
        assert_eq!(say(13, 5), "One oh five");
        assert_eq!(say(22, 40), "Ten forty");
        assert_eq!(say(9, 59), "Nine fifty nine");
        for h in 0..24 { for m in 0..60 { say(h, m); } }
    }
}
