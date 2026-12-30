//! Configuration: the built-in mapping (`defaults.toml`) with the user's
//! `nightsky.toml` laid over it, table by table.
//!
//! Five contexts share one grammar of controls. A control names an action, an
//! intent (`@back`: what "back" means for the app in front) or a wheel. Each
//! context defines its intents' words, icons and usual actions; app entries
//! only say how their app does an intent.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::action::Action;
use crate::label::{default_feel, describe, describe_turn};

pub const DEFAULTS: &str = include_str!("../defaults.toml");

/// Written on first run: the built-in mapping applies until you change something.
pub const STARTER: &str = "\
# Project Night Sky: your changes to the built-in mapping. The settings app writes this
# file for you; editing it by hand works too and applies when you save.
#
# Only what you set here changes; everything else stays as built in. Examples:
#
# [contexts.work]
# top_middle = { do = \"mic:toggle\", label = \"Microphone\", icon = \"mic\" }
#
# [[app]]
# name = \"My player\"
# match = { exe = \"myplayer.exe\" }
# context = \"video\"
# intents.back = \"keys:left\"
#
# [island]
# offset_y = 8
";

/// What kind of thing is in front. Decides what every control means.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Context {
    Video,
    Music,
    Browser,
    Work,
    Game,
}

impl Context {
    pub const ALL: [Context; 5] = [Self::Video, Self::Music, Self::Browser, Self::Work, Self::Game];

    pub fn key(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Music => "music",
            Self::Browser => "browser",
            Self::Work => "work",
            Self::Game => "game",
        }
    }
}

/// One of the dial's seven keys, by position.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum KeyId {
    TopLeft,
    TopMiddle,
    TopRight,
    SideLeftUpper,
    SideRightUpper,
    SideLeftLower,
    SideRightLower,
    /// A key or mouse button mapped straight to something, not one of the seven.
    Bound,
}

impl KeyId {
    pub const ALL: [KeyId; 7] = [
        Self::TopLeft,
        Self::TopMiddle,
        Self::TopRight,
        Self::SideLeftUpper,
        Self::SideLeftLower,
        Self::SideRightUpper,
        Self::SideRightLower,
    ];

    /// Name in the profiles file.
    pub fn key(self) -> &'static str {
        match self {
            Self::TopLeft => "top_left",
            Self::TopMiddle => "top_middle",
            Self::TopRight => "top_right",
            Self::SideLeftUpper => "side_left_upper",
            Self::SideRightUpper => "side_right_upper",
            Self::SideLeftLower => "side_left_lower",
            Self::SideRightLower => "side_right_lower",
            Self::Bound => "bound",
        }
    }

    pub fn from_control(control: nightsky_protocol::Control) -> Option<Self> {
        use nightsky_protocol::Control as C;
        Some(match control {
            C::TopLeft => Self::TopLeft,
            C::TopMiddle => Self::TopMiddle,
            C::TopRight => Self::TopRight,
            C::SideLeftUpper => Self::SideLeftUpper,
            C::SideRightUpper => Self::SideRightUpper,
            C::SideLeftLower => Self::SideLeftLower,
            C::SideRightLower => Self::SideRightLower,
            _ => return None,
        })
    }
}

/// The knob's three gestures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Knob {
    Turn,
    PressTurn,
    Click,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    /// A wheel key held at least this long closes the wheel on release
    /// (shorter: the wheel stays open until a knob click).
    pub hold_ms: u64,
    /// Faster turning moves further per notch.
    pub acceleration: bool,
    /// Holding a wheel key this long without turning hands the dial back.
    pub panic_hold_ms: u64,
    /// No keystrokes, text or scrolling into an exclusive full-screen game.
    pub game_guard: bool,
    /// An open wheel closes after this long without input.
    pub wheel_idle_ms: u64,
    /// How far the pointer goes, in pixels, before it points at a wheel's items.
    pub flick_px: f32,
    /// A mouse button down this long is held, not tapped.
    pub mouse_hold_ms: u64,
    /// An adjuster (zoom, speed…) returns the knob to volume after this long
    /// without a turn; 0, the default, keeps it until a click, a key, a wheel
    /// or another window ends it.
    pub adjust_idle_ms: u64,
    /// Executables that are web browsers (their context follows the page).
    pub browsers: Vec<String>,
    /// Counts what the dial is used for, per day, in usage.json on this PC
    /// (never sent anywhere), so its wheels can be arranged by real use.
    pub count_use: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hold_ms: 300,
            acceleration: true,
            panic_hold_ms: 10_000,
            game_guard: true,
            wheel_idle_ms: 5000,
            flick_px: 40.0,
            mouse_hold_ms: 180,
            adjust_idle_ms: 0,
            browsers: Vec::new(),
            count_use: true,

        }
    }
}

/// What a control, intent or wheel item does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Action(Action),
    /// A knob turn, or a wheel item that turns the knob into this control.
    Turn(Action, Action),
    /// `@name`: resolved through the app in front, then the context.
    Intent(String),
    /// `wheel:system`, `wheel:app`, or any wheel by name.
    Wheel(String),
    /// `list:apps`, `list:games`, `list:sound`: a rotating ring of things the
    /// daemon finds when it opens. `list:wallpapers` opens the wallpaper picker.
    List(String),
    /// `switch`: the knob drives the Alt+Tab switcher; `switch:<wheel>` opens
    /// that wheel for the window you pick (`switch:windows` to arrange it).
    Switch(Option<String>),
    /// `type`: the typing ring; `type:<action>` does that first (`type:keys:ctrl+l`
    /// opens the address bar, then you type).
    Type(Option<Action>),
}

/// A control binding, intent definition or wheel item, with its words.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(try_from = "ItemRaw")]
pub struct Item {
    pub target: Target,
    pub label: Option<String>,
    pub icon: Option<String>,
    /// Knob click strength while this turns the knob (0 smooth – 255 firm).
    pub feel: Option<u8>,
    /// Needs a second click before it runs (restart, shut down).
    pub confirm: bool,
    /// The view this item turns on or off (`theater`, `fullscreen`, `mini`,
    /// `pip`…): a wheel marks it while that view is on.
    pub view: Option<String>,
    /// What turns that view off, when it isn't the same key (Venuta's big
    /// screen lyrics open on F11 and close on Esc).
    pub off: Option<Box<Action>>,
    /// Shown only while its view is on (Skip ad, while an ad plays).
    pub only: bool,
    /// Why it can't be done here, for an item that does nothing (`none`): it
    /// stays in its place, greyed, and says so ("Chrome's pop-out has no full
    /// screen").
    pub why: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
// Only lives while one item is read.
#[allow(clippy::large_enum_variant)]
enum ItemRaw {
    Text(String),
    Table {
        /// One action, or several done in a row.
        #[serde(rename = "do", default)]
        action: Option<Names>,
        #[serde(default)]
        turn: Option<String>,
        #[serde(default)]
        left: Option<String>,
        #[serde(default)]
        right: Option<String>,
        #[serde(default)]
        wheel: Option<String>,
        #[serde(rename = "use", default)]
        intent: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        feel: Option<FeelRaw>,
        #[serde(default)]
        confirm: bool,
        #[serde(default)]
        view: Option<String>,
        #[serde(default)]
        off: Option<String>,
        #[serde(default)]
        only: bool,
        #[serde(default)]
        why: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum FeelRaw {
    Named(String),
    Strength(u8),
}

fn feel(raw: FeelRaw) -> Result<u8, String> {
    match raw {
        FeelRaw::Strength(v) => Ok(v),
        FeelRaw::Named(name) => match name.as_str() {
            "smooth" => Ok(0),
            "soft" => Ok(80),
            "medium" => Ok(160),
            "firm" => Ok(255),
            other => Err(format!("unknown feel \"{other}\" (smooth, soft, medium, firm or 0-255)")),
        },
    }
}

/// `@intent`, `wheel:name`, an action, or a knob preset (`volume:playing`).
fn target(text: &str) -> Result<Target, String> {
    let text = text.trim();
    if let Some(name) = text.strip_prefix('@') {
        return Ok(Target::Intent(name.to_string()));
    }
    if let Some(name) = text.strip_prefix("wheel:") {
        return Ok(Target::Wheel(name.to_string()));
    }
    if let Some(name) = text.strip_prefix("list:") {
        return Ok(Target::List(name.to_string()));
    }
    if text == "switch" {
        return Ok(Target::Switch(None));
    }
    if let Some(then) = text.strip_prefix("switch:") {
        return Ok(Target::Switch(Some(then.to_string())));
    }
    if text == "type" {
        return Ok(Target::Type(None));
    }
    if let Some(first) = text.strip_prefix("type:") {
        return Ok(Target::Type(Some(Action::parse(first)?)));
    }
    match Action::parse(text) {
        Ok(action) => Ok(Target::Action(action)),
        Err(action_error) => match Action::parse_turn(text) {
            Ok((l, r)) => Ok(Target::Turn(l, r)),
            Err(_) => Err(action_error),
        },
    }
}

impl TryFrom<ItemRaw> for Item {
    type Error = String;
    fn try_from(raw: ItemRaw) -> Result<Self, String> {
        Ok(match raw {
            ItemRaw::Text(text) => Self { target: target(&text)?, label: None, icon: None, feel: None, confirm: false, view: None, off: None, only: false, why: None },
            ItemRaw::Table { action, turn, left, right, wheel, intent, label, icon, feel: f, confirm, view, off, only, why } => {
                let target = match (action, turn, left, right, wheel, intent) {
                    (Some(Names(a)), None, None, None, None, None) if a.len() == 1 => target(&a[0])?,
                    (Some(Names(steps)), None, None, None, None, None) => {
                        Target::Action(Action::Steps(steps.iter().map(|s| Action::parse(s)).collect::<Result<_, _>>()?))
                    }
                    (None, Some(t), None, None, None, None) => {
                        let (l, r) = Action::parse_turn(&t)?;
                        Target::Turn(l, r)
                    }
                    (None, None, Some(l), Some(r), None, None) => Target::Turn(Action::parse(&l)?, Action::parse(&r)?),
                    (None, None, None, None, Some(w), None) => Target::Wheel(w),
                    (None, None, None, None, None, Some(i)) => target(&i)?,
                    // Only words: an app renaming an intent its context already defines.
                    (None, None, None, None, None, None) => Target::Intent(String::new()),
                    _ => return Err("give one of do, turn, left + right, wheel or use".into()),
                };
                let off = off.map(|o| Action::parse(&o).map(Box::new)).transpose()?;
                Self { target, label, icon, feel: f.map(feel).transpose()?, confirm, view, off, only, why }
            }
        })
    }
}

impl Item {
    /// The name shown on the island: the label, else one made from the action.
    pub fn name(&self) -> String {
        if let Some(label) = &self.label {
            return label.clone();
        }
        match &self.target {
            Target::Action(a) => describe(a),
            Target::Turn(l, r) => describe_turn(l, r),
            Target::Intent(i) => i.replace('_', " "),
            Target::Wheel(w) | Target::List(w) => w.clone(),
            Target::Switch(_) => "Switch".into(),
            Target::Type(_) => "Type".into(),
        }
    }

    pub fn turn_feel(&self) -> u8 {
        self.feel.unwrap_or_else(|| match &self.target {
            Target::Turn(_, r) => default_feel(r),
            Target::Action(a) => default_feel(a),
            _ => 255,
        })
    }
}

/// What a key or mouse button does: what one of the dial's controls does there,
/// or anything a control can do. `none` leaves the key to the app in front.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(try_from = "ItemRaw")]
// A few dozen, read once from the settings: boxing would save nothing.
#[allow(clippy::large_enum_variant)]
pub enum Binding {
    Control(nightsky_protocol::Control),
    Item(Item),
}

impl TryFrom<ItemRaw> for Binding {
    type Error = String;
    fn try_from(raw: ItemRaw) -> Result<Self, String> {
        if let ItemRaw::Text(text) = &raw {
            if let Some(control) = nightsky_protocol::Control::from_key(text.trim()) {
                return Ok(Self::Control(control));
            }
        }
        Item::try_from(raw).map(Self::Item)
    }
}

impl Binding {
    /// Mapped to nothing, so the key stays free.
    pub fn is_none(&self) -> bool {
        matches!(self, Self::Item(Item { target: Target::Action(Action::None), .. }))
    }

    /// Held down it keeps going, as a knob does when it's turned.
    pub fn repeats(&self) -> bool {
        matches!(self, Self::Control(control) if control.is_rotation())
    }
}

/// What happens around headphones and speakers connecting and dropping.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct AudioSettings {
    /// Sound moves to a device you connect.
    pub move_on_connect: bool,
    /// Calls move too. Off: Bluetooth earbuds drop to low quality for a call.
    pub calls_follow: bool,
    /// Playing stops when a device drops, rather than coming out of the speakers.
    pub pause_on_drop: bool,
    /// A device that drops is tried once more.
    pub reconnect: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self { move_on_connect: true, calls_follow: false, pause_on_drop: true, reconnect: true }
    }
}

/// How a keyboard and a mouse drive Project Night Sky.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Controls {
    /// You use a dial. Without one, nothing talks about it or waits for it.
    pub dial: bool,
    /// The shortcuts in `map` are on.
    pub keyboard: bool,
    /// The mouse buttons in `map` are watched.
    pub mouse: bool,
    /// The right button over files or the desktop opens Project Night Sky's menu.
    pub hold_menu: bool,
    /// Only holding it does, and a click is Windows' own menu.
    pub menu_by_holding: bool,
    /// Each key or button, and what it does.
    pub map: HashMap<String, Binding>,
    /// The keys that drive what's open.
    pub wheel: WheelKeys,
}

impl Default for Controls {
    fn default() -> Self {
        Self { dial: true, keyboard: true, mouse: false, hold_menu: true, menu_by_holding: false, map: HashMap::new(), wheel: WheelKeys::default() }
    }
}

/// The keys taken while a wheel, an adjuster or a panel is open, and free otherwise.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct WheelKeys {
    pub previous: Names,
    pub next: Names,
    pub pick: Names,
    pub back: Names,
}

/// One context's layout, its intents and its App wheel.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub name: String,
    pub top_left: Option<Item>,
    pub top_middle: Option<Item>,
    pub top_right: Option<Item>,
    pub side_left_upper: Option<Item>,
    pub side_right_upper: Option<Item>,
    pub side_left_lower: Option<Item>,
    pub side_right_lower: Option<Item>,
    pub knob_turn: Option<Item>,
    pub knob_press_turn: Option<Item>,
    pub knob_click: Option<Item>,
    pub intents: HashMap<String, Item>,
    /// The App wheel's items for this context.
    pub wheel: Vec<Item>,
    /// Keys and mouse buttons that do something else in this context.
    pub controls: HashMap<String, Binding>,
}

impl Layout {
    pub fn key(&self, key: KeyId) -> Option<&Item> {
        match key {
            KeyId::TopLeft => self.top_left.as_ref(),
            KeyId::TopMiddle => self.top_middle.as_ref(),
            KeyId::TopRight => self.top_right.as_ref(),
            KeyId::SideLeftUpper => self.side_left_upper.as_ref(),
            KeyId::SideRightUpper => self.side_right_upper.as_ref(),
            KeyId::SideLeftLower => self.side_left_lower.as_ref(),
            KeyId::SideRightLower => self.side_right_lower.as_ref(),
            KeyId::Bound => None,
        }
    }

    pub fn knob(&self, knob: Knob) -> Option<&Item> {
        match knob {
            Knob::Turn => self.knob_turn.as_ref(),
            Knob::PressTurn => self.knob_press_turn.as_ref(),
            Knob::Click => self.knob_click.as_ref(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Wheel {
    pub title: String,
    pub items: Vec<Item>,
}

/// Chromium browsers (Chrome, Edge, Brave, Vivaldi, Opera): an intent here
/// wins over the context's and the app's while one of them is in front, for
/// what they do another way or not at all (a pop-out key).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Chromium {
    pub exe: Names,
    pub intents: HashMap<String, Item>,
    /// One browser's own keys where it differs from Chromium's (Edge's F9
    /// for Immersive Reader, Brave's Ctrl+M), by a name of your choosing:
    /// `[chromium.browser.edge]`. They win over the intents above.
    pub browser: HashMap<String, ChromiumBrowser>,
}

/// A Chromium browser's own keys, over Chromium's.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ChromiumBrowser {
    pub exe: Names,
    pub intents: HashMap<String, Item>,
}

/// One name or several: `"chrome.exe"` or `["chrome.exe", "msedge.exe"]`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(from = "OneOrMany")]
pub struct Names(pub Vec<String>);

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl From<OneOrMany> for Names {
    fn from(v: OneOrMany) -> Self {
        Self(match v {
            OneOrMany::One(s) => vec![s],
            OneOrMany::Many(v) => v,
        })
    }
}

/// Which window an app entry applies to. Every field given must match.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Match {
    /// Executable file name(s), e.g. `Code.exe` (case-insensitive).
    pub exe: Option<Names>,
    /// Text(s) the window title contains, e.g. `YouTube` (case-insensitive).
    pub title: Option<Names>,
    /// Text the page address contains (needs the browser extension).
    pub url: Option<String>,
    /// The window's class, e.g. `MozillaDialogClass` (case-insensitive).
    pub class: Option<Names>,
    /// A video (`video`) or page (`page`) popped out of a browser into a
    /// window of its own that floats on top.
    pub pop_out: Option<String>,
    /// Only in a web browser.
    pub browser: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum When {
    #[default]
    Always,
    /// Only while the window plays media.
    Playing,
}

#[derive(Clone, Debug, Deserialize)]
pub struct App {
    pub name: String,
    #[serde(rename = "match", default)]
    pub matcher: Match,
    #[serde(default)]
    pub when: When,
    /// The context this app puts the dial in (Auto when unset).
    #[serde(default)]
    pub context: Option<Context>,
    /// How this app names itself in Windows media controls (defaults to its
    /// exe names without `.exe`).
    #[serde(default)]
    pub media: Option<Names>,
    /// For apps with their own volume (a player in exclusive mode): the keys
    /// that turn it down / up while it plays, even from another app.
    #[serde(default)]
    pub own_volume: Option<Item>,
    /// A player that takes Space for play and pause. That's for when it isn't in
    /// Windows' media controls: one that has joined them is asked there.
    #[serde(default)]
    pub space_pauses: bool,
    #[serde(default)]
    pub intents: HashMap<String, Item>,
    /// Replaces the context's App wheel for this app.
    #[serde(default)]
    pub wheel: Option<Vec<Item>>,
    /// Keys and mouse buttons that do something else in this app.
    #[serde(default)]
    pub controls: HashMap<String, Binding>,
    /// Views this app shows in a window of their own, by that window's title
    /// (Venuta's mini player, its desktop lyrics): marked on its wheel while on.
    #[serde(default)]
    pub views: HashMap<String, ViewWindow>,
}

/// How a view of an app shows: one of the app's windows has this title (and
/// stays on top, where `on_top` says so).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct ViewWindow {
    pub title: String,
    #[serde(default)]
    pub on_top: bool,
}

impl App {
    /// Lower-case texts that identify this app in a media-controls id.
    pub fn media_names(&self) -> Vec<String> {
        let names = match (&self.media, &self.matcher.exe) {
            (Some(media), _) => media.0.clone(),
            (None, Some(exe)) => exe.0.iter().map(|e| e.to_lowercase().trim_end_matches(".exe").to_string()).collect(),
            (None, None) => Vec::new(),
        };
        names.into_iter().map(|n| n.to_lowercase()).filter(|n| !n.is_empty()).collect()
    }
}

/// A player that takes Space when it's in front.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Player {
    pub name: String,
    pub exes: Vec<String>,
}

/// Connection settings for apps Project Night Sky talks to over the network.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Integrations {
    pub obs: ObsSettings,
    pub govee: GoveeSettings,
    pub calendar: CalendarSettings,
}

/// Your calendar, for the next meeting on the island.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct CalendarSettings {
    /// Its private address in iCal format (Google Calendar: Settings > your
    /// calendar > Secret address in iCal format; Outlook: Publish a calendar).
    pub url: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct ObsSettings {
    pub host: String,
    pub port: u16,
    /// OBS > Tools > WebSocket Server Settings > Server Password.
    pub password: String,
}

impl Default for ObsSettings {
    fn default() -> Self {
        Self { host: "127.0.0.1".into(), port: 4455, password: String::new() }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct GoveeSettings {
    /// Light addresses; found on the network when empty.
    pub ips: Vec<String>,
}

/// How everything looks.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Appearance {
    /// The theme's id; empty means the built-in default.
    pub theme: String,
    /// Alt+Tab's style, any with any theme; unset, the theme's own.
    pub switcher: Option<String>,
    /// Start's style, any with any theme; unset, the theme's own.
    pub start: Option<String>,
    /// What the right-click menu is made of, any with any theme; unset, the
    /// theme's own.
    pub menu: Option<String>,
    /// "dark", "light" or "wallpaper" (light for a bright one), in any theme;
    /// "sun" (light while it's up) or "hours", for themes that have both;
    /// unset, the theme's own, or as Windows is set when it has both.
    pub mode: Option<String>,
    /// With "hours": when light starts and when dark does, like "07:00".
    pub light_from: Option<String>,
    pub dark_from: Option<String>,
    /// Windows goes light and dark with Project Night Sky (only for a mode chosen here).
    pub mode_windows: bool,
    /// Where the colours come from: "wallpaper", "cover", "windows" or a
    /// colour like "#2F6FD8"; unset, the theme's own.
    pub colour: Option<String>,
    /// Every colour follows it, not only the accent.
    pub colour_all: bool,
    /// The font words and titles are in; unset, the theme's.
    pub font: Option<String>,
    /// Parts taken from other themes: colour, glass, shape, motion, type,
    /// pointer or effects, each a theme's id.
    pub layers: BTreeMap<String, String>,
    /// How much of what's behind shows through everything: "solid", "frosted",
    /// "clear" or an amount from 0 to 1; unset, as the theme has it.
    pub glass: crate::vibe_config::Glass,
    /// Parts with a look of their own, which nothing above changes: "wheel",
    /// "dock", "island", "menu" (the right-click menu) or "start".
    pub parts: BTreeMap<String, crate::vibe_config::OwnLook>,
    /// The mouse pointers follow the theme; unset, they do.
    pub pointers: Option<bool>,
    /// How big the overlays are, in percent: 100, or 150 or 200 for the sofa.
    pub ui_scale: Option<u32>,
}

/// Island preferences.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct IslandSettings {
    pub enabled: bool,
    /// Distance from the top of the screen in pixels (at 100% scale).
    pub offset_y: i32,
    /// Hovering the top edge of the screen opens the dashboard.
    pub dashboard: bool,
    /// The weather in Start, on the dashboard and on the lock screen. Off until
    /// asked for: whoever is asked sees this PC's internet address. A file
    /// that doesn't say has it on once it names a city.
    pub weather: bool,
    pub weather_city: String,
    pub clipboard: bool,
    pub privacy_dots: bool,
    pub battery: bool,
    pub bluetooth: bool,
    pub caps_lock: bool,
    /// Num Lock turning on or off, as Caps Lock.
    pub num_lock: bool,
    /// The screen's brightness changed by the keys (or Windows' slider): a
    /// bar with the level. Project Night Sky's own changes show as they always have.
    pub brightness: bool,
    /// Live lyrics from LRCLIB (off unless you turn them on): the song's
    /// artist, title, album and length are sent when the song changes, and
    /// what comes back is kept on this PC.
    pub lyrics: bool,
    /// Lyrics come this many milliseconds later than their times (less than
    /// nothing: sooner), for a player that runs ahead or behind.
    pub lyrics_offset_ms: i32,
    /// The audio spectrum of what plays, while the island shows music: read
    /// from the output's loopback only then, and never kept or sent.
    pub spectrum: bool,
    /// Files dropped on the island are held on its shelf (their paths only,
    /// kept on this PC), to be dragged out again.
    pub shelf: bool,
    /// Quick lookup (off unless you turn it on): `nightsky:lookup` opens the
    /// words selected in the app in front, or the word at the caret, in the
    /// browser at `lookup_address`. Project Night Sky itself sends nothing.
    pub lookup: bool,
    /// Where words are looked up, with `%s` where they go: a dictionary
    /// unless you choose another.
    pub lookup_address: String,
    /// The hardware monitor on the island from the start (`nightsky:monitor`
    /// shows or hides it any time): read once a second only while it shows.
    pub monitor: bool,
    /// Where the island stands along the top of its screen: in the middle,
    /// as it always has (`part` reads as the middle too), or at the left or
    /// right; then `shift` DIPs right (left when less than nothing).
    pub at: Along,
    pub shift: i32,
    /// Which screen it's on: `active` (the one you work on), `primary` or `pointer`.
    pub screen: String,
    /// How big it's drawn, in percent of the overlays' size (50 to 200).
    pub size: u32,
    /// Seconds a lasting state (an activity, a lyric line, the monitor) stays
    /// with nothing new before the island tucks it away; 0 keeps it.
    pub idle_hide_s: u32,
    pub notifications: bool,
    /// The older Calm wheels switch, still read so an older file reads
    /// cleanly. It was the wheels' alone, so it no longer calms anything:
    /// `[motion] mode` does.
    pub calm_wheel: bool,
    /// Alt+Tab opens Project Night Sky's own switcher instead of Windows' one.
    pub switcher: bool,
    /// The keyboard's volume keys show on the island instead of Windows' popup.
    pub volume_keys: bool,
    /// Project Night Sky's dock takes over from the Windows taskbar, which auto-hides.
    pub dock: bool,
    /// Leave the Windows taskbar as it is under the dock.
    pub dock_keeps_taskbar: bool,
    /// What the other screens have while the dock replaces the main screen's
    /// taskbar: "taskbar" (Windows' own), "dock" (Project Night Sky's, with the apps open
    /// there), or "none".
    pub dock_other_screens: String,
    /// Which desktops' windows the dock shows: "windows" (as Windows' taskbar
    /// setting has it), "this" or "all".
    pub dock_desktops: String,
    /// The island names the desktop you switch to, and says when one is made,
    /// closed or renamed.
    pub desktop_chip: bool,
    /// A new desktop is switched to, as Windows does.
    pub new_desktop_switches: bool,
    /// Live activities on the island: calls, downloads, sessions, countdowns.
    pub activities: bool,
    /// A short sound when a live activity starts needing you (not in Do not
    /// disturb, over a full-screen game or while the PC is locked).
    pub activity_sound: bool,
    /// A game being played is a live activity with how long it's been played.
    pub game_time: bool,
    /// Each source of live activities on or off (Bluetooth and charging are
    /// `bluetooth` and `battery`, game play time `game_time`). A source off
    /// puts up nothing, and stops looking.
    /// Calls: an app on the microphone, and an incoming call's notification
    /// (read only while `notifications` is on).
    pub activity_calls: bool,
    /// Downloads in the browser (the extension).
    pub activity_downloads: bool,
    /// File Explorer's copies.
    pub activity_copies: bool,
    /// Recording and streaming in OBS.
    pub activity_recording: bool,
    /// Steam's downloads and updates.
    pub activity_steam: bool,
    /// The quick timer, the stopwatch and the focus timer (off, the focus
    /// timer is the island's own timer, as before activities).
    pub activity_timers: bool,
    /// A Windows update waiting for a restart.
    pub activity_updates: bool,
    /// The next meeting on your calendar.
    pub activity_calendar: bool,
    /// A video or page popped out of a browser.
    pub activity_popouts: bool,
    /// Claude Code and Codex sessions, from their hooks.
    pub activity_coding: bool,
    /// VS Code's tasks and debugging, from its extension.
    pub activity_vscode: bool,
    /// Everything else on the channel: `nightsky activity`, `nightsky track`, the
    /// PowerShell hook, scripts, your own programs.
    pub activity_own: bool,
    /// Keep awake: until when, with Stop, beside its small mark.
    pub activity_awake: bool,
    /// Sign-in codes from notifications, with Copy (with `notifications`).
    pub activity_codes: bool,
    /// The dock's icons show an activity's progress ring and a needs-you pulse.
    pub dock_rings: bool,
    /// Something that needs you (an incoming call, a timer that's up) shows
    /// over a full-screen window too. Never over an exclusive full-screen game
    /// or a presentation.
    pub activities_over_full_screen: bool,
    /// The island and its panels are left out of screen sharing and recording
    /// (meeting names, file names and notifications stay on your screen only).
    pub hide_from_sharing: bool,
    /// Older name for `appearance.theme`, still read.
    pub wheel_theme: String,
}

impl Default for IslandSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            offset_y: 8,
            dashboard: true,
            weather: false,
            weather_city: String::new(),
            clipboard: true,
            privacy_dots: true,
            battery: true,
            bluetooth: true,
            caps_lock: true,
            num_lock: true,
            brightness: true,
            lyrics: false,
            lyrics_offset_ms: 0,
            spectrum: true,
            shelf: true,
            lookup: false,
            lookup_address: LOOKUP_ADDRESS.into(),
            monitor: false,
            at: Along::Part,
            shift: 0,
            screen: "active".into(),
            size: 100,
            idle_hide_s: 0,
            notifications: true,
            calm_wheel: false,
            switcher: true,
            volume_keys: true,
            dock: false,
            dock_keeps_taskbar: false,
            dock_other_screens: "taskbar".into(),
            dock_desktops: "windows".into(),
            desktop_chip: true,
            new_desktop_switches: true,
            activities: true,
            activity_sound: true,
            game_time: true,
            activity_calls: true,
            activity_downloads: true,
            activity_copies: true,
            activity_recording: true,
            activity_steam: true,
            activity_timers: true,
            activity_updates: true,
            activity_calendar: true,
            activity_popouts: true,
            activity_coding: true,
            activity_vscode: true,
            activity_own: true,
            activity_awake: true,
            activity_codes: true,
            dock_rings: true,
            activities_over_full_screen: false,
            hide_from_sharing: false,
            wheel_theme: String::new(),
        }
    }
}

/// One thing the Apps or Games ring opens.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Launcher {
    pub name: String,
    /// A program, shortcut, folder, website, or `shell:AppsFolder\<app id>`.
    pub path: String,
    /// A picture shown instead of the program's icon (a game's cover).
    #[serde(default)]
    pub art: Option<String>,
}

/// What the Apps, Games and Wallpaper rings hold.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct LaunchSettings {
    pub apps: Vec<Launcher>,
    pub games: Vec<Launcher>,
    /// Installed Steam games join the Games ring on their own.
    pub steam: bool,
    /// Names left out of the Games ring (Steam's own tools).
    pub hide: Vec<String>,
    /// Folders the Wallpaper ring shows pictures from.
    pub wallpapers: Vec<String>,
    /// A random wallpaper every this many minutes (0: never).
    pub wallpaper_minutes: u32,
    /// The same in seconds (30 or more), over the minutes when set.
    pub wallpaper_seconds: u32,
}

impl LaunchSettings {
    /// How long between changes on their own, in seconds (0: never).
    pub fn wallpaper_every_s(&self) -> u32 {
        if self.wallpaper_seconds > 0 { self.wallpaper_seconds.max(crate::wall_config::MIN_SECONDS) } else { self.wallpaper_minutes.saturating_mul(60) }
    }
}

impl Default for LaunchSettings {
    fn default() -> Self {
        Self {
            apps: Vec::new(),
            games: Vec::new(),
            steam: true,
            hide: ["Wallpaper Engine", "Steamworks Common Redistributables", "Steam Linux Runtime", "SteamVR", "Proton"].map(String::from).to_vec(),
            wallpapers: Vec::new(),
            wallpaper_minutes: 0,
            wallpaper_seconds: 0,
        }
    }
}

/// How wallpapers change: `[wallpaper]`.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct WallpaperSettings {
    /// The transition: one of skwd-paper's by name ("iris", "sand-galaxy",
    /// "photo-cutout", "fade"…), "random" (another of them each time), or "nightsky:<id>" for one of
    /// Project Night Sky's own. Themes no longer choose it.
    pub effect: String,
    /// How long a transition takes, in ms (50 to 10 000); 0, each has its
    /// own length.
    pub effect_ms: u32,
    /// The Studio effects keep their own lengths (skwd's presets), and
    /// Project Night Sky's own theirs, instead of `effect_ms`.
    pub preset_timing: bool,
    /// Older settings, still read so an older file reads; nothing follows
    /// them any more (`effect` took their place).
    pub transition: Option<String>,
    pub transitions: Vec<String>,
    /// How quick Project Night Sky's own transitions (`nightsky:<id>`) are with
    /// `preset_timing` on: "snappy" (a dial or key change in 0.35 to
    /// 0.5 s, the picker's in 0.45 to 0.7 s), "normal" (the transitions'
    /// own lengths) or "cinematic" (half as long again).
    pub speed: String,
    /// Project Night Sky's own transitions' lengths, as a share of theirs: 0.5 to 2.
    pub duration: f64,
    /// Where transitions start: "auto", "centre", "pointer", "dial" or "dock".
    pub origin: String,
    /// The picker's layout by name, or "random": another one of `pickers`
    /// each time it opens. Unset, Slant.
    pub picker: Option<String>,
    /// The layouts "random" takes from; none named, all of them.
    pub pickers: Vec<String>,
    /// How pictures fill the screens: "fill", "fit", "stretch", "tile",
    /// "centre" or "span". Unset, as Windows has it now.
    pub fit: Option<String>,
    /// Each screen's own fit, by its place in Windows' list (first is 1).
    pub fits: HashMap<String, String>,
    /// The colour round a picture that doesn't fill the screen: "theme",
    /// "edge" (the picture's own edge) or a colour like "#202020". Unset, as
    /// Windows has it now.
    pub fill: Option<String>,
    /// "alike" (every screen shows the same picture) or "each".
    pub screens: String,
    /// Lighter transitions on battery saver.
    pub battery: bool,
    /// When Windows can't show a picture exactly as Project Night Sky drew it, give it
    /// Project Night Sky's own last frame: "auto", "always" or "never".
    pub exact: String,
    /// Close the picker once a picture is chosen (skwd's closeOnSelection); off: it stays open.
    pub close_after_choosing: bool,
    /// Win+W brings up the switcher on the next wallpaper (Win+Shift+W: the
    /// one before) for as long as Win is held, and letting go chooses, in
    /// place of Windows' Widgets: on unless switched off.
    pub win_w: bool,
}

/// The default length of a transition (each its own), and skwd-paper's bounds.
pub const EFFECT_MS: u32 = 0;
pub const EFFECT_MS_MIN: u32 = 50;
pub const EFFECT_MS_MAX: u32 = 10_000;

impl WallpaperSettings {
    /// The transition asked for, as written (trimmed); "random" when none is.
    pub fn effect_name(&self) -> &str {
        let e = self.effect.trim();
        if e.is_empty() { "random" } else { e }
    }

    /// How long a transition takes, kept inside skwd's bounds; 0, its own.
    pub fn effect_time(&self) -> u32 {
        if self.effect_ms == 0 {
            return 0;
        }
        self.effect_ms.clamp(EFFECT_MS_MIN, EFFECT_MS_MAX)
    }
}

impl Default for WallpaperSettings {
    fn default() -> Self {
        Self {
            effect: "random".into(),
            effect_ms: EFFECT_MS,
            preset_timing: true,
            transition: None,
            transitions: Vec::new(),
            speed: "snappy".into(),
            duration: 1.0,
            origin: "auto".into(),
            picker: None,
            pickers: Vec::new(),
            fit: None,
            fits: HashMap::new(),
            fill: None,
            screens: "alike".into(),
            battery: true,
            exact: "auto".into(),
            close_after_choosing: true,
            win_w: true,
        }
    }
}

/// How much Project Night Sky moves, everywhere: the dock, the island, the wheels and
/// Start. `[motion]`. It also says how other apps' windows move as Project Night Sky
/// sees them go: minimized into the dock, closed, let go after a drag.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct MotionSettings {
    /// "lively", "windows" or "calm". Unset, or anything else, it's "lively".
    pub mode: Option<String>,
    /// How a window goes into the dock and comes back: "genie", "scale",
    /// "swell", "random" (one of those each time) or "off". Anything else
    /// is "genie".
    pub minimize: String,
    /// How a closed window goes: "dissolve", "fade", "shatter", "tv",
    /// "random" (one of those each time) or "off". Anything else is
    /// "dissolve".
    pub close: String,
    /// How long minimizing and restoring take, in ms.
    pub minimize_ms: u32,
    /// How long a close takes, in ms.
    pub close_ms: u32,
    /// The size of a dissolving window's specks, in pixels.
    pub dust: u32,
    /// A window let go while moving slides on and stops; the dial's
    /// arrangements glide there.
    pub glide: bool,
    /// A window let go this close to an edge you can see of another window,
    /// or of the screen's free area, goes to it (pixels at 100%; 0: never).
    pub snap: u32,
    /// Keys that, held, stop a window snapping: any of "ctrl", "alt" and
    /// "shift" (others are skipped; none: nothing stops it).
    pub snap_keys: Vec<String>,
    /// A window's side dragged this close to an edge goes to it as well.
    pub snap_resize: bool,
    /// While a window is dragged, an outline shows where it will snap.
    pub snap_outline: bool,
    /// A thrown window snaps to an edge near where it slides to.
    pub slide_snap: bool,
    /// With Win held, a window is moved from anywhere on it (the left
    /// button) and sized from the nearest side (the right).
    pub win_drag: bool,
    /// How quickly a thrown window slows: it travels its speed divided by
    /// this, per second (2 to 30).
    pub slowdown: u32,
    /// How a window maximized, brought back from it, snapped or moved to
    /// another screen gets there: "morph" (its picture morphs while it
    /// waits hidden) or "off".
    pub morph: String,
    /// How long a morph takes, in ms.
    pub morph_ms: u32,
    /// How a window opens: "rise" (from a little smaller, fading up; out
    /// of its dock icon when the dock started it) or "off".
    pub open: String,
    /// How long opening takes, in ms.
    pub open_ms: u32,
    /// How a window brought to the front by the switcher or the dock
    /// arrives: "arrive" (growing in and fading up) or "off".
    pub switch: String,
    /// How long arriving takes, in ms.
    pub switch_ms: u32,
}

impl Default for MotionSettings {
    fn default() -> Self {
        Self {
            mode: None,
            minimize: "genie".into(),
            close: "dissolve".into(),
            minimize_ms: 360,
            close_ms: 630,
            dust: 5,
            glide: true,
            snap: 25,
            snap_keys: vec!["alt".into()],
            snap_resize: true,
            snap_outline: true,
            slide_snap: true,
            win_drag: true,
            slowdown: 9,
            morph: "morph".into(),
            morph_ms: 250,
            open: "rise".into(),
            open_ms: 200,
            switch: "arrive".into(),
            switch_ms: 200,
        }
    }
}

/// How a window goes into the dock and comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MinimizeEffect {
    Genie,
    Scale,
    /// Swells a little, then shrinks into its icon.
    Swell,
    /// One of the others, picked each time.
    Random,
    Off,
}

/// How a closed window goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseEffect {
    Dissolve,
    Fade,
    /// Breaks into shards that fall away.
    Shatter,
    /// Goes out as an old television does: to a line, then a dot.
    Tv,
    /// One of the others, picked each time.
    Random,
    Off,
}

impl MinimizeEffect {
    /// The value written in `[motion] minimize`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Genie => "genie",
            Self::Scale => "scale",
            Self::Swell => "swell",
            Self::Random => "random",
            Self::Off => "off",
        }
    }
}

impl CloseEffect {
    /// The value written in `[motion] close`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Dissolve => "dissolve",
            Self::Fade => "fade",
            Self::Shatter => "shatter",
            Self::Tv => "tv",
            Self::Random => "random",
            Self::Off => "off",
        }
    }
}

impl MotionSettings {
    pub fn minimize_effect(&self) -> MinimizeEffect {
        match self.minimize.trim().to_ascii_lowercase().as_str() {
            "scale" => MinimizeEffect::Scale,
            "swell" => MinimizeEffect::Swell,
            "random" => MinimizeEffect::Random,
            "off" => MinimizeEffect::Off,
            _ => MinimizeEffect::Genie,
        }
    }

    pub fn close_effect(&self) -> CloseEffect {
        match self.close.trim().to_ascii_lowercase().as_str() {
            "fade" => CloseEffect::Fade,
            "shatter" => CloseEffect::Shatter,
            "tv" => CloseEffect::Tv,
            "random" => CloseEffect::Random,
            "off" => CloseEffect::Off,
            _ => CloseEffect::Dissolve,
        }
    }

    /// Minimizing's time, kept between 120 ms and 2 s.
    pub fn minimize_time(&self) -> u32 {
        self.minimize_ms.clamp(120, 2000)
    }

    /// A close's time, kept between 120 ms and 2 s.
    pub fn close_time(&self) -> u32 {
        self.close_ms.clamp(120, 2000)
    }

    /// The specks' size, kept between 2 and 32 pixels.
    pub fn dust_px(&self) -> u32 {
        self.dust.clamp(2, 32)
    }

    /// Whether a window's maximize, un-maximize and snaps morph: anything
    /// but "off" (written in any case) is on.
    pub fn morph_on(&self) -> bool {
        !is_off(&self.morph)
    }

    /// Whether windows rise as they open.
    pub fn open_on(&self) -> bool {
        !is_off(&self.open)
    }

    /// Whether a window brought to the front arrives.
    pub fn switch_on(&self) -> bool {
        !is_off(&self.switch)
    }

    /// A morph's time, kept between 120 ms and 800 ms (a hidden window is
    /// never hidden longer than a second).
    pub fn morph_time(&self) -> u32 {
        self.morph_ms.clamp(120, 800)
    }

    /// Opening's time, kept between 120 ms and 800 ms.
    pub fn open_time(&self) -> u32 {
        self.open_ms.clamp(120, 800)
    }

    /// Arriving's time, kept between 120 ms and 800 ms.
    pub fn switch_time(&self) -> u32 {
        self.switch_ms.clamp(120, 800)
    }

    /// The snap reach, kept below 200 pixels.
    pub fn snap_px(&self) -> u32 {
        self.snap.min(200)
    }

    /// Which keys stop a snap, held: (Ctrl, Alt, Shift).
    pub fn snap_off_keys(&self) -> (bool, bool, bool) {
        let has = |k: &str| self.snap_keys.iter().any(|s| s.trim().eq_ignore_ascii_case(k));
        (has("ctrl"), has("alt"), has("shift"))
    }

    /// The slowdown, kept between 2 and 30.
    pub fn slowdown_rate(&self) -> u32 {
        self.slowdown.clamp(2, 30)
    }
}

/// The dock: when it slides away, what its clicks do, its size and how it
/// swells under the pointer. `[dock]`. Every default is how the dock was
/// before these were settings, except `asked_hide_ms`.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct DockSettings {
    /// When it slides away: "touches" (a window reaches into it),
    /// "maximized", "always" or "never". Anything else is "maximized". A
    /// window with the screen to itself puts it away in every one.
    pub hide: String,
    /// Which windows decide: "front" (the one in front, or the top one on
    /// another screen) or "any" (every window on that screen).
    pub hide_for: String,
    /// Each screen's dock decides from its own screen's windows; off, one
    /// decision from every screen goes for every dock.
    pub hide_each_screen: bool,
    /// A window snapped to a side or corner counts as maximized.
    pub hide_snapped: bool,
    /// Apps that never put it away: a program's name (`vlc` or `vlc.exe`),
    /// its full path, or its AppUserModelID.
    pub hide_except: Vec<String>,
    /// It stays up while Task View is open.
    pub task_view_shows: bool,
    /// How long windows settle before it looks again, in ms.
    pub hide_wait_ms: u32,
    /// After coming up for an app asking for you, it slides away again after
    /// this long (ms) while the icon keeps pulsing. 0: it stays up until the
    /// app has been looked at.
    pub asked_hide_ms: u32,
    /// A middle click on an app: "new" (another window) or "close".
    pub middle: String,
    /// Ctrl and a middle click ends the app's task (asks once first).
    pub ctrl_middle_ends: bool,
    /// The wheel over an app turns that app's own volume, and Shift with a
    /// middle click mutes it.
    pub app_volume: bool,
    /// Closing an app with several windows from a middle click: "all",
    /// "front" (the one used last) or "none".
    pub group: String,
    /// The bar's height, its icons and the room each takes, in DIPs.
    pub height: u32,
    pub icon: u32,
    pub cell: u32,
    /// How big the icon under the pointer grows, in percent (100: not at all).
    pub magnify: u32,
    /// How far along the bar the growing reaches, in DIPs.
    pub reach: u32,
    /// How it falls off: "bell", "cosine", "linear" or "exponential".
    pub curve: String,
    /// How much of an icon's growth its neighbours make room for, in percent.
    pub spacing: u32,
    /// The icon nearest the pointer breathes, a small slow bounce, after
    /// the pointer has rested half a second.
    pub breathe: bool,
    /// How the swell follows the pointer: "off", "light", "medium" or "heavy".
    pub smoothing: String,
    /// What swells: "start_and_apps" or "apps".
    pub magnify_parts: String,
    /// How high an app hops as it opens, in DIPs (0: not at all).
    pub hop: u32,
    /// A Wallpaper part before the clock: a small picture of the wallpaper;
    /// click for the picker, the wheel for next and previous.
    pub wallpaper: bool,
}

impl Default for DockSettings {
    fn default() -> Self {
        Self {
            hide: "maximized".into(),
            hide_for: "front".into(),
            hide_each_screen: true,
            hide_snapped: false,
            hide_except: Vec::new(),
            task_view_shows: true,
            hide_wait_ms: 60,
            asked_hide_ms: 1500,
            middle: "new".into(),
            ctrl_middle_ends: false,
            app_volume: true,
            group: "all".into(),
            height: 50,
            icon: 28,
            cell: 46,
            magnify: 124,
            reach: 78,
            curve: "bell".into(),
            spacing: 100,
            breathe: false,
            smoothing: "light".into(),
            magnify_parts: "start_and_apps".into(),
            hop: 7,
            wallpaper: true,
        }
    }
}

/// When the dock slides away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockHide {
    /// A window's frame reaches into the dock.
    Touches,
    Maximized,
    Always,
    Never,
}

/// What a middle click on an app does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockMiddle {
    NewWindow,
    Close,
}

/// What closing an app with several windows closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockGroup {
    All,
    Front,
    Nothing,
}

/// How the swell falls off along the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockCurve {
    Bell,
    Cosine,
    Linear,
    Exponential,
}

/// How the swell follows the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockSmoothing {
    Off,
    Light,
    Medium,
    Heavy,
}

fn word(text: &str) -> String {
    text.trim().to_ascii_lowercase()
}

/// Project Night Sky's Alt+Tab: the keys that open it, which windows it lists, the
/// pointer, and what shows behind it. `[switcher]`. Every default is how it
/// was before these were settings; the pointer and closing are new, and on.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct SwitcherSettings {
    /// Win+Tab opens it too, held as Alt is (letting go of Win picks), in
    /// place of Windows' Task View. Off: Win+Tab is Task View.
    pub win_tab: bool,
    /// Ctrl+Alt+Tab opens it and it stays open with the keys let go: Tab,
    /// the arrows or the wheel move, Enter or a click picks, Esc puts it
    /// away. Off: Ctrl+Alt+Tab is Windows' own.
    pub sticky: bool,
    /// Which desktops' windows it lists: "this" (the one in front), "all",
    /// or "windows" (as Windows' own Alt+Tab setting has it). Anything else
    /// is "this".
    pub desktops: String,
    /// Only the windows on the screen it opens on (the front window's).
    pub this_screen: bool,
    /// Apps it never lists: a program's name (`vlc` or `vlc.exe`), its full
    /// path, or its AppUserModelID.
    pub exclude: Vec<String>,
    /// The most windows it lists, the ones used last first; 0: every one.
    pub max_windows: u32,
    /// What's behind it: "style" (each style's own: the stacks blur the
    /// screen, the rail leaves it be), "blur", "dim" or "none".
    pub background: String,
    /// The pointer: over a window it marks it, a click picks it, the wheel
    /// moves along.
    pub mouse: bool,
    /// A middle click on a window closes it, and so does the X on the one
    /// under the pointer.
    pub close: bool,
    /// Alt and [`Self::same_app_key`] goes round the front app's own windows,
    /// Shift the other way.
    pub same_app: bool,
    /// That key, by where it is on the keyboard and not by its letter: a
    /// browser's name for it ("Backquote" is the one above Tab).
    pub same_app_key: String,
    /// What Win+Tab opens with `win_tab` on: "overview" (all windows, staying
    /// open, where Windows has Task View) or "switcher" (held on Win, as Alt
    /// holds Alt+Tab).
    pub win_tab_shows: String,
    /// The corner of the screen that opens all windows when the pointer rests
    /// in it: "top-left", "top-right", "bottom-left", "bottom-right"; "off".
    pub corner: String,
    /// How long it rests there first, in milliseconds.
    pub corner_wait_ms: u32,
}

impl Default for SwitcherSettings {
    fn default() -> Self {
        Self { win_tab: false, sticky: false, desktops: "this".into(), this_screen: false, exclude: Vec::new(), max_windows: 0, background: "style".into(), mouse: true, close: true, same_app: true, same_app_key: "Backquote".into(), win_tab_shows: "overview".into(), corner: "off".into(), corner_wait_ms: 200 }
    }
}

impl SwitcherSettings {
    /// The scan code of the key that goes round the front app's windows; none
    /// when that's off. A name no key has is the one above Tab.
    pub fn same_app_scan(&self) -> Option<u32> {
        self.same_app.then(|| crate::key_place::scan_code(&self.same_app_key).unwrap_or(0x29))
    }

    /// Win+Tab opens all windows, not the switcher.
    pub fn win_tab_overview(&self) -> bool {
        self.win_tab && word(&self.win_tab_shows) == "overview"
    }

    /// The corner that opens all windows: whether it's at the right, and at
    /// the bottom.
    pub fn corner(&self) -> Option<(bool, bool)> {
        match word(&self.corner).as_str() {
            "top-left" => Some((false, false)),
            "top-right" => Some((true, false)),
            "bottom-left" => Some((false, true)),
            "bottom-right" => Some((true, true)),
            _ => None,
        }
    }

    /// How long the pointer rests in it first: long enough that passing
    /// through never opens it.
    pub fn corner_wait(&self) -> u32 {
        self.corner_wait_ms.clamp(100, 2000)
    }

    pub fn desktops(&self) -> SwitchDesktops {
        match word(&self.desktops).as_str() {
            "all" => SwitchDesktops::All,
            "windows" => SwitchDesktops::Windows,
            _ => SwitchDesktops::This,
        }
    }

    pub fn background(&self) -> SwitchBackground {
        match word(&self.background).as_str() {
            "blur" => SwitchBackground::Blur,
            "dim" => SwitchBackground::Dim,
            "none" => SwitchBackground::Nothing,
            _ => SwitchBackground::Style,
        }
    }

    /// The most windows to list; none for every one.
    pub fn most(&self) -> Option<usize> {
        (self.max_windows > 0).then_some(self.max_windows as usize)
    }
}

/// Which desktops' windows the switcher lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchDesktops {
    This,
    All,
    /// As Windows' own Alt+Tab is set.
    Windows,
}

/// What shows behind the switcher.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwitchBackground {
    /// Each style's own: the stacks blur the screen, the rail leaves it be.
    #[default]
    Style,
    Blur,
    Dim,
    Nothing,
}

impl DockSettings {
    pub fn hide_mode(&self) -> DockHide {
        match word(&self.hide).as_str() {
            "touches" => DockHide::Touches,
            "always" => DockHide::Always,
            "never" => DockHide::Never,
            _ => DockHide::Maximized,
        }
    }

    /// Only the window in front (the top one on another screen) decides.
    pub fn front_only(&self) -> bool {
        word(&self.hide_for) != "any"
    }

    /// How long windows settle, kept between 16 ms and 2 s.
    pub fn wait_ms(&self) -> u32 {
        self.hide_wait_ms.clamp(16, 2000)
    }

    /// How long it stays up for an app asking (None: until it's looked at),
    /// kept below a minute.
    pub fn asked_for(&self) -> Option<u32> {
        (self.asked_hide_ms > 0).then(|| self.asked_hide_ms.min(60_000))
    }

    pub fn middle_click(&self) -> DockMiddle {
        if word(&self.middle) == "close" { DockMiddle::Close } else { DockMiddle::NewWindow }
    }

    pub fn group_close(&self) -> DockGroup {
        match word(&self.group).as_str() {
            "front" => DockGroup::Front,
            "none" => DockGroup::Nothing,
            _ => DockGroup::All,
        }
    }

    /// The bar's height, kept between 40 and 72 DIPs.
    pub fn bar(&self) -> f32 {
        self.height.clamp(40, 72) as f32
    }

    /// An icon's side, kept between 16 and 48 DIPs and inside the bar.
    pub fn icon_side(&self) -> f32 {
        (self.icon.clamp(16, 48) as f32).min(self.bar() - 8.0)
    }

    /// The room an app takes along the bar, kept between 28 and 96 DIPs and
    /// never less than its icon.
    pub fn cell_width(&self) -> f32 {
        (self.cell.clamp(28, 96) as f32).max(self.icon_side() + 4.0)
    }

    /// How much bigger the icon under the pointer gets: 0 for none, up to 1
    /// for twice the size.
    pub fn swell(&self) -> f32 {
        (self.magnify.clamp(100, 200) as f32 - 100.0) / 100.0
    }

    /// How far the swell reaches, kept between 20 and 300 DIPs.
    pub fn reach_dips(&self) -> f32 {
        self.reach.clamp(20, 300) as f32
    }

    pub fn falloff(&self) -> DockCurve {
        match word(&self.curve).as_str() {
            "cosine" => DockCurve::Cosine,
            "linear" => DockCurve::Linear,
            "exponential" => DockCurve::Exponential,
            _ => DockCurve::Bell,
        }
    }

    /// The share of the growth neighbours make room for, 0 to 1.
    pub fn room(&self) -> f32 {
        self.spacing.min(100) as f32 / 100.0
    }

    pub fn smooth(&self) -> DockSmoothing {
        match word(&self.smoothing).as_str() {
            "off" => DockSmoothing::Off,
            "medium" => DockSmoothing::Medium,
            "heavy" => DockSmoothing::Heavy,
            _ => DockSmoothing::Light,
        }
    }

    /// Start swells with the apps.
    pub fn start_swells(&self) -> bool {
        word(&self.magnify_parts) != "apps"
    }

    /// The hop's height, kept below 24 DIPs.
    pub fn hop_dips(&self) -> f32 {
        self.hop.min(24) as f32
    }
}

/// Whether a written choice is "off", in any case and spacing.
fn is_off(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case("off")
}

/// How much Project Night Sky moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// Always moves, whatever Windows' animation effects say.
    Lively,
    /// Moves while Windows' animation effects are on, and is calm while
    /// they're off.
    FollowWindows,
    /// Never moves: things fade or are there at once.
    Calm,
}

impl Motion {
    /// The value written in `[motion] mode`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Lively => "lively",
            Self::FollowWindows => "windows",
            Self::Calm => "calm",
        }
    }

    /// Whether Project Night Sky is calm, given Windows' animation effects switch.
    pub fn calm(self, windows_animates: bool) -> bool {
        match self {
            Self::Lively => false,
            Self::FollowWindows => !windows_animates,
            Self::Calm => true,
        }
    }
}

/// Quick Look: `[quick_look]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct QuickLookSettings {
    /// Space on a file in Explorer or on the desktop opens its preview.
    pub on: bool,
}

impl Default for QuickLookSettings {
    fn default() -> Self {
        Self { on: true }
    }
}

/// Project Night Sky's own Start: `[start]`.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct StartSettings {
    /// What the dock's Start opens: "nightsky" for Project Night Sky's Start, "windows"
    /// for Windows' Start menu. Anything else is taken as "nightsky".
    pub button: String,
    /// The Win key alone opens Project Night Sky's Start instead of Windows', and
    /// Win+S opens it ready to search: on unless switched off.
    pub win_key: bool,
    /// The Windows key is taken inside Explorer, by a DLL of Project Night Sky's
    /// loaded there, which no window in front can get before. Off, nothing is
    /// loaded: the keyboard hook takes the key alone, and Win+S, Win+N and Win
    /// with a number stay Windows'.
    pub in_explorer: bool,
    /// Win+N opens the dock's clock panel (calendar and notifications)
    /// instead of Windows' notification centre: on unless switched off.
    /// Taken only with [`Self::win_key`] on and the dock there.
    pub win_n: bool,
    /// Win+A opens Project Night Sky's Quick Settings over the dock instead of
    /// Windows': on unless switched off. Taken only with the dock there.
    pub win_a: bool,
    /// The last line of the results searches the web.
    pub web_search: bool,
    /// The web search's address, with `%s` where the words go.
    pub web_address: String,
    /// Start finds files and folders on this PC's drives by name.
    pub files: bool,
    /// Folders it leaves out, by their whole path.
    pub files_off: Vec<String>,
    /// Seconds with nothing done before Start closes by itself.
    pub close_after_s: u32,
    /// The idle life (blinks, each style's loop) keeps going on battery saver.
    pub lively_on_battery: bool,
    /// Windows' clipboard history shows in Start's Inbox while it's empty. Off,
    /// the history is never read.
    pub clipboard: bool,
    /// The side sections, each shown or hidden.
    pub sections: StartSections,
    /// Where Start stands along the screen: "part" (over the dock, as
    /// before), "left", "centre" or "right".
    pub at: Along,
    /// DIPs Start moves right of there (left when less than nothing).
    pub shift: i32,
}

impl StartSettings {
    pub fn aim(&self) -> Aim {
        Aim { at: self.at, shift: self.shift }
    }
}

/// Where a panel or Start stands along its screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Along {
    /// Over the dock part that opened it (Start: over the dock).
    #[default]
    Part,
    Left,
    Centre,
    Right,
}

/// Anything not known is taken as over its part.
impl<'de> Deserialize<'de> for Along {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(d)?.to_ascii_lowercase().as_str() {
            "left" => Self::Left,
            "centre" | "center" | "middle" => Self::Centre,
            "right" => Self::Right,
            _ => Self::Part,
        })
    }
}

/// Where something stands along its screen, and how far it's shifted from there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Aim {
    pub at: Along,
    /// DIPs right of there (left when less than nothing).
    pub shift: i32,
}

/// Where each of the dock's panels opens: `[panels.quick]`, `[panels.links]`…
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct PanelsSettings {
    /// Quick Settings (Win+A).
    pub quick: Aim,
    /// Wi-Fi and Bluetooth.
    pub links: Aim,
    pub sound: Aim,
    pub power: Aim,
    /// The clock's calendar and notifications (Win+N).
    pub calendar: Aim,
    pub desktops: Aim,
    /// The tray's hidden icons.
    pub tray: Aim,
}

/// Bing, unless you choose another.
pub const WEB_ADDRESS: &str = "https://www.bing.com/search?q=%s";

/// What Start does when it's been left alone, in seconds: never sooner than
/// this, never later than that.
const CLOSE_AFTER_S: std::ops::RangeInclusive<u32> = 10..=600;

impl Default for StartSettings {
    fn default() -> Self {
        Self {
            button: "nightsky".into(),
            win_key: true,
            in_explorer: true,
            win_n: true,
            win_a: true,
            web_search: true,
            web_address: WEB_ADDRESS.into(),
            files: true,
            files_off: Vec::new(),
            close_after_s: 45,
            lively_on_battery: false,
            clipboard: false,
            sections: StartSections::default(),
            at: Along::Part,
            shift: 0,
        }
    }
}

/// What the dock's Start button opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartButton {
    NightSky,
    Windows,
}

impl StartSettings {
    pub fn button(&self) -> StartButton {
        if self.button.trim().eq_ignore_ascii_case("windows") { StartButton::Windows } else { StartButton::NightSky }
    }

    /// How long Start waits, left alone, before it closes.
    pub fn close_after(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.close_after_s.clamp(*CLOSE_AFTER_S.start(), *CLOSE_AFTER_S.end()).into())
    }

    /// The address that searches the web for `words`, or none with web search
    /// off. An address without `%s` has the words put on its end.
    pub fn web_search_url(&self, words: &str) -> Option<String> {
        if !self.web_search || words.trim().is_empty() {
            return None;
        }
        let address = match self.web_address.trim() {
            a if a.starts_with("https://") || a.starts_with("http://") => a,
            _ => WEB_ADDRESS,
        };
        let words = url_words(words.trim());
        Some(if address.contains("%s") { address.replacen("%s", &words, 1) } else { format!("{address}{words}") })
    }
}

/// Where quick lookup looks words up unless another address is chosen.
pub const LOOKUP_ADDRESS: &str = "https://www.merriam-webster.com/dictionary/%s";

impl IslandSettings {
    /// How many times bigger than the overlays the island is drawn.
    pub fn size_scale(&self) -> f32 {
        self.size.clamp(50, 200) as f32 / 100.0
    }

    /// The address that looks up `words`, or none with quick lookup off or
    /// nothing to look up. Only http and https addresses are used; anything
    /// else falls back to the dictionary.
    pub fn lookup_url(&self, words: &str) -> Option<String> {
        if !self.lookup || words.trim().is_empty() {
            return None;
        }
        let address = match self.lookup_address.trim() {
            a if a.starts_with("https://") || a.starts_with("http://") => a,
            _ => LOOKUP_ADDRESS,
        };
        let words = url_words(words.trim());
        Some(if address.contains("%s") { address.replacen("%s", &words, 1) } else { format!("{address}{words}") })
    }
}

/// Words made safe for an address: letters, digits and `-_.~` as they are,
/// spaces as `+`, anything else as its UTF-8 bytes in `%XX`.
fn url_words(words: &str) -> String {
    let mut out = String::with_capacity(words.len());
    for b in words.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Start's side sections: each one is shown unless it's switched off.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct StartSections {
    /// Calls and live activities waiting on you.
    pub needs_you: bool,
    pub timers: bool,
    pub now_playing: bool,
    /// File Explorer's copies.
    pub copies: bool,
    pub desktops: bool,
    /// Your next meetings.
    pub events: bool,
    /// Windows' notifications.
    pub notices: bool,
    /// Power, Wi-Fi, Bluetooth, volume and the sound output.
    pub system: bool,
    /// The dial: connected, its battery.
    pub dial: bool,
    pub weather: bool,
}

impl Default for StartSections {
    fn default() -> Self {
        Self { needs_you: true, timers: true, now_playing: true, copies: true, desktops: true, events: true, notices: true, system: true, dial: true, weather: true }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    pub island: IslandSettings,
    /// How much Project Night Sky moves.
    pub motion: MotionSettings,
    pub appearance: Appearance,
    /// Project Night Sky's own Start.
    pub start: StartSettings,
    /// Space previews the file selected in Explorer.
    pub quick_look: QuickLookSettings,
    /// The dock: hiding, clicks, size and swell.
    pub dock: DockSettings,
    /// Where the dock's panels open.
    pub panels: PanelsSettings,
    /// Project Night Sky's Alt+Tab: keys, which windows, the pointer, the background.
    pub switcher: SwitcherSettings,
    pub launch: LaunchSettings,
    /// How wallpapers change and the picker looks.
    pub wallpaper: WallpaperSettings,
    /// Where wallpapers come from: `[wallpaper_sources]`.
    pub wallpaper_sources: crate::wall_config::WallpaperSources,
    /// Wallpaper Engine's items: `[wallpaper_engine]`.
    pub wallpaper_engine: crate::wall_config::EngineSettings,
    /// Project Night Sky's own live wallpapers: `[live]`.
    pub live: crate::wall_config::LiveSettings,
    /// Named groups of wallpapers, each with its rotation: `[[wallpaper_sets]]`.
    pub wallpaper_sets: Vec<crate::wall_config::WallSet>,
    /// Video files as wallpapers: `[wallpaper_video]`.
    pub wallpaper_video: crate::wall_config::VideoSettings,
    /// Widgets on the desktop: `[desk]`.
    pub desk: crate::desk_config::DeskSettings,
    /// Project Night Sky's own lock screen: `[lock]`.
    pub lock: crate::lock_config::LockSettings,
    /// Project Night Sky's own short sounds: `[sounds]`.
    pub sounds: crate::vibe_config::SoundSettings,
    /// Other apps that take Project Night Sky's colours: `[exports]`.
    pub exports: crate::vibe_config::ExportSettings,
    /// Keeping the PC awake: `[awake]`.
    pub awake: crate::daily_config::AwakeSettings,
    /// The clipboard panel: `[clipboard]`.
    pub clipboard: crate::daily_config::ClipboardSettings,
    pub integrations: Integrations,
    pub audio: AudioSettings,
    pub controls: Controls,
    pub contexts: HashMap<Context, Layout>,
    pub wheels: HashMap<String, Wheel>,
    #[serde(rename = "app")]
    pub apps: Vec<App>,
    /// Where Chromium browsers differ from the browser keys (Zen's).
    pub chromium: Chromium,
    /// Each mod by its id: on or off, the permissions granted, and its
    /// settings as written, checked against its schema only when it loads.
    pub mods: HashMap<String, ModEntry>,
    /// Keys in the file this version doesn't know, which it went on without.
    #[serde(skip)]
    pub ignored: Vec<String>,
    /// The keys under `[controls.map]` in your file: yours, not built in.
    #[serde(skip)]
    pub own_keys: std::collections::HashSet<String>,
}

/// `[mods.<id>]`: one mod as the user left it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct ModEntry {
    pub on: bool,
    /// The permission groups the user agreed to, as the grant sheet showed them.
    pub granted: Vec<String>,
    /// Only what was changed; the rest is the schema's defaults.
    pub settings: toml::Table,
}

/// The format of `nightsky.toml`. A file saying nothing is this version.
const FILE_VERSION: i64 = 1;

/// Settings that are gone on purpose: a file that still has one is read
/// without a word about it.
const RETIRED: &[&str] = &[
    // The desktops' strip on the dock: desktops are on keys, the dial and the island now.
    "island.desktop_strip",
    // See-through windows of other apps.
    "glass",
];

impl Config {
    /// The built-in mapping with `user` (a `nightsky.toml`) laid over it.
    pub fn parse(user: &str) -> Result<Self, String> {
        let mut base: toml::Table = DEFAULTS.parse().map_err(|e| format!("built-in mapping: {e}"))?;
        let user: toml::Table = user.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let version = user.get("version").and_then(toml::Value::as_integer).unwrap_or(FILE_VERSION);
        let own_keys = user.get("controls").and_then(|c| c.get("map")).and_then(toml::Value::as_table).map(|map| map.keys().cloned().collect()).unwrap_or_default();
        let weather_said = user.get("island").and_then(|i| i.get("weather")).is_some();
        merge(&mut base, user);
        // A key this version doesn't know costs that key, not the whole file:
        // a typo, or a file from a newer Project Night Sky.
        let mut ignored = Vec::new();
        let mut config: Self = serde_ignored::deserialize(toml::Value::Table(base), |key| ignored.push(key.to_string())).map_err(|e: toml::de::Error| e.to_string())?;
        ignored.retain(|key| key != "version" && !RETIRED.contains(&key.as_str()));
        if version > FILE_VERSION {
            ignored.insert(0, format!("version {version}: this file is from a newer Project Night Sky"));
        }
        config.island.weather |= !weather_said && !config.island.weather_city.trim().is_empty();
        config.ignored = ignored;
        config.own_keys = own_keys;
        Ok(config)
    }

    /// The theme chosen, by id.
    pub fn theme_id(&self) -> &str {
        match (self.appearance.theme.as_str(), self.island.wheel_theme.as_str()) {
            ("", "") => "graphite",
            ("", older) => older,
            (id, _) => id,
        }
    }

    /// The look as it's set, its theme named even when an older file did.
    pub fn look(&self) -> Appearance {
        Appearance { theme: self.theme_id().to_string(), ..self.appearance.clone() }
    }

    /// Whether the mouse pointers follow the theme.
    pub fn themed_pointers(&self) -> bool {
        self.appearance.pointers.unwrap_or(true)
    }

    /// How much Project Night Sky moves: `[motion] mode`, Lively unless it says
    /// "windows" or "calm". Windows' animation effects are off on many PCs,
    /// so following them is a choice, not the usual.
    pub fn motion(&self) -> Motion {
        match self.motion.mode.as_deref().map(|m| m.trim().to_ascii_lowercase()) {
            Some(m) if m == "calm" => Motion::Calm,
            Some(m) if m == "windows" => Motion::FollowWindows,
            _ => Motion::Lively,
        }
    }

    /// How many times bigger the overlays are drawn. Anything else in the file
    /// is taken as the nearest size it reaches.
    pub fn ui_scale(&self) -> f32 {
        match self.appearance.ui_scale {
            Some(200..) => 2.0,
            Some(150..) => 1.5,
            _ => 1.0,
        }
    }

    pub fn defaults() -> Self {
        Self::parse("").expect("the built-in mapping parses")
    }

    pub fn layout(&self, context: Context) -> Option<&Layout> {
        self.contexts.get(&context)
    }
}

/// Lays `over` onto `base`: tables merge key by key, `app` entries merge by
/// name (new names go first, so they win), anything else is replaced.
fn merge(base: &mut toml::Table, over: toml::Table) {
    for (key, value) in over {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Array(old)), toml::Value::Array(new)) if key == "app" => {
                let mut added = Vec::new();
                for entry in new {
                    let name = entry.get("name").and_then(|n| n.as_str()).map(str::to_string);
                    let existing = name.as_ref().and_then(|n| old.iter_mut().find(|e| e.get("name").and_then(|x| x.as_str()) == Some(n)));
                    match (existing, entry) {
                        (Some(toml::Value::Table(e)), toml::Value::Table(n)) => merge(e, n),
                        (_, entry) => added.push(entry),
                    }
                }
                added.append(old);
                *old = added;
            }
            (Some(toml::Value::Table(old)), toml::Value::Table(new)) => merge(old, new),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wallpapers_defaults_are_written_out_as_they_are() {
        assert_eq!(Config::defaults().wallpaper, WallpaperSettings::default());
        let mine = Config::parse("[wallpaper]\ntransition = \"iris\"\n").unwrap();
        assert_eq!(mine.wallpaper.transition.as_deref(), Some("iris"));
        assert_eq!((mine.wallpaper.duration, mine.wallpaper.exact.as_str()), (1.0, "auto"), "the rest stays");
    }

    #[test]
    fn an_older_wallpaper_table_reads_and_the_transition_is_skwds_random() {
        // A file from before: a theme-era transition, its pool and speed.
        let old = Config::parse("[wallpaper]\ntransition = \"ink-bleed\"\ntransitions = [\"iris\", \"fade\"]\nspeed = \"cinematic\"\nduration = 1.5\n").unwrap();
        let w = &old.wallpaper;
        assert_eq!((w.effect_name(), w.effect_time(), w.preset_timing, w.close_after_choosing), ("random", 0, true, true), "the older keys no longer choose");
        assert_eq!(w.transition.as_deref(), Some("ink-bleed"), "still read, so the file keeps them");
        let d = Config::defaults().wallpaper;
        assert_eq!((d.effect_name(), d.effect_time()), ("random", 0), "each transition its own length");
        let mine = Config::parse("[wallpaper]\neffect = \" sand-galaxy \"\neffect_ms = 20\npreset_timing = false\nclose_after_choosing = false\n").unwrap().wallpaper;
        assert_eq!((mine.effect_name(), mine.effect_time(), mine.preset_timing, mine.close_after_choosing), ("sand-galaxy", 50, false, false), "clamped to 50");
        let long = Config::parse("[wallpaper]\neffect = \"\"\neffect_ms = 99999\n").unwrap().wallpaper;
        assert_eq!((long.effect_name(), long.effect_time()), ("random", 10_000));
    }

    #[test]
    fn the_dock_keeps_how_it_was_unless_told_and_odd_values_land_inside() {
        let d = Config::defaults().dock;
        assert_eq!(d.hide_mode(), DockHide::Maximized);
        assert!(d.front_only() && d.hide_each_screen && !d.hide_snapped && d.task_view_shows && d.hide_except.is_empty());
        assert_eq!(d.wait_ms(), 60);
        assert_eq!(d.asked_for(), Some(1500));
        assert_eq!((d.middle_click(), d.group_close(), d.ctrl_middle_ends), (DockMiddle::NewWindow, DockGroup::All, false));
        assert_eq!((d.bar(), d.icon_side(), d.cell_width()), (50.0, 28.0, 46.0));
        assert!((d.swell() - 0.24).abs() < 1e-6);
        assert_eq!((d.reach_dips(), d.falloff(), d.room(), d.smooth(), d.start_swells(), d.hop_dips(), d.breathe), (78.0, DockCurve::Bell, 1.0, DockSmoothing::Light, true, 7.0, false));
        let c = Config::parse(
            "[dock]\nhide = \"Touches\"\nhide_for = \"any\"\nhide_wait_ms = 5\nasked_hide_ms = 0\nmiddle = \"close\"\ngroup = \"front\"\nheight = 200\nicon = 70\ncell = 10\nmagnify = 400\nreach = 1\ncurve = \"cosine\"\nspacing = 250\nsmoothing = \"heavy\"\nmagnify_parts = \"apps\"\nhop = 90\nhide_except = [\"vlc\"]\n",
        )
        .unwrap();
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
        let d = c.dock;
        assert_eq!((d.hide_mode(), d.front_only(), d.wait_ms(), d.asked_for()), (DockHide::Touches, false, 16, None));
        assert_eq!((d.middle_click(), d.group_close()), (DockMiddle::Close, DockGroup::Front));
        assert_eq!((d.bar(), d.icon_side(), d.cell_width()), (72.0, 48.0, 52.0), "the icon fits the bar, the cell fits the icon");
        assert_eq!((d.swell(), d.reach_dips(), d.falloff(), d.room(), d.smooth(), d.start_swells(), d.hop_dips()), (1.0, 20.0, DockCurve::Cosine, 1.0, DockSmoothing::Heavy, false, 24.0));
        assert_eq!(d.hide_except, ["vlc"]);
        assert_eq!(Config::parse("[dock]\nhide = \"sometimes\"\n").unwrap().dock.hide_mode(), DockHide::Maximized, "an unknown word is the usual");
    }

    #[test]
    fn the_switcher_keeps_how_it_was_unless_told_and_odd_values_land_inside() {
        let s = Config::defaults().switcher;
        assert!(!s.win_tab && !s.sticky && !s.this_screen && s.exclude.is_empty() && s.mouse && s.close);
        assert_eq!((s.desktops(), s.background(), s.most()), (SwitchDesktops::This, SwitchBackground::Style, None));
        let c = Config::parse("[switcher]\nwin_tab = true\nsticky = true\ndesktops = \"All\"\nthis_screen = true\nexclude = [\"vlc\"]\nmax_windows = 12\nbackground = \"dim\"\nmouse = false\nclose = false\n").unwrap();
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
        let s = c.switcher;
        assert!(s.win_tab && s.sticky && s.this_screen && !s.mouse && !s.close);
        assert_eq!((s.desktops(), s.background(), s.most(), s.exclude.as_slice()), (SwitchDesktops::All, SwitchBackground::Dim, Some(12), ["vlc".to_string()].as_slice()));
        for (word, background) in [("blur", SwitchBackground::Blur), ("none", SwitchBackground::Nothing), ("style", SwitchBackground::Style), ("mica", SwitchBackground::Style)] {
            assert_eq!(Config::parse(&format!("[switcher]\nbackground = \"{word}\"\n")).unwrap().switcher.background(), background);
        }
        for (word, desktops) in [("windows", SwitchDesktops::Windows), ("this", SwitchDesktops::This), ("some", SwitchDesktops::This)] {
            assert_eq!(Config::parse(&format!("[switcher]\ndesktops = \"{word}\"\n")).unwrap().switcher.desktops(), desktops);
        }
    }

    #[test]
    fn the_same_apps_key_win_tab_and_the_corner() {
        let s = Config::defaults().switcher;
        assert_eq!((s.same_app_scan(), s.win_tab_overview(), s.corner(), s.corner_wait()), (Some(0x29), false, None, 200));
        assert!(Config::parse("[switcher]\nwin_tab = true\n").unwrap().switcher.win_tab_overview(), "as its switch in Settings says: all windows");
        assert!(!Config::parse("[switcher]\nwin_tab = true\nwin_tab_shows = \"switcher\"\n").unwrap().switcher.win_tab_overview());
        let c = Config::parse("[switcher]\nsame_app_key = \"KeyQ\"\nwin_tab = true\nwin_tab_shows = \"overview\"\ncorner = \"Bottom-Right\"\ncorner_wait_ms = 5\n").unwrap();
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
        let s = c.switcher;
        assert_eq!((s.same_app_scan(), s.win_tab_overview(), s.corner(), s.corner_wait()), (Some(0x10), true, Some((true, true)), 100));
        assert_eq!(Config::parse("[switcher]\nsame_app = false\n").unwrap().switcher.same_app_scan(), None);
        assert_eq!(Config::parse("[switcher]\nsame_app_key = \"Tab\"\n").unwrap().switcher.same_app_scan(), Some(0x29), "Tab is Alt+Tab's");
        assert!(!Config::parse("[switcher]\nwin_tab_shows = \"overview\"\n").unwrap().switcher.win_tab_overview(), "only with Win+Tab taken");
    }

    #[test]
    fn a_mapping_is_a_dial_control_or_anything_a_control_can_do() {
        let c = Config::parse("[controls.map]\nmouse6 = \"knob_left\"\nmouse7 = \"wheel:tools\"\nmouse8 = \"none\"\n").unwrap();
        assert_eq!(c.controls.map["mouse6"], Binding::Control(nightsky_protocol::Control::KnobLeft));
        assert!(c.controls.map["mouse6"].repeats());
        assert!(matches!(&c.controls.map["mouse7"], Binding::Item(Item { target: Target::Wheel(w), .. }) if w == "tools"));
        assert!(c.controls.map["mouse8"].is_none());
    }

    #[test]
    fn mappings_lay_over_the_defaults_one_key_at_a_time() {
        let base = Config::defaults();
        assert!(base.controls.keyboard);
        assert!(!base.controls.mouse, "nobody's mouse is watched until they ask");
        assert!(base.controls.map.contains_key("ctrl+alt+shift+space"));
        let c = Config::parse("[controls.map]\n\"ctrl+alt+shift+space\" = \"none\"\n\"ctrl+shift+f12\" = \"side_left_lower\"\n").unwrap();
        assert!(c.controls.map["ctrl+alt+shift+space"].is_none());
        assert!(c.controls.map.contains_key("ctrl+alt+shift+a"));
        assert!(c.controls.map.contains_key("ctrl+shift+f12"));
    }

    #[test]
    fn desktops_have_keys_for_what_windows_has_none_for() {
        use crate::action::DesktopOp;
        let map = Config::defaults().controls.map;
        let does = |key: &str| match &map[key] {
            Binding::Item(item) => item.target.clone(),
            other => panic!("{key}: {other:?}"),
        };
        // F1 to F8: the number row is Firefox's and Word's (see the clash test),
        // F9 Excel's; a ninth desktop is on the wheel.
        for n in 1..=8u8 {
            assert_eq!(does(&format!("ctrl+alt+shift+f{n}")), Target::Action(Action::Desktop(DesktopOp::Go(n - 1))));
        }
        assert!(!map.contains_key("ctrl+alt+shift+f9"), "Excel's");
        assert_eq!(does("ctrl+alt+shift+d"), Target::Wheel("desktops".into()));
        // Windows' own switch keys stay its own, and the column selection of
        // code editors (Ctrl+Shift+Alt+Left / Right) is left alone.
        for key in ["ctrl+alt+shift+left", "ctrl+alt+shift+right", "win+ctrl+left", "win+ctrl+right", "win+ctrl+d", "win+ctrl+f4"] {
            assert!(!map.contains_key(key), "{key}");
        }
    }

    #[test]
    fn the_keyboards_volume_is_plus_and_minus_and_leaves_column_selection_alone() {
        let map = Config::defaults().controls.map;
        assert_eq!(map["ctrl+alt+shift+equals"], Binding::Control(nightsky_protocol::Control::KnobRight));
        assert_eq!(map["ctrl+alt+shift+minus"], Binding::Control(nightsky_protocol::Control::KnobLeft));
        assert!(map["ctrl+alt+shift+equals"].repeats(), "held down, it keeps turning");
        // Code editors select columns with Ctrl+Alt+Shift and an arrow or Page Up / Down.
        for key in ["up", "down", "left", "right", "pageup", "pagedown"] {
            assert!(!map.contains_key(&format!("ctrl+alt+shift+{key}")), "{key}");
        }
    }

    #[test]
    fn someone_who_kept_the_old_volume_keys_still_has_them() {
        let c = Config::parse("[controls.map]\n\"ctrl+alt+shift+up\" = \"knob_right\"\n\"ctrl+alt+shift+down\" = \"knob_left\"\n").unwrap();
        assert_eq!(c.controls.map["ctrl+alt+shift+up"], Binding::Control(nightsky_protocol::Control::KnobRight));
        assert_eq!(c.controls.map["ctrl+alt+shift+down"], Binding::Control(nightsky_protocol::Control::KnobLeft));
        assert!(c.controls.map.contains_key("ctrl+alt+shift+equals"), "and the new ones too");
    }

    #[test]
    fn no_default_shortcut_types_a_letter_or_uses_the_windows_key() {
        for name in Config::defaults().controls.map.keys().filter(|name| !name.starts_with("mouse")) {
            assert!(name.contains("shift") || !name.contains("ctrl+alt"), "{name} is AltGr on many keyboards");
            assert!(!name.contains("win+"), "{name}: the Windows key is kept for Windows");
        }
    }

    /// Ctrl+Alt+Shift keys common apps have, as their own lists give them.
    const APPS_TAKE: &[&str] = &[
        // VS Code: column select and the rest of its Ctrl+Shift+Alt keys.
        "`", "a", "g", "l", "m", "o", "s", "enter", "left", "right", "up", "down", "pageup", "pagedown",
        // Firefox: the Browser Toolbox and the profiler. Zen: copy the address as Markdown.
        "i", "1", "2", "c",
        // Word: the bottom of the window, Styles, ¿ and ¡. Excel: calculate all. Outlook: MSAA.
        // OneNote: a subpage, open a section.
        "slash", "f9", "n", "o",
    ];

    /// A chord in one spelling: its modifiers in order, then its key.
    fn chord(text: &str) -> String {
        let mut mods = Vec::new();
        let mut key = String::new();
        for part in text.to_ascii_lowercase().split('+').map(str::trim) {
            match part {
                "ctrl" | "control" => mods.push(0),
                "alt" => mods.push(1),
                "shift" => mods.push(2),
                "win" => mods.push(3),
                "." => key = "period".into(),
                "," => key = "comma".into(),
                "/" | "?" => key = "slash".into(),
                other => key = other.into(),
            }
        }
        mods.sort_unstable();
        mods.dedup();
        let names = ["ctrl", "alt", "shift", "win"];
        mods.iter().map(|m| names[*m]).chain(std::iter::once(key.as_str())).collect::<Vec<_>>().join("+")
    }

    /// Chords given twice, and chords a common app has, each once and in order.
    fn shortcut_conflicts(keys: &[String]) -> (Vec<String>, Vec<String>) {
        let all: Vec<String> = keys.iter().map(|k| chord(k)).collect();
        let mut clashes: Vec<String> = all.iter().enumerate().filter(|(i, c)| all[..*i].contains(c)).map(|(_, c)| c.clone()).collect();
        clashes.dedup();
        let mut taken: Vec<String> = all.iter().filter(|c| c.strip_prefix("ctrl+alt+shift+").is_some_and(|k| APPS_TAKE.contains(&k))).cloned().collect();
        taken.sort();
        taken.dedup();
        (clashes, taken)
    }

    /// No two defaults are one chord however spelled, and no new default takes
    /// a Ctrl+Alt+Shift key another common app has (VS Code, Firefox, Zen,
    /// Word, Excel, Outlook, as their lists said on 2026-12-15).
    #[test]
    fn no_default_shortcut_clashes_with_another_or_a_common_apps() {
        let defaults: Vec<String> = Config::defaults().controls.map.keys().filter(|name| !name.starts_with("mouse")).cloned().collect();
        let (clashes, taken) = shortcut_conflicts(&defaults);
        assert!(clashes.is_empty(), "defaults on one chord: {clashes:?}");
        // Chosen before these lists were kept here: Ctrl+Alt+Shift+A, VS Code's
        // only in some editors.
        let older = ["ctrl+alt+shift+a"];
        let new: Vec<&String> = taken.iter().filter(|t| !older.contains(&t.as_str())).collect();
        assert!(new.is_empty(), "taken by a common app: {new:?}");
        for wall in ["ctrl+alt+shift+w", "ctrl+alt+shift+period", "ctrl+alt+shift+comma", "ctrl+alt+shift+e", "ctrl+alt+shift+h"] {
            assert!(defaults.iter().any(|d| chord(d) == chord(wall)), "{wall} is a default");
        }
        // The desktops left the number row: 1 and 2 are Firefox's profiler and
        // Word's ¡, and digits type on some layouts.
        let map = Config::defaults().controls.map;
        for n in 1..=8u8 {
            let key = format!("ctrl+alt+shift+f{n}");
            let go = Action::parse(&format!("desktop:go:{n}")).unwrap();
            assert!(matches!(&map[&key], Binding::Item(Item { target: Target::Action(a), .. }) if *a == go), "{key} goes to desktop {n}");
        }
        let digits: Vec<String> = defaults.iter().map(|d| chord(d)).filter(|c| c.strip_prefix("ctrl+alt+shift+").is_some_and(|k| k.len() == 1 && k.as_bytes()[0].is_ascii_digit())).collect();
        assert!(digits.is_empty(), "defaults on the number row: {digits:?}");
        let (_, taken) = shortcut_conflicts(&["ctrl+alt+shift+1".to_string(), "Shift+Ctrl+Alt+2".to_string(), "ctrl+alt+shift+f9".to_string(), "ctrl+alt+shift+f8".to_string()]);
        assert_eq!(taken, ["ctrl+alt+shift+1", "ctrl+alt+shift+2", "ctrl+alt+shift+f9"]);
        // Spelling doesn't hide a clash.
        let (clashes, taken) = shortcut_conflicts(&["shift+ctrl+alt+.".to_string(), "Ctrl+Alt+Shift+Period".to_string(), "ctrl+alt+shift+s".to_string()]);
        assert_eq!(clashes, ["ctrl+alt+shift+period"]);
        assert_eq!(taken, ["ctrl+alt+shift+s"], "Word's Styles pane");
    }

    #[test]
    fn it_knows_which_keys_are_yours() {
        let c = Config::parse("[controls.map]
\"ctrl+alt+shift+a\" = \"wheel:tools\"
\"ctrl+shift+f12\" = \"none\"
").unwrap();
        let mut own: Vec<&str> = c.own_keys.iter().map(String::as_str).collect();
        own.sort();
        assert_eq!(own, ["ctrl+alt+shift+a", "ctrl+shift+f12"]);
        assert!(Config::defaults().own_keys.is_empty());
    }

    #[test]
    fn an_old_file_with_no_controls_gets_the_defaults() {
        let c = Config::parse("[settings]\nhold_ms = 250\n").unwrap();
        assert_eq!(c.controls.wheel.pick.0, ["enter"]);
        assert_eq!(c.controls.wheel.previous.0, ["left", "up"]);
    }

    #[test]
    fn an_unknown_key_costs_that_key_and_not_the_file() {
        let c = Config::parse("[settings]\nhold_ms = 321\nmade_up = true\n[island]\nswitcher_v2 = 1\n").unwrap();
        assert_eq!(c.settings.hold_ms, 321);
        let mut ignored = c.ignored.clone();
        ignored.sort();
        assert_eq!(ignored, ["island.switcher_v2", "settings.made_up"]);
    }

    #[test]
    fn mods_are_settings_and_not_ignored_keys() {
        let c = Config::parse("[mods.focus-chime]
on = true
granted = [\"island\"]
[mods.focus-chime.settings]
style = \"chip\"
anything = [1, 2]
[mods.other]
settings = { a = 1 }
made_up = 2
").unwrap();
        let chime = &c.mods["focus-chime"];
        assert!(chime.on);
        assert_eq!(chime.granted, ["island"]);
        assert_eq!(chime.settings["style"].as_str(), Some("chip"));
        assert!(!c.mods["other"].on);
        assert_eq!(c.ignored, ["mods.other.made_up"]);
    }

    #[test]
    fn a_retired_setting_is_read_without_a_word() {
        let c = Config::parse("[island]\ndesktop_strip = false\nmade_up = 1\n").unwrap();
        assert_eq!(c.ignored, ["island.made_up"]);
    }

    #[test]
    fn the_file_version_is_known_and_a_newer_one_is_noted() {
        assert!(Config::parse("version = 1\n").unwrap().ignored.is_empty());
        assert!(Config::parse("").unwrap().ignored.is_empty());
        assert!(Config::parse("version = 9\n").unwrap().ignored[0].contains("newer"));
    }

    #[test]
    fn the_overlays_come_in_three_sizes() {
        assert_eq!(Config::defaults().ui_scale(), 1.0);
        let size = |text: &str| Config::parse(&format!("[appearance]\nui_scale = {text}\n")).unwrap().ui_scale();
        assert_eq!(size("100"), 1.0);
        assert_eq!(size("150"), 1.5);
        assert_eq!(size("200"), 2.0);
        assert_eq!(size("120"), 1.0);
        assert_eq!(size("175"), 1.5);
        assert_eq!(size("400"), 2.0);
    }

    #[test]
    fn the_tools_wheel_reaches_the_overlays_and_the_system_wheel_holds_nine() {
        let c = Config::defaults();
        let does = |wheel: &str, action: &str| {
            let action = Action::parse(action).unwrap();
            c.wheels[wheel].items.iter().position(|i| i.target == Target::Action(action.clone()))
        };
        // On the ring, which holds eight with More.
        for action in ["keys:win+shift+s", "nightsky:dock", "nightsky:dashboard", "nightsky:settings", "keys:win+h"] {
            assert!(does("tools", action).is_some_and(|at| at < 8), "{action}");
        }
        // Behind More, one notch further.
        assert!(does("tools", "nightsky:expand").is_some_and(|at| at >= 8));
        assert!(does("tools", "nightsky:swap").is_some_and(|at| at >= 8));
        // Nine on the System wheel's ring, none behind More.
        assert_eq!(c.wheels["system"].items.len(), 9);
    }

    /// The rules the built-in wheels are laid out by: nothing used daily two
    /// levels down, and the main dial job listed last on the App wheels, which
    /// puts it one notch left of Cancel.
    #[test]
    fn the_built_in_wheels_keep_their_rules() {
        let c = Config::defaults();
        let labels = |items: &[Item]| items.iter().map(|i| i.label.clone().unwrap_or_default()).collect::<Vec<_>>();
        let system = labels(&c.wheels["system"].items);
        assert_eq!(system, ["Switch", "Apps", "Type", "Windows", "Wallpaper", "Power", "Sound", "Desktops", "Tools"]);
        // Wallpaper at the bottom, so everything else is as many notches from
        // Cancel as it was: four down the right, four back up the left.
        let pick = Target::Action(Action::parse("wallpaper:pick").unwrap());
        assert_eq!(c.wheels["system"].items[4].target, pick);
        assert!(c.wheels["tools"].items.iter().any(|i| i.target == pick), "the Tools wheel still has Wallpaper");
        assert!(!c.wheels["windows"].items.iter().any(|i| i.target == Target::Wheel("desktops".into())), "Desktops is on the System wheel");
        let browser = c.layout(Context::Browser).unwrap();
        let last_intent = |wheel: &[Item]| match &wheel.last().unwrap().target {
            Target::Intent(i) => i.clone(),
            _ => String::new(),
        };
        assert_eq!(last_intent(&browser.wheel), "tabs");
        assert_eq!(last_intent(&c.layout(Context::Video).unwrap().wheel), "speed");
        assert_eq!(last_intent(&c.layout(Context::Work).unwrap().wheel), "zoom");
        for (app, job) in [("YouTube", "Tabs"), ("Claude", "Zoom"), ("VS Code", "Zoom"), ("Terminal", "Switch pane"), ("PotPlayer", "Speed")] {
            let a = c.apps.iter().find(|a| a.name == app).unwrap();
            let wheel = a.wheel.as_ref().unwrap();
            let at = wheel.len() - 1;

            let label = wheel[at].label.clone().or_else(|| match &wheel[at].target {
                Target::Intent(i) => c.layout(a.context.unwrap()).and_then(|l| l.intents.get(i)).and_then(|i| i.label.clone()),
                _ => None,
            });
            assert_eq!(label.as_deref(), Some(job), "{app}");
        }
    }


    /// PotPlayer's keys as its own menu shows them: A and L only open the
    /// audio and subtitle menus, and < and > belong to audio sync.
    #[test]
    fn potplayer_keys_are_the_ones_its_menu_shows() {
        let c = Config::defaults();
        let wheel = c.apps.iter().find(|a| a.name == "PotPlayer").and_then(|a| a.wheel.clone()).unwrap();
        let target = |label: &str| wheel.iter().find(|i| i.label.as_deref() == Some(label)).map(|i| i.target.clone()).unwrap();
        let key = |k: &str| Action::parse(&format!("keys:{k}")).unwrap();
        assert_eq!(target("Audio track"), Target::Action(key("alt+a")));
        assert_eq!(target("Subtitle track"), Target::Action(key("alt+l")));
        assert_eq!(target("Video info"), Target::Action(key("ctrl+f1")));
        assert_eq!(target("Audio delay"), Target::Turn(key("shift+comma"), key("shift+period")));
        assert_eq!(target("Subtitle delay"), Target::Turn(key("comma"), key("period")));
    }

    #[test]
    fn a_wrong_kind_of_value_is_still_an_error() {
        assert!(Config::parse("[settings]\nhold_ms = \"long\"\n").is_err());
    }
    use crate::action::AudioTarget;

    #[test]
    fn the_built_in_mapping_covers_every_context() {
        let c = Config::defaults();
        for context in Context::ALL {
            let layout = c.layout(context).unwrap_or_else(|| panic!("{context:?}"));
            for key in KeyId::ALL {
                assert!(layout.key(key).is_some(), "{context:?} {key:?}");
            }
            assert!(layout.knob(Knob::Turn).is_some());
            // Every intent the layout names is defined by the context.
            for item in KeyId::ALL.iter().filter_map(|k| layout.key(*k)).chain([Knob::Turn, Knob::PressTurn, Knob::Click].iter().filter_map(|k| layout.knob(*k))) {
                if let Target::Intent(name) = &item.target {
                    assert!(layout.intents.contains_key(name), "{context:?} @{name}");
                }
            }
        }
        assert_eq!(c.wheels["system"].items.len(), 9);
        assert_eq!(c.wheels["system"].items[0].target, Target::Switch(None));
        assert_eq!(c.wheels["system"].items[1].target, Target::List("apps".into()));
        // Several actions in one item run in a row.
        let reply = &c.wheels["replies"].items[0].target;
        assert!(matches!(reply, Target::Action(Action::Steps(steps)) if steps.len() == 2), "{reply:?}");
        let vlc = c.apps.iter().find(|a| a.name == "VLC").unwrap();
        assert_eq!(vlc.intents["back"].target, Target::Action(Action::parse("keys:alt+left").unwrap()));
        assert_eq!(c.layout(Context::Video).unwrap().intents["volume"].target, Target::Turn(
            Action::Volume { target: AudioTarget::Playing, delta: -2 },
            Action::Volume { target: AudioTarget::Playing, delta: 2 },
        ));
    }

    #[test]
    fn the_user_file_overrides_and_adds() {
        let c = Config::parse(
            r#"
            [settings]
            hold_ms = 250
            [contexts.work]
            top_middle = { do = "mic:toggle", label = "Mic" }
            [[app]]
            name = "VLC"
            intents.back = "keys:shift+left"
            [[app]]
            name = "My player"
            match = { exe = "mine.exe" }
            context = "video"
            "#,
        )
        .unwrap();
        assert_eq!(c.settings.hold_ms, 250);
        assert!(!c.settings.browsers.is_empty(), "untouched settings keep the defaults");
        let work = c.layout(Context::Work).unwrap();
        assert_eq!(work.top_middle.as_ref().unwrap().label.as_deref(), Some("Mic"));
        assert!(work.top_left.is_some());
        let vlc = c.apps.iter().find(|a| a.name == "VLC").unwrap();
        assert_eq!(vlc.intents["back"].target, Target::Action(Action::parse("keys:shift+left").unwrap()));
        assert!(vlc.intents.contains_key("captions"), "the rest of VLC's entry stays");
        assert_eq!(c.apps[0].name, "My player");
    }

    #[test]
    fn reports_bad_actions_with_their_text() {
        let err = Config::parse("[contexts.work]\ntop_left = \"keys:ctrl+nope\"").unwrap_err();
        assert!(err.contains("nope"), "{err}");
    }

    #[test]
    fn start_says_nothing_and_gets_the_plans_defaults() {
        let c = Config::defaults();
        let s = &c.start;
        assert_eq!(s.button(), StartButton::NightSky, "the dock's Start opens Project Night Sky's");
        assert!(s.win_key, "the Win key opens Project Night Sky's Start");
        assert!(s.win_n, "Win+N opens the clock's panel");
        assert!(s.web_search);
        assert!(s.files && s.files_off.is_empty(), "files on every drive are found");
        assert!(c.quick_look.on);
        assert_eq!(s.web_address, WEB_ADDRESS);
        assert_eq!(s.close_after(), std::time::Duration::from_secs(45));
        assert!(!s.lively_on_battery);
        assert!(!s.clipboard, "the clipboard history isn't read unless it's asked for");
        assert_eq!(s.sections, StartSections::default());
        assert!(s.sections.needs_you && s.sections.weather, "every section shows");
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
    }

    #[test]
    fn the_win_key_is_on_unless_switched_off() {
        let win_key = |toml: &str| Config::parse(toml).unwrap().start.win_key;
        assert!(win_key(""), "no [start] at all: on");
        let inside = |toml: &str| Config::parse(toml).unwrap().start.in_explorer;
        assert!(inside("") && !inside("[start]\nin_explorer = false\n"), "kept out of Explorer when told");
        assert!(win_key("[start]
web_search = false
"), "[start] without the key: on");
        assert!(!win_key("[start]
win_key = false
"), "switched off stays off");
        assert!(win_key("[start]
win_key = true
"), "switched on stays on");
    }

    #[test]
    fn panels_and_start_stand_over_their_part_unless_told() {
        let c = Config::parse("").unwrap();
        assert_eq!(c.panels.quick, Aim::default());
        assert_eq!(c.start.aim(), Aim { at: Along::Part, shift: 0 });
        let c = Config::parse("[panels.quick]
at = \"right\"
shift = -12
[panels.sound]
at = \"Center\"
[panels.tray]
at = \"somewhere\"
[start]
at = \"left\"
shift = 40
").unwrap();
        assert_eq!(c.panels.quick, Aim { at: Along::Right, shift: -12 });
        assert_eq!(c.panels.sound.at, Along::Centre, "either spelling");
        assert_eq!(c.panels.tray.at, Along::Part, "anything else: over its part");
        assert_eq!(c.panels.links, Aim::default(), "the others as they were");
        assert_eq!(c.start.aim(), Aim { at: Along::Left, shift: 40 });
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
    }

    #[test]
    fn win_a_is_on_unless_switched_off() {
        let win_a = |toml: &str| Config::parse(toml).unwrap().start.win_a;
        assert!(win_a(""), "no [start] at all: on");
        assert!(win_a("[start]
win_key = false
win_n = false
"), "its own switch");
        assert!(!win_a("[start]
win_a = false
"), "switched off stays off");
    }

    #[test]
    fn win_w_is_on_unless_switched_off() {
        let win_w = |toml: &str| Config::parse(toml).unwrap().wallpaper.win_w;
        assert!(win_w("") && win_w("[wallpaper]\neffect = \"fade\"\n"));
        assert!(!win_w("[wallpaper]\nwin_w = false\n"), "Windows' Widgets have it back");
    }

    #[test]
    fn win_n_is_on_unless_switched_off() {
        let win_n = |toml: &str| Config::parse(toml).unwrap().start.win_n;
        assert!(win_n(""), "no [start] at all: on");
        assert!(win_n("[start]\nwin_key = false\n"), "its own switch, apart from the Win key's");
        assert!(!win_n("[start]\nwin_n = false\n"), "switched off stays off");
        assert!(win_n("[start]\nwin_n = true\n"), "switched on stays on");
    }

    /// Nobody is asked about the weather until you say so: a new file has it
    /// off, and one that names a city from before there was a switch has it on.
    #[test]
    fn the_weather_is_off_until_asked_for() {
        let weather = |file: &str| Config::parse(file).unwrap().island.weather;
        assert!(!weather(""));
        assert!(!weather("[island]\nweather_city = \" \"\n"));
        assert!(weather("[island]\nweather_city = \"Lisbon\"\n"));
        assert!(!weather("[island]\nweather = false\nweather_city = \"Lisbon\"\n"), "switched off, a city doesn't turn it on");
        assert!(weather("[island]\nweather = true\n"));
    }

    #[test]
    fn start_reads_back_everything_written_to_it() {
        let c = Config::parse(concat!(
            "[start]\nbutton = \"windows\"\nwin_key = true\nwin_n = false\nweb_search = false\n",
            "web_address = \"https://duckduckgo.com/?q=%s\"\nclose_after_s = 90\nlively_on_battery = true\nclipboard = true\n",
            "[start.sections]\nweather = false\ncopies = false\n",
        ))
        .unwrap();
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
        let s = &c.start;
        assert_eq!(s.button(), StartButton::Windows);
        assert!(s.win_key && !s.win_n && !s.web_search && s.lively_on_battery && s.clipboard);
        assert_eq!(s.web_address, "https://duckduckgo.com/?q=%s");
        assert_eq!(s.close_after(), std::time::Duration::from_secs(90));
        assert!(!s.sections.weather && !s.sections.copies);
        assert!(s.sections.timers && s.sections.now_playing, "the rest still show");
    }

    #[test]
    fn a_start_button_it_doesnt_know_is_nightskys_and_a_typo_is_named() {
        let c = Config::parse("[start]\nbutton = \"Windows \"\n").unwrap();
        assert_eq!(c.start.button(), StartButton::Windows, "case and spaces don't matter");
        let c = Config::parse("[start]\nbutton = \"mac\"\nclose_after = 3\n").unwrap();
        assert_eq!(c.start.button(), StartButton::NightSky);
        assert_eq!(c.ignored, ["start.close_after"]);
    }

    #[test]
    fn start_closes_neither_too_soon_nor_never() {
        let at = |s: u32| StartSettings { close_after_s: s, ..StartSettings::default() }.close_after().as_secs();
        assert_eq!((at(0), at(3), at(45), at(100_000)), (10, 10, 45, 600));
    }

    #[test]
    fn quick_lookup_is_off_until_turned_on_and_goes_to_its_address() {
        let off = IslandSettings::default();
        assert!(!off.lookup, "off unless you turn it on");
        assert_eq!(off.lookup_url("serendipity"), None);
        let on = IslandSettings { lookup: true, ..IslandSettings::default() };
        assert_eq!(on.lookup_url(" made up ").as_deref(), Some("https://www.merriam-webster.com/dictionary/made+up"));
        assert_eq!(on.lookup_url("  "), None);
        let search = IslandSettings { lookup: true, lookup_address: "https://duckduckgo.com/?q=define+%s".into(), ..IslandSettings::default() };
        assert_eq!(search.lookup_url("a&b").as_deref(), Some("https://duckduckgo.com/?q=define+a%26b"));
        let odd = IslandSettings { lookup: true, lookup_address: "file:///c:/x?%s".into(), ..IslandSettings::default() };
        assert!(odd.lookup_url("x").unwrap().starts_with("https://www.merriam-webster.com/"));
    }

    #[test]
    fn the_web_line_goes_to_the_address_with_the_words_made_safe() {
        let s = StartSettings::default();
        assert_eq!(s.web_search_url(" rust & café ").as_deref(), Some("https://www.bing.com/search?q=rust+%26+caf%C3%A9"));
        assert_eq!(s.web_search_url("  "), None, "nothing typed, no web line");
        let ddg = StartSettings { web_address: "https://duckduckgo.com/?q=%s&ia=web".into(), ..StartSettings::default() };
        assert_eq!(ddg.web_search_url("a/b").as_deref(), Some("https://duckduckgo.com/?q=a%2Fb&ia=web"));
        let tail = StartSettings { web_address: "https://example.com/find?q=".into(), ..StartSettings::default() };
        assert_eq!(tail.web_search_url("x y").as_deref(), Some("https://example.com/find?q=x+y"));
        let odd = StartSettings { web_address: "file:///c:/x?%s".into(), ..StartSettings::default() };
        assert!(odd.web_search_url("x").unwrap().starts_with("https://www.bing.com/"), "only web addresses");
        let off = StartSettings { web_search: false, ..StartSettings::default() };
        assert_eq!(off.web_search_url("rust"), None);
    }

    #[test]
    fn motion_is_lively_by_default() {
        let c = Config::defaults();
        assert_eq!(c.motion(), Motion::Lively);
        assert!(!c.motion().calm(true) && !c.motion().calm(false), "it moves whatever Windows' animation effects say");
        let c = Config::parse("[motion]\nmode = \"wobbly\"\n").unwrap();
        assert_eq!(c.motion(), Motion::Lively, "a value it doesn't know is Lively");
    }

    #[test]
    fn window_effects_have_their_defaults_and_read_what_they_know() {
        let m = Config::defaults().motion;
        assert_eq!((m.minimize_effect(), m.close_effect()), (MinimizeEffect::Genie, CloseEffect::Dissolve));
        assert_eq!((m.minimize_time(), m.close_time(), m.dust_px(), m.glide, m.snap_px()), (360, 630, 5, true, 25));
        assert_eq!((m.morph_on(), m.open_on(), m.switch_on()), (true, true, true));
        assert_eq!((m.morph_time(), m.open_time(), m.switch_time()), (250, 200, 200));
        let m = Config::parse("[motion]\nmorph = \" Off\"\nopen = \"OFF\"\nswitch = \"off\"\nmorph_ms = 1\nopen_ms = 5000\nswitch_ms = 300\n").unwrap().motion;
        assert_eq!((m.morph_on(), m.open_on(), m.switch_on()), (false, false, false));
        assert_eq!((m.morph_time(), m.open_time(), m.switch_time()), (120, 800, 300), "kept short: a window waits hidden while they play");
        let c = Config::parse("[motion]\nminimize = \" Scale\"\nclose = \"fade\"\nminimize_ms = 5\nclose_ms = 99999\ndust = 0\nglide = false\nsnap = 0\n").unwrap();
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
        let m = c.motion;
        assert_eq!((m.minimize_effect(), m.close_effect()), (MinimizeEffect::Scale, CloseEffect::Fade));
        assert_eq!((m.minimize_time(), m.close_time(), m.dust_px(), m.glide, m.snap_px()), (120, 2000, 2, false, 0));
        let m = Config::parse("[motion]\nminimize = \"off\"\nclose = \"OFF\"\n").unwrap().motion;
        assert_eq!((m.minimize_effect(), m.close_effect()), (MinimizeEffect::Off, CloseEffect::Off));
        let m = Config::parse("[motion]\nminimize = \"wobbly\"\nclose = \"thanos\"\n").unwrap().motion;
        assert_eq!((m.minimize_effect(), m.close_effect()), (MinimizeEffect::Genie, CloseEffect::Dissolve), "a value it doesn't know is the default");
        for e in [MinimizeEffect::Genie, MinimizeEffect::Scale, MinimizeEffect::Swell, MinimizeEffect::Random, MinimizeEffect::Off] {
            assert_eq!(Config::parse(&format!("[motion]\nminimize = \"{}\"\n", e.key())).unwrap().motion.minimize_effect(), e, "{} reads back", e.key());
        }
        for e in [CloseEffect::Dissolve, CloseEffect::Fade, CloseEffect::Shatter, CloseEffect::Tv, CloseEffect::Random, CloseEffect::Off] {
            assert_eq!(Config::parse(&format!("[motion]\nclose = \"{}\"\n", e.key())).unwrap().motion.close_effect(), e, "{} reads back", e.key());
        }
    }

    #[test]
    fn arranging_windows_has_its_defaults_and_reads_what_it_knows() {
        let m = Config::defaults().motion;
        assert_eq!(m.snap_off_keys(), (false, true, false), "Alt stops a snap by default");
        assert!(m.snap_resize && m.snap_outline && m.slide_snap);
        assert_eq!(m.slowdown_rate(), 9);
        let c = Config::parse("[motion]
snap_keys = [\" Ctrl\", \"SHIFT\", \"win\"]
snap_resize = false
snap_outline = false
slide_snap = false
slowdown = 99
").unwrap();
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
        let m = c.motion;
        assert_eq!(m.snap_off_keys(), (true, false, true), "a key it doesn't know is skipped");
        assert!(!m.snap_resize && !m.snap_outline && !m.slide_snap);
        assert_eq!(m.slowdown_rate(), 30);
        let m = Config::parse("[motion]
snap_keys = []
slowdown = 0
").unwrap().motion;
        assert_eq!((m.snap_off_keys(), m.slowdown_rate()), ((false, false, false), 2), "no keys: nothing stops it");
    }

    #[test]
    fn follow_windows_is_calm_while_windows_animation_effects_are_off() {
        let c = Config::parse("[motion]\nmode = \"windows\"\n").unwrap();
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
        assert_eq!(c.motion(), Motion::FollowWindows);
        assert!(!c.motion().calm(true), "lively while they're on");
        assert!(c.motion().calm(false), "calm while they're off");
    }

    #[test]
    fn lively_ignores_windows_animation_effects() {
        let c = Config::parse("[motion]\nmode = \"Lively \"\n").unwrap();
        assert!(c.ignored.is_empty(), "{:?}", c.ignored);
        assert_eq!(c.motion(), Motion::Lively, "case and spaces don't matter");
        assert!(!c.motion().calm(false) && !c.motion().calm(true));
        let c = Config::parse("[motion]\nmode = \"lively\"\n[island]\ncalm_wheel = true\n").unwrap();
        assert_eq!(c.motion(), Motion::Lively, "the new setting wins over the old one");
        let c = Config::parse("[motion]\nmode = \"calm\"\n").unwrap();
        assert!(c.motion().calm(true) && c.motion().calm(false), "Calm ignores them too");
    }

    #[test]
    fn calm_wheels_no_longer_calms_everything() {
        // It was the wheels' switch alone: it mustn't silence the dock and Start.
        let c = Config::parse("[island]\ncalm_wheel = true\n").unwrap();
        assert!(c.ignored.is_empty(), "an older file still reads cleanly: {:?}", c.ignored);
        assert_eq!(c.motion(), Motion::Lively);
        let c = Config::parse("[island]\ncalm_wheel = true\n[motion]\nmode = \"calm\"\n").unwrap();
        assert_eq!(c.motion(), Motion::Calm, "Calm is chosen in [motion]");
        for m in [Motion::Lively, Motion::FollowWindows, Motion::Calm] {
            let c = Config::parse(&format!("[motion]\nmode = \"{}\"\n", m.key())).unwrap();
            assert_eq!(c.motion(), m, "{} reads back", m.key());
        }
    }
}

#[cfg(test)]
mod doc_examples {
    use super::Config;

    /// Every TOML example in the guides is a working `nightsky.toml`.
    #[test]
    fn the_guides_examples_load() {
        for guide in ["INTEGRATIONS.md", "SCRIPTING.md"] {
            let text = std::fs::read_to_string(format!("{}/../../docs/{guide}", env!("CARGO_MANIFEST_DIR"))).unwrap();
            for block in text.split("```toml").skip(1) {
                let toml = block.split("```").next().unwrap_or_default();
                if let Err(e) = Config::parse(toml) {
                    panic!("{guide}: {e}\n{toml}");
                }
            }
        }
    }
}
