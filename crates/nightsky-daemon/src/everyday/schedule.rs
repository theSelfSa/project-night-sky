//! When a set's rotation changes the wallpaper, and what holds it back.
//!
//! A change is due when a boundary (an hour, the daily time, the start of a
//! part of the day) has passed since the last change, when the minutes are
//! up, when the theme turned light or dark, or after a new sign-in. A change
//! held back (full screen, battery saver, locked, the picker, Keep) stays due
//! and happens once when it's let go: missed boundaries never play out one
//! by one.

use nightsky_engine::wall_config::{DayParts, Rotation, When, minutes_of};
use serde::{Deserialize, Serialize};

/// The time now: seconds since 1970, and this PC's offset from UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    pub unix: i64,
    pub offset_min: i32,
}

impl Now {
    fn local(self, unix: i64) -> i64 {
        unix + self.offset_min as i64 * 60
    }

    /// Minutes after local midnight.
    pub fn minute(self) -> u32 {
        (self.local(self.unix).rem_euclid(86_400) / 60) as u32
    }
}

/// What a set's rotation remembers (kept on disk).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// When the wallpaper last changed (or the rotation began).
    pub since: Option<i64>,
    /// Whether the theme was dark then.
    pub dark: Option<bool>,
    /// The sign-in it was last seen in.
    pub signin: Option<u64>,
}

/// The parts of the day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Morning,
    Day,
    Evening,
    Night,
}

impl Period {
    pub fn word(self) -> &'static str {
        match self {
            Period::Morning => "morning",
            Period::Day => "day",
            Period::Evening => "evening",
            Period::Night => "night",
        }
    }
}

/// Each part's start, in minutes after midnight (an unreadable time keeps its default).
pub fn starts(t: &DayParts) -> [(Period, u32); 4] {
    let d = DayParts::default();
    let at = |own: &str, def: &str| minutes_of(own).or_else(|| minutes_of(def)).unwrap_or(0);
    [
        (Period::Morning, at(&t.morning, &d.morning)),
        (Period::Day, at(&t.day, &d.day)),
        (Period::Evening, at(&t.evening, &d.evening)),
        (Period::Night, at(&t.night, &d.night)),
    ]
}

/// The part of the day at `minute`: the one that started last (night runs
/// on past midnight).
pub fn period_at(t: &DayParts, minute: u32) -> Period {
    let s = starts(t);
    s.iter().filter(|(_, m)| *m <= minute).max_by_key(|(_, m)| *m).or_else(|| s.iter().max_by_key(|(_, m)| *m)).map_or(Period::Night, |(p, _)| *p)
}

/// The last moment (local seconds) at or before `local` when the clock
/// read one of these minutes.
fn last_boundary(local: i64, minutes: &[u32]) -> Option<i64> {
    let day = local.div_euclid(86_400);
    [day, day - 1].iter().flat_map(|d| minutes.iter().map(move |m| d * 86_400 + *m as i64 * 60)).filter(|t| *t <= local).max()
}

/// Whether the rotation is due a change.
pub fn due(r: &Rotation, mem: &Memory, now: Now, dark: bool, signin: Option<u64>) -> bool {
    let since = mem.since;
    match r.when {
        When::Off => false,
        When::Minutes => since.is_some_and(|s| now.unix - s >= r.every_s()),
        When::Hourly => since.is_some_and(|s| now.local(now.unix).div_euclid(3600) > now.local(s).div_euclid(3600)),
        When::Daily => {
            let at = minutes_of(&r.at).unwrap_or(7 * 60);
            since.is_some_and(|s| last_boundary(now.local(now.unix), &[at]).is_some_and(|b| now.local(s) < b))
        }
        When::TimeOfDay => {
            let m: Vec<u32> = starts(&r.times).iter().map(|(_, m)| *m).collect();
            since.is_some_and(|s| last_boundary(now.local(now.unix), &m).is_some_and(|b| now.local(s) < b))
        }
        When::LightDark => mem.dark.is_some_and(|d| d != dark),
        When::SignIn => matches!((mem.signin, signin), (Some(a), Some(b)) if a != b),
    }
}

/// After a change (or when a rotation begins): what it remembers.
pub fn changed(mem: &mut Memory, now: Now, dark: bool, signin: Option<u64>) {
    mem.since = Some(now.unix);
    mem.dark = Some(dark);
    if signin.is_some() {
        mem.signin = signin;
    }
}

/// Another set the rotation draws from now: a part of the day's, or light's
/// or dark's (none: its own).
pub fn drawn_from(r: &Rotation, now: Now, dark: bool) -> Option<String> {
    let name = match r.when {
        When::TimeOfDay => r.period_sets.get(period_at(&r.times, now.minute()).word()).cloned(),
        When::LightDark => Some(if dark { r.dark_set.clone() } else { r.light_set.clone() }),
        _ => None,
    };
    name.filter(|n| !n.trim().is_empty())
}

/// What holds rotation back now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gates {
    /// Something has the screen to itself (a game, a presentation, a
    /// full-screen window).
    pub full_screen: bool,
    pub saver: bool,
    pub locked: bool,
    /// The picker is open.
    pub picker: bool,
    /// You kept the wallpaper.
    pub kept: bool,
}

/// Why rotation waits, if it does.
pub fn held(g: Gates) -> Option<&'static str> {
    if g.kept {
        Some("kept")
    } else if g.locked {
        Some("locked")
    } else if g.full_screen {
        Some("full screen")
    } else if g.saver {
        Some("battery saver")
    } else if g.picker {
        Some("the picker is open")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-15 at hh:mm, local, in a UTC+5:30 zone.
    fn at(hh: i64, mm: i64) -> Now {
        let offset_min = 330;
        let local_midnight = 20_437 * 86_400; // 2026-12-15
        Now { unix: local_midnight + hh * 3600 + mm * 60 - offset_min as i64 * 60, offset_min }
    }

    fn rot(when: When) -> Rotation {
        Rotation { when, ..Default::default() }
    }

    fn since(n: Now) -> Memory {
        Memory { since: Some(n.unix), dark: Some(false), signin: Some(1) }
    }

    #[test]
    fn seconds_and_their_floor() {
        let r = Rotation { seconds: 45, ..rot(When::Minutes) };
        let t = at(9, 0);
        let later = |s: i64| Now { unix: t.unix + s, ..t };
        assert!(!due(&r, &since(t), later(44), false, None));
        assert!(due(&r, &since(t), later(45), false, None));
        let quick = Rotation { seconds: 5, ..rot(When::Minutes) };
        assert!(!due(&quick, &since(t), later(29), false, None) && due(&quick, &since(t), later(30), false, None), "never under 30 s");
    }

    #[test]
    fn minutes_and_hours() {
        let r = Rotation { minutes: 30, ..rot(When::Minutes) };
        assert!(!due(&r, &since(at(9, 0)), at(9, 29), false, None));
        assert!(due(&r, &since(at(9, 0)), at(9, 30), false, None));
        assert!(!due(&r, &Memory::default(), at(9, 30), false, None), "a rotation not begun waits for its start");
        let h = rot(When::Hourly);
        assert!(!due(&h, &since(at(9, 1)), at(9, 59), false, None));
        assert!(due(&h, &since(at(9, 59)), at(10, 0), false, None), "on the hour, local");
        assert!(!due(&rot(When::Off), &since(at(0, 0)), at(23, 0), false, None));
    }

    #[test]
    fn daily_across_midnight_and_one_catch_up() {
        let r = Rotation { at: "07:00".into(), ..rot(When::Daily) };
        assert!(!due(&r, &since(at(6, 0)), at(6, 59), false, None));
        assert!(due(&r, &since(at(6, 0)), at(7, 0), false, None));
        assert!(!due(&r, &since(at(7, 0)), at(23, 59), false, None));
        // Yesterday 20:00 to today 01:00: yesterday's 07:00 was before; not due.
        let yesterday_eight = Now { unix: at(20, 0).unix - 86_400, ..at(20, 0) };
        assert!(!due(&r, &since(yesterday_eight), at(1, 0), false, None));
        // Three days missed: due once; after that change, not again.
        let long_ago = Now { unix: at(12, 0).unix - 3 * 86_400, ..at(12, 0) };
        assert!(due(&r, &since(long_ago), at(12, 0), false, None));
        let mut m = since(long_ago);
        changed(&mut m, at(12, 0), false, None);
        assert!(!due(&r, &m, at(12, 1), false, None));
    }

    #[test]
    fn parts_of_the_day_with_edited_hours() {
        let t = DayParts::default();
        assert_eq!(period_at(&t, 5 * 60 + 59), Period::Night, "night runs past midnight");
        assert_eq!(period_at(&t, 6 * 60), Period::Morning);
        assert_eq!(period_at(&t, 12 * 60), Period::Day);
        assert_eq!(period_at(&t, 18 * 60), Period::Evening);
        assert_eq!(period_at(&t, 23 * 60), Period::Night);
        let own = DayParts { morning: "05:30".into(), night: "nonsense".into(), ..Default::default() };
        assert_eq!(period_at(&own, 5 * 60 + 45), Period::Morning);
        assert_eq!(starts(&own)[3].1, 22 * 60, "an unreadable time keeps its default");
        // A night that starts after midnight.
        let late = DayParts { night: "01:00".into(), ..Default::default() };
        assert_eq!(period_at(&late, 23 * 60), Period::Evening);
        assert_eq!(period_at(&late, 2 * 60), Period::Night);
        let r = rot(When::TimeOfDay);
        assert!(due(&r, &since(at(17, 0)), at(18, 0), false, None));
        assert!(!due(&r, &since(at(18, 0)), at(21, 59), false, None));
        assert!(due(&r, &since(at(23, 0)), Now { unix: at(6, 1).unix + 86_400, ..at(6, 1) }, false, None), "night to the next morning");
    }

    #[test]
    fn parts_of_the_day_and_light_or_dark_name_their_sets() {
        let mut r = rot(When::TimeOfDay);
        r.period_sets.insert("night".into(), "Dark skies".into());
        r.period_sets.insert("day".into(), " ".into());
        assert_eq!(drawn_from(&r, at(23, 0), false).as_deref(), Some("Dark skies"));
        assert_eq!(drawn_from(&r, at(12, 0), false), None, "blank: the set's own");
        let ld = Rotation { light_set: "Bright".into(), ..rot(When::LightDark) };
        assert_eq!(drawn_from(&ld, at(12, 0), false).as_deref(), Some("Bright"));
        assert_eq!(drawn_from(&ld, at(12, 0), true), None);
        assert_eq!(drawn_from(&rot(When::Minutes), at(12, 0), true), None);
    }

    #[test]
    fn light_dark_and_sign_in() {
        let ld = rot(When::LightDark);
        assert!(due(&ld, &since(at(9, 0)), at(9, 1), true, None));
        assert!(!due(&ld, &since(at(9, 0)), at(9, 1), false, None));
        assert!(!due(&ld, &Memory::default(), at(9, 1), true, None), "first seen: remembered, not changed");
        let si = rot(When::SignIn);
        assert!(due(&si, &since(at(9, 0)), at(9, 1), false, Some(2)));
        assert!(!due(&si, &since(at(9, 0)), at(9, 1), false, Some(1)), "the same sign-in: a restart of Project Night Sky isn't one");
        assert!(!due(&si, &Memory::default(), at(9, 1), false, Some(2)));
        let mut m = Memory::default();
        changed(&mut m, at(9, 0), true, Some(5));
        assert_eq!(m, Memory { since: Some(at(9, 0).unix), dark: Some(true), signin: Some(5) });
    }

    #[test]
    fn what_holds_rotation_back() {
        assert_eq!(held(Gates::default()), None);
        assert_eq!(held(Gates { full_screen: true, ..Default::default() }), Some("full screen"));
        assert_eq!(held(Gates { saver: true, ..Default::default() }), Some("battery saver"));
        assert_eq!(held(Gates { locked: true, full_screen: true, ..Default::default() }), Some("locked"));
        assert_eq!(held(Gates { picker: true, ..Default::default() }), Some("the picker is open"));
        assert_eq!(held(Gates { kept: true, saver: true, ..Default::default() }), Some("kept"));
    }
}
