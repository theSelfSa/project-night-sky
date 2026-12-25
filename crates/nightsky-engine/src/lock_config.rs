//! `[lock]`: Project Night Sky's own lock screen, above Windows' own. Off until it's
//! turned on in Settings, which sets it up with one administrator prompt.
//!
//! The designs are named by id here; what they are is `nightsky-lockart`'s.

use serde::{Deserialize, Serialize};

/// Which designs take turns.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LockDesigns {
    /// The one that goes with the theme.
    #[default]
    Theme,
    /// The ones in `picks`.
    Picks,
    All,
}

/// When another design takes its turn.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LockChange {
    /// Every time you lock.
    #[default]
    Lock,
    /// Every day.
    Day,
}

/// What the design stands on.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LockBehind {
    /// Its own scene; Depth, Hatch and Quiet show the wallpaper's picture.
    #[default]
    Design,
    /// The wallpaper, for every design, and one that moves goes on moving.
    Wallpaper,
}

/// `[lock]`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct LockSettings {
    pub on: bool,
    pub designs: LockDesigns,
    /// Design ids, for `picks`. One is always that one; none is the theme's.
    pub picks: Vec<String>,
    pub change: LockChange,
    pub behind: LockBehind,
    /// What it shows besides the time.
    pub weather: bool,
    pub song: bool,
    /// The next meeting's time, never what it's about.
    pub meeting: bool,
    pub battery: bool,
}

impl Default for LockSettings {
    fn default() -> Self {
        Self { on: false, designs: LockDesigns::Theme, picks: Vec::new(), change: LockChange::Lock, behind: LockBehind::Design, weather: true, song: true, meeting: true, battery: true }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    #[test]
    fn nothing_written_is_off_and_goes_with_the_theme() {
        let lock = Config::parse("").unwrap().lock;
        assert_eq!(lock, LockSettings::default());
        assert!(!lock.on && lock.weather && lock.song && lock.meeting && lock.battery);
        assert_eq!((lock.designs, lock.change), (LockDesigns::Theme, LockChange::Lock));
    }

    #[test]
    fn a_full_table_reads() {
        let c = Config::parse("[lock]\non = true\ndesigns = \"picks\"\npicks = [\"hatch\", \"paper\"]\nchange = \"day\"\nbehind = \"wallpaper\"\nsong = false\n").unwrap();
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
        assert!(c.lock.on && !c.lock.song && c.lock.weather);
        assert_eq!((c.lock.designs, c.lock.change, c.lock.behind), (LockDesigns::Picks, LockChange::Day, LockBehind::Wallpaper));
        assert_eq!(c.lock.picks, ["hatch", "paper"]);
    }
}
