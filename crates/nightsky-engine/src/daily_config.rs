//! Settings for the small everyday helpers: keeping the PC awake.

use serde::{Deserialize, Serialize};

/// Keep awake: `[awake]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct AwakeSettings {
    /// The screen stays on too; off, the screen may go dark while the PC
    /// goes on working.
    pub screen: bool,
    /// How long the key and Quick Settings turn it on for, in minutes;
    /// 0 is until you turn it off.
    pub minutes: u16,
    /// On battery it ends by itself at this many percent.
    pub low_battery: u8,
}

impl Default for AwakeSettings {
    fn default() -> Self {
        Self { screen: true, minutes: 0, low_battery: 20 }
    }
}

/// The clipboard panel: `[clipboard]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct ClipboardSettings {
    /// Keeps what's copied, for the panel. Off, nothing is kept.
    pub on: bool,
    /// How many copies it keeps.
    pub items: u16,
    /// Pictures too.
    pub pictures: bool,
    /// Kept through a restart, on this PC, sealed for this Windows user.
    pub keep: bool,
    /// Win+V opens it in place of Windows' own.
    pub win_v: bool,
}

impl Default for ClipboardSettings {
    fn default() -> Self {
        Self { on: true, items: 50, pictures: true, keep: false, win_v: false }
    }
}
