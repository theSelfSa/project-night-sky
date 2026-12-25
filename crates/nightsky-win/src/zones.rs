//! The time in other cities, by Windows' own time zones and their rules
//! for summer time.

use std::sync::OnceLock;

use windows::Win32::System::Time::{DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx};

use crate::locale::Local;

/// The cities there are, and what Windows calls their time zones.
pub const CITIES: [(&str, &str); 54] = [
    ("Accra", "Greenwich Standard Time"),
    ("Amsterdam", "W. Europe Standard Time"),
    ("Athens", "GTB Standard Time"),
    ("Auckland", "New Zealand Standard Time"),
    ("Bangkok", "SE Asia Standard Time"),
    ("Beijing", "China Standard Time"),
    ("Berlin", "W. Europe Standard Time"),
    ("Bogotá", "SA Pacific Standard Time"),
    ("Buenos Aires", "Argentina Standard Time"),
    ("Cairo", "Egypt Standard Time"),
    ("Cape Town", "South Africa Standard Time"),
    ("Chicago", "Central Standard Time"),
    ("Colombo", "Sri Lanka Standard Time"),
    ("Delhi", "India Standard Time"),
    ("Denver", "Mountain Standard Time"),
    ("Dhaka", "Bangladesh Standard Time"),
    ("Dubai", "Arabian Standard Time"),
    ("Dublin", "GMT Standard Time"),
    ("Helsinki", "FLE Standard Time"),
    ("Hong Kong", "China Standard Time"),
    ("Honolulu", "Hawaiian Standard Time"),
    ("Istanbul", "Turkey Standard Time"),
    ("Jakarta", "SE Asia Standard Time"),
    ("Johannesburg", "South Africa Standard Time"),
    ("Karachi", "Pakistan Standard Time"),
    ("Kathmandu", "Nepal Standard Time"),
    ("Kyiv", "FLE Standard Time"),
    ("Lagos", "W. Central Africa Standard Time"),
    ("Lima", "SA Pacific Standard Time"),
    ("Lisbon", "GMT Standard Time"),
    ("London", "GMT Standard Time"),
    ("Los Angeles", "Pacific Standard Time"),
    ("Madrid", "Romance Standard Time"),
    ("Manila", "Singapore Standard Time"),
    ("Mexico City", "Central Standard Time (Mexico)"),
    ("Moscow", "Russian Standard Time"),
    ("Mumbai", "India Standard Time"),
    ("Nairobi", "E. Africa Standard Time"),
    ("New York", "Eastern Standard Time"),
    ("Paris", "Romance Standard Time"),
    ("Perth", "W. Australia Standard Time"),
    ("Riyadh", "Arab Standard Time"),
    ("Rome", "W. Europe Standard Time"),
    ("San Francisco", "Pacific Standard Time"),
    ("Santiago", "Pacific SA Standard Time"),
    ("São Paulo", "E. South America Standard Time"),
    ("Seoul", "Korea Standard Time"),
    ("Singapore", "Singapore Standard Time"),
    ("Stockholm", "W. Europe Standard Time"),
    ("Sydney", "AUS Eastern Standard Time"),
    ("Tehran", "Iran Standard Time"),
    ("Tokyo", "Tokyo Standard Time"),
    ("Toronto", "Eastern Standard Time"),
    ("Vancouver", "Pacific Standard Time"),
];

fn zones() -> &'static [(String, DYNAMIC_TIME_ZONE_INFORMATION)] {
    static ZONES: OnceLock<Vec<(String, DYNAMIC_TIME_ZONE_INFORMATION)>> = OnceLock::new();
    ZONES.get_or_init(|| {
        let mut out = Vec::new();
        for i in 0..1000 {
            let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
            // SAFETY: fills a local struct; anything but 0 is past the last.
            if unsafe { EnumDynamicTimeZoneInformation(i, &mut z) } != 0 {
                break;
            }
            let n = z.TimeZoneKeyName.iter().position(|c| *c == 0).unwrap_or(z.TimeZoneKeyName.len());
            let name = String::from_utf16_lossy(&z.TimeZoneKeyName[..n]);
            if CITIES.iter().any(|(_, zone)| *zone == name) {
                out.push((name, z));
            }
        }
        out
    })
}

/// The time in one of [`CITIES`] at `unix`, seconds since 1970; none for any
/// other name.
pub fn time_in(city: &str, unix: i64) -> Option<Local> {
    let (_, zone) = CITIES.iter().find(|(c, _)| *c == city)?;
    let (_, z) = zones().iter().find(|(n, _)| n == zone)?;
    let mut t = Default::default();
    // SAFETY: fills a local struct.
    unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(z), &crate::locale::utc(unix)?, &mut t).ok()? };
    Some(Local { year: t.wYear, month: t.wMonth, day: t.wDay, weekday: t.wDayOfWeek, hour: t.wHour, minute: t.wMinute, second: t.wSecond, ms: t.wMilliseconds })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 24 December 2026, 16:11 in UTC.
    const THEN: i64 = 1_798_128_660;

    #[test]
    fn every_city_has_a_time_zone_windows_knows() {
        for (i, (city, zone)) in CITIES.iter().enumerate() {
            assert!(time_in(city, THEN).is_some(), "{city}: {zone}");
            assert!(CITIES[i + 1..].iter().all(|(c, _)| c != city), "{city} twice");
        }
        // None of these has summer time.
        let at = |c| time_in(c, THEN).map(|t| i32::from(t.hour) * 60 + i32::from(t.minute)).unwrap();
        assert_eq!((at("Tokyo") - at("Dubai")).rem_euclid(1440), 300);
        assert_eq!((at("Mumbai") - at("Dubai")).rem_euclid(1440), 90);
        assert_eq!(at("Mumbai"), 21 * 60 + 41);
        assert!(time_in("Atlantis", THEN).is_none());
    }
}
