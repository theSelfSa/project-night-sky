//! Where wallpapers come from and how live ones run: `[wallpaper_sources]`,
//! `[wallpaper_engine]` and `[live]`. The switcher's own `[wallpaper]` table
//! (transitions, picker, fit) is separate.
//!
//! Every default here is the built-in value, so `defaults.toml` needs no
//! entry for these tables.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// How the screens share wallpapers.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ScreenMode {
    /// One picture on every screen.
    #[default]
    Same,
    /// Each screen its own (by its device path).
    Each,
    /// One picture across all screens.
    Span,
}

/// `[wallpaper_sources]`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct WallpaperSources {
    pub screens: ScreenMode,
    /// Per screen, by the screen's device path: a picture's path.
    pub screen: BTreeMap<String, String>,
    /// Per virtual desktop (its id as 32 hex digits, as Settings names it), then per screen ("*" for every
    /// screen): a picture's path. Applied when that desktop comes to the front.
    pub desktop: BTreeMap<String, BTreeMap<String, String>>,
    /// Watched folders of pictures (also the rotation's, with `[launch]`'s).
    pub folders: Vec<String>,
    pub subfolders: bool,
    /// Pictures OneDrive hasn't downloaded are listed but never opened, unless this is on.
    pub download_placeholders: bool,
    /// The download cache's cap, in megabytes; kept pictures don't count.
    pub cache_mb: u32,
    pub online: OnlineSources,
    /// A dynamic set (`dynamic.json`) shown now, or empty.
    pub dynamic: String,
    /// Where you are, for sun-driven sets and the solar sky; empty: from the weather.
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

impl Default for WallpaperSources {
    fn default() -> Self {
        Self {
            screens: ScreenMode::Same,
            screen: BTreeMap::new(),
            desktop: BTreeMap::new(),
            folders: Vec::new(),
            subfolders: true,
            download_placeholders: false,
            cache_mb: 2048,
            online: OnlineSources::default(),
            dynamic: String::new(),
            latitude: None,
            longitude: None,
        }
    }
}

/// Which online provider gives the picture of the day.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Daily {
    #[default]
    Off,
    Bing,
    Spotlight,
    Apod,
    Wallhaven,
}

/// `[wallpaper_sources.online]`. Every provider is off until chosen.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct OnlineSources {
    pub daily: Daily,
    pub wallhaven: bool,
    /// What to search Wallhaven for (empty: its toplist).
    pub wallhaven_query: String,
    /// Wallhaven's purity: only "sfw" unless `wallhaven_sketchy` is turned on
    /// and a key is stored. NSFW is never asked for.
    pub wallhaven_sketchy: bool,
    pub bing: bool,
    /// Bing's market, like "en-GB"; empty: Windows' own.
    pub bing_market: String,
    pub spotlight: bool,
    pub apod: bool,
}

impl Default for OnlineSources {
    fn default() -> Self {
        Self { daily: Daily::Off, wallhaven: false, wallhaven_query: String::new(), wallhaven_sketchy: false, bing: false, bing_market: String::new(), spotlight: false, apod: false }
    }
}

/// The highest Wallpaper Engine content rating shown.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Rating {
    #[default]
    Everyone,
    Questionable,
    Mature,
}

/// `[wallpaper_engine]`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct EngineSettings {
    /// Wallpaper Engine's items appear among the sources when it's installed.
    pub show: bool,
    pub rating: Rating,
    /// Project Night Sky pauses and plays Wallpaper Engine as it does its own live
    /// wallpapers (all screens at once: WE has no per-screen pause).
    pub control_playback: bool,
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self { show: true, rating: Rating::Everyone, control_playback: false }
    }
}

/// How smooth live wallpapers run.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    /// 24 frames a second.
    Eco,
    /// 30.
    #[default]
    Balanced,
    /// The screen's own rate.
    Smooth,
}

impl Quality {
    /// Frames a second for a screen refreshing at `hz`.
    pub fn fps(self, hz: u32) -> u32 {
        match self {
            Quality::Eco => 24.min(hz.max(1)),
            Quality::Balanced => 30.min(hz.max(1)),
            Quality::Smooth => hz.max(1),
        }
    }
}

/// What a live wallpaper does on battery.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum OnBattery {
    /// Keeps its last frame and draws nothing.
    #[default]
    Hold,
    /// Runs at 24 frames and half scale.
    Eco,
    Run,
}

/// `[live]`: Project Night Sky's own live wallpapers. Off until a scene is chosen.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct LiveSettings {
    /// The scene, by id ("aurora", "mesh", …); empty: no live wallpaper.
    pub scene: String,
    /// Per screen (device path): another scene, or "" for none there.
    pub screen: BTreeMap<String, String>,
    pub quality: Quality,
    /// Render scale, 0.5–1.
    pub scale: f32,
    /// Keep Windows' own wallpaper set to a still of the scene, so Task View,
    /// the lock screen, Mica and Windows' colours match.
    pub freeze_still: bool,
    pub audio: bool,
    pub pause_covered: bool,
    pub pause_full_screen: bool,
    pub battery: OnBattery,
    pub pause_locked: bool,
    /// Remote desktop: a still instead of frames.
    pub freeze_remote: bool,
    /// Energy saver: a still.
    pub freeze_saver: bool,
    /// The lock screen shows the current still (Picture mode only; undone on
    /// turning it off).
    pub lock_image: bool,
    /// Per scene: its knob's value (0–1), as last set.
    pub knob: BTreeMap<String, f32>,
}

impl Default for LiveSettings {
    fn default() -> Self {
        Self {
            scene: String::new(),
            screen: BTreeMap::new(),
            quality: Quality::Balanced,
            scale: 1.0,
            freeze_still: true,
            audio: true,
            pause_covered: true,
            pause_full_screen: true,
            battery: OnBattery::Hold,
            pause_locked: true,
            freeze_remote: true,
            freeze_saver: true,
            lock_image: false,
            knob: BTreeMap::new(),
        }
    }
}

/// When a set's rotation changes the wallpaper.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum When {
    #[default]
    Off,
    /// Every `minutes`.
    Minutes,
    /// On the hour.
    Hourly,
    /// Once a day, at `at`.
    Daily,
    /// Each time you sign in to Windows.
    SignIn,
    /// At the start of morning, day, evening and night.
    TimeOfDay,
    /// When the theme turns light or dark.
    LightDark,
}

/// The order a set is shown in.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Order {
    /// Every one once, in a shuffled order, before any repeats.
    #[default]
    Shuffle,
    /// As the folders list them.
    InOrder,
}

/// Whether the screens rotate together.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Together {
    /// The same wallpaper on every screen.
    #[default]
    Alike,
    /// Each screen its own.
    Each,
}

/// Where the parts of the day start, as "HH:MM".
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct DayParts {
    pub morning: String,
    pub day: String,
    pub evening: String,
    pub night: String,
}

impl Default for DayParts {
    fn default() -> Self {
        Self { morning: "06:00".into(), day: "10:00".into(), evening: "18:00".into(), night: "22:00".into() }
    }
}

/// "HH:MM" as minutes after midnight.
pub fn minutes_of(text: &str) -> Option<u32> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// A set's rotation.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Rotation {
    pub when: When,
    /// For `minutes`: how many (1 or more).
    pub minutes: u32,
    /// For `minutes`: this many seconds instead, when set (30 or more).
    pub seconds: u32,
    /// For `daily`: when, as "HH:MM".
    pub at: String,
    pub order: Order,
    pub screens: Together,
    /// For `time-of-day`.
    pub times: DayParts,
    /// For `time-of-day`: another set for a part of the day ("morning",
    /// "day", "evening", "night"); none: this set.
    pub period_sets: BTreeMap<String, String>,
    /// For `light-dark`: another set while the theme is light, or dark.
    pub light_set: String,
    pub dark_set: String,
}

impl Default for Rotation {
    fn default() -> Self {
        Self {
            when: When::Off,
            minutes: 30,
            seconds: 0,
            at: "07:00".into(),
            order: Order::Shuffle,
            screens: Together::Alike,
            times: DayParts::default(),
            period_sets: BTreeMap::new(),
            light_set: String::new(),
            dark_set: String::new(),
        }
    }
}

impl Rotation {
    /// For `minutes`: how long between changes, in seconds (30 or more).
    pub fn every_s(&self) -> i64 {
        if self.seconds > 0 { i64::from(self.seconds.max(MIN_SECONDS)) } else { i64::from(self.minutes.max(1)) * 60 }
    }
}

/// The shortest wait between changes on their own.
pub const MIN_SECONDS: u32 = 30;

/// `[[wallpaper_sets]]`: a named group of wallpapers. Its members are the
/// pictures and videos in its folders, the library's items with one of its
/// tags, and its picks; less its excludes. A set named "Everything" is the
/// whole library.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct WallSet {
    pub name: String,
    pub folders: Vec<String>,
    pub subfolders: bool,
    /// Wallpaper Engine's tags, colour words ("red", "warm"), kinds ("still",
    /// "video", "live", "online") or "favourite".
    pub tags: Vec<String>,
    /// Picked by hand: paths, `we:<id>` or `lively:<id>`.
    pub items: Vec<String>,
    pub exclude: Vec<String>,
    pub rotation: Rotation,
}

impl Default for WallSet {
    fn default() -> Self {
        Self { name: String::new(), folders: Vec::new(), subfolders: true, tags: Vec::new(), items: Vec::new(), exclude: Vec::new(), rotation: Rotation::default() }
    }
}

/// The name of the set that is the whole library.
pub const EVERYTHING: &str = "Everything";

impl WallSet {
    pub fn is_everything(&self) -> bool {
        self.name.trim().eq_ignore_ascii_case(EVERYTHING)
    }
}

/// How a video fills its screen.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum VideoFit {
    /// Covers the screen; the edges that don't fit are cut.
    #[default]
    Fill,
    /// All of it shows, with bars.
    Fit,
}

/// `[wallpaper_video]`: video files as wallpapers.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct VideoSettings {
    /// Off: videos play muted.
    pub sound: bool,
    /// 0–1, when sound is on.
    pub volume: f32,
    pub fit: VideoFit,
    /// A focused video card in the picker plays.
    pub previews: bool,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self { sound: false, volume: 0.3, fit: VideoFit::Fill, previews: true }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Doc {
        wallpaper_sources: WallpaperSources,
        wallpaper_engine: EngineSettings,
        live: LiveSettings,
        wallpaper_sets: Vec<WallSet>,
        wallpaper_video: VideoSettings,
    }

    #[test]
    fn nothing_written_is_the_defaults() {
        let d: Doc = toml::from_str("").unwrap();
        assert_eq!(d.wallpaper_sources, WallpaperSources::default());
        assert_eq!(d.wallpaper_engine.rating, Rating::Everyone);
        assert!(d.live.scene.is_empty() && d.live.freeze_still && d.live.pause_covered);
        assert_eq!(d.live.quality.fps(60), 30);
        assert!(!d.wallpaper_sources.online.wallhaven_sketchy);
    }

    #[test]
    fn a_full_table_reads() {
        let d: Doc = toml::from_str(
            r#"
            [wallpaper_sources]
            screens = "each"
            folders = ['D:\Pictures']
            [wallpaper_sources.screen]
            '\\?\DISPLAY#AUS32F6#5&1&UID4353#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}' = 'D:\Pictures\a.jpg'
            [wallpaper_sources.desktop."{11111111-2222-3333-4444-555555555555}"]
            "*" = 'D:\Pictures\b.jpg'
            [wallpaper_sources.online]
            daily = "bing"
            bing = true
            [wallpaper_engine]
            rating = "questionable"
            [live]
            scene = "aurora"
            quality = "smooth"
            battery = "eco"
            "#,
        )
        .unwrap();
        assert_eq!(d.wallpaper_sources.screens, ScreenMode::Each);
        assert_eq!(d.wallpaper_sources.screen.len(), 1);
        assert_eq!(d.wallpaper_sources.desktop.values().next().unwrap()["*"], r"D:\Pictures\b.jpg");
        assert_eq!(d.wallpaper_sources.online.daily, Daily::Bing);
        assert!(d.wallpaper_engine.rating > Rating::Everyone && d.wallpaper_engine.rating < Rating::Mature);
        assert_eq!(d.live.quality.fps(144), 144);
        assert_eq!(d.live.battery, OnBattery::Eco);
    }

    #[test]
    fn frame_rates_never_pass_the_screen() {
        assert_eq!(Quality::Eco.fps(60), 24);
        assert_eq!(Quality::Balanced.fps(24), 24);
        assert_eq!(Quality::Smooth.fps(0), 1);
    }

    #[test]
    fn sets_and_their_rotation_read() {
        let d: Doc = toml::from_str(
            r#"
            [[wallpaper_sets]]
            name = "Calm"
            folders = ['D:\Calm']
            tags = ["Nature", "blue"]
            items = ["we:123", 'E:\a.mp4']
            [wallpaper_sets.rotation]
            when = "time-of-day"
            order = "in-order"
            screens = "each"
            times = { morning = "05:30" }
            period_sets = { night = "Dark" }
            [[wallpaper_sets]]
            name = "everything "
            rotation = { when = "minutes", minutes = 15 }
            [wallpaper_video]
            sound = true
            fit = "fit"
            "#,
        )
        .unwrap();
        let calm = &d.wallpaper_sets[0];
        assert!(calm.subfolders, "folders include subfolders unless told");
        assert_eq!(calm.rotation.when, When::TimeOfDay);
        assert_eq!((calm.rotation.order, calm.rotation.screens), (Order::InOrder, Together::Each));
        assert_eq!((calm.rotation.times.morning.as_str(), calm.rotation.times.night.as_str()), ("05:30", "22:00"));
        assert_eq!(calm.rotation.period_sets["night"], "Dark");
        assert!(!calm.is_everything() && d.wallpaper_sets[1].is_everything());
        assert_eq!((d.wallpaper_sets[1].rotation.when, d.wallpaper_sets[1].rotation.minutes), (When::Minutes, 15));
        assert!(d.wallpaper_video.sound && d.wallpaper_video.fit == VideoFit::Fit && d.wallpaper_video.previews);
        let none: Doc = toml::from_str("").unwrap();
        assert!(none.wallpaper_sets.is_empty() && !none.wallpaper_video.sound);
    }

    #[test]
    fn times_of_day_read_as_minutes() {
        assert_eq!(minutes_of("06:00"), Some(360));
        assert_eq!(minutes_of(" 23:59 "), Some(1439));
        assert_eq!(minutes_of("0:05"), Some(5));
        assert_eq!(minutes_of("24:00"), None);
        assert_eq!(minutes_of("7"), None);
        assert_eq!(minutes_of("ab:cd"), None);
    }
}
