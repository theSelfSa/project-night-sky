//! The weather widget's forecast: wttr.in's j1 format, read for now, the
//! next few hours and the sun. Fetched on a thread of its own every half
//! hour while the widget shows (two minutes after a failure); a forecast
//! older than three hours shows as old.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::feed;

/// How often it's fetched, and how soon again after a failure.
pub const EVERY: Duration = Duration::from_secs(30 * 60);
pub const RETRY: Duration = Duration::from_secs(2 * 60);
/// Older than this, it says how old.
pub const STALE: Duration = Duration::from_secs(3 * 3600);
/// How many hours ahead are shown.
const HOURS: usize = 8;

/// One forecast hour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hour {
    /// The hour of the day it's for, 0 to 23.
    pub hour: u8,
    pub temp_c: i32,
    pub icon: &'static str,
}

/// One day: today, or one of the next two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Day {
    pub high: i32,
    pub low: i32,
    pub icon: &'static str,
}

/// The weather now and next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forecast {
    pub temp_c: i32,
    pub feels_c: i32,
    pub text: String,
    pub place: String,
    pub icon: &'static str,
    pub high: Option<i32>,
    pub low: Option<i32>,
    /// The next few forecast hours after now.
    pub hours: Vec<Hour>,
    /// Today and the next two days.
    pub days: Vec<Day>,
    /// Today's sunrise and sunset, minutes after midnight there.
    pub sunrise: Option<u16>,
    pub sunset: Option<u16>,
    /// Tomorrow's sunrise, for after today's sunset.
    pub next_sunrise: Option<u16>,
}

/// An icon name for wttr's weather code.
pub fn icon_of(code: i32) -> &'static str {
    match code {
        113 => "sun",
        116 | 119 | 122 => "cloud",
        200 | 386 | 389 | 392 | 395 => "storm",
        227 | 230 | 323..=377 => "snow",
        143 | 248 | 260 => "fog",
        _ => "rain",
    }
}

/// "07:01 AM" as minutes after midnight.
fn clock_minutes(s: &str) -> Option<u16> {
    let s = s.trim();
    let (hm, half) = match s.rsplit_once(' ') {
        Some((hm, h)) => (hm, Some(h.to_ascii_uppercase())),
        None => (s, None),
    };
    let (h, m) = hm.split_once(':')?;
    let (mut h, m): (u16, u16) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    if h > 23 || m > 59 {
        return None;
    }
    match half.as_deref() {
        Some("AM") if h == 12 => h = 0,
        Some("PM") if h < 12 => h += 12,
        Some("AM" | "PM") | None => {}
        Some(_) => return None,
    }
    Some(h * 60 + m)
}

/// Reads wttr's j1 answer; `pc_hour` is the hour of the day where the
/// forecast is for (from its observation time, else this PC's).
pub fn parse(body: &[u8], pc_hour: u8) -> Option<Forecast> {
    let v = serde_json::from_slice::<Value>(body).ok()?;
    let now = &v["current_condition"][0];
    let num = |x: &Value| x.as_str().and_then(|s| s.trim().parse::<i32>().ok());
    let (temp_c, feels_c) = (num(&now["temp_C"])?, num(&now["FeelsLikeC"]).unwrap_or(num(&now["temp_C"])?));
    let text = now["weatherDesc"][0]["value"].as_str().unwrap_or_default().trim().to_string();
    let place = v["nearest_area"][0]["areaName"][0]["value"].as_str().unwrap_or_default().trim().to_string();
    let icon = icon_of(num(&now["weatherCode"]).unwrap_or(113));
    // "2026-12-16 09:12 AM": the hour there.
    let hour_now = now["localObsDateTime"].as_str().and_then(|s| s.split_once(' ')).and_then(|(_, t)| clock_minutes(t)).map_or(pc_hour, |m| (m / 60) as u8);
    let days = v["weather"].as_array()?;
    let today = days.first()?;
    let sun = |day: &Value, which: &str| day["astronomy"][0][which].as_str().and_then(clock_minutes);
    let mut hours = Vec::new();
    for (d, day) in days.iter().take(2).enumerate() {
        for h in day["hourly"].as_array().map(Vec::as_slice).unwrap_or_default() {
            // "0", "300" … "2100": hundreds of minutes, as wttr writes them.
            let Some(at) = num(&h["time"]).map(|t| (t / 100) as u8) else { continue };
            if d == 0 && at <= hour_now {
                continue;
            }
            let Some(t) = num(&h["tempC"]) else { continue };
            hours.push(Hour { hour: at, temp_c: t, icon: icon_of(num(&h["weatherCode"]).unwrap_or(113)) });
        }
    }
    hours.truncate(HOURS);
    // A day looks as its early afternoon does.
    let each = days
        .iter()
        .take(3)
        .filter_map(|d| {
            let noon = d["hourly"].as_array().and_then(|h| h.iter().min_by_key(|h| (num(&h["time"]).unwrap_or(0) - 1300).abs()));
            Some(Day { high: num(&d["maxtempC"])?, low: num(&d["mintempC"])?, icon: icon_of(noon.and_then(|h| num(&h["weatherCode"])).unwrap_or(113)) })
        })
        .collect();
    Some(Forecast {
        temp_c,
        feels_c,
        text,
        place,
        icon,
        high: num(&today["maxtempC"]),
        low: num(&today["mintempC"]),
        hours,
        days: each,
        sunrise: sun(today, "sunrise"),
        sunset: sun(today, "sunset"),
        next_sunrise: days.get(1).and_then(|d| sun(d, "sunrise")),
    })
}

/// The path asked of wttr.in: the city, or where this PC seems to be.
pub fn path_for(city: &str) -> String {
    let city: String = city.trim().chars().map(|c| if c == ' ' { '+' } else { c }).filter(|c| c.is_alphanumeric() || matches!(c, '+' | '-' | ',' | '.' | '~' | '@')).collect();
    format!("/{city}?format=j1")
}

/// Fetches once, on a thread of its own, and tells `done` how it went.
pub fn fetch(city: String, done: impl FnOnce(Option<Forecast>) + Send + 'static) {
    let _ = std::thread::Builder::new().name("nightsky-desk-sky".into()).spawn(move || {
        let hour = nightsky_win::locale::now().hour as u8;
        done(nightsky_win::http::get("wttr.in", &path_for(&city)).and_then(|b| parse(&b, hour)));
    });
}

static OUT: AtomicBool = AtomicBool::new(false);

/// Fetches when it's time to, once for whoever shows it: the desk's widget,
/// the lock screen.
pub fn follow(city: &str) {
    if !due(feed::now().sky.asked(), Instant::now()) || OUT.swap(true, Ordering::AcqRel) {
        return;
    }
    fetch(city.to_string(), |got| {
        let at = Instant::now();
        let sky = match got {
            Some(forecast) => feed::Sky::Got { forecast, at },
            None => feed::Sky::Failed { last: feed::now().sky.shown().map(|(f, t)| (f.clone(), t)), at },
        };
        feed::set_sky(sky);
        OUT.store(false, Ordering::Release);
    });
}

/// Whether to fetch now: never asked, or the last one is old enough.
pub fn due(asked: Option<(Instant, bool)>, now: Instant) -> bool {
    match asked {
        None => true,
        Some((at, ok)) => now.saturating_duration_since(at) >= if ok { EVERY } else { RETRY },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shaped as wttr.in's j1 answer, cut to the fields read (hand-made: no
    /// download in tests).
    const J1: &str = include_str!("sky_j1.json");

    #[test]
    fn a_j1_answer_gives_now_the_next_hours_and_the_sun() {
        let f = parse(J1.as_bytes(), 3).expect("parses");
        assert_eq!((f.temp_c, f.feels_c, f.icon, f.high, f.low), (24, 25, "cloud", Some(31), Some(17)));
        assert_eq!((f.text.as_str(), f.place.as_str()), ("Partly cloudy", "Lisbon"));
        // Observed at 13:12 there: the hours after it, into tomorrow.
        let hours: Vec<(u8, i32, &str)> = f.hours.iter().map(|h| (h.hour, h.temp_c, h.icon)).collect();
        assert_eq!(hours, vec![(15, 30, "sun"), (18, 27, "cloud"), (21, 22, "rain"), (0, 19, "sun"), (3, 17, "sun")]);
        assert_eq!(f.days, vec![Day { high: 31, low: 17, icon: "sun" }, Day { high: 30, low: 16, icon: "sun" }]);
        assert_eq!((f.sunrise, f.sunset, f.next_sunrise), (Some(7 * 60 + 1), Some(18 * 60 + 2), Some(7 * 60 + 2)));
    }

    #[test]
    fn broken_answers_give_nothing() {
        assert_eq!(parse(b"", 0), None);
        assert_eq!(parse(b"{\"current_condition\":[]}", 0), None);
        assert_eq!(parse(b"<html>Unknown location</html>", 0), None);
    }

    #[test]
    fn clock_times_and_paths() {
        assert_eq!(clock_minutes("12:05 AM"), Some(5));
        assert_eq!(clock_minutes("12:30 PM"), Some(750));
        assert_eq!(clock_minutes("06:02 PM"), Some(1082));
        assert_eq!(clock_minutes("18:02"), Some(1082));
        assert_eq!(clock_minutes("25:00"), None);
        assert_eq!(path_for("New Delhi"), "/New+Delhi?format=j1");
        assert_eq!(path_for(""), "/?format=j1");
        assert_eq!(path_for("a/b?c"), "/abc?format=j1");
    }

    /// wttr.in's real answer still has what's read: one request, for a
    /// fixed public city (not this PC's), run by hand.
    #[test]
    #[ignore = "asks wttr.in once"]
    fn a_real_answer_has_what_is_read() {
        let body = nightsky_win::http::get("wttr.in", &path_for("London")).expect("wttr.in answers");
        let f = parse(&body, 12).expect("parses");
        eprintln!("{f:?}");
        assert_eq!((f.hours.len(), f.days.len()), (HOURS, 3));
        assert!(f.sunrise.is_some() && f.sunset.is_some() && f.next_sunrise.is_some());
        assert!(!f.place.is_empty());
    }

    #[test]
    fn fetched_every_half_hour_and_soon_after_a_failure() {
        let t = Instant::now();
        assert!(due(None, t));
        assert!(!due(Some((t, true)), t + Duration::from_secs(60)));
        assert!(due(Some((t, true)), t + EVERY));
        assert!(due(Some((t, false)), t + RETRY));
    }
}
