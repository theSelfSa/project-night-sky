//! When light turns to dark and back: with the sun or at set hours. One
//! timer waits for the next change; nothing ticks between.

use std::sync::{Mutex, PoisonError};

use nightsky_engine::vibe_config::LightDark;
use nightsky_theme::Mode;

use crate::wallpaper::solar;

/// The sun is up once its upper edge shows (its disc is half a degree wide).
const RISEN: f64 = -0.27;
const DAY_S: u32 = 86_400;

/// Now, and where: what the plan needs to know.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    /// UTC seconds.
    pub unix: f64,
    /// Seconds since midnight here.
    pub of_day: u32,
    pub lat: f64,
    pub lon: f64,
}

impl Clock {
    pub fn now(config: &nightsky_engine::Config) -> Self {
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        let offset = crate::wallpaper::utc_offset_minutes();
        let s = &config.wallpaper_sources;
        Self {
            unix,
            of_day: (unix + f64::from(offset) * 60.0).rem_euclid(f64::from(DAY_S)) as u32,
            // No place set: a mid-latitude sky at this time zone's longitude.
            lat: s.latitude.unwrap_or(45.0),
            lon: s.longitude.unwrap_or(f64::from(offset) / 4.0),
        }
    }
}

/// What it should be now, and in how many seconds that changes.
pub fn plan(how: LightDark, c: Clock) -> Option<(Mode, u32)> {
    match how {
        LightDark::Windows | LightDark::Light | LightDark::Dark | LightDark::Wallpaper => None,
        LightDark::Hours { light, dark } if light == dark => Some((Mode::Light, DAY_S)),
        LightDark::Hours { light, dark } => {
            let until = |minute: u16| match (u32::from(minute) * 60 + DAY_S - c.of_day) % DAY_S {
                0 => DAY_S,
                s => s,
            };
            let (to_light, to_dark) = (until(light), until(dark));
            Some(if to_dark < to_light { (Mode::Light, to_dark) } else { (Mode::Dark, to_light) })
        }
        LightDark::Sun => {
            let up = |after: u32| solar::sun(c.unix + f64::from(after), c.lat, c.lon).altitude > RISEN;
            let now = up(0);
            let mode = if now { Mode::Light } else { Mode::Dark };
            // To the nearest ten minutes, then halving to the second. A far
            // north summer has no change at all: look again tomorrow.
            let Some(step) = (1..=DAY_S / 600).map(|i| i * 600).find(|s| up(*s) != now) else { return Some((mode, DAY_S)) };
            let (mut low, mut high) = (step - 600, step);
            while high - low > 1 {
                let mid = (low + high) / 2;
                if up(mid) == now { low = mid } else { high = mid }
            }
            Some((mode, high))
        }
    }
}

/// What's on screen: it changes at its time or, with a game or a film over
/// the whole screen, once that's done. Another choice in Settings acts at once.
static IN_FORCE: Mutex<Option<(LightDark, Mode)>> = Mutex::new(None);

/// Light or dark on screen now, for a mode that follows the clock.
pub fn mode(how: LightDark, c: Clock) -> Option<Mode> {
    let (wants, _) = plan(how, c)?;
    let mut f = IN_FORCE.lock().unwrap_or_else(PoisonError::into_inner);
    match *f {
        Some((h, mode)) if h == how => Some(mode),
        _ => {
            *f = Some((how, wants));
            Some(wants)
        }
    }
}

/// Its time came: what's on screen is what should be. Says whether that changed it.
pub fn turn(how: LightDark, wants: Mode) -> bool {
    let mut f = IN_FORCE.lock().unwrap_or_else(PoisonError::into_inner);
    let changed = *f != Some((how, wants));
    *f = Some((how, wants));
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> Clock {
        Clock { unix: 0.0, of_day: h * 3600 + m * 60, lat: 0.0, lon: 0.0 }
    }

    #[test]
    fn set_hours_on_either_side_of_midnight() {
        let day = LightDark::Hours { light: 420, dark: 1140 };
        assert_eq!(plan(day, at(6, 59)), Some((Mode::Dark, 60)));
        assert_eq!(plan(day, at(7, 0)), Some((Mode::Light, 12 * 3600)));
        assert_eq!(plan(day, at(19, 0)), Some((Mode::Dark, 12 * 3600)));
        assert_eq!(plan(day, at(23, 0)), Some((Mode::Dark, 8 * 3600)));
        // Someone who works nights.
        let night = LightDark::Hours { light: 1200, dark: 300 };
        assert_eq!(plan(night, at(23, 0)), Some((Mode::Light, 6 * 3600)));
        assert_eq!(plan(night, at(12, 0)), Some((Mode::Dark, 8 * 3600)));
        assert_eq!(plan(LightDark::Windows, at(12, 0)), None);
    }

    #[test]
    fn the_sun_rises_and_sets_when_the_almanac_says() {
        // Greenwich on 21 June 2026: up 03:43, down 20:21 UTC.
        let c = |h: u32, m: u32| Clock { unix: solar::unix_of(2026, 6, 21, h, m), of_day: 0, lat: 51.48, lon: 0.0 };
        let (mode, left) = plan(LightDark::Sun, c(0, 0)).unwrap();
        assert_eq!(mode, Mode::Dark);
        assert!((left as i64 - (3 * 60 + 43) * 60).abs() <= 120, "{} min", left / 60);
        let (mode, left) = plan(LightDark::Sun, c(12, 0)).unwrap();
        assert_eq!(mode, Mode::Light);
        assert!((left as i64 - (8 * 60 + 21) * 60).abs() <= 120, "{} min", left / 60);
        // Tromsø that day: no night, so it looks again tomorrow.
        assert_eq!(plan(LightDark::Sun, Clock { lat: 69.6, lon: 18.9, ..c(12, 0) }), Some((Mode::Light, DAY_S)));
    }

    #[test]
    fn a_change_waits_for_its_turn_and_another_choice_does_not() {
        let hours = LightDark::Hours { light: 421, dark: 1141 };
        assert_eq!(mode(hours, at(12, 0)), Some(Mode::Light));
        assert_eq!(mode(hours, at(22, 0)), Some(Mode::Light), "still light until its turn");
        assert!(turn(hours, Mode::Dark) && !turn(hours, Mode::Dark));
        assert_eq!(mode(hours, at(22, 0)), Some(Mode::Dark));
        assert_eq!(mode(LightDark::Hours { light: 1200, dark: 300 }, at(22, 0)), Some(Mode::Light));
    }
}
