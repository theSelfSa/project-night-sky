//! Windhawk, the mod manager Project Night Sky replaces: the mods it had, which of
//! Project Night Sky's built-in features each one overlaps (Project Night Sky holds that feature
//! off while the mod is on, so only one of them does it), and how each mod's
//! settings carry over into Project Night Sky's on a one-time import.
//!
//! Nothing here reads the registry: the daemon and Settings read Windhawk's
//! key (only read, never written) and hand the values in as [`Found`].

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use toml::Value;

use crate::Config;

/// A setting's value as Windhawk keeps it: a number (its switches are 0 and
/// 1, and a number below zero is kept as its 32-bit pattern) or text.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Raw {
    Number(u32),
    Text(String),
}

/// One mod found under Windhawk's key.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Found {
    pub id: String,
    /// On in Windhawk: installed and not switched off.
    pub on: bool,
    pub version: String,
    /// Its settings by Windhawk's names (`close.duration_ms`,
    /// `RuledPrograms[0].target`).
    pub settings: BTreeMap<String, Raw>,
}

/// A Windhawk mod Project Night Sky stands in for.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Known {
    pub id: &'static str,
    /// Older ids of the same mod.
    pub also: &'static [&'static str],
    /// Its name as Windhawk lists it.
    pub name: &'static str,
    /// The built-in features (`mods::BUILTINS` ids) it overlaps, held off
    /// while it's on.
    pub builtins: &'static [&'static str],
    /// What Project Night Sky leaves to it while it's on, in words.
    pub leaves: &'static str,
}

/// The fourteen mods of the plan, each with the Project Night Sky feature it overlaps.
pub const KNOWN: [Known; 14] = [
    Known { id: "windows-animations", also: &[], name: "Windows Animations", builtins: &["nightsky-window-motion"], leaves: "minimize, close, maximize and snap, open and switch effects" },
    Known { id: "slick-window-arrangement", also: &[], name: "Slick Window Arrangement", builtins: &["nightsky-arrangement"], leaves: "snapping and the glide" },
    Known { id: "translucent-windows", also: &[], name: "Translucent Windows", builtins: &["nightsky-glass"], leaves: "Glass" },
    Known { id: "windows-11-notification-center-styler", also: &[], name: "Windows 11 Notification Center Styler", builtins: &["nightsky-panels"], leaves: "Win+A and Win+N, so Windows' styled panels open" },
    Known { id: "windows-11-start-menu-styler", also: &[], name: "Windows 11 Start Menu Styler", builtins: &["nightsky-start", "nightsky-win-key"], leaves: "the Win key and the dock's Start, so Windows' styled Start opens" },
    Known { id: "windows-11-taskbar-styler", also: &[], name: "Windows 11 Taskbar Styler", builtins: &["nightsky-dock"], leaves: "the taskbar: the dock steps aside for Windows' styled one" },
    Known { id: "taskbar-auto-hide-when-maximized", also: &[], name: "Taskbar auto-hide when maximized", builtins: &["nightsky-dock"], leaves: "the taskbar: the dock steps aside for Windows' one" },
    Known { id: "taskbar-autohide-better", also: &[], name: "Taskbar Auto-Hide Better", builtins: &["nightsky-dock"], leaves: "the taskbar: the dock steps aside for Windows' one" },
    Known { id: "taskbar-button-click", also: &[], name: "Middle click to close on the taskbar", builtins: &["nightsky-dock"], leaves: "the taskbar: the dock steps aside for Windows' one" },
    Known { id: "taskbar-dock-animation", also: &[], name: "Taskbar Dock Animation", builtins: &["nightsky-dock"], leaves: "the taskbar: the dock steps aside for Windows' one" },
    Known { id: "taskbar-icon-size", also: &[], name: "Taskbar height and icon size", builtins: &["nightsky-dock"], leaves: "the taskbar: the dock steps aside for Windows' one" },
    Known { id: "shell-flyout-positions", also: &[], name: "Shell Flyout Positions", builtins: &["nightsky-panels"], leaves: "Win+A and Win+N, so Windows' panels open where the mod puts them" },
    Known { id: "alt-tab-flip-3d", also: &[], name: "Alt+Tab Flip 3D", builtins: &["nightsky-switcher"], leaves: "Alt+Tab, Win+Tab and Ctrl+Alt+Tab (the dial still opens Project Night Sky's)" },
    Known { id: "dynamic-island-for-windows", also: &["dynamic-island"], name: "Dynamic Island for Windows", builtins: &["nightsky-island"], leaves: "the island (the dock and Start go on)" },
];

/// The mod Project Night Sky knows by this id (or an older one).
pub fn known(id: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.id == id || k.also.contains(&id))
}

/// Every id to look for under Windhawk's key, older ones too.
pub fn ids() -> impl Iterator<Item = &'static str> {
    KNOWN.iter().flat_map(|k| std::iter::once(k.id).chain(k.also.iter().copied()))
}

/// For each built-in feature, the Windhawk mods that are on and hold it off.
pub fn held(on: &[&str]) -> BTreeMap<&'static str, Vec<String>> {
    let mut out: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    for id in on {
        if let Some(k) = known(id) {
            for b in k.builtins {
                let list = out.entry(b).or_default();
                if !list.iter().any(|m| m == id) {
                    list.push((*id).to_string());
                }
            }
        }
    }
    out
}

/// The built-in features whose hold-off is made in the settings the daemon
/// runs on (the file is never written): the dock off, Win+A and Win+N left to
/// Windows, the Win key and the dock's Start opening Windows' Start. The
/// others hold off where they run (window motion, snapping, Glass, Alt+Tab
/// and the island each watch Windhawk themselves).
pub const HELD_IN_SETTINGS: [&str; 4] = ["nightsky-dock", "nightsky-panels", "nightsky-start", "nightsky-win-key"];

/// Holds off, in `config` as the daemon runs it, the features of
/// [`HELD_IN_SETTINGS`] that a Windhawk mod in `on` overlaps. Returns them,
/// each with its mods, in order.
pub fn hold(config: &mut Config, on: &[&str]) -> Vec<(&'static str, Vec<String>)> {
    let held = held(on);
    let mut out = Vec::new();
    for b in HELD_IN_SETTINGS {
        let Some(mods) = held.get(b) else { continue };
        match b {
            "nightsky-dock" => config.island.dock = false,
            "nightsky-panels" => {
                config.start.win_a = false;
                config.start.win_n = false;
            }
            "nightsky-start" => config.start.button = "windows".into(),
            "nightsky-win-key" => config.start.win_key = false,
            _ => continue,
        }
        out.push((b, mods.clone()));
    }
    out
}

// The import.

/// What one of Windhawk's settings (or a few together) becomes in Project Night Sky.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    /// Stable within its mod: the import picks rows by it.
    pub id: String,
    /// Windhawk's setting names it comes from; empty for the mod itself.
    pub from: Vec<String>,
    /// What Windhawk has, in words.
    pub was: String,
    /// Project Night Sky's setting it becomes, if any.
    pub to: Option<Change>,
    /// Why nothing changes, or a note on how it carries over.
    pub why: String,
}

/// One of Project Night Sky's settings and the value the import gives it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Change {
    /// Its path in nightsky.toml (`["motion", "close_ms"]`).
    pub path: Vec<String>,
    pub value: Value,
    /// Where it is in Settings, in words.
    pub label: String,
    /// What it is now, when Project Night Sky can say.
    pub now: Option<Value>,
    /// It's that already: nothing to bring over.
    pub same: bool,
}

/// One mod as the import sheet lists it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModPlan {
    pub id: String,
    pub name: String,
    pub version: String,
    pub on: bool,
    /// Not one of the mods Project Night Sky stands in for.
    pub unknown: bool,
    /// The Project Night Sky features it overlaps.
    pub builtins: Vec<&'static str>,
    pub rows: Vec<Row>,
}

/// Every mod found, each setting with what it becomes in Project Night Sky (or why
/// nothing), against Project Night Sky's settings now.
pub fn plan(found: &[Found], config: &Config) -> Vec<ModPlan> {
    let mut out: Vec<ModPlan> = found.iter().map(|f| plan_one(f, config)).collect();
    // The mods Project Night Sky stands in for first, in the plan's order; then the rest.
    let rank = |id: &str| KNOWN.iter().position(|k| k.id == id || k.also.contains(&id)).unwrap_or(KNOWN.len());
    out.sort_by(|a, b| rank(&a.id).cmp(&rank(&b.id)).then_with(|| a.id.cmp(&b.id)));
    out
}

/// One mod's rows.
pub fn plan_one(found: &Found, config: &Config) -> ModPlan {
    let mut r = Rows { found, used: BTreeSet::new(), out: Vec::new() };
    let k = known(&found.id);
    match k.map(|k| k.id) {
        Some("windows-animations") => windows_animations(&mut r),
        Some("slick-window-arrangement") => slick(&mut r),
        Some("translucent-windows") => translucent(&mut r),
        Some("windows-11-notification-center-styler") => styler(&mut r, "Quick Settings and the clock's panel are Project Night Sky's own, drawn by its theme"),
        Some("windows-11-start-menu-styler") => styler(&mut r, "Start is Project Night Sky's own, drawn by its theme"),
        Some("windows-11-taskbar-styler") => styler(&mut r, "the dock is Project Night Sky's own, drawn by its theme"),
        Some("taskbar-auto-hide-when-maximized") => auto_hide(&mut r),
        Some("taskbar-autohide-better") => autohide_better(&mut r),
        Some("taskbar-button-click") => button_click(&mut r),
        Some("taskbar-dock-animation") => dock_animation(&mut r),
        Some("taskbar-icon-size") => icon_size(&mut r),
        Some("shell-flyout-positions") => flyouts(&mut r),
        Some("alt-tab-flip-3d") => flip_3d(&mut r),
        Some("dynamic-island-for-windows") => island(&mut r),
        Some(_) => {}
        None => r.none(&[], "", "Not one of the mods Project Night Sky stands in for, so nothing of it carries over"),
    }
    // What a newer version added, or an older one left behind.
    let rest: Vec<String> = found.settings.keys().filter(|key| !r.used.contains(*key)).cloned().collect();
    if k.is_some() {
        for key in rest {
            let was = shown(&found.settings[&key]);
            r.none(&[key.as_str()], &was, "Project Night Sky doesn't know this setting: the mod's version may be newer or older than the one this import was made for");
        }
    }
    let mut rows = r.out;
    for (n, row) in rows.iter_mut().enumerate() {
        row.id = format!("{n}:{}", row.from.first().map_or("", String::as_str));
        if let Some(to) = &mut row.to {
            to.now = now_value(config, &to.path);
            to.same = to.now.as_ref() == Some(&to.value);
        }
    }
    ModPlan {
        id: found.id.clone(),
        name: k.map_or(found.id.as_str(), |k| k.name).to_string(),
        version: found.version.clone(),
        on: found.on,
        unknown: k.is_none(),
        builtins: k.map_or(Vec::new(), |k| k.builtins.to_vec()),
        rows,
    }
}

/// Builds one mod's rows, keeping count of the settings used.
struct Rows<'a> {
    found: &'a Found,
    used: BTreeSet<String>,
    out: Vec<Row>,
}

impl Rows<'_> {
    fn raw(&mut self, key: &str) -> Option<&Raw> {
        let v = self.found.settings.get(key)?;
        self.used.insert(key.to_string());
        Some(v)
    }

    /// A number setting (a number kept as text reads too).
    fn num(&mut self, key: &str) -> Option<i64> {
        match self.raw(key)? {
            Raw::Number(n) => Some(*n as i32 as i64),
            Raw::Text(t) => t.trim().parse::<f64>().ok().map(|f| f.round() as i64),
        }
    }

    /// A switch: on unless 0 (or "false").
    fn flag(&mut self, key: &str) -> Option<bool> {
        match self.raw(key)? {
            Raw::Number(n) => Some(*n != 0),
            Raw::Text(t) => Some(!matches!(t.trim().to_ascii_lowercase().as_str(), "" | "0" | "false")),
        }
    }

    fn text(&mut self, key: &str) -> Option<String> {
        match self.raw(key)? {
            Raw::Number(n) => Some(n.to_string()),
            Raw::Text(t) => Some(t.trim().to_string()),
        }
    }

    /// Marks settings as seen without reading them.
    fn seen(&mut self, keys: &[&str]) -> bool {
        let mut any = false;
        for key in keys {
            any |= self.raw(key).is_some();
        }
        any
    }

    fn to(&mut self, from: &[&str], was: impl Into<String>, path: &[&str], value: impl Into<Value>, label: &str, why: &str) {
        self.out.push(Row {
            id: String::new(),
            from: from.iter().map(|s| s.to_string()).collect(),
            was: was.into(),
            to: Some(Change { path: path.iter().map(|s| s.to_string()).collect(), value: value.into(), label: label.into(), now: None, same: false }),
            why: why.into(),
        });
    }

    fn none(&mut self, from: &[&str], was: &str, why: &str) {
        self.out.push(Row { id: String::new(), from: from.iter().map(|s| s.to_string()).collect(), was: was.into(), to: None, why: why.into() });
    }

    /// A setting with no equivalent, when it's there and not on a row yet.
    fn skip(&mut self, key: &str, why: &str) {
        if self.used.contains(key) {
            return;
        }
        if let Some(v) = self.found.settings.get(key) {
            let was = shown(v);
            self.used.insert(key.to_string());
            self.none(&[key], &was, why);
        }
    }

    /// A switch as a switch.
    fn switch(&mut self, key: &str, path: &[&str], label: &str) {
        if let Some(on) = self.flag(key) {
            self.to(&[key], on_off(on), path, on, label, "");
        }
    }

    /// A number into a range Project Night Sky takes, saying so when it had to move.
    fn number(&mut self, key: &str, path: &[&str], label: &str, unit: &str, range: (i64, i64)) {
        if let Some(n) = self.num(key) {
            let kept = n.clamp(range.0, range.1);
            let why = if kept == n { String::new() } else { format!("Project Night Sky takes {} to {}{unit}, so {kept}{unit}", range.0, range.1) };
            self.to(&[key], format!("{n}{unit}"), path, kept, label, &why);
        }
    }
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

fn shown(v: &Raw) -> String {
    match v {
        Raw::Number(n) => (*n as i32).to_string(),
        Raw::Text(t) if t.is_empty() => "(empty)".into(),
        Raw::Text(t) => t.clone(),
    }
}

/// The numbered entries of a list setting (`excludedApps[0]`…), non-empty ones only.
fn list(r: &mut Rows, name: &str) -> (Vec<String>, Vec<String>) {
    let prefix = format!("{name}[");
    let keys: Vec<String> = r.found.settings.keys().filter(|k| k.starts_with(&prefix) && k.ends_with(']')).cloned().collect();
    let mut values = Vec::new();
    for key in &keys {
        if let Some(t) = r.text(key) {
            if !t.is_empty() {
                values.push(t);
            }
        }
    }
    (keys, values)
}

// Each mod.

fn windows_animations(r: &mut Rows) {
    const MINIMIZE: &str = "Window motion › Minimize";
    const CLOSE: &str = "Window motion › Close";
    // Minimize and restore: off, shuffled or one style.
    let animate = r.flag("minimize_restore.minimize_animation");
    let random = r.flag("minimize_restore.random_effect");
    let style = r.text("minimize_restore.effect_style");
    let from = ["minimize_restore.minimize_animation", "minimize_restore.random_effect", "minimize_restore.effect_style"];
    match (animate, random, style.as_deref()) {
        (None, None, None) => {}
        (Some(false), ..) => r.to(&from, "off", &["motion", "minimize"], "off", MINIMIZE, ""),
        (_, Some(true), _) => r.to(&from, "shuffled", &["motion", "minimize"], "random", MINIMIZE, "Project Night Sky's Random picks one of Genie, Scale and Swell each time"),
        (_, _, Some(s)) => match s {
            "genie" => r.to(&from, "Genie", &["motion", "minimize"], "genie", MINIMIZE, ""),
            "windows10" => r.to(&from, "Windows 10", &["motion", "minimize"], "scale", MINIMIZE, "Windows 10's collapse is closest to Project Night Sky's Scale"),
            "swell" => r.to(&from, "Swell", &["motion", "minimize"], "swell", MINIMIZE, ""),
            other => r.none(&from, other, "Project Night Sky has no such style: it has Genie, Scale and Swell, so its own stays"),
        },
        _ => {}
    }
    if let Some(on) = r.flag("minimize_restore.restore_animation") {
        r.none(&["minimize_restore.restore_animation"], on_off(on), "Project Night Sky's restore is its minimize played back, so it follows Minimize");
    }
    if let Some(on) = r.flag("minimize_restore.launch_animation") {
        r.to(&["minimize_restore.launch_animation"], on_off(on), &["motion", "open"], if on { "rise" } else { "off" }, "Window motion › Open", "Project Night Sky rises in place, or out of the dock icon when the dock started the app");
    }
    r.number("minimize_restore.duration_ms", &["motion", "minimize_ms"], "Window motion › Minimize time", " ms", (120, 2000));
    r.skip("minimize_restore.unhide_taskbar", "Project Night Sky's dock always rises for a flight into it");
    r.skip("minimize_restore.unhide_duration_ms", "Project Night Sky's dock rises for as long as the flight");
    r.skip("minimize_restore.show_desktop_top_window_only", "Project Night Sky flies up to eight windows for Show desktop and puts the rest away at once");
    r.skip("minimize_restore.gpu_acceleration", "Project Night Sky always draws its effects on the GPU");
    // Close.
    let animate = r.flag("close.close_animation");
    let random = r.flag("close.random_effect");
    let style = r.text("close.effect_style");
    let from = ["close.close_animation", "close.random_effect", "close.effect_style"];
    match (animate, random, style.as_deref()) {
        (None, None, None) => {}
        (Some(false), ..) => r.to(&from, "off", &["motion", "close"], "off", CLOSE, ""),
        (_, Some(true), _) => r.to(&from, "shuffled", &["motion", "close"], "random", CLOSE, "Project Night Sky's Random picks one of Dissolve, Fade, Shatter and TV off each time"),
        (_, _, Some(s)) => match s {
            "thanos" => r.to(&from, "Thanos Snap", &["motion", "close"], "dissolve", CLOSE, "Project Night Sky's Dissolve is the same turn to dust"),
            "shatter" => r.to(&from, "Square Shatter", &["motion", "close"], "shatter", CLOSE, ""),
            "tv_off" => r.to(&from, "Retro TV Off", &["motion", "close"], "tv", CLOSE, ""),
            other => r.none(&from, other, "Project Night Sky has no such style: it has Dissolve, Fade, Shatter and TV off, so its own stays"),
        },
        _ => {}
    }
    r.skip("close.hide_as_close", "Project Night Sky plays the close for a window hidden to the tray as well");
    r.number("close.duration_ms", &["motion", "close_ms"], "Window motion › Close time", " ms", (120, 2000));
    r.number("close.shatter_block_size", &["motion", "dust"], "Window motion › Dust size", " px", (2, 32));
    r.skip("close.gpu_acceleration", "Project Night Sky always draws its effects on the GPU");
    // Switch.
    if let Some(on) = r.flag("window_switch.switch_animation") {
        r.to(&["window_switch.switch_animation"], on_off(on), &["motion", "switch"], if on { "arrive" } else { "off" }, "Window motion › Switch", "");
    }
    r.number("window_switch.duration_ms", &["motion", "switch_ms"], "Window motion › Switch time", " ms", (120, 800));
    r.skip("diagnostics.performance_telemetry", "Project Night Sky's numbers for each effect are in `nightsky status`, always");
}

fn slick(r: &mut Rows) {
    let dragging = r.flag("SnapWindowsWhenDragging");
    match dragging {
        Some(false) => {
            r.to(&["SnapWindowsWhenDragging"], "off", &["motion", "snap"], 0, "Snapping › Snap distance", "No snapping: the distance 0");
            r.skip("SnapWindowsDistance", "Not used: snapping is off in Windhawk");
        }
        _ => {
            if dragging.is_some() {
                r.none(&["SnapWindowsWhenDragging"], "on", "Project Night Sky snaps while you drag whenever its snap distance isn't 0");
            }
            r.number("SnapWindowsDistance", &["motion", "snap"], "Snapping › Snap distance", " px", (0, 200));
        }
    }
    let keys = ["KeysToDisableSnapping.Ctrl", "KeysToDisableSnapping.Alt", "KeysToDisableSnapping.Shift"];
    let held: Vec<(&str, Option<bool>)> = keys.iter().map(|k| (k.rsplit('.').next().unwrap_or(""), r.flag(k))).collect();
    if held.iter().any(|(_, on)| on.is_some()) {
        let names: Vec<String> = held.iter().filter(|(_, on)| *on == Some(true)).map(|(name, _)| name.to_ascii_lowercase()).collect();
        let was = if names.is_empty() { "none".to_string() } else { names.iter().map(|n| capital(n)).collect::<Vec<_>>().join("+") };
        let value = Value::Array(names.into_iter().map(Value::String).collect());
        r.to(&keys, was, &["motion", "snap_keys"], value, "Snapping › Keys that stop a snap", "");
    }
    r.switch("SlidingAnimation", &["motion", "glide"], "Snapping › Glide");
    r.switch("SnapWindowsWhenSliding", &["motion", "slide_snap"], "Snapping › Snap after a throw");
    r.number("SlidingAnimationSlowdown", &["motion", "slowdown"], "Snapping › Slowdown", "", (2, 30));
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// Windhawk's background types as Project Night Sky's backdrops.
fn backdrop(kind: &str) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        "acrylicblur" => ("acrylic", "Blur (AccentBlurBehind)"),
        "acrylicsystem" => ("acrylic", "Acrylic"),
        "mica" => ("mica", "Mica"),
        "mica_tabbed" => ("tabbed", "Mica Alt"),
        "none" | "" => ("leave", "Default"),
        _ => return None,
    })
}

/// The settings of older versions of translucent-windows that 1.8 no longer reads.
const TRANSLUCENT_OLD: [&str; 18] = [
    "type",
    "AccentBlurBehind",
    "ImmersiveDarkTitle",
    "ExtendFrame",
    "CornerOption",
    "RainbowSpeed",
    "TitlebarColor.ColorTitlebar",
    "TitlebarColor.RainbowTitlebar",
    "TitlebarColor.titlerbarstyles_active",
    "TitlebarColor.titlerbarstyles_inactive",
    "TitlebarTextColor.ColorTitlebarText",
    "TitlebarTextColor.RainbowTextColor",
    "TitlebarTextColor.titlerbarcolorstyles_active",
    "TitlebarTextColor.titlerbarcolorstyles_inactive",
    "BorderColor.ColorBorder",
    "BorderColor.RainbowBorder",
    "BorderColor.borderstyles_active",
    "BorderColor.borderstyles_inactive",
];

fn translucent(r: &mut Rows) {
    const OLD: &str = "Left over from an older version of the mod: the one installed no longer reads it";
    // The mod reached every window, so Glass and its rule for every other window go on.
    r.to(&[], "the mod", &["glass", "on"], true, "Glass › Glass", "Glass was off unless you turned it on");
    r.to(&[], "every window", &["glass", "default", "on"], true, "Glass › Every other window", "The mod reached every window; Project Night Sky's rule for every other window does the same");
    if let Some(kind) = r.text("BackgroundEffects.type") {
        match backdrop(&kind) {
            Some((to, words)) => r.to(&["BackgroundEffects.type"], words, &["glass", "default", "backdrop"], to, "Glass › Backdrop", ""),
            None => r.none(&["BackgroundEffects.type"], &kind, "Project Night Sky has no such backdrop, so acrylic stays"),
        }
    }
    r.skip("BackgroundEffects.AccentBlurBehind", "Project Night Sky's backdrops take Windows' own tint; a colour blend over the blur has no setting yet");
    r.skip("RenderingMod.ThemeBackground", "Project Night Sky's inside layer goes only into apps you pick, never every app: turn it on for an app on the Glass page");
    r.skip("RenderingMod.SysColors", "Project Night Sky never changes the system colours for every app; the inside layer makes an app you pick dark on its own");
    r.skip("RenderingMod.AccentColorControls", "No equivalent: Project Night Sky leaves an app's controls their own colours");
    r.skip("FlyoutsEffects", "No equivalent: Project Night Sky leaves menus and tooltips as Windows draws them");
    // Each app's rule.
    for n in 0.. {
        let target_key = format!("RuledPrograms[{n}].target");
        let Some(target) = r.text(&target_key) else { break };
        let key = |rest: &str| format!("RuledPrograms[{n}].{rest}");
        let (kind_key, tint_key, back_key, accent_key) = (key("BackgroundEffects.type"), key("BackgroundEffects.AccentBlurBehind"), key("RenderingMod.ThemeBackground"), key("RenderingMod.AccentColorControls"));
        if target.is_empty() {
            r.seen(&[&kind_key, &tint_key, &back_key, &accent_key]);
            continue;
        }
        if target.contains('\\') && !target.to_ascii_lowercase().ends_with(".exe") {
            let rule: Vec<String> = r.found.settings.keys().filter(|k| k.starts_with(&format!("RuledPrograms[{n}]."))).cloned().collect();
            r.seen(&rule.iter().map(String::as_str).collect::<Vec<_>>());
            r.none(&rule.iter().map(String::as_str).collect::<Vec<_>>(), &target, "Project Night Sky's rules are per app, not per folder: add each app of that folder on the Glass page");
            continue;
        }
        // As the mod reads it: no type is Default, and the inside off unless set.
        let kind = r.text(&kind_key).unwrap_or_default();
        let inside = r.flag(&back_key).unwrap_or(false);
        let label = format!("Glass › {target}");
        let app = target.as_str();
        match backdrop(&kind) {
            Some(("leave", _)) if !inside => {
                r.seen(&[&kind_key, &back_key]);
                r.to(&[&target_key, &kind_key, &back_key], "no effect", &["glass", "apps", app, "on"], false, &label, "The mod's rule left this app alone: Project Night Sky's rule leaves it alone too");
            }
            Some((to, words)) => {
                r.to(&[&target_key, &kind_key], words, &["glass", "apps", app, "backdrop"], to, &label, "");
                if inside {
                    r.to(&[&back_key], "theme rendering on", &["glass", "apps", app, "inside"], true, &label, "The inside layer goes into this app only, under Project Night Sky's safety rules");
                }
            }
            None => r.none(&[&target_key, &kind_key], &kind, "Project Night Sky has no such backdrop"),
        }
        r.skip(&tint_key, "No equivalent: Project Night Sky's backdrops take Windows' own tint");
        r.skip(&accent_key, "No equivalent: Project Night Sky leaves an app's controls their own colours");
        // What older versions kept on a rule.
        let old: Vec<String> = r.found.settings.keys().filter(|k| k.starts_with(&format!("RuledPrograms[{n}]."))).filter(|k| !r.used.contains(*k)).cloned().collect();
        for k in old {
            r.skip(&k, OLD);
        }
    }
    for k in TRANSLUCENT_OLD {
        r.skip(k, OLD);
    }
    // The other list entries the mod kept for an empty rule.
    let leftover: Vec<String> = r.found.settings.keys().filter(|k| k.starts_with("RuledPrograms[") && !r.used.contains(*k)).cloned().collect();
    for k in leftover {
        r.skip(&k, OLD);
    }
}

fn styler(r: &mut Rows, ours: &str) {
    let keys: Vec<String> = r.found.settings.keys().cloned().collect();
    let shown_theme = r.text("theme");
    if let Some(theme) = shown_theme {
        r.none(&["theme"], &theme, &format!("No equivalent: {ours}. Pick a theme under Look"));
    }
    for key in keys.iter().filter(|k| *k != "theme") {
        r.skip(key, &format!("No equivalent: {ours}"));
    }
}

fn auto_hide(r: &mut Rows) {
    if let Some(mode) = r.text("mode") {
        let to = match mode.as_str() {
            "intersected" => Some(("touches", "a window maximized or reaching into it")),
            "maximized" => Some(("maximized", "only a window maximized")),
            "never" => Some(("never", "never")),
            _ => None,
        };
        match to {
            Some((to, words)) => r.to(&["mode"], words, &["dock", "hide"], to, "Dock › Hide the dock", ""),
            None => r.none(&["mode"], &mode, "Project Night Sky has no such mode"),
        }
    }
    if let Some(front) = r.flag("foregroundWindowOnly") {
        r.to(&["foregroundWindowOnly"], if front { "the front window only" } else { "any window" }, &["dock", "hide_for"], if front { "front" } else { "any" }, "Dock › Windows that hide it", "");
    }
    let (keys, apps) = list(r, "excludedPrograms");
    if !apps.is_empty() {
        let from: Vec<&str> = keys.iter().map(String::as_str).collect();
        let value = Value::Array(apps.iter().cloned().map(Value::String).collect());
        r.to(&from, apps.join(", "), &["dock", "hide_except"], value, "Dock › Apps that never hide it", "");
    }
    r.skip("primaryMonitorOnly", "No equivalent: each screen's dock hides by its own screen's windows (Dock › Each screen on its own)");
    r.skip("oldTaskbarOnWin11", "Not needed: Project Night Sky's dock isn't Windows' taskbar, old or new");
}

fn autohide_better(r: &mut Rows) {
    r.number("delay", &["dock", "asked_hide_ms"], "Dock › After an app asks for you", " ms", (0, 60_000));
}

fn button_click(r: &mut Rows) {
    r.to(&[], "middle-click closes", &["dock", "middle"], "close", "Dock › Middle-click an app", "The mod's whole point; Project Night Sky's own middle-click opens a new window unless you choose close");
    if let Some(how) = r.text("multipleItemsBehavior") {
        let to = match how.as_str() {
            "closeAll" => Some(("all", "close all windows")),
            "closeForeground" => Some(("front", "close the front window")),
            "none" => Some(("none", "do nothing")),
            _ => None,
        };
        match to {
            Some((to, words)) => r.to(&["multipleItemsBehavior"], words, &["dock", "group"], to, "Dock › Closing an app with several windows", ""),
            None => r.none(&["multipleItemsBehavior"], &how, "Project Night Sky has no such choice"),
        }
    }
    let ctrl = r.flag("keysToEndTask.Ctrl");
    let alt = r.flag("keysToEndTask.Alt");
    match (ctrl, alt) {
        (None, None) => {}
        (ctrl, Some(true)) => r.none(&["keysToEndTask.Ctrl", "keysToEndTask.Alt"], if ctrl == Some(true) { "Ctrl+Alt" } else { "Alt" }, "Project Night Sky ends a task with Ctrl and a middle click only; turn that on under Dock if you want it"),
        (ctrl, _) => {
            let on = ctrl == Some(true);
            r.to(&["keysToEndTask.Ctrl", "keysToEndTask.Alt"], if on { "Ctrl" } else { "none" }, &["dock", "ctrl_middle_ends"], on, "Dock › Ctrl+middle-click ends the task", if on { "Project Night Sky asks once before the first end" } else { "" });
        }
    }
    r.skip("oldTaskbarOnWin11", "Not needed: Project Night Sky's dock isn't Windows' taskbar, old or new");
}

fn dock_animation(r: &mut Rows) {
    if let Some(kind) = r.num("AnimationType") {
        let to = match kind {
            0 => Some(("cosine", "Cosine")),
            1 => Some(("linear", "Linear")),
            2 => Some(("exponential", "Exponential")),
            _ => None,
        };
        match to {
            Some((to, words)) => r.to(&["AnimationType"], words, &["dock", "curve"], to, "Dock › Magnify curve", ""),
            None => r.none(&["AnimationType"], &kind.to_string(), "Project Night Sky has no such curve"),
        }
    }
    r.number("MaxScale", &["dock", "magnify"], "Dock › Magnify", "%", (100, 200));
    r.number("EffectRadius", &["dock", "reach"], "Dock › Magnify reach", " px", (20, 300));
    r.number("SpacingFactor", &["dock", "spacing"], "Dock › Room for magnified icons", "%", (0, 100));
    let off = r.flag("DisableBounce");
    let vertical_off = r.flag("DisableVerticalBounce");
    if off.is_some() || vertical_off.is_some() {
        let on = off != Some(true) && vertical_off != Some(true);
        r.to(&["DisableBounce", "DisableVerticalBounce"], if on { "bounce on" } else { "bounce off" }, &["dock", "breathe"], on, "Dock › Breathe", "");
    }
    r.skip("BounceDelay", "Project Night Sky's dock breathes after the pointer has rested half a second");
    r.skip("FocusDuration", "No equivalent: Project Night Sky's names fade with the theme's motion");
    if let Some(speed) = r.num("LerpSpeed") {
        let (to, words) = match speed {
            0 => ("off", "off"),
            1..=30 => ("heavy", "smooth"),
            31..=70 => ("medium", "balanced"),
            _ => ("light", "snappy"),
        };
        r.to(&["LerpSpeed"], format!("{speed} ({words})"), &["dock", "smoothing"], to, "Dock › Magnify follows", "Windhawk's speed in Project Night Sky's four steps");
    }
    if let Some(mode) = r.num("ExcludeSystemButtonsMode") {
        let (to, words) = if mode == 0 { ("start_and_apps", "everything") } else { ("apps", "apps only") };
        r.to(&["ExcludeSystemButtonsMode"], words, &["dock", "magnify_parts"], to, "Dock › What magnifies", if mode == 1 || mode == 2 { "Project Night Sky's dock has Start and the apps; leaving Start out leaves the apps" } else { "" });
    }
    r.skip("MirrorForTopTaskbar", "Not needed: Project Night Sky's dock stands at the bottom");
    r.skip("TaskbarLabelsMode", "Not needed: Project Night Sky's dock shows icons, not window titles");
}

fn icon_size(r: &mut Rows) {
    r.number("TaskbarHeight", &["dock", "height"], "Dock › Dock height", " px", (40, 72));
    r.number("IconSize", &["dock", "icon"], "Dock › Icon size", " px", (16, 48));
    r.number("TaskbarButtonWidth", &["dock", "cell"], "Dock › Icon width", " px", (28, 96));
    r.skip("IconSizeSmall", "Project Night Sky's dock has one icon size");
    r.skip("TaskbarButtonWidthSmall", "Project Night Sky's dock has one icon width");
}

/// shell-flyout-positions' alignment as where Project Night Sky's panel stands.
fn along(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "windowsDefault" | "tray" | "startButtonCenter" => "part",
        "left" | "startButtonLeft" => "left",
        "center" => "centre",
        "right" | "startButtonRight" => "right",
        _ => return None,
    })
}

fn flyouts(r: &mut Rows) {
    let centre = r.text("notificationCenter.horizontalAlignment");
    let centre_shift = r.num("notificationCenter.horizontalShift");
    if let Some(at) = &centre {
        match along(at) {
            Some(to) => r.to(&["notificationCenter.horizontalAlignment"], at.as_str(), &["panels", "calendar", "at"], to, "Where panels open › Clock panel", "Windows' notification centre is Project Night Sky's clock panel"),
            None => r.none(&["notificationCenter.horizontalAlignment"], at, "Project Night Sky has no such place"),
        }
    }
    if let Some(n) = centre_shift {
        r.to(&["notificationCenter.horizontalShift"], format!("{n} px"), &["panels", "calendar", "shift"], n, "Where panels open › Clock panel", "");
    }
    let quick = r.text("actionCenter.horizontalAlignment");
    let quick_shift = r.num("actionCenter.horizontalShift");
    match quick.as_deref() {
        None => {}
        Some("same") => {
            if let Some(to) = centre.as_deref().and_then(along) {
                r.to(&["actionCenter.horizontalAlignment"], "same as the notification centre", &["panels", "quick", "at"], to, "Where panels open › Quick Settings panel", "Windows' action centre is Project Night Sky's Quick Settings");
            }
            if let Some(n) = centre_shift {
                r.to(&["actionCenter.horizontalShift"], format!("{n} px (the notification centre's)"), &["panels", "quick", "shift"], n, "Where panels open › Quick Settings panel", "");
            }
        }
        Some(at) => {
            match along(at) {
                Some(to) => r.to(&["actionCenter.horizontalAlignment"], at, &["panels", "quick", "at"], to, "Where panels open › Quick Settings panel", "Windows' action centre is Project Night Sky's Quick Settings"),
                None => r.none(&["actionCenter.horizontalAlignment"], at, "Project Night Sky has no such place"),
            }
            if let Some(n) = quick_shift {
                r.to(&["actionCenter.horizontalShift"], format!("{n} px"), &["panels", "quick", "shift"], n, "Where panels open › Quick Settings panel", "");
            }
        }
    }
    if let Some(at) = r.text("startMenu.horizontalAlignment") {
        match along(&at) {
            Some(to) => r.to(&["startMenu.horizontalAlignment"], at.as_str(), &["start", "at"], to, "Start › Where Start opens", ""),
            None => r.none(&["startMenu.horizontalAlignment"], &at, "Project Night Sky has no such place"),
        }
    }
    if let Some(n) = r.num("startMenu.horizontalShift") {
        r.to(&["startMenu.horizontalShift"], format!("{n} px"), &["start", "shift"], n, "Start › Where Start opens", "");
    }
    r.skip("startMenu.verticalAlignment", "Project Night Sky's Start always stands on the dock");
    r.skip("startMenu.verticalShift", "Project Night Sky's Start always stands on the dock");
}

fn flip_3d(r: &mut Rows) {
    if let Some(style) = r.text("style") {
        let to = match style.as_str() {
            "flip3d" => Some("flip"),
            "cascade" => Some("cascade"),
            "fan" => Some("fan"),
            "tunnel" => Some("tunnel"),
            _ => None,
        };
        match to {
            Some(to) => r.to(&["style"], style.as_str(), &["appearance", "switcher"], to, "Alt+Tab › Alt+Tab style", ""),
            None if style == "native" => r.to(&["style"], "Windows' own", &["island", "switcher"], false, "Alt+Tab › Project Night Sky's Alt+Tab", "Windows' own Alt+Tab, as the mod's Native style"),
            None => r.none(&["style"], &style, "Project Night Sky has no such style; it has Flip, Cascade, Fan, Tunnel and ten of its own"),
        }
    }
    if let Some(keys) = r.text("shortcut") {
        let win_tab = matches!(keys.as_str(), "winTab" | "both");
        let why = if keys == "winTab" { "Project Night Sky's switcher keeps Alt+Tab too; switch Project Night Sky's Alt+Tab off for Windows' own" } else { "" };
        r.to(&["shortcut"], keys.as_str(), &["switcher", "win_tab"], win_tab, "Alt+Tab › Win+Tab opens it too", why);
    }
    r.skip("winTabStyle", "Project Night Sky's Win+Tab opens the same switcher as Alt+Tab");
    r.switch("stickyShortcut", &["switcher", "sticky"], "Alt+Tab › Ctrl+Alt+Tab stays open");
    r.switch("currentMonitorOnly", &["switcher", "this_screen"], "Alt+Tab › This screen only");
    r.skip("monitor", "Project Night Sky's switcher opens on the screen of the window in front");
    r.skip("allMonitorsKey", "No equivalent: Project Night Sky's switcher shows every screen's windows unless This screen only is on");
    let extra: Vec<String> = r.found.settings.keys().filter(|k| k.starts_with("extraShortcuts[")).cloned().collect();
    for k in extra {
        r.skip(&k, "No equivalent: Ctrl+Alt+Tab is Project Night Sky's one shortcut that stays open");
    }
    for key in ["animationDuration", "flipSpeed", "showDelay", "tiltAngle", "stackSpacing", "windowSize", "depth"] {
        r.skip(key, "Each Project Night Sky style has its own motion and size, set by the theme");
    }
    r.skip("showOnSecondTab", "Project Night Sky's switcher shows at once, and a quick tap switches without showing");
    r.number("maxWindows", &["switcher", "max_windows"], "Alt+Tab › At most", " windows", (0, 200));
    if let Some(back) = r.text("background") {
        let to = match back.as_str() {
            "blur" => Some(("blur", "")),
            "dim" => Some(("dim", "")),
            "wallpaper" | "mica" | "micaAlt" | "desktop" => Some(("style", "Project Night Sky has blur, dim, none or the style's own")),
            _ => None,
        };
        match to {
            Some((to, why)) => r.to(&["background"], back.as_str(), &["switcher", "background"], to, "Alt+Tab › Behind Alt+Tab", why),
            None => r.none(&["background"], &back, "Project Night Sky has no such background"),
        }
    }
    r.skip("blurAmount", "Project Night Sky's blur is set by the theme");
    r.skip("dimOpacity", "Project Night Sky's dim is set by the theme");
    r.skip("showTitle", "Project Night Sky's switcher always names the window");
    r.skip("titlePosition", "Each Project Night Sky style places its own title");
    r.skip("shadows", "Each Project Night Sky style draws its own shadows");
    r.skip("includeMinimized", "Project Night Sky's switcher always lists minimized windows");
    r.skip("minimizedContent", "Project Night Sky shows a minimized window's last picture");
    if let Some(desks) = r.text("virtualDesktops") {
        let to = match desks.as_str() {
            "windows" => Some("windows"),
            "current" => Some("this"),
            "all" => Some("all"),
            _ => None,
        };
        match to {
            Some(to) => r.to(&["virtualDesktops"], desks.as_str(), &["switcher", "desktops"], to, "Alt+Tab › Windows from", ""),
            None => r.none(&["virtualDesktops"], &desks, "Project Night Sky has no such choice"),
        }
    }
    r.skip("managerHiddenWindows", "No equivalent: Project Night Sky lists the windows Windows' own Alt+Tab would");
    for key in ["liveContent", "frameRate", "customFrameRate", "hdr"] {
        r.skip(key, "Project Night Sky's pictures are live and drawn at the screen's rate");
    }
    let middle = r.flag("middleClickClose");
    let button = r.flag("closeButton");
    if middle.is_some() || button.is_some() {
        let on = middle == Some(true) || button == Some(true);
        r.to(&["middleClickClose", "closeButton"], on_off(on), &["switcher", "close"], on, "Alt+Tab › Close from Alt+Tab", "Project Night Sky has the middle click and the X together");
    }
    r.skip("hideBars", "Project Night Sky's switcher never lists bars and docks");
    let (keys, apps) = list(r, "excludedApps");
    if !apps.is_empty() {
        let from: Vec<&str> = keys.iter().map(String::as_str).collect();
        let value = Value::Array(apps.iter().cloned().map(Value::String).collect());
        r.to(&from, apps.join(", "), &["switcher", "exclude"], value, "Alt+Tab › Left out of Alt+Tab", "");
    }
}

/// The island's hotkey as Project Night Sky writes a key (`ctrl+alt+d`).
fn hotkey(modifiers: &str, key: &str) -> Option<String> {
    let key = key.trim().to_ascii_lowercase();
    if key.is_empty() {
        return None;
    }
    let mods: Vec<&str> = modifiers.split(['_', '+']).map(str::trim).filter(|m| matches!(*m, "ctrl" | "alt" | "shift" | "win")).collect();
    if mods.is_empty() {
        return None;
    }
    Some(format!("{}+{key}", mods.join("+")))
}

fn island(r: &mut Rows) {
    const NO_THEME: &str = "Project Night Sky's island takes its look from the theme under Look, so its colours, materials and type follow that";
    if let Some(pos) = r.text("Appearance.Position") {
        let to = match pos.as_str() {
            "top-center" => Some("part"),
            "top-left" => Some("left"),
            "top-right" => Some("right"),
            _ => None,
        };
        match to {
            Some(to) => r.to(&["Appearance.Position"], pos.as_str(), &["island", "at"], to, "Island › Where the island stands", ""),
            None => r.none(&["Appearance.Position"], &pos, "Project Night Sky's island stands at the top of the screen"),
        }
    }
    if let Some(screen) = r.text("Appearance.TargetMonitor") {
        let to = match screen.as_str() {
            "primary" => Some("primary"),
            "follow" => Some("pointer"),
            _ => None,
        };
        match to {
            Some(to) => r.to(&["Appearance.TargetMonitor"], screen.as_str(), &["island", "screen"], to, "Island › Island's screen", ""),
            None => r.none(&["Appearance.TargetMonitor"], &screen, "Project Night Sky picks a screen as the main one, the one you work on or the pointer's, not by number"),
        }
    }
    if let Some(x) = r.num("Appearance.OffsetX") {
        r.to(&["Appearance.OffsetX"], format!("{x} px"), &["island", "shift"], x, "Island › Where the island stands", "");
    }
    if let Some(y) = r.num("Appearance.OffsetY") {
        // The mod stands 8 px down, then this; Project Night Sky counts from the top.
        let top = (8 + y).max(0);
        let why = if top == 8 + y { "The mod's island stands 8 px down and moves from there; Project Night Sky counts from the top".to_string() } else { format!("The mod's island stands 8 px down; {y} px up from there is past the top, so 0") };
        r.to(&["Appearance.OffsetY"], format!("{y} px"), &["island", "offset_y"], top, "Island › Distance from the top", &why);
    }
    if let Some(scale) = r.text("Appearance.SizeScale") {
        match scale.parse::<f64>() {
            Ok(f) => {
                let pct = ((f * 100.0).round() as i64).clamp(50, 200);
                r.to(&["Appearance.SizeScale"], scale.as_str(), &["island", "size"], pct, "Island › Island size", "");
            }
            Err(_) => r.none(&["Appearance.SizeScale"], &scale, "Not a number"),
        }
    }
    if let Some(s) = r.text("Behavior.AutoHideIdleSeconds") {
        match s.parse::<f64>() {
            Ok(f) => r.to(&["Behavior.AutoHideIdleSeconds"], format!("{s} s"), &["island", "idle_hide_s"], f.round().max(0.0) as i64, "Island › Hide when idle", ""),
            Err(_) => r.none(&["Behavior.AutoHideIdleSeconds"], &s, "Not a number"),
        }
    }
    r.skip("Behavior.AutoHideFullscreen", "Project Night Sky's island always steps away over full-screen apps");
    for key in ["Appearance.AutoDpiScale", "Behavior.AlwaysOnTop", "Behavior.ExpandOnHover", "Behavior.UnhideOnHover", "Appearance.SeparateExpandedOffsetY", "Appearance.OffsetYExpanded", "Appearance.BorderMergedMode", "Appearance.ShapeStyle", "Appearance.ProgressStyle", "Appearance.SpectrumStyle"] {
        r.skip(key, "Project Night Sky's island does this its own way, with no setting");
    }
    for key in ["Animations.TargetFPS", "Animations.AnimationStyle", "Animations.AnimationSpeed", "Animations.ExpandedMediaTransitions", "Animations.PillCoverSpin"] {
        r.skip(key, "Project Night Sky's motion comes from Look › Motion and the theme");
    }
    let theme: Vec<String> = r.found.settings.keys().filter(|k| k.starts_with("Themes.")).cloned().collect();
    for k in theme {
        r.skip(&k, NO_THEME);
    }
    r.switch("Indicators.PrivacyDots", &["island", "privacy_dots"], "Island › Microphone and camera dots");
    for key in ["Indicators.PrivacyDotsMic", "Indicators.PrivacyDotsCam", "Indicators.PrivacyDotsMicHex", "Indicators.PrivacyDotsCamHex"] {
        r.skip(key, "Project Night Sky's dots show both, in the theme's colours");
    }
    r.switch("Modules.Volume", &["island", "volume_keys"], "Island › Volume keys");
    r.switch("Modules.Brightness", &["island", "brightness"], "Island › Brightness keys");
    r.switch("Modules.CapsLock", &["island", "caps_lock"], "Island › Caps Lock");
    r.switch("Modules.Battery", &["island", "battery"], "Island › Battery");
    r.switch("Modules.BluetoothIndicator", &["island", "bluetooth"], "Island › Bluetooth");
    r.switch("Modules.TimerModule", &["island", "activity_timers"], "Live activities › Timers");
    r.switch("Modules.Clipboard", &["island", "clipboard"], "Island › Copied text and pictures");
    r.switch("Modules.HardwareMonitorModule", &["island", "monitor"], "Island › Hardware monitor");
    r.switch("Modules.Lyrics", &["island", "lyrics"], "Island › Live lyrics");
    r.number("Modules.LyricsOffsetMs", &["island", "lyrics_offset_ms"], "Island › Lyrics timing", " ms", (-10_000, 10_000));
    r.switch("Modules.QuickLookup", &["island", "lookup"], "Island › Quick lookup");
    r.switch("Modules.FileTrayModule", &["island", "shelf"], "Island › File shelf");
    if let Some(city) = r.text("Modules.WeatherCity") {
        if city.is_empty() {
            r.none(&["Modules.WeatherCity"], "(empty)", "No city set: Project Night Sky's weather finds where you are");
        } else {
            r.to(&["Modules.WeatherCity"], city.as_str(), &["island", "weather_city"], city.as_str(), "Island › Weather city", "");
        }
    }
    r.skip("Modules.Media", "Project Night Sky's island always shows what's playing");
    r.skip("Modules.Weather", "Project Night Sky's weather shows on the dashboard and in Start");
    r.skip("Modules.Progress", "Project Night Sky shows progress as live activities, each source on its own (Desktop › Where live activities come from)");
    r.skip("Modules.GameOverlay", "Not carried over: game FPS needs admin event tracing, which Project Night Sky doesn't do");
    let rest: Vec<String> = r.found.settings.keys().filter(|k| k.starts_with("Modules.GameOverlay")).cloned().collect();
    for k in rest {
        r.skip(&k, "Not carried over: game FPS needs admin event tracing, which Project Night Sky doesn't do");
    }
    let enabled = r.flag("Shortcuts.HideShowHotkeyEnabled");
    let mods = r.text("Shortcuts.HideShowModifiers");
    let key = r.text("Shortcuts.HideShowKey");
    let from = ["Shortcuts.HideShowHotkeyEnabled", "Shortcuts.HideShowModifiers", "Shortcuts.HideShowKey"];
    match (enabled, mods.as_deref().zip(key.as_deref()).and_then(|(m, k)| hotkey(m, k))) {
        (Some(true), Some(keys)) => r.to(&from, keys.as_str(), &["controls", "map", keys.as_str()], "nightsky:island", "Keys › Show or hide island", "Check the keys aren't taken by another app"),
        (Some(false), _) => r.none(&from, "off", "No hotkey to bring over"),
        (Some(true), None) => r.none(&from, "", "Not keys Project Night Sky can read"),
        _ => {}
    }
    let lookup_on = r.found.settings.get("Modules.QuickLookup").is_some_and(|v| *v != Raw::Number(0));
    let mods = r.text("Shortcuts.LookupModifiers");
    let key = r.text("Shortcuts.LookupKey");
    if let Some(keys) = mods.as_deref().zip(key.as_deref()).and_then(|(m, k)| hotkey(m, k)) {
        if lookup_on {
            r.to(&["Shortcuts.LookupModifiers", "Shortcuts.LookupKey"], keys.as_str(), &["controls", "map", keys.as_str()], "nightsky:lookup", "Keys › Look up", "Check the keys aren't taken by another app");
        } else {
            r.none(&["Shortcuts.LookupModifiers", "Shortcuts.LookupKey"], &keys, "Quick lookup is off in Windhawk, so no key for it");
        }
    }
    let other: Vec<String> = r.found.settings.keys().filter(|k| k.starts_with("Modules.") && !r.used.contains(*k)).cloned().collect();
    for k in other {
        r.skip(&k, "Project Night Sky's island does this its own way, with no setting");
    }
}

// What Project Night Sky has now.

/// A setting's value in `config`, for the paths the import writes.
fn now_value(c: &Config, path: &[String]) -> Option<Value> {
    let (first, rest) = path.split_first()?;
    let section = match first.as_str() {
        "motion" => Value::try_from(&c.motion).ok()?,
        "dock" => Value::try_from(&c.dock).ok()?,
        "switcher" => Value::try_from(&c.switcher).ok()?,
        "start" => Value::try_from(&c.start).ok()?,
        "panels" => Value::try_from(&c.panels).ok()?,
        "glass" => Value::try_from(&c.glass).ok()?,
        "appearance" if rest.len() == 1 && rest[0] == "switcher" => return Some(Value::String(c.appearance.switcher.clone().unwrap_or_default())),
        "island" if rest.len() == 1 => return island_value(&c.island, &rest[0]),
        _ => return None,
    };
    let mut at = &section;
    for key in rest {
        at = at.get(key.as_str())?;
    }
    Some(at.clone())
}

fn island_value(i: &crate::IslandSettings, key: &str) -> Option<Value> {
    Some(match key {
        "enabled" => i.enabled.into(),
        "switcher" => i.switcher.into(),
        "dock" => i.dock.into(),
        "at" => Value::try_from(i.at).ok()?,
        "shift" => i64::from(i.shift).into(),
        "offset_y" => i64::from(i.offset_y).into(),
        "screen" => i.screen.as_str().into(),
        "size" => i64::from(i.size).into(),
        "idle_hide_s" => i64::from(i.idle_hide_s).into(),
        "privacy_dots" => i.privacy_dots.into(),
        "volume_keys" => i.volume_keys.into(),
        "brightness" => i.brightness.into(),
        "caps_lock" => i.caps_lock.into(),
        "battery" => i.battery.into(),
        "bluetooth" => i.bluetooth.into(),
        "activity_timers" => i.activity_timers.into(),
        "clipboard" => i.clipboard.into(),
        "monitor" => i.monitor.into(),
        "lyrics" => i.lyrics.into(),
        "lyrics_offset_ms" => i64::from(i.lyrics_offset_ms).into(),
        "lookup" => i.lookup.into(),
        "shelf" => i.shelf.into(),
        "weather_city" => i.weather_city.as_str().into(),
        _ => return None,
    })
}

#[cfg(test)]
#[path = "windhawk_tests.rs"]
mod tests;
