//! `[glass]`: see-through windows. The outside layer sets a backdrop, a dark
//! title, corners and colours on other apps' windows from Project Night Sky's own
//! process; the inside layer, for apps you pick, also makes their own
//! classic content see-through. `nightsky-glass` reads these.
//!
//! ```toml
//! [glass]
//! on = true
//!
//! [glass.default]          # every other window
//! on = true
//! backdrop = "acrylic"
//!
//! [glass.apps."mspaint.exe"]
//! backdrop = "mica"
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `[glass]`. Off unless you turn it on, and then only apps with a rule of
/// their own, until the default rule is on too.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct GlassSettings {
    /// Glass at all. Off, every window Project Night Sky changed gets its own look back.
    pub on: bool,
    /// The rule for every window without one of its own (`[glass.default]`).
    /// Its `on` is off unless you turn it on.
    pub default: GlassRule,
    /// Rules per app, by a program's name (`mspaint` or `mspaint.exe`), its
    /// full path, or its AppUserModelID. What a rule leaves out comes from
    /// the default rule.
    pub apps: BTreeMap<String, GlassRule>,
    /// Apps never touched, as for `apps`. Windows Terminal draws its own
    /// title and content, so glass does nothing there but undo its settings.
    pub skip: Vec<String>,
    /// The kill switch's keys: every inside-layer DLL takes its hooks out and
    /// leaves. Empty: no keys (the switch stays in Settings and on pause).
    pub kill_key: String,
}

impl Default for GlassSettings {
    fn default() -> Self {
        Self {
            on: false,
            default: GlassRule { on: Some(false), ..GlassRule::default() },
            apps: BTreeMap::new(),
            skip: vec!["WindowsTerminal.exe".into()],
            kill_key: "ctrl+alt+shift+g".into(),
        }
    }
}

/// One rule. What it leaves out comes from the default rule, and what that
/// leaves out from [`GlassRule::BUILT_IN`].
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct GlassRule {
    /// Off: this app is left alone. An app's own rule is on unless it says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    /// "acrylic", "mica", "tabbed", "none" (takes the app's own away) or
    /// "leave" (the app's own).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<String>,
    /// The title bar dark: "on", "off", "system" (as Windows' app mode is)
    /// or "leave".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dark: Option<String>,
    /// "round", "small", "square" or "leave".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corners: Option<String>,
    /// The border's colour, `#rrggbb`, "none" (no border) or "leave".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<String>,
    /// The title bar's colour, `#rrggbb` or "leave". A colour covers the
    /// glass on the title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The glass reaches into the whole window: classic apps' black parts
    /// become glass. Apps with their own backdrop have this already.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extend: Option<bool>,
    /// The inside layer, for this app only: Project Night Sky's DLL in it makes its own
    /// classic content see-through, with readable text and dark colours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inside: Option<bool>,
}

impl GlassRule {
    /// What a rule is when nothing says otherwise: acrylic (as Windhawk's
    /// translucent-windows had it), the title dark as Windows' app mode is,
    /// and everything else the app's own.
    pub const BUILT_IN: Built = Built { backdrop: "acrylic", dark: "system", corners: "leave", border: "leave", title: "leave", extend: false };
}

/// [`GlassRule::BUILT_IN`]'s values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Built {
    pub backdrop: &'static str,
    pub dark: &'static str,
    pub corners: &'static str,
    pub border: &'static str,
    pub title: &'static str,
    pub extend: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_is_off_and_leaves_terminal_alone_until_asked() {
        let g = GlassSettings::default();
        assert!(!g.on);
        assert_eq!(g.default.on, Some(false));
        assert!(g.apps.is_empty());
        assert_eq!(g.skip, ["WindowsTerminal.exe"]);
    }

    #[test]
    fn a_rule_per_app_reads_from_its_own_table() {
        let text = "on = true\n[default]\non = true\n[apps.\"mspaint.exe\"]\nbackdrop = \"mica\"\ninside = true\n";
        let g: GlassSettings = toml::from_str(text).unwrap();
        assert!(g.on && g.default.on == Some(true));
        let paint = &g.apps["mspaint.exe"];
        assert_eq!(paint.backdrop.as_deref(), Some("mica"));
        assert_eq!(paint.inside, Some(true));
        assert_eq!(paint.dark, None, "left to the default rule");
        // Untouched keys keep theirs.
        assert_eq!(g.skip, ["WindowsTerminal.exe"]);
    }
}
