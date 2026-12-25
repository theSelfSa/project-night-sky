//! `[desk]`: widgets on the desktop.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `[desk]`: widgets on the desktop, placed to fit whatever wallpaper shows.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct DeskSettings {
    pub on: bool,
    /// The widgets shown, in order: "clock", "media", "weather", "calendar".
    pub widgets: Vec<String>,
    /// A style for a widget, over the theme's (`clock = "poster"`).
    pub styles: BTreeMap<String, String>,
    /// The clock shows seconds.
    pub seconds: bool,
    /// "auto" (as Windows has it), "12" or "24".
    pub hours: String,
    /// Widgets slide inside their zone to the wallpaper's calm parts.
    pub auto_fit: bool,
    /// "auto" (a plate only when the text can't be read), "plate" or "plain".
    pub legibility: String,
    /// The privacy curtain is drawn when Project Night Sky starts.
    pub curtain_at_start: bool,
    /// Left alone, the windows give way to the wallpaper and one large clock.
    pub idle: bool,
    /// After so many minutes; 0: a minute before the display goes out.
    pub idle_after: u32,
}

impl Default for DeskSettings {
    fn default() -> Self {
        Self {
            on: true,
            widgets: vec!["clock".into()],
            styles: BTreeMap::new(),
            seconds: false,
            hours: "auto".into(),
            auto_fit: true,
            legibility: "auto".into(),
            curtain_at_start: false,
            idle: true,
            idle_after: 0,
        }
    }
}

impl DeskSettings {
    /// 24 hours or 12, or as Windows has it.
    pub fn hour24(&self) -> Option<bool> {
        match self.hours.trim() {
            "24" => Some(true),
            "12" => Some(false),
            _ => None,
        }
    }

    /// The widgets shown, known ones only, each once.
    pub fn shown(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for w in &self.widgets {
            let w = w.trim().to_ascii_lowercase();
            if matches!(w.as_str(), "clock" | "media" | "weather" | "calendar") && !out.contains(&w) {
                out.push(w);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Doc {
        desk: DeskSettings,
    }

    #[test]
    fn nothing_written_is_a_clock() {
        let d: Doc = toml::from_str("").unwrap();
        assert!(d.desk.on && d.desk.auto_fit && !d.desk.seconds);
        assert_eq!(d.desk.shown(), ["clock"]);
        assert_eq!(d.desk.hour24(), None);
    }

    #[test]
    fn a_full_table_reads_and_odd_widgets_drop() {
        let d: Doc = toml::from_str(
            r#"
            [desk]
            widgets = ["clock", "Weather", "clock", "toaster"]
            seconds = true
            hours = "24"
            legibility = "plate"
            curtain_at_start = true
            [desk.styles]
            clock = "poster"
            "#,
        )
        .unwrap();
        assert_eq!(d.desk.shown(), ["clock", "weather"]);
        assert_eq!((d.desk.hour24(), d.desk.styles["clock"].as_str(), d.desk.legibility.as_str()), (Some(true), "poster", "plate"));
        assert!(d.desk.seconds && d.desk.curtain_at_start);
    }
}
