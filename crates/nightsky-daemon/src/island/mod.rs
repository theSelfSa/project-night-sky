//! The island: a body of armour at the top of the screen that deploys, morphs
//! between what the dial just did (volume, an action, the wheel, now playing…)
//! and goes away again.
//!
//! It lives on its own thread so drawing never delays a dial press. While it
//! moves it draws at the screen's refresh rate; at rest the window is hidden,
//! the thread sleeps on its message queue, and after a while the GPU objects
//! are released.

mod art;
mod cost;
mod dock;
mod drive;
mod flair;
pub(crate) mod fly;
mod form;
mod fx;
pub(crate) mod gfx;
mod icons;
mod kit;
pub(crate) mod looks;
pub(crate) mod menu;
pub(crate) mod board;
pub(crate) mod mass;
pub(crate) mod motion;
mod morph;
mod nav;
mod overlay;
mod overview;
pub(crate) mod pacer;
mod panel;
mod place;
mod scene;
mod shelf;
mod spring;
pub(crate) mod spectrum;
mod stack;
mod start;
#[cfg(test)]
mod match_look;
#[cfg(test)]
pub(crate) mod strips;
mod surface;
pub mod spread;
mod switcher;
pub(crate) mod time;
mod tools;
mod unit;
mod weather;
pub(crate) mod wallpick;
mod windows;

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Instant;

use nightsky_engine::WheelView;
use ::windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use ::windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub use scene::{CANVAS_H, CANVAS_W};
pub use cost::cost;
pub use tools::{dial_samples, preview, start_previews, thumbnails};

use looks::Looks;
use overlay::run;
use windows::WM_WAKE;

/// Album art as premultiplied BGRA pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Art {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Art {
    /// At most `side` pixels on its longer side, each new pixel the average of
    /// the old ones it covers. Drawing small through a good filter every frame
    /// costs far more than doing this once.
    pub fn shrunk(&self, side: u32) -> Self {
        let longer = self.width.max(self.height).max(1);
        if longer <= side {
            return self.clone();
        }
        let (width, height) = ((self.width * side / longer).max(1), (self.height * side / longer).max(1));
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            let rows = (y * self.height / height)..((y + 1) * self.height).div_ceil(height);
            for x in 0..width {
                let columns = (x * self.width / width)..((x + 1) * self.width).div_ceil(width);
                let (mut sum, mut count) = ([0u32; 4], 0);
                for row in rows.clone() {
                    for column in columns.clone() {
                        let at = ((row * self.width + column) * 4) as usize;
                        for (total, value) in sum.iter_mut().zip(&self.pixels[at..at + 4]) {
                            *total += u32::from(*value);
                        }
                        count += 1;
                    }
                }
                pixels.extend(sum.map(|total| (total / count) as u8));
            }
        }
        Self { pixels, width, height }
    }
}

/// A media button on the dashboard (or a request for fresh media facts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaCommand {
    Refresh,
    Previous,
    Toggle,
    Next,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
    /// Seconds into the track and its length, when the player reports them.
    pub position: Option<f64>,
    pub duration: Option<f64>,
    pub art: Option<Arc<Art>>,
}

/// What to show.
/// Where a live activity has got to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Running,
    Paused,
    /// Waiting on you: a question, a permission, an incoming call.
    NeedsYou,
    Done,
    Failed,
}

/// A live activity's clock: counting down to a moment, or up from one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    Until(Instant),
    Since(Instant),
}

/// The activity that shows a sign-in code: while it's up, what shows it is
/// kept out of screen sharing whatever the setting says.
pub const SECRET: &str = "code:now";

/// A live activity, as the island, the dashboard and the dock draw it.
#[derive(Clone, Debug, PartialEq)]
pub struct ActivityView {
    pub id: String,
    /// A glyph, for when there's no app icon.
    pub icon: String,
    /// The app's icon, by what icons are found by.
    pub art: Option<String>,
    pub title: String,
    pub detail: String,
    /// 0 to 1, when it has a measure.
    pub progress: Option<f32>,
    /// What's said on the right, when it isn't the clock.
    pub value: String,
    pub clock: Option<Clock>,
    pub phase: Phase,
    /// Its buttons: (label, glyph).
    pub actions: Vec<(String, String)>,
    /// It may take the island; otherwise it's only in the dashboard and the ring.
    pub on_island: bool,
}

impl ActivityView {
    /// The words on the right as they stand now: the clock read now, else the value.
    pub fn value_at(&self, now: Instant) -> String {
        let clock = |secs: u64| if secs >= 3600 { format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60) } else { format!("{}:{:02}", secs / 60, secs % 60) };
        match (self.phase, self.clock) {
            (Phase::Running | Phase::Paused, Some(Clock::Until(at))) if self.value.is_empty() => clock(at.saturating_duration_since(now).as_secs()),
            (Phase::Running | Phase::Paused, Some(Clock::Since(at))) if self.value.is_empty() => clock(now.saturating_duration_since(at).as_secs()),
            // With nothing to say of its own, it says where it's got to.
            (Phase::NeedsYou, _) if self.value.is_empty() => "Needs you".into(),
            (Phase::Done, _) if self.value.is_empty() => "Done".into(),
            (Phase::Failed, _) if self.value.is_empty() => "Failed".into(),
            _ => self.value.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Show {
    /// Every live activity, the one to show first first.
    Activities(Vec<ActivityView>),
    /// The virtual desktops: their names, the one in front, and what just
    /// happened (none: a switch). `moved`: a window went to a desktop (its
    /// app's icon, and that desktop's place), and its icon flies there.
    Desktop { names: Vec<String>, current: usize, note: Option<String>, moved: Option<(String, usize)> },
    /// A level that changed by itself, 0 to 1: the brightness keys.
    Level { icon: String, label: String, level: f32 },
    /// Volume level 0–1 (None for players that keep their own volume).
    Volume { level: Option<f32>, muted: bool, label: String, right: bool, at_limit: bool },
    /// A key or wheel item ran.
    Did { icon: String, label: String },
    Unavailable { label: String, app: String },
    /// Something the dial asked for did not happen, and why.
    Failed { label: String, reason: String },
    /// The knob turned something without a level (scrolling, tabs…).
    Turn { icon: String, label: String, right: bool },
    Scrub { right: bool, position: Option<f64>, duration: Option<f64> },
    /// The knob adjusts this until it's ended; `detail` is what it's on (the
    /// tab's title while it moves through tabs).
    Adjust { icon: String, label: String, value: Option<String>, detail: Option<String> },
    AdjustEnd,
    Wheel(WheelView),
    /// The wheel closed: by choosing an item (it fires), or not (it shuts).
    WheelEnd { chosen: bool },
    /// Waiting for a click until `until`; a turn cancels it.
    Confirm { icon: String, label: String, until: Instant },
    ConfirmEnd,
    NowPlaying(NowPlaying),
    /// What plays now, for the dashboard (kept quietly, never shown by itself).
    Media(Option<NowPlaying>),
    /// The song's lyrics, while they're on (none: off, or nothing plays).
    Lyrics(Option<Arc<crate::lyrics::Lyrics>>),
    Notice { icon: String, title: String, text: String },
    Context { icon: String, label: String },
    /// A short status line (Caps Lock, a headset connected, charging…).
    Chip { icon: String, label: String, tone: Tone },
    /// A status line that stays until it's taken back: something is waiting on
    /// you that the dial can't answer, and that may hide the island while it does.
    Held(Option<(String, String)>),
    /// What was just copied.
    Clipboard { text: String, image: Option<Arc<Art>> },
    /// Mic / camera in use: small dots stay beside the island.
    Privacy { mic: bool, camera: bool },
    /// The PC is kept awake: a small mark stays with the island, saying
    /// until when. None: no longer.
    Awake(Option<String>),
    /// Background facts for the dashboard.
    Status { dial_battery: Option<u8>, timer_until: Option<Instant> },
    Weather(Weather),
    /// The weather was asked for and didn't come.
    WeatherFailed,
    /// New island preferences (from the settings app, applied at once).
    Options(Options),
    /// A first-run step that stays until it is done: (icon, title, text, step, steps).
    Tour(Option<(String, String, String, u8, u8)>),
    /// Opens (stays up for a while without the pointer), closes or scrolls the dashboard.
    Dashboard { open: Option<bool>, scroll: i32 },
    /// System load for the dashboard, from its sampling thread (None: it can't be read).
    Load(Option<nightsky_win::stats::Load>),
    /// The hardware monitor on the island: on, off, or (none) the other way.
    Monitor(Option<bool>),
    /// Shows the island if it's hidden or empty, hides what lasts on it if not.
    Toggle,
    /// The window switcher.
    Switcher(SwitchShow),
    /// The dial, while it drives the dock, its panels or the dashboard.
    Nav(Nav),
    /// Opens what's on the island to its full detail, or lets it go small again.
    Expand,
    /// Puts the activity in the bubble in front.
    Swap,
    /// The dock.
    Dock(DockShow),
    /// A picture that was asked for (`None`: there is none to show).
    Art { key: String, art: Option<Arc<Art>>, shelf: Shelf },
    /// Everything off now and nothing left moving: the dial was handed back, the
    /// session locked, the computer is going to sleep, or a window took the screen.
    Quiet,
    /// A screen came or went, or changed its size or scale.
    Displays,
    /// A window has the screen to itself, or has given it back.
    Covered(bool),
    /// Project Night Sky's own Start: open it on a screen, or close it.
    Start(StartShow),
    /// What Start's sides show: sent on open, then on change, at most once a second.
    StartData(Box<StartData>),
    /// The rows Start found for `line`.
    StartResults { line: String, rows: Vec<StartRow> },
    /// The wallpaper picker.
    WallPick(WallShow),
    /// The wallpaper is changing: everything goes over to `to`, the look in
    /// the new picture's colours, `after` ms from now and over `ms`.
    LookTurns { to: Box<Looks>, after: u32, ms: u32 },
    /// Project Night Sky's menu: open one, fill it in, or put it away.
    Menu(menu::MenuShow),
    /// The clipboard panel and the shortcut sheet.
    Board(board::BoardShow),
    /// Files for the island's shelf, as if dropped there.
    Shelve(Vec<String>),
}

pub use panel::PanelKind;
pub use dock::{Look as DockLook, bar_on as dock_bar_on, bars as dock_bars};
pub use dock::{AwakeState, Cover, DeskAsk, Desks, ScreenDock, NightSkyMenu, DockCommand, DockItem, DockShow, DockStatus, LinkLine, SoundApp, TrayItem, WallMenu};
pub use nav::{Goal, Nav};
pub use wallpick::{Held as WallHeld, Opening as WallOpening, WallSaid, WallShow, pick::Button as WallButton, pick::Item as WallItem, pick::Source as WallSource};
pub use self::windows::{WM_WHEEL_POINTER, WheelPointer};
pub use overview::{DropTo, Mini, OverDesk, OverSaid, OverState, Spot};
pub use switcher::{SwitchItem, SwitchLook, SwitchShow};
pub use start::{Source as StartSource, StartShow};
pub use start::data::{Row as StartRow, Section as StartSection, StartCommand, StartData};
pub(crate) use start::data as start_parts;
pub(crate) use start::paths as start_paths;

/// Where a picture is kept, which also says how large it's loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shelf {
    /// App icons, small, for the dock and the switcher, which stay up.
    Icons,
    /// Whatever rotating rings show, large, and let go of at rest.
    Covers,
}

/// How a chip's icon is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Warm,
    Good,
    Alert,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    pub temp_c: i32,
    pub feels_c: i32,
    pub text: String,
    pub place: String,
    pub icon: String,
    pub humidity: Option<i32>,
    pub wind_kmh: Option<i32>,
    pub high: Option<i32>,
    pub low: Option<i32>,
}

/// A handle to the island; cheap to clone for other threads.
#[derive(Clone)]
pub struct Island {
    tx: Sender<Show>,
    hwnd: Arc<AtomicIsize>,
    /// "Show the island" in settings; off drops everything but Quiet and Options.
    enabled: Arc<std::sync::atomic::AtomicBool>,
    /// What it goes on showing until told otherwise: said again when it's
    /// turned back on.
    lasting: Arc<std::sync::Mutex<Lasting>>,
    /// Where the dashboard's media buttons go (set once the media worker runs).
    media: Arc<std::sync::OnceLock<MediaSink>>,
    dock: Arc<std::sync::OnceLock<DockSink>>,
    /// Where Start says what was typed and chosen.
    start: Arc<std::sync::OnceLock<StartSink>>,
    /// Where the wallpaper picker says what was chosen.
    wall: Arc<std::sync::OnceLock<WallSink>>,
    /// Where a menu says what was chosen.
    menu: Arc<std::sync::OnceLock<MenuSink>>,
    /// Where a board says what's to be done.
    board: Arc<std::sync::OnceLock<BoardSink>>,
    /// Where all windows at once says what was done on it.
    overview: Arc<std::sync::OnceLock<OverviewSink>>,
}

type OverviewSink = Box<dyn Fn(OverSaid) + Send + Sync>;

type MediaSink = Box<dyn Fn(MediaCommand) + Send + Sync>;
type StartSink = Box<dyn Fn(StartCommand) + Send + Sync>;
type WallSink = Box<dyn Fn(WallSaid) + Send + Sync>;
type MenuSink = Box<dyn Fn(menu::MenuSaid) + Send + Sync>;
type BoardSink = Box<dyn Fn(board::BoardSaid) + Send + Sync>;
type DockSink = Box<dyn Fn(DockCommand) + Send + Sync>;

/// Island preferences the thread needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub offset_y: i32,
    /// Hovering the top edge opens the dashboard.
    pub dashboard: bool,
    /// Whether Start and the dashboard may ask for the weather.
    pub weather: bool,
    pub weather_city: String,
    /// Everything moves less: `[motion] mode` is Calm, or follows Windows while
    /// its animation effects are off.
    pub calm: bool,
    /// Windows' transparency effects are on, so the desktop can show through.
    pub glass: bool,
    /// How many times bigger the overlays are drawn, for reading from the sofa.
    pub ui: f32,
    /// What everything is drawn in, and the parts that have their own.
    pub looks: Looks,
    /// Left out of screen sharing and recording.
    pub private: bool,
    /// What needs you shows over a full-screen window too.
    pub over_full_screen: bool,
    /// How long Start stays open with nothing heard from the keys, the pointer or the dial.
    pub start_close_after: std::time::Duration,
    /// Start's idle life keeps going with battery saver on.
    pub start_lively_on_battery: bool,
    /// The dock's size, swell and clicks: `[dock]`.
    pub dock: DockLook,
    /// Where Start stands along the screen.
    pub start_aim: nightsky_engine::Aim,
    /// Where the dock's panels stand along the screen.
    pub panels: nightsky_engine::PanelsSettings,
    /// How Alt+Tab takes the pointer and what's behind it: `[switcher]`.
    pub switcher: SwitchLook,
    /// Lyrics come this many seconds later than their times (less than nothing: sooner).
    pub lyrics_offset: f32,
    /// The audio spectrum while music shows.
    pub spectrum: bool,
    /// Files dropped on the island are held on its shelf.
    pub shelf: bool,
    /// The hardware monitor shows from the start.
    pub monitor: bool,
    /// Where the island stands, on which screen, and how big.
    pub look: IslandLook,
    /// A lasting state tucks away after this long with nothing new.
    pub idle_hide: Option<std::time::Duration>,
}

/// Which screen the island is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IslandScreen {
    /// The one with the window you work in, as it always has been.
    #[default]
    Active,
    Primary,
    /// The one the pointer is on.
    Pointer,
}

impl IslandScreen {
    pub fn parse(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "primary" | "main" => Self::Primary,
            "pointer" | "mouse" => Self::Pointer,
            _ => Self::Active,
        }
    }
}

/// Where the island stands along the top of its screen, which screen, and how big.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IslandLook {
    pub at: nightsky_engine::Along,
    /// DIPs right of there.
    pub shift: i32,
    pub screen: IslandScreen,
    /// Times the overlays' size.
    pub size: f32,
}

impl Default for IslandLook {
    fn default() -> Self {
        Self { at: nightsky_engine::Along::Part, shift: 0, screen: IslandScreen::Active, size: 1.0 }
    }
}


/// A wheel to show a theme on.
pub fn sample_wheel(config: &nightsky_engine::Config) -> WheelView {
    let items = config.wheels.get("system").map_or_else(Vec::new, |wheel| {
        wheel.items.iter().map(|i| nightsky_engine::WheelItem { label: i.name(), icon: i.icon.clone().unwrap_or_default(), enabled: true, ..Default::default() }).collect()
    });
    WheelView { title: "System".into(), items, index: Some(1), sticky: true, ..Default::default() }
}

/// Windows lets anything be see-through now.
pub fn windows_glass() -> bool {
    nightsky_win::system::see_through()
}

/// Windows' "Animation effects" switch.
pub fn windows_animates() -> bool {
    nightsky_win::effects::animates()
}

/// Keep awake's mark, the microphone and camera dots and the live activities,
/// as they were last.
#[derive(Default)]
struct Lasting {
    awake: Option<String>,
    mic: bool,
    camera: bool,
    activities: Vec<ActivityView>,
}

impl Island {
    pub fn start(options: Options) -> Self {
        let (tx, rx) = channel();
        let hwnd = Arc::new(AtomicIsize::new(0));
        let island = Self { tx, hwnd, enabled: Arc::new(std::sync::atomic::AtomicBool::new(true)), media: Arc::default(), dock: Arc::default(), start: Arc::default(), wall: Arc::default(), menu: Arc::default(), board: Arc::default(), lasting: Arc::default(), overview: Arc::default() };
        let handle = island.clone();
        let _ = std::thread::Builder::new().name("nightsky-island".into()).spawn(move || run(rx, handle, options));
        island
    }

    pub fn set_enabled(&self, on: bool) {
        let lasting = self.lasting.lock().unwrap_or_else(|p| p.into_inner());
        let was = self.enabled.swap(on, Ordering::AcqRel);
        if !on {
            self.tell(Show::Quiet);
        }
        if on != was {
            // Off, they'd stay as they were, and come back out of date.
            self.tell(Show::Awake(lasting.awake.clone().filter(|_| on)));
            self.tell(Show::Privacy { mic: on && lasting.mic, camera: on && lasting.camera });
            self.tell(Show::Activities(if on { lasting.activities.clone() } else { Vec::new() }));
        }
    }

    /// Connects the dashboard's media buttons (once).
    pub fn on_media(&self, sink: impl Fn(MediaCommand) + Send + Sync + 'static) {
        let _ = self.media.set(Box::new(sink));
    }

    /// Connects the dock's clicks (once).
    pub fn on_dock(&self, sink: impl Fn(DockCommand) + Send + Sync + 'static) {
        let _ = self.dock.set(Box::new(sink));
    }

    /// Connects what Start says: what's typed, what's chosen (once).
    pub fn on_start(&self, sink: impl Fn(StartCommand) + Send + Sync + 'static) {
        let _ = self.start.set(Box::new(sink));
    }

    /// Connects what the wallpaper picker says (once).
    pub fn on_wall_pick(&self, sink: impl Fn(WallSaid) + Send + Sync + 'static) {
        let _ = self.wall.set(Box::new(sink));
    }

    /// Connects what a menu says (once).
    pub fn on_menu(&self, sink: impl Fn(menu::MenuSaid) + Send + Sync + 'static) {
        let _ = self.menu.set(Box::new(sink));
    }

    /// Connects what a board says (once).
    pub fn on_board(&self, sink: impl Fn(board::BoardSaid) + Send + Sync + 'static) {
        let _ = self.board.set(Box::new(sink));
    }

    fn board_said(&self, said: board::BoardSaid) {
        if let Some(sink) = self.board.get() {
            sink(said);
        }
    }

    /// Connects what's done on all windows at once (once).
    pub fn on_overview(&self, sink: impl Fn(OverSaid) + Send + Sync + 'static) {
        let _ = self.overview.set(Box::new(sink));
    }

    fn overview_said(&self, said: OverSaid) {
        if let Some(sink) = self.overview.get() {
            sink(said);
        }
    }

    /// The keyboard is with all windows at once.
    pub fn overview_has_keys(&self) -> bool {
        let key = self::windows::OVER_KEY_WINDOW.load(Ordering::Acquire);
        // SAFETY: a plain query.
        key != 0 && unsafe { ::windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as isize == key
    }

    /// Takes the keyboard back for it, after a desktop changed under it.
    pub fn overview_take_keys(&self) {
        let key = self::windows::OVER_KEY_WINDOW.load(Ordering::Acquire);
        if key != 0 {
            nightsky_win::focus::take_forward_soon(key, |_| ());
        }
    }

    fn menu_said(&self, said: menu::MenuSaid) {
        if let Some(sink) = self.menu.get() {
            sink(said);
        }
    }

    fn wall_said(&self, said: WallSaid) {
        if let Some(sink) = self.wall.get() {
            sink(said);
        }
    }

    fn start_said(&self, command: StartCommand) {
        if let Some(sink) = self.start.get() {
            sink(command);
        }
    }

    fn dock(&self, command: DockCommand) {
        if let Some(sink) = self.dock.get() {
            sink(command);
        }
    }

    fn media(&self, command: MediaCommand) {
        if let Some(sink) = self.media.get() {
            sink(command);
        }
    }

    /// Which window hears what the pointer does on an open wheel.
    pub fn hear_wheel_pointer(&self, window: isize) {
        self::windows::WHEEL_POINTER_TO.store(window, std::sync::atomic::Ordering::Release);
    }

    pub fn show(&self, show: Show) {
        crate::vibe::sounds::heard(&show);
        let always = matches!(show, Show::Quiet | Show::Held(None) | Show::Displays | Show::Covered(_) | Show::Options(_) | Show::Status { .. } | Show::Weather(_) | Show::WeatherFailed | Show::Media(_) | Show::Lyrics(_) | Show::Load(_) | Show::Art { .. } | Show::Switcher(_) | Show::Dock(_) | Show::Nav(_) | Show::Start(_) | Show::StartData(_) | Show::StartResults { .. } | Show::WallPick(_) | Show::LookTurns { .. } | Show::Menu(_) | Show::Board(_));
        // Kept in step with `set_enabled`, which another thread may be in.
        let _lasting = match &show {
            Show::Awake(until) => {
                let mut l = self.lasting.lock().unwrap_or_else(|p| p.into_inner());
                l.awake.clone_from(until);
                Some(l)
            }
            Show::Privacy { mic, camera } => {
                let mut l = self.lasting.lock().unwrap_or_else(|p| p.into_inner());
                (l.mic, l.camera) = (*mic, *camera);
                Some(l)
            }
            Show::Activities(list) => {
                let mut l = self.lasting.lock().unwrap_or_else(|p| p.into_inner());
                l.activities.clone_from(list);
                Some(l)
            }
            _ => None,
        };
        if !always && !self.enabled.load(Ordering::Acquire) {
            return;
        }
        self.tell(show);
    }

    fn tell(&self, show: Show) {
        if self.tx.send(show).is_ok() {
            let hwnd = self.hwnd.load(Ordering::Acquire);
            if hwnd != 0 {
                // SAFETY: posting to the island's window; a stale handle only fails.
                let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut c_void)), WM_WAKE, WPARAM(0), LPARAM(0)) };
            }
        }
    }
}

#[cfg(test)]
mod lasting_tests {
    use super::*;

    #[test]
    fn what_changed_while_the_island_was_off_is_right_when_its_on_again() {
        let (tx, rx) = channel();
        let island = Island { tx, hwnd: Arc::default(), enabled: Arc::new(std::sync::atomic::AtomicBool::new(true)), media: Arc::default(), dock: Arc::default(), start: Arc::default(), wall: Arc::default(), menu: Arc::default(), board: Arc::default(), lasting: Arc::default(), overview: Arc::default() };
        let told = || rx.try_iter().collect::<Vec<_>>();
        let on = |words: &str| Show::Awake(Some(words.into()));
        let dots = |mic, camera| Show::Privacy { mic, camera };
        island.show(on("until 23:40"));
        assert_eq!(told(), [on("until 23:40")]);
        island.set_enabled(true);
        assert_eq!(told(), [], "it was on already");
        // Off, nothing of it stays, and nothing new shows.
        island.set_enabled(false);
        assert_eq!(told(), [Show::Quiet, Show::Awake(None), dots(false, false), Show::Activities(Vec::new())]);
        island.show(on("until 00:40"));
        island.show(dots(true, false));
        assert_eq!(told(), []);
        island.set_enabled(true);
        assert_eq!(told(), [on("until 00:40"), dots(true, false), Show::Activities(Vec::new())]);
        // Ended while it was off: no mark comes back, and no dot.
        island.set_enabled(false);
        island.show(Show::Awake(None));
        island.show(dots(false, false));
        told();
        island.set_enabled(true);
        assert_eq!(told()[..2], [Show::Awake(None), dots(false, false)]);
    }
}

#[cfg(test)]
mod art_tests {
    use super::Art;

    #[test]
    fn a_picture_shrinks_by_averaging_and_keeps_its_shape() {
        // Two by two blocks of grey levels, as BGRA.
        let px = |v: u8| [v, v, v, 255];
        let pixels: Vec<u8> = [0u8, 100, 200, 100, 0, 100, 200, 100, 40, 40, 80, 80, 40, 40, 80, 80].iter().flat_map(|v| px(*v)).collect();
        let art = Art { pixels, width: 4, height: 4 };
        let small = art.shrunk(2);
        assert_eq!((small.width, small.height), (2, 2));
        assert_eq!(small.pixels[..4], [50, 50, 50, 255]);
        assert_eq!(small.pixels[12..16], [80, 80, 80, 255]);
        let wide = Art { pixels: vec![9; 400 * 100 * 4], width: 400, height: 100 }.shrunk(40);
        assert_eq!((wide.width, wide.height, wide.pixels.len()), (40, 10, 40 * 10 * 4));
        // Small enough already: left as it is.
        assert_eq!(art.shrunk(96), art);
    }
}
