//! What goes with the look: `[sounds]`, `[exports]`, and the words of
//! `[appearance]` that need reading.

use serde::{Deserialize, Serialize};

use crate::config::Appearance;

/// `[sounds]`: Project Night Sky's own short sounds. None unless a pack is chosen.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct SoundSettings {
    /// "glass", "wood" or "console"; empty is silence.
    pub pack: String,
    /// In percent.
    pub volume: u32,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self { pack: String::new(), volume: 50 }
    }
}

/// `[exports]`: other apps that take Project Night Sky's colours, each off until asked.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct ExportSettings {
    /// A colour scheme called Project Night Sky in Windows Terminal.
    pub terminal: bool,
    /// VS Code's window and terminal colours, in a marked part of its settings.
    pub vscode: bool,
    /// A theme called Project Night Sky in Windows' list of themes.
    pub windows_theme: bool,
}

impl ExportSettings {
    pub fn any(self) -> bool {
        self.terminal || self.vscode || self.windows_theme
    }
}

/// Light or dark: how it's decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightDark {
    /// As Windows is set.
    Windows,
    Light,
    Dark,
    /// Light from sunrise to sunset.
    Sun,
    /// As light or dark as the wallpaper is.
    Wallpaper,
    /// Light from one minute of the day to another.
    Hours { light: u16, dark: u16 },
}

/// The minute of the day `text` ("07:30") says.
pub fn minute_of_day(text: &str) -> Option<u16> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m) = (h.parse::<u16>().ok()?, m.parse::<u16>().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

impl Appearance {
    /// The theme to draw: the chosen one, or the glass form of it you asked for.
    pub fn drawn(&self) -> &str {
        match self.theme.as_str() {
            "graphite" | "" if self.glass => "crystal",
            "" => "graphite",
            id => id,
        }
    }

    /// Whether a change of wallpaper may change this look. A theme may follow
    /// it without being asked, so only a colour from elsewhere says no.
    pub fn follows_wallpaper(&self) -> bool {
        self.light_dark() == LightDark::Wallpaper || matches!(self.colour.as_deref(), None | Some("" | "theme" | "wallpaper"))
    }

    pub fn light_dark(&self) -> LightDark {
        let at = |text: &Option<String>, usual: u16| text.as_deref().and_then(minute_of_day).unwrap_or(usual);
        match self.mode.as_deref() {
            Some("light") => LightDark::Light,
            Some("dark") => LightDark::Dark,
            Some("sun") => LightDark::Sun,
            Some("wallpaper") => LightDark::Wallpaper,
            Some("hours") => LightDark::Hours { light: at(&self.light_from, 7 * 60), dark: at(&self.dark_from, 19 * 60) },
            _ => LightDark::Windows,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    #[test]
    fn light_and_dark_as_the_file_says_it() {
        let of = |text: &str| Config::parse(&format!("[appearance]\n{text}\n")).unwrap().appearance.light_dark();
        assert_eq!((of(""), of("mode = \"auto\"")), (LightDark::Windows, LightDark::Windows));
        assert_eq!((of("mode = \"light\""), of("mode = \"dark\""), of("mode = \"sun\"")), (LightDark::Light, LightDark::Dark, LightDark::Sun));
        assert_eq!(of("mode = \"wallpaper\""), LightDark::Wallpaper);
        assert_eq!(of("mode = \"hours\""), LightDark::Hours { light: 420, dark: 1140 });
        assert_eq!(of("mode = \"hours\"\nlight_from = \"06:15\"\ndark_from = \"26:00\""), LightDark::Hours { light: 375, dark: 1140 });
    }

    #[test]
    fn everything_here_is_off_until_asked() {
        let c = Config::parse("").unwrap();
        assert_eq!((c.sounds.pack.as_str(), c.exports.any(), c.appearance.mode_windows), ("", false, false));
        assert!(c.appearance.colour.is_none() && c.appearance.layers.is_empty() && !c.appearance.colour_all);
        let c = Config::parse("[appearance]\ncolour = \"wallpaper\"\ncolour_all = true\n[appearance.layers]\nmotion = \"washi\"\n[sounds]\npack = \"wood\"\n[exports]\nterminal = true\n").unwrap();
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
        assert_eq!((c.appearance.layers["motion"].as_str(), c.sounds.volume, c.exports.terminal), ("washi", 50, true));
    }
}
