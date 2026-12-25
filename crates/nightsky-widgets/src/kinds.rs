//! The widgets there are.

/// What a widget shows, so it's only collected while something shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Time,
    Weather,
    Music,
    Lyrics,
    Sound,
    Meetings,
    /// Processor, memory, disk.
    Meters,
    Network,
    Battery,
    Devices,
}

#[derive(Debug)]
pub struct Kind {
    pub id: &'static str,
    pub group: &'static str,
    pub name: &'static str,
    /// Large type: readable at less contrast.
    pub big: bool,
    /// Some of it is in the highlight colour.
    pub hot: bool,
    /// The content options it has.
    pub has: &'static [&'static str],
    pub needs: &'static [Need],
}

impl PartialEq for Kind {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id
    }
}

const fn k(id: &'static str, group: &'static str, name: &'static str, big: bool, hot: bool, has: &'static [&'static str], needs: &'static [Need]) -> Kind {
    Kind { id, group, name, big, hot, has, needs }
}

use Need::*;

pub const PANEL: &str = "more/panel";
pub const GROUPS: [&str; 8] = ["Clock", "Date", "Weather", "Music", "Sound", "Your day", "This PC", "More"];

pub static KINDS: &[Kind] = &[
    k("clock/plain", "Clock", "Plain", true, false, &["hours", "seconds"], &[Time]),
    k("clock/date", "Clock", "With the date", true, false, &["hours", "seconds", "date"], &[Time]),
    k("clock/stacked", "Clock", "Stacked", true, true, &["hours"], &[Time]),
    k("clock/day", "Clock", "Day first", true, false, &["hours"], &[Time]),
    k("clock/words", "Clock", "In words", true, false, &[], &[Time]),
    k("clock/hands", "Clock", "Hands", true, true, &[], &[Time]),
    k("clock/outline", "Clock", "Outline", true, false, &["hours", "seconds"], &[Time]),
    k("clock/line", "Clock", "Day line", true, true, &["hours", "seconds"], &[Time]),
    k("date/today", "Date", "Today", true, true, &[], &[Time]),
    k("date/week", "Date", "Week", false, true, &["week"], &[Time]),
    k("date/month", "Date", "Month", false, true, &["week"], &[Time]),
    k("date/year", "Date", "Year in dots", false, true, &[], &[Time]),
    k("weather/now", "Weather", "Now", true, false, &["degrees"], &[Weather]),
    k("weather/hours", "Weather", "Next hours", false, true, &["degrees"], &[Weather, Time]),
    k("weather/days", "Weather", "Three days", false, false, &["degrees"], &[Weather, Time]),
    k("weather/sun", "Weather", "Sun", false, true, &["hours"], &[Weather, Time]),
    k("weather/sentence", "Weather", "One sentence", true, false, &["degrees"], &[Weather, Time]),
    k("music/title", "Music", "Title", false, true, &[], &[Music]),
    k("music/cover", "Music", "With the cover", false, false, &[], &[Music]),
    k("music/buttons", "Music", "With buttons", false, false, &[], &[Music]),
    k("music/words", "Music", "Words of the song", false, true, &[], &[Music, Lyrics]),
    k("sound/bars", "Sound", "Bars", false, true, &["detail", "lively"], &[Music, Sound]),
    k("sound/line", "Sound", "Line", false, false, &["detail", "lively"], &[Music, Sound]),
    k("sound/mirror", "Sound", "Mirror", false, false, &["detail", "lively"], &[Music, Sound]),
    k("sound/dots", "Sound", "Dots", false, false, &["detail", "lively"], &[Music, Sound]),
    k("sound/ring", "Sound", "Ring", false, false, &["detail", "lively"], &[Music, Sound]),
    k("day/next", "Your day", "Next", false, false, &["hours"], &[Meetings, Time]),
    k("day/today", "Your day", "Today", false, true, &["rows", "hours"], &[Meetings, Time]),
    k("day/todo", "Your day", "To do", false, true, &["list"], &[]),
    k("day/countdown", "Your day", "Countdown", true, true, &["day_name", "day"], &[Time]),
    k("day/note", "Your day", "Note", false, false, &["note"], &[]),
    k("pc/rings", "This PC", "Rings", false, true, &["parts"], &[Meters]),
    k("pc/lines", "This PC", "Lines", false, true, &["parts"], &[Meters]),
    k("pc/network", "This PC", "Network", false, true, &[], &[Network]),
    k("pc/battery", "This PC", "Battery", true, true, &[], &[Battery]),
    k("pc/devices", "This PC", "Devices", false, true, &[], &[Devices]),
    k("more/clocks", "More", "World clocks", false, false, &["city1", "city2", "city3", "hours"], &[Time]),
    k("more/moon", "More", "Moon", false, false, &[], &[Time]),
    k("more/words", "More", "Your words", true, false, &["words"], &[]),
    k(PANEL, "More", "Panel", false, false, &[], &[]),
];

pub fn kind(id: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.id == id)
}

impl Kind {
    pub fn is_panel(&self) -> bool {
        self.id == PANEL
    }

    pub fn needs(&self, n: Need) -> bool {
        self.needs.contains(&n)
    }

    /// Its group is one thing in several styles, not a drawer of different
    /// things.
    pub fn styles(&self) -> bool {
        !matches!(self.group, "Your day" | "This PC" | "More")
    }

    /// What it's called on its own: "Clock", but "To do".
    pub fn title(&self) -> &'static str {
        if self.styles() { self.group } else { self.name }
    }
}

/// One widget of a ready-made desktop: its kind, its size, and whether it
/// stands behind the scenery.
type Part = (&'static str, f32, bool);
/// Widgets that go together, and where.
type Together = (&'static str, &'static [Part]);

/// The ready-made desktops: groups by where they go (`t`op, `m`iddle or
/// `b`ottom, then `l`eft, `c`entre or `r`ight; `row` runs along an edge).
pub const READY: &[(&str, &[Together])] = &[
    ("Quiet corner", &[("bl", &[("clock/date", 1.25, false), ("weather/sentence", 0.75, false)])]),
    ("In the middle", &[("tc", &[("clock/day", 1.45, false), ("sound/mirror", 0.8, false)])]),
    ("Behind the scenery", &[("mc", &[("clock/plain", 2.15, true)]), ("bl", &[("weather/now", 0.9, false)]), ("br", &[("music/title", 0.9, false)])]),
    ("Working day", &[("tl", &[("clock/date", 1.0, false), ("day/today", 1.0, false), ("day/todo", 1.0, false)]), ("tr", &[("date/month", 0.95, false), ("weather/hours", 0.9, false)])]),
    ("Side column", &[("tl", &[("clock/stacked", 1.1, false), ("date/week", 0.95, false), ("weather/days", 0.9, false), ("pc/lines", 0.9, false)])]),
    ("Music", &[("bl", &[("music/buttons", 1.15, false), ("sound/bars", 1.15, false)]), ("tr", &[("clock/plain", 0.7, false)])]),
    ("Bottom line", &[("row", &[("clock/plain", 0.62, false), ("weather/now", 0.85, false), ("day/next", 0.95, false), ("music/cover", 0.85, false)])]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{Of, option};

    #[test]
    fn each_widget_is_known_once_with_options_that_exist() {
        for (i, a) in KINDS.iter().enumerate() {
            assert!(KINDS[i + 1..].iter().all(|b| b.id != a.id), "{} twice", a.id);
            assert!(GROUPS.contains(&a.group), "{}", a.id);
            for h in a.has {
                assert!(option(h).is_some_and(|o| o.of != Of::All), "{} has {h}", a.id);
            }
        }
        assert_eq!(KINDS.len(), 40);
    }

    #[test]
    fn ready_made_desktops_use_widgets_there_are() {
        for (name, groups) in READY {
            for (zone, parts) in *groups {
                assert!(*zone == "row" || ("tmb".contains(&zone[..1]) && "lcr".contains(&zone[1..])), "{name} {zone}");
                assert!(parts.iter().all(|(id, z, _)| kind(id).is_some() && (0.35..6.0).contains(z)), "{name}");
            }
        }
    }
}
