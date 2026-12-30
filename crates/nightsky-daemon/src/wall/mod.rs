//! What the wallpaper looks like, and every change of it: a thread of its own
//! (`nightsky-wall`) that decodes, draws on the paper and tells Windows.
//!
//! The paper (`paper.rs`) is Project Night Sky's own window on the desktop layer of
//! every screen, under the icons, as skwd-paper's wallpaper layer is: it
//! shows every still and plays every transition, and goes see-through where
//! Wallpaper Engine plays. Windows is told in the background only so the lock
//! screen, Task View and a Project Night Sky exit show the right picture; nothing waits
//! for it.
//!
//! The thread sleeps on its message queue at rest (waking every two seconds
//! to see whether something else changed the wallpaper or the screens) and
//! runs at the screen's refresh only while a change is under way. It never
//! waits on a disk or on Explorer: pictures open on a decode helper and
//! Windows is told on a shell helper, both reporting back here (`work.rs`).
//! What happens, and when, is the change machine's to say (`machine.rs`).

pub mod bake;
pub mod capture;
pub mod effects;
pub mod fit;
pub mod fx;
pub mod gpu;
pub mod live;
pub mod machine;
pub mod mask;
pub mod own;
pub mod paper;
#[cfg(test)]
mod pace;
#[cfg(test)]
mod stand_in_test;
pub mod preview;
pub mod ready;
pub mod shaders;
pub mod we;
pub mod work;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightsky_win::desktop_layer::Note;

use nightsky_theme::Motion;
use serde_json::{Value, json};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Direct3D11::ID3D11RenderTargetView;
use windows::Win32::UI::WindowsAndMessaging::{MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostThreadMessageW, QS_ALLINPUT, WM_APP, WM_QUIT};

use crate::island::pacer::Pacer;
use crate::vibe::colours::Key;
use effects::Effect;
use fit::{Exact, Fit, Place, Rect};
use fx::{Moment, Origin};
use gpu::{Gpu, Picture, Uniforms};
use machine::{Command, Event, Machine, Request};
use paper::{Paper, Shows};
use work::{Heard, Job, SetJob};

pub use machine::Taker;

const WM_WALL: u32 = WM_APP + 0x57;

/// How wallpaper changes look: the user's choices (themes no longer choose
/// the transition).
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The transition asked for: one of skwd's, "random", or `nightsky:<id>`.
    pub effect: String,
    /// How long a transition plays, in ms (50 to 10 000).
    pub effect_ms: u32,
    /// Studio effects play their own length.
    pub preset_timing: bool,
    /// The picker closes once a wallpaper is chosen.
    pub close_after_choosing: bool,
    pub motion: Motion,
    pub calm: bool,
    /// Windows' "Animation effects".
    pub animations: bool,
    pub lighter_on_battery: bool,
    /// The user's duration setting, 0.5 to 2 (Project Night Sky's own family).
    pub scale: f64,
    /// How quick changes are (Project Night Sky's own family).
    pub speed: fx::Speed,
    pub kanji: bool,
    pub origin: Origin,
    /// The fit every change asks Windows for; none keeps Windows' own.
    pub fit: Option<Fit>,
    /// The colour around a picture that doesn't fill the screen.
    pub fill: Option<u32>,
    pub exact: Exact,
    /// Each screen its own picture ("each"), or all alike.
    pub each_screen: bool,
    /// The theme's glow and edge colours (0xRRGGBB).
    pub glow: u32,
    pub edge: u32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            effect: "random".into(),
            effect_ms: nightsky_engine::EFFECT_MS,
            preset_timing: true,
            close_after_choosing: true,
            motion: Motion::Glide,
            calm: false,
            animations: true,
            lighter_on_battery: true,
            scale: 1.0,
            speed: fx::Speed::default(),
            kanji: true,
            origin: Origin::Auto,
            fit: None,
            fill: None,
            exact: Exact::Auto,
            each_screen: false,
            glow: 0xFFB000,
            edge: 0xFFFFFF,
        }
    }
}

impl Look {
    /// From `[wallpaper]` and the theme in use.
    pub fn of(settings: &nightsky_engine::WallpaperSettings, theme: &nightsky_theme::Theme, calm: bool, animations: bool) -> Self {
        Self {
            effect: settings.effect_name().to_string(),
            effect_ms: settings.effect_time(),
            preset_timing: settings.preset_timing,
            close_after_choosing: settings.close_after_choosing,
            motion: theme.motion,
            calm,
            animations,
            lighter_on_battery: settings.battery,
            scale: if settings.duration.is_finite() { settings.duration.clamp(0.5, 2.0) } else { 1.0 },
            speed: fx::Speed::from_name(&settings.speed),
            kanji: theme.kanji,
            origin: Origin::from_name(&settings.origin),
            fit: settings.fit.as_deref().and_then(Fit::from_name),
            fill: settings.fill.as_deref().and_then(nightsky_theme::parse_hex),
            exact: Exact::from_name(&settings.exact),
            each_screen: settings.screens.trim().eq_ignore_ascii_case("each"),
            glow: theme.wallpaper_glow,
            edge: theme.wallpaper_edge,
        }
    }
}

/// One change asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub path: String,
    /// Who asked: the open picker or something outside it (both play on the
    /// paper).
    pub taker: Taker,
    /// A dial "next", the rotation or a hotkey: set only where a run of them
    /// rests.
    pub quick: bool,
    /// Where it starts from (screen fractions), when the caller knows.
    pub at: Option<(f32, f32)>,
    /// The transition asked for this once (none: the picture's own, else the
    /// setting's).
    pub effect: Option<Effect>,
    /// The screens it goes to (monitor ids, as `wallpaper::monitors` names
    /// them); none means every screen.
    pub screens: Option<Vec<String>>,
}

/// What the wall thread tells Project Night Sky.
#[derive(Clone, Debug, PartialEq)]
pub enum Says {
    /// The transition's clock started (its first frame is on every screen):
    /// `seconds` long, whether the main screen changes (the look may follow
    /// it: its key is in `vibe::colours`), the picture as asked for
    /// (`path`: a file or `we:<id>`), and what each screen changing will show
    /// (`shown`), for the desk's widgets to read.
    Started { id: u64, seconds: f64, main: bool, path: String, shown: Vec<Shown> },
    /// The transition finished: the paper shows the new picture.
    Landed { id: u64, path: String },
    Failed { id: u64, why: String },
    /// A frame of the small preview `id`, as premultiplied BGRA.
    PreviewFrame { id: u64, pixels: Vec<u8>, width: u32, height: u32 },
    /// Wallpaper Engine started or stopped, by itself.
    Engine,
}

pub type Sink = Box<dyn Fn(Says) + Send>;

/// The picture a screen is changing to, as decoded for it: premultiplied
/// BGRA, and where it lands on the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// The screen's id (IDesktopWallpaper's).
    pub screen: String,
    /// The screen, in physical pixels on the virtual screen.
    pub rect: (i32, i32, i32, i32),
    pub pixels: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    pub place: Place,
}

enum Order {
    /// A change, and when it was asked for (the press).
    Change(u64, Change, Instant),
    /// Pictures to make ready ahead (the next and previous, the picker's card).
    Prepare(Vec<String>),
    /// The picker opened (true) or closed.
    Picker(bool),
    /// Wallpaper Engine's config changed: its facts are read again.
    EngineChanged,
    Abrupt,
    Look(Box<Look>),
    Preview(u64, preview::Ask),
    PreviewEnd,
}

/// The picture on the desktop as you chose it: an exact copy Project Night Sky gave
/// Windows is named by its original.
pub fn current() -> Option<String> {
    nightsky_win::wallpaper::current().map(|p| crate::wallpaper::engine_still::original_of_still(&p).unwrap_or_else(|| bake::original(&p)))
}

/// The picture file the desktop shows (an exact copy named by its original;
/// a Wallpaper Engine item's still as itself): something to read.
pub fn current_file() -> Option<String> {
    nightsky_win::wallpaper::current().map(|p| bake::original(&p))
}

/// What `nightsky status` says of it.
#[derive(Clone, Debug, Default)]
struct Status {
    changes: u64,
    last_ms: Option<u64>,
    last_transition: Option<String>,
    /// The last transition's length as played, from its clock's start.
    played_ms: Option<u64>,
    /// From the call to the clock's start (decode, upload, first frame).
    setup_ms: Option<u64>,
    /// From telling Windows to Windows naming the picture.
    hold_ms: Option<u64>,
    failed: Option<String>,
    no_gpu: bool,
    /// The last change's steps, in ms after it was asked for.
    steps: Vec<(&'static str, u64)>,
    /// The last wait on Wallpaper Engine.
    live: Option<LiveStatus>,
    /// What each screen's paper shows.
    paper: Vec<String>,
    /// Into a Wallpaper Engine item: from the call to its first frame, and
    /// what said so ("probes" or "cap").
    first_frame_ms: Option<u64>,
    first_frame_by: Option<&'static str>,
    /// Out of an item: whether its last frame was held on the paper.
    held: Option<bool>,
}

/// What `nightsky status` says of the last wait on Wallpaper Engine.
#[derive(Clone, Debug, Default, PartialEq)]
struct LiveStatus {
    /// `open <id>` or `close`.
    what: String,
    /// The rule per screen ("same window", "web", "video", "new window").
    rules: Vec<&'static str>,
    /// Which signal ended it ("config+window", "config", "cap", "closed").
    released_by: Option<&'static str>,
    /// From the call to letting go.
    hold_ms: Option<u64>,
    refused: Option<String>,
    /// Signals seen, in ms after the call.
    seen: Vec<(String, u64)>,
}

/// When each step of a change happened, for `nightsky status`.
#[derive(Clone, Debug, Default)]
struct Steps {
    asked: Option<Instant>,
    marks: Vec<(&'static str, u64)>,
}

impl Steps {
    fn begin(&mut self, pressed: Instant) {
        self.asked = Some(pressed);
        self.marks.clear();
    }

    fn mark(&mut self, what: &'static str) {
        if let Some(at) = self.asked
            && self.marks.len() < 32
        {
            self.marks.push((what, at.elapsed().as_millis() as u64));
        }
    }
}

/// A handle to the wall thread.
#[derive(Clone)]
pub struct Wall {
    orders: Sender<Order>,
    thread: Arc<AtomicU32>,
    ids: Arc<AtomicU64>,
    shell_ready: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
}

impl Wall {
    pub fn start(look: Look, says: Sink) -> Self {
        let (orders, heard) = channel();
        let thread = Arc::new(AtomicU32::new(0));
        let shell_ready = Arc::new(AtomicBool::new(true));
        let status = Arc::new(Mutex::new(Status::default()));
        let wall = Self { orders, thread: thread.clone(), ids: Arc::new(AtomicU64::new(1)), shell_ready: shell_ready.clone(), status: status.clone() };
        let (ready, started) = channel();
        let spawned = std::thread::Builder::new().name("nightsky-wall".into()).spawn(move || run(heard, look, says, thread, shell_ready, status, ready));
        if spawned.is_ok() {
            let _ = started.recv_timeout(Duration::from_secs(2));
        }
        wall
    }

    fn send(&self, order: Order) {
        if self.orders.send(order).is_ok() {
            wake(self.thread.load(Ordering::Acquire));
        }
    }

    /// Changes the wallpaper; the id comes back in what it `Says`.
    pub fn change(&self, change: Change) -> u64 {
        self.change_at(change, Instant::now())
    }

    /// Changes the wallpaper, asked for at `pressed` (a key or the dial):
    /// its steps are timed from there.
    pub fn change_at(&self, change: Change, pressed: Instant) -> u64 {
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        self.send(Order::Change(id, change, pressed));
        id
    }

    /// Makes these pictures ready ahead, at background priority, so a change
    /// to one starts at once: the newest list wins, and what isn't on it is
    /// let go (the picture shown now is always kept, as the old side).
    pub fn prepare(&self, paths: Vec<String>) {
        self.send(Order::Prepare(paths));
    }

    /// The picker opened, or closed: while it's open the graphics card is
    /// there, so the first transition starts at once.
    pub fn picker(&self, open: bool) {
        self.send(Order::Picker(open));
    }

    /// Wallpaper Engine's config.json was written: what it plays is read again.
    pub fn engine_changed(&self) {
        self.send(Order::EngineChanged);
    }

    /// Plays a transition over and over without changing anything, until
    /// [`Wall::preview_end`] or a change; the id comes back with its frames.
    /// On a screen it plays on the paper, behind everything.
    pub fn preview(&self, ask: preview::Ask) -> u64 {
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        self.send(Order::Preview(id, ask));
        id
    }

    /// The preview ends; the paper shows the wallpaper again.
    pub fn preview_end(&self) {
        self.send(Order::PreviewEnd);
    }

    /// Kept for callers from before the paper: the picker draws nothing of
    /// its own now, so there is nothing to take.
    pub fn taken(&self, _id: u64) {}

    /// Sleep, lock or a screen change: whatever is under way lands now.
    pub fn abrupt(&self) {
        self.send(Order::Abrupt);
    }

    /// Explorer restarted (the paper's windows come back by themselves).
    pub fn shell_lost(&self) {
        self.send(Order::Abrupt);
    }

    pub fn update(&self, look: Look) {
        self.send(Order::Look(Box::new(look)));
    }

    /// Whether the desktop shows the last picture asked for: the paper does
    /// once its transition is over.
    pub fn shell_ready(&self) -> bool {
        self.shell_ready.load(Ordering::Acquire)
    }

    pub fn status_json(&self) -> Value {
        self.status
            .lock()
            .map(|s| {
                let steps: Vec<Value> = s.steps.iter().map(|(w, ms)| json!([w, ms])).collect();
                let live = s.live.as_ref().map(|l| {
                    let seen: Vec<Value> = l.seen.iter().map(|(w, ms)| json!([w, ms])).collect();
                    json!({ "what": l.what, "rules": l.rules, "released_by": l.released_by, "hold_ms": l.hold_ms, "refused": l.refused, "seen": seen })
                });
                json!({ "changes": s.changes, "last_ms": s.last_ms, "transition": s.last_transition, "played_ms": s.played_ms, "setup_ms": s.setup_ms, "hold_ms": s.hold_ms, "failed": s.failed, "no_gpu": s.no_gpu, "shell_ready": self.shell_ready(), "steps": steps, "engine": live, "paper": s.paper, "first_frame_ms": s.first_frame_ms, "first_frame_by": s.first_frame_by, "held": s.held })
            })
            .unwrap_or(Value::Null)
    }
}

fn wake(thread: u32) {
    if thread != 0 {
        // SAFETY: a message to the wall thread's own queue.
        let _ = unsafe { PostThreadMessageW(thread, WM_WALL, WPARAM(0), LPARAM(0)) };
    }
}

/// One screen while a change is under way.
struct Screen {
    monitor: String,
    rect: Rect,
    from: Option<Picture>,
    to: Option<Picture>,
    from_place: Option<Place>,
    to_place: Option<Place>,
    /// The new picture's file and fit, to keep it once it lands.
    to_of: Option<(String, Fit)>,
    /// The old side is Wallpaper Engine playing under the paper: see-through.
    from_clear: bool,
    /// The new side is Wallpaper Engine opening under the paper: see-through.
    to_clear: bool,
    /// How far the new side is Wallpaper Engine itself under the paper, not
    /// its still (0 to 1, linear): it opened while the transition plays.
    live: f32,
    /// The old side is a frame of ours the old item showed through.
    seen_through: bool,
    /// Each side drawn screen-size as it shows (fit and fill), for skwd's
    /// effects, which take whole textures.
    plates: Option<(Option<Picture>, Option<Picture>)>,
}

impl Screen {
    fn new(monitor: String, rect: Rect) -> Self {
        Self { monitor, rect, from: None, to: None, from_place: None, to_place: None, to_of: None, from_clear: false, to_clear: false, live: 0.0, seen_through: false, plates: None }
    }

    fn at(&self) -> (i32, i32, i32, i32) {
        (self.rect.x.round() as i32, self.rect.y.round() as i32, self.rect.w.round() as i32, self.rect.h.round() as i32)
    }
}

/// The picture a screen shows, kept on the card: the old side of the next
/// change, with nothing to decode.
#[derive(Clone)]
struct Kept {
    monitor: String,
    rect: Rect,
    /// The file as asked for (an exact copy's original).
    path: String,
    fit: Fit,
    picture: Picture,
    place: Place,
}

/// How a transition plays.
#[derive(Clone, Copy, Debug, PartialEq)]
struct How {
    effect: Effect,
    seconds: f64,
    /// Project Night Sky's own family: its ease and cel steps; skwd's run linear.
    ease: Option<(fx::Ease, u32)>,
    seed: f32,
    origin: (f32, f32),
}

impl How {
    fn eased(&self, p: f64) -> f32 {
        match self.ease {
            Some((ease, steps)) => {
                let mut q = ease.at(p);
                if steps > 1 && q < 1.0 {
                    q = (q * f64::from(steps)).floor() / f64::from(steps);
                }
                q as f32
            }
            None => p as f32,
        }
    }
}

/// What plays for the change under way.
#[derive(Clone, Debug)]
struct Playing {
    id: u64,
    /// The picture, as asked for: the machine has let go of the change by
    /// the time it says it finished.
    path: String,
    how: How,
    /// The transition is over, on the item's still: only a fade to the item
    /// is left ([`State::wake_under`]).
    waking: bool,
    /// Wallpaper Engine didn't take the item: it stays its still.
    refused: bool,
    asked: Instant,
    screens: Option<Vec<String>>,
    /// What it does about Wallpaper Engine.
    plan: live::Plan,
    /// The facts it was planned on (for the old items' stills).
    facts: Value,
}

impl Playing {
    /// What is drawn now: its transition, then the fade to the item.
    fn draws(&self) -> How {
        if self.waking { How { effect: effects::PLAIN, ease: None, ..self.how } } else { self.how }
    }
}

/// A change waiting for Wallpaper Engine's facts before it starts.
struct Asking {
    id: u64,
    change: Change,
    pressed: Instant,
    since: Instant,
    facts: Option<Value>,
}

/// How long a change waits for the facts (a Wallpaper Engine item, which
/// can't be planned without them, waits longer).
const FACTS_WAIT: Duration = Duration::from_millis(250);
const FACTS_WAIT_ITEM: Duration = Duration::from_secs(2);
/// How often the thread looks, at rest, whether something else changed the
/// wallpaper or the screens.
const POLL: Duration = Duration::from_secs(2);
/// How long the graphics card stays after it was last needed, with nothing of
/// the paper's to show.
const CARD_AFTER: Duration = Duration::from_secs(5 * 60);
/// How long Windows may take to name a picture before the paper believes
/// what it says again.
const SETTLE: Duration = Duration::from_secs(7);
/// Decodes for the paper at rest (what Windows shows) count down from here,
/// apart from changes' ids.
const RECONCILE_IDS: u64 = u64::MAX / 2;

/// Wallpaper Engine called for a change, until it draws.
struct Waiting {
    id: u64,
    hold: live::Hold,
    /// (monitor, location, the item's folder key) opening; (monitor, location) closing.
    opens: Vec<(String, String, String)>,
    closes: Vec<(String, String)>,
    /// Where each screen is, for the windows' events.
    rects: Vec<we::ScreenRect>,
    hooks: Option<we::Hooks>,
    called: Instant,
    /// The compositor's frame when the last closed window went.
    gone_frame: Option<u64>,
}

/// A preview playing (or waiting for its pictures).
struct Previewing {
    id: u64,
    ask: preview::Ask,
    how: How,
    /// Old to new, and new to old (played back).
    there: Option<Screen>,
    back: Option<Screen>,
    /// The paper's sheet it plays on, and what that showed before.
    sheet: Option<(usize, Shows)>,
    canvas: Option<Picture>,
    /// When it began playing (its pictures in).
    since: Option<Instant>,
    sent: Option<Instant>,
}

/// Which of the screens there are (by id) a change goes to: every one, or
/// those asked for that are still there.
pub fn targets(all: &[String], wanted: Option<&[String]>) -> Vec<usize> {
    match wanted {
        None => (0..all.len()).collect(),
        Some(w) => (0..all.len()).filter(|&i| w.iter().any(|m| nightsky_win::wallpaper::same_screen(m, &all[i]))).collect(),
    }
}

/// The item Wallpaper Engine plays on `monitor`, by the facts, when it runs
/// and its still is named.
fn item_on(facts: &Value, monitor: &str) -> Option<Value> {
    if !facts["running"].as_bool().unwrap_or(false) {
        return None;
    }
    facts["screens"].as_array()?.iter().find(|s| s["screen"].as_str().is_some_and(|m| nightsky_win::wallpaper::same_screen(m, monitor)) && s["item"].is_string() && s["still"].is_string()).cloned()
}

/// What Wallpaper Engine is told for a change, and what to wait for: the
/// calls, the screens it opens on (monitor, location, item), and those it
/// closes (monitor, location).
type Calls = (Vec<crate::wallpaper::engine::Control>, Vec<(String, String, String)>, Vec<(String, String)>);

fn calls_for(plan: &live::Plan, facts: &Value) -> Calls {
    use crate::wallpaper::engine::{Control, item_key};
    let project = facts["target"]["project"].as_str().unwrap_or_default().to_string();
    let mut calls = Vec::new();
    let mut opens = Vec::new();
    let mut closes = Vec::new();
    for (monitor, location) in plan.closes() {
        calls.push(Control::Close { location: location.clone() });
        closes.push((monitor, location));
    }
    if !project.is_empty() {
        for (monitor, location) in plan.opens() {
            calls.push(Control::Open { project: std::path::PathBuf::from(&project), location: location.clone() });
            opens.push((monitor, location, item_key(&project)));
        }
        // Played at once: an item opened under the paper was seen not to draw
        // until told to (see the paper-layer notes); harmless when it would
        // play anyway (12-16 ms).
        if !opens.is_empty() {
            calls.push(Control::Play);
        }
    }
    (calls, opens, closes)
}

/// The compositor's frame count.
fn composed() -> Option<u64> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
    let mut info = DWM_TIMING_INFO { cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    // SAFETY: fills a local.
    unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut info) }.ok()?;
    Some(info.cFrame)
}

fn colour(rgb: u32, a: f32) -> [f32; 4] {
    [((rgb >> 16) & 0xFF) as f32 / 255.0, ((rgb >> 8) & 0xFF) as f32 / 255.0, (rgb & 0xFF) as f32 / 255.0, a]
}

fn position_of(fit: Fit) -> nightsky_win::wallpaper::Position {
    use nightsky_win::wallpaper::Position as P;
    match fit {
        Fit::Fill => P::Fill,
        Fit::Fit => P::Fit,
        Fit::Stretch => P::Stretch,
        Fit::Tile => P::Tile,
        Fit::Centre => P::Center,
        Fit::Span => P::Span,
    }
}

pub(crate) fn fit_of(p: nightsky_win::wallpaper::Position) -> Fit {
    use nightsky_win::wallpaper::Position as P;
    match p {
        P::Fill => Fit::Fill,
        P::Fit => Fit::Fit,
        P::Stretch => Fit::Stretch,
        P::Tile => Fit::Tile,
        P::Center => Fit::Centre,
        P::Span => Fit::Span,
    }
}

/// A transition's uniforms for one screen (Project Night Sky's own shaders).
#[allow(clippy::too_many_arguments)]
pub fn uniforms(size: (u32, u32), progress: f32, from: Option<&Place>, to: Option<&Place>, fill_from: u32, fill_to: u32, look: &Look, seed: f32, seconds: f32, origin: (f32, f32), opacity: f32) -> Uniforms {
    let mut u = Uniforms::whole(size, progress);
    let screen = (f64::from(size.0), f64::from(size.1));
    u.head[2] = seed;
    u.head[3] = seconds;
    let mut tiles = 0.0;
    if let Some(p) = from {
        u.from_place = p.uniform(screen);
        if p.tile {
            tiles += 1.0;
        }
    }
    if let Some(p) = to {
        u.to_place = p.uniform(screen);
        if p.tile {
            tiles += 2.0;
        }
    }
    u.from_fill = colour(fill_from, 1.0);
    u.to_fill = colour(fill_to, 1.0);
    u.origin = [origin.0, origin.1, 1.0, 0.0];
    u.tint = colour(look.glow, 1.0);
    u.edge = colour(look.edge, 1.0);
    u.flash = colour(look.edge, 1.0);
    u.own = [if from.is_some() { 1.0 } else { 0.0 }, if to.is_some() { 1.0 } else { 0.0 }, opacity, tiles];
    u
}

/// One picture as the desktop shows it, at its fit, with the fill around it.
fn draw_still(gpu: &mut Gpu, rtv: &ID3D11RenderTargetView, size: (u32, u32), picture: &Picture, place: &Place, fill: u32, look: &Look) -> windows::core::Result<()> {
    let u = uniforms(size, 1.0, None, Some(place), fill, fill, look, 0.0, 0.0, (0.5, 0.5), 1.0);
    gpu.draw(rtv, size, "fade", &u, None, Some(picture))
}

/// A side drawn screen-size as it shows, for skwd's effects.
fn plate(gpu: &mut Gpu, picture: &Picture, place: &Place, size: (u32, u32), fill: u32, look: &Look) -> windows::core::Result<Picture> {
    let canvas = gpu.canvas(size)?;
    let rtv = canvas.target(gpu)?;
    draw_still(gpu, &rtv, size, picture, place, fill, look)?;
    Ok(canvas)
}

/// One frame of a screen's transition at linear progress `p`.
#[allow(clippy::too_many_arguments)]
fn render(gpu: &mut Gpu, fx: &mut effects::Skwd, s: &mut Screen, how: &How, p: f64, rtv: &ID3D11RenderTargetView, size: (u32, u32), fill: u32, look: &Look, seconds: f32) -> windows::core::Result<()> {
    let from = if s.from_clear { None } else { s.from.as_ref().zip(s.from_place.as_ref()) };
    let to = if s.to_clear { None } else { s.to.as_ref().zip(s.to_place.as_ref()) };
    match how.effect {
        Effect::NightSky(t) => {
            let u = uniforms(size, how.eased(p), from.map(|x| x.1), to.map(|x| x.1), fill, fill, look, how.seed, seconds, how.origin, 1.0);
            gpu.draw(rtv, size, t.id(), &u, from.map(|x| x.0), to.map(|x| x.0))
        }
        Effect::Skwd(name) => {
            if s.plates.is_none() {
                let a = match from {
                    Some((pic, place)) => Some(plate(gpu, pic, place, size, fill, look)?),
                    None => None,
                };
                let b = match to {
                    Some((pic, place)) => Some(plate(gpu, pic, place, size, fill, look)?),
                    None => None,
                };
                s.plates = Some((a, b));
            }
            let (a, b) = s.plates.as_ref().map_or((None, None), |(a, b)| (a.as_ref(), b.as_ref()));
            match (a, b) {
                (Some(a), Some(b)) if s.live > 0.0 && s.live < 1.0 => fx.draw_turning(gpu.context(), rtv, size, name, p as f32, a.view(), b.view(), s.live),
                _ => fx.draw(gpu.context(), rtv, size, name, p as f32, a.map(Picture::view), b.filter(|_| s.live < 1.0).map(Picture::view)),
            }
        }
    }
}

/// A reconcile's decode: the sheet, the picture and its fit.
type Reconciled = (usize, String, Fit);

/// Into an item: the first-frame rule for change `id`, read on one screen.
type Probing = (u64, capture::FirstFrame, (i32, i32, i32, i32));

/// The paper's sheet for a screen.
fn sheet_of(paper: &Paper, monitor: &str, rect: Rect) -> Option<usize> {
    paper.sheets.iter().position(|s| nightsky_win::wallpaper::same_screen(&s.monitor, monitor) && s.rect == rect)
}

/// Whether a window is shown (a plain read of its style; nothing is sent).
fn visible(hwnd: isize) -> bool {
    // SAFETY: reads a window's style bits.
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(windows::Win32::Foundation::HWND(hwnd as *mut core::ffi::c_void)) }.as_bool()
}

/// The screens' rectangles as Windows lays them out now (no call into
/// Explorer): a screen added, moved or rescaled shows here.
fn displays() -> Vec<(i32, i32, i32, i32)> {
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    use windows::core::BOOL;
    unsafe extern "system" fn each(_: HMONITOR, _: HDC, r: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the list below, alive for the call; `r` is Windows'.
        unsafe {
            let list = &mut *(data.0 as *mut Vec<(i32, i32, i32, i32)>);
            let r = *r;
            list.push((r.left, r.top, r.right - r.left, r.bottom - r.top));
        }
        BOOL(1)
    }
    let mut list: Vec<(i32, i32, i32, i32)> = Vec::new();
    // SAFETY: the callback only pushes to the list, which outlives the call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut list as *mut _ as isize));
    }
    list.sort_unstable();
    list
}

/// Another live wallpaper host, whose way the paper stays out of at rest: ours
/// (known without a look) or Lively (a scan of the processes, about 4 ms).
fn other_live() -> bool {
    crate::wallpaper::live::host_up() || crate::wallpaper::lively::running()
}

/// Whether Wallpaper Engine runs now.
fn engine_runs() -> bool {
    #[cfg(test)]
    if let Some(told) = stand_in_test::engine() {
        return told["running"] == true;
    } else if tests::NO_ENGINE.load(Ordering::Relaxed) {
        return false;
    }
    crate::wallpaper::engine::running()
}

/// How often the wall looks whether a Wallpaper Engine just started has drawn.
const STARTED_POLL: Duration = Duration::from_millis(250);

/// How often the wall looks for Lively while nothing happens; a change looks
/// at once.
const LIVELY_POLL: Duration = Duration::from_secs(10);

/// How long after the graphics card couldn't be had it's asked for again.
const GPU_AGAIN: Duration = Duration::from_secs(30);

/// Nanoseconds now, for a random pick.
fn nanos() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
}

/// How long the paper holds the old side for an item's first frame.
fn first_frame_limit(plan: &live::Plan) -> f64 {
    let limit = if plan.target.as_ref().is_some_and(|t| t.kind == live::ItemKind::Video) { machine::VIDEO_LIMIT } else { machine::LIVE_LIMIT };
    // Held on its own still, a longer wait isn't seen.
    if plan.step == Some(live::Step::After) { limit + 1.0 } else { limit }
}

/// The transition a change plays, from what was asked (the change's own,
/// the picture's own, the setting), and how long.
#[allow(clippy::too_many_arguments)]
fn how_for(asked: &str, look: &Look, moment: &Moment, nanos: u64, lately: &[&str], id: u64, origin: (f32, f32)) -> Option<How> {
    let performance = moment.battery_saver && moment.lighter_on_battery;
    let effect = effects::choose(asked, nanos, lately, performance);
    let seed = ((id.wrapping_mul(0x9E37_79B9) >> 8) % 1000) as f32 / 1000.0;
    match effect {
        Effect::Skwd(name) => Some(How { effect, seconds: f64::from(effects::duration_ms(name, look.effect_ms, look.preset_timing)) / 1000.0, ease: None, seed, origin }),
        Effect::NightSky(t) => {
            // Reduced motion and battery saver don't stop a transition.
            let m = Moment { calm: false, animations: true, battery_saver: false, no_motion: false, ..*moment };
            let c = fx::choose(t, &m)?;
            let seconds = if look.preset_timing || look.effect_ms == 0 { c.seconds } else { f64::from(look.effect_ms) / 1000.0 };
            Some(How { effect: Effect::NightSky(c.t), seconds, ease: Some((c.ease, c.steps)), seed, origin })
        }
    }
}

struct State {
    look: Look,
    says: Sink,
    machine: Machine,
    clock: Instant,
    gpu: Option<Gpu>,
    gpu_failed: bool,
    /// When it did: it's asked for again a while after.
    gpu_failed_at: Instant,
    /// The paper's own drawing (stills, the fade; skwd's effects).
    fx: Option<effects::Skwd>,
    paper: Paper,
    layer_rx: Receiver<Note>,
    screens: Vec<Screen>,
    decode: Sender<(u64, Vec<Job>)>,
    decoded: Receiver<Heard>,
    shell: Sender<SetJob>,
    shell_heard: Receiver<Heard>,
    /// What plays, by request id (the current and a waiting one).
    playing: Vec<Playing>,
    /// The last transitions played, so random ones don't come again soon.
    lately: Vec<&'static str>,
    /// Each change's key: its picture's colour, and light or dark.
    keys: Vec<(u64, Option<Key>)>,
    /// Each change's new pictures, for [`Says::Started`].
    shown: Vec<(u64, Vec<Shown>)>,
    /// Exact copies drawn, waiting for their set.
    bakes: Vec<(u64, bake::Baked)>,
    /// The request id Windows was last given, and whether it has named it
    /// since (until then what Windows says is the picture before).
    set_id: Option<u64>,
    settled: bool,
    set_from: Option<Instant>,
    shell_ready: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
    steps: Steps,
    thread_id: u32,
    preview: Option<Previewing>,
    /// The Wallpaper Engine helper.
    we: Sender<we::Want>,
    we_said: Receiver<we::Said>,
    /// Changes waiting for its facts, oldest first.
    asking: std::collections::VecDeque<Asking>,
    /// Project Night Sky's own calls of the last moments (count over a late config).
    asked: Vec<live::Asked>,
    /// Wallpaper Engine called, until it draws.
    waiting: Option<Waiting>,
    /// Its facts as last read (what plays where): a change to a picture
    /// starts on these at once, and they are read again after each change
    /// and whenever its config is written.
    facts: Option<Value>,
    /// The screens, Windows' fit and fill, as last read (never per frame).
    monitors: Vec<(String, Rect)>,
    shell_fit: Fit,
    before_fit: Option<Fit>,
    /// The fit the picture changing to keeps of its own (its This wallpaper page).
    own_fit: Option<Fit>,
    /// The fit Windows had before a picture's own fit replaced it (`own::usual`).
    usual_fit: Option<Fit>,
    fill: u32,
    /// Whether there is a card to make pictures ahead for.
    card: Arc<AtomicBool>,
    /// When the card was last asked for, and whether the picker, which wants
    /// it, is open ([`State::card_rests`]).
    needed_at: Instant,
    picker: bool,
    /// The round of cutouts the kept pictures' masks came from.
    masks_at: u64,
    /// Pictures made ahead during a change, put on the card once it is over.
    unloaded: Vec<ready::Decoded>,
    ahead: Sender<Vec<ready::Job>>,
    ahead_heard: Receiver<ready::Back>,
    /// Pictures made ahead, and the files last asked for.
    ready: Vec<ready::Made>,
    to_ready: ready::Ahead,
    /// Each screen's picture as the paper shows it.
    kept: Vec<Kept>,
    /// The exact copy's own decode (HighQualityCubic), apart from the quick one.
    exact: Sender<(u64, Vec<Job>)>,
    exact_heard: Receiver<Heard>,
    /// An exact copy being made for this change, its screens' rectangles;
    /// Windows is told only once it is.
    baking: Option<(u64, Vec<Rect>)>,
    held_set: Option<Request>,
    /// The new picture's facts, by change.
    new_facts: Option<(u64, nightsky_win::picture::Facts)>,
    /// A change whose pictures were all ready when it started.
    ready_now: Option<u64>,
    /// The change whose first frame is presented, until every sheet shows it.
    priming: Option<u64>,
    /// The change the paper draws, its last progress, and when its clock started.
    drawing: Option<u64>,
    last_p: f64,
    clock_at: Option<Instant>,
    /// The paper shows a frozen frame (a change cut short); the frozen
    /// change's new pictures, put back if the next one fails.
    frozen: bool,
    thawed: Vec<Kept>,
    /// Says::Started was sent for this change.
    started_id: Option<u64>,
    /// At rest: when to look again at what Windows shows and the screens.
    poll_at: Instant,
    drawn: nightsky_win::wallpaper::Transcoded,
    layout: Vec<(i32, i32, i32, i32)>,
    /// What the paper decodes at rest, by sheet: (id, [(sheet, file, fit)]).
    reconciling: Option<(u64, Vec<Reconciled>)>,
    reconcile_id: u64,
    /// The paper should look again once nothing is under way.
    reconcile_due: bool,
    /// The capture of the desktop layer, while a change into or out of
    /// Wallpaper Engine needs it.
    watch: Option<capture::Watch>,
    /// Into an item: the first-frame rule, for change `id`, read on this screen.
    first: Option<Probing>,
    /// nightsky-live or Lively runs (the paper keeps out of their way).
    other_live: bool,
    /// Lively, as last seen, and when to look again.
    lively: bool,
    lively_at: Instant,
    /// Wallpaper Engine started while a still was up: it stays until the live
    /// wallpaper has drawn.
    engine_started: Option<live::Started>,
}

impl State {
    fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64()
    }

    fn moment(&self, change: &Change, plan: &live::Plan) -> Moment {
        Moment { quick: change.quick, live_from: plan.live_from(), live_to: plan.step == Some(live::Step::First), ..self.moment_now() }
    }

    fn moment_now(&self) -> Moment {
        Moment {
            motion: self.look.motion,
            calm: self.look.calm,
            animations: self.look.animations,
            battery_saver: nightsky_win::power::saver_on(),
            lighter_on_battery: self.look.lighter_on_battery,
            live_from: false,
            live_to: false,
            quick: false,
            scale: self.look.scale,
            speed: self.look.speed,
            kanji: self.look.kanji,
            no_motion: self.gpu_failed,
        }
    }

    fn order(&mut self, order: Order) {
        match order {
            Order::Change(id, change, pressed) => self.ask_facts(id, change, pressed),
            Order::Prepare(paths) => self.prepare(paths),
            Order::Picker(open) => {
                self.picker = open;
                self.needed_at = Instant::now();
                if open && self.gpu_now() {
                    self.catch_up();
                }
            }
            Order::EngineChanged => self.read_facts(),
            Order::Abrupt => {
                self.step(Event::Abrupt);
                // A screen may have come or gone.
                if !self.machine.busy() {
                    self.read_shell();
                    self.reconcile_due = true;
                }
            }
            Order::Look(look) => {
                let fill_changed = look.fill != self.look.fill;
                self.look = *look;
                if fill_changed {
                    // The colour around a picture is drawn by the paper.
                    for s in &mut self.paper.sheets {
                        if matches!(s.shows, Shows::Still { .. }) {
                            s.shows = Shows::Nothing;
                        }
                    }
                    self.reconcile_due = true;
                }
            }
            Order::Preview(id, ask) => self.preview_start(id, ask),
            Order::PreviewEnd => self.preview_end(),
        }
    }

    /// What plays where decides how a change is made: a change to a picture
    /// starts at once on Wallpaper Engine's facts as last read; a change to
    /// one of its items waits for that item's facts.
    fn ask_facts(&mut self, id: u64, change: Change, pressed: Instant) {
        let target = change.path.strip_prefix("we:").map(str::to_string);
        if target.is_none()
            && self.asking.is_empty()
            && let Some(facts) = self.facts.clone()
        {
            self.change(id, change, Some(facts), pressed);
            return;
        }
        if self.we.send(we::Want::Facts { id, target }).is_err() {
            self.change(id, change, None, pressed);
            return;
        }
        self.asking.push_back(Asking { id, change, pressed, since: Instant::now(), facts: None });
        // Made while Wallpaper Engine is asked, if it had been let go.
        let _ = self.gpu_now();
    }

    /// Reads Wallpaper Engine's facts again, on its helper (id 0: no change waits).
    fn read_facts(&mut self) {
        let _ = self.we.send(we::Want::Facts { id: 0, target: None });
    }

    /// Reads the screens, Windows' fit and its fill colour again: at the
    /// start, after each change lands, and when a screen may have changed.
    fn read_shell(&mut self) {
        self.monitors = nightsky_win::wallpaper::monitors()
            .into_iter()
            .map(|m| (m.id, Rect::new(f64::from(m.rect.0), f64::from(m.rect.1), f64::from(m.rect.2), f64::from(m.rect.3))))
            .filter(|(_, r)| r.w > 0.0 && r.h > 0.0)
            .collect();
        self.shell_fit = nightsky_win::wallpaper::position().map_or(Fit::Fill, fit_of);
        self.before_fit = bake::fit_before().as_deref().and_then(Fit::from_name);
        self.usual_fit = own::usual();
        self.fill = nightsky_win::wallpaper::background().unwrap_or(0);
        self.layout = displays();
        // What was kept for a screen that went, or moved, is no use.
        let screens = self.monitors.clone();
        let here = |m: &str, r: Rect| screens.iter().any(|(id, rect)| nightsky_win::wallpaper::same_screen(id, m) && *rect == r);
        self.kept.retain(|k| here(&k.monitor, k.rect));
        self.ready.retain(|m| screens.iter().any(|(_, r)| *r == m.rect));
        if !self.machine.busy() && self.preview.is_none() {
            self.paper.screens(&screens);
        }
    }

    /// Changes whose facts came (or whose wait ran out) start, in order.
    fn start_asked(&mut self) {
        while let Some(front) = self.asking.front() {
            let wait = if front.change.path.starts_with("we:") { FACTS_WAIT_ITEM } else { FACTS_WAIT };
            if front.facts.is_none() && front.since.elapsed() < wait {
                break;
            }
            let Some(a) = self.asking.pop_front() else { break };
            if a.facts.is_none() {
                crate::log::info("wallpaper: Wallpaper Engine's facts didn't come in time");
            }
            self.change(a.id, a.change, a.facts, a.pressed);
        }
    }

    /// What Wallpaper Engine does for this change (a refusal fails it
    /// before anything moves).
    fn plan_for(&self, change: &Change, facts: Option<&Value>) -> Result<live::Plan, String> {
        if facts.is_none() && change.path.starts_with("we:") {
            return Err("Wallpaper Engine didn't answer in time".into());
        }
        let null = Value::Null;
        let v = facts.unwrap_or(&null);
        let now = self.now();
        let facts = live::Facts::from_json(v).with_asked(&self.asked, now);
        let ids: Vec<String> = if facts.screens.is_empty() { self.monitors.iter().map(|(m, _)| m.clone()).collect() } else { facts.screens.iter().map(|s| s.monitor.clone()).collect() };
        let monitors: Vec<String> = targets(&ids, change.screens.as_deref()).into_iter().map(|i| ids[i].clone()).collect();
        let target = match change.path.strip_prefix("we:") {
            Some(_) if facts.installed && facts.running && v["target"].is_null() => return Err("That item isn't in Wallpaper Engine's library".into()),
            Some(id) => Some(live::Target {
                id: id.to_string(),
                kind: live::ItemKind::of(v["target"]["kind"].as_str().unwrap_or_default()),
                still: v["target"]["still"].as_str().unwrap_or_default().to_string(),
                scheme: v["target"]["scheme"].as_u64().map(|c| c as u32),
                sharp: crate::wallpaper::engine_still::Source::from_json(&v["target"]).is_some_and(|s| !crate::wallpaper::engine_still::small(&s)),
            }),
            None => None,
        };
        if target.as_ref().is_some_and(|t| t.still.is_empty()) && facts.running {
            return Err("That Wallpaper Engine item has no preview".into());
        }
        live::plan(&facts, &monitors, target).map_err(|r| r.why())
    }

    /// What can be drawn of the transition asked for: all of them on a
    /// graphics card, the fade where Windows draws in software (sand takes
    /// seconds a frame there), and only Project Night Sky's own and the fade if skwd's
    /// couldn't be made.
    fn playable(&mut self, asked: String) -> String {
        if !self.gpu_now() {
            return asked;
        }
        let software = self.gpu.as_ref().is_some_and(|g| g.software);
        let skwds = self.fx.as_ref().is_some_and(effects::Skwd::whole);
        if software || (!skwds && !asked.trim().starts_with(effects::NIGHTSKY)) { effects::PLAIN.name() } else { asked }
    }

    /// The paper can play now: its windows, a graphics card, and nothing
    /// that stops drawing (a locked session changes at once).
    fn can_play(&mut self) -> bool {
        self.gpu_now() && self.fx.is_some() && self.paper.usable() && !nightsky_win::power::session_locked()
    }

    fn change(&mut self, id: u64, change: Change, facts: Option<Value>, pressed: Instant) {
        self.steps.begin(pressed);
        self.steps.mark("asked");
        if self.monitors.is_empty() {
            self.read_shell();
        }
        self.preview_end();
        // What the picture keeps of its own: its transition, unless this
        // change asks for one, and its fit.
        let own = own::of(&change.path);
        self.own_fit = own.fit;
        let plan = match self.plan_for(&change, facts.as_ref()) {
            Ok(p) => p,
            Err(why) => {
                crate::log::info(format!("wallpaper: {why}"));
                if let Ok(mut s) = self.status.lock() {
                    s.failed = Some(why.clone());
                }
                (self.says)(Says::Failed { id, why });
                return;
            }
        };
        if plan.step.is_some() {
            self.steps.mark(if plan.live_from() { "out of a live item" } else { "into an item" });
        }
        // A change under way on other screens can't carry on into this one:
        // it lands now.
        if self.machine.busy() && !self.screens.is_empty() {
            let ids: Vec<String> = self.monitors.iter().map(|(m, _)| m.clone()).collect();
            let going: Vec<String> = targets(&ids, change.screens.as_deref()).into_iter().map(|i| ids[i].clone()).collect();
            let same = going.len() == self.screens.len() && self.screens.iter().all(|s| going.iter().any(|g| nightsky_win::wallpaper::same_screen(g, &s.monitor)));
            if !same {
                self.step(Event::Abrupt);
            }
        }
        let moment = self.moment(&change, &plan);
        let asked = change
            .effect
            .or(own.effect)
            .map_or_else(|| self.look.effect.clone(), Effect::name);
        let origin = change.at.unwrap_or((0.5, 0.5));
        let play = self.can_play();
        let how = how_for(&self.playable(asked), &self.look, &moment, nanos(), &self.lately, id, origin)
            .filter(|_| play);
        if let Some(How { effect: Effect::Skwd(name), .. }) = how {
            self.lately.push(name);
            if self.lately.len() > effects::LATELY {
                self.lately.remove(0);
            }
        }
        let how_now = how.unwrap_or(How { effect: effects::PLAIN, seconds: 0.0, ease: None, seed: 0.0, origin });
        self.playing.retain(|p| self.machine.current().is_some_and(|c| c.id == p.id) || self.drawing == Some(p.id));
        // Windows is given an item's still; the change is named by the item.
        let given = plan.target.as_ref().map_or_else(|| change.path.clone(), |t| t.still.clone());
        let step = plan.step;
        let first_frame = first_frame_limit(&plan);
        self.playing.push(Playing { id, path: change.path.clone(), how: how_now, waking: false, refused: false, asked: pressed, screens: change.screens.clone(), plan, facts: facts.unwrap_or(Value::Null) });
        let request = Request { id, path: given, duration: how.map_or(0.0, |h| h.seconds), taker: change.taker, set_delay: if change.quick { 0.6 } else { 0.0 }, engine: step, first_frame, blends: matches!(how_now.effect, Effect::Skwd(_)), early: true };
        self.step(Event::Want(request));
    }

    fn playing(&self, id: u64) -> Option<Playing> {
        self.playing.iter().find(|p| p.id == id).cloned()
    }

    fn step(&mut self, event: Event) {
        let now = self.now();
        let was = self.machine.stage();
        let commands = self.machine.step(event, now);
        let stage = self.machine.stage();
        if stage != was {
            self.steps.mark(match stage {
                machine::Stage::Idle => "idle",
                machine::Stage::Decoding => "decoding",
                machine::Stage::Holding => "holding for Wallpaper Engine",
                machine::Stage::Priming => "priming",
                machine::Stage::Animating => "clock started",
                machine::Stage::Waking => "still shown, Wallpaper Engine waking",
                machine::Stage::Revealing => "revealing",
            });
        }
        if stage == machine::Stage::Animating
            && was != machine::Stage::Animating
            && let Some(id) = self.machine.current().map(|c| c.id)
        {
            self.priming = None;
            self.clock_at = Some(Instant::now());
            self.started(id);
        }
        for c in commands {
            self.command(c);
        }
        self.shell_ready.store(self.machine.shell_ready(), Ordering::Release);
        if let Some(id) = self.ready_now.take() {
            self.decoded(id, Vec::new(), None, None);
        }
    }

    fn command(&mut self, c: Command) {
        match c {
            Command::Decode(r) => self.decode(&r),
            Command::Prime(id) => self.prime(id),
            Command::Wake(id) => self.wake_under(id),
            Command::Freeze => self.freeze(),
            Command::Unfreeze => self.unfreeze(),
            Command::Set(r) => {
                // An exact copy still being made: Windows is told once it is.
                if self.baking.as_ref().is_some_and(|(id, _)| *id == r.id) {
                    self.steps.mark("set waits for the copy");
                    self.held_set = Some(r);
                    return;
                }
                self.set(&r);
            }
            Command::Engine(id) => {
                if self.machine.stage() == machine::Stage::Holding {
                    self.probe_for(id);
                }
                self.call_engine(id);
            }
            Command::Land(id) => self.land(id),
            Command::Failed(id, why) => {
                if let Ok(mut s) = self.status.lock() {
                    s.failed = Some(why.clone());
                }
                if self.machine.current().is_none() {
                    self.screens.clear();
                    self.watch = None;
                    self.first = None;
                }
                (self.says)(Says::Failed { id, why });
            }
            Command::Finished(id) => {
                let path = self.playing(id).map(|p| p.path).unwrap_or_default();
                self.steps.mark("landed");
                if let Some(p) = self.playing(id)
                    && let Ok(mut s) = self.status.lock()
                {
                    s.changes += 1;
                    // A change that lands clears the last one's failure.
                    s.failed = None;
                    s.last_ms = Some(p.asked.elapsed().as_millis() as u64);
                    s.last_transition = (p.how.seconds > 0.0).then_some(p.how.effect.name());
                    s.played_ms = self.clock_at.map(|c| c.elapsed().as_millis() as u64);
                    s.setup_ms = self.clock_at.map(|c| c.duration_since(p.asked).as_millis() as u64);
                    s.steps = self.steps.marks.clone();
                }
                self.clock_at = None;
                // The capture and the plates are only for a change into or
                // out of an item.
                if let Some(fx) = self.fx.as_mut() {
                    fx.rest();
                }
                self.watch = None;
                self.first = None;
                (self.says)(Says::Landed { id, path });
                // What Windows shows now, and what Wallpaper Engine plays, for the next one.
                if !self.machine.busy() {
                    self.read_shell();
                    self.read_facts();
                    self.at_rest();
                }
            }
        }
    }

    /// Tells Windows, in the background.
    fn set(&mut self, r: &Request) {
        let bake = self.bakes.iter().position(|(i, _)| *i == r.id).map(|i| self.bakes.remove(i).1);
        // Every screen at once, unless each has its own picture, a copy,
        // or only some screens take it.
        let some = self.playing(r.id).is_some_and(|p| p.screens.is_some());
        let monitors = if self.look.each_screen || bake.is_some() || some { self.screens.iter().map(|s| s.monitor.clone()).collect() } else { Vec::new() };
        let monitors = if monitors.is_empty() && (self.look.each_screen || some) { self.monitors.iter().map(|(m, _)| m.clone()).collect() } else { monitors };
        self.set_id = Some(r.id);
        self.settled = false;
        self.set_from = Some(Instant::now());
        self.steps.mark("set");
        let (fit, usual) = own::fit_for_set(self.own_fit, self.look.fit, self.usual_fit, self.before_fit, self.shell_fit);
        if usual != self.usual_fit {
            own::keep_usual(usual);
            self.usual_fit = usual;
        }
        let _ = self.shell.send(SetJob { id: r.id, monitors, path: r.path.clone(), position: fit.map(position_of), background: self.look.fill, bake });
    }

    /// The graphics card and every screen's frames, made when they're needed
    /// and kept a while after: making the card costs a fifth of a second.
    fn gpu_now(&mut self) -> bool {
        if self.gpu.as_ref().is_some_and(Gpu::lost) {
            crate::log::info("wallpaper paper: the graphics card was reset; made again");
            self.gpu_gone();
        }
        self.needed_at = Instant::now();
        // It may only have been a bad moment, mid driver update.
        if self.gpu_failed && self.gpu_failed_at.elapsed() > GPU_AGAIN {
            self.gpu_failed = false;
            if let Ok(mut s) = self.status.lock() {
                s.no_gpu = false;
            }
        }
        if self.gpu.is_none() && !self.gpu_failed {
            let made = Gpu::new();
            self.steps.mark("graphics made");
            match made.and_then(|g| effects::Skwd::new(&g.device).map(|f| (g, f))) {
                Ok((g, f)) => {
                    self.card.store(true, Ordering::Release);
                    self.gpu = Some(g);
                    self.fx = Some(f);
                    let children = self.paper.children();
                    self.paper.placed(&children);
                }
                Err(e) => {
                    crate::log::info(format!("wallpaper paper: no graphics card ({e}); Windows draws the wallpaper"));
                    self.gpu_failed = true;
                    self.gpu_failed_at = Instant::now();
                    self.paper.hide();
                    if let Ok(mut s) = self.status.lock() {
                        s.no_gpu = true;
                    }
                }
            }
        }
        if let Some(gpu) = &self.gpu {
            self.paper.wake(gpu);
        }
        self.gpu.is_some()
    }

    /// Nothing under way draws, or is about to.
    fn quiet(&self) -> bool {
        !self.machine.busy() && self.preview.is_none() && self.asking.is_empty() && self.waiting.is_none() && self.priming.is_none() && self.first.is_none() && self.watch.is_none() && self.reconciling.is_none()
    }

    /// Not needed for a while, the card goes: all of it where nothing of the
    /// paper's shows (Wallpaper Engine plays, or Windows draws its own),
    /// else the hidden screens' frames.
    fn card_rests(&mut self, now: Instant) {
        if self.gpu.is_none() || self.picker || !self.quiet() || now.saturating_duration_since(self.needed_at) < CARD_AFTER {
            return;
        }
        if self.paper.shows_anything() {
            if self.paper.sleep()
                && let Some(gpu) = &self.gpu
            {
                gpu.trim();
            }
            return;
        }
        crate::log::info("wallpaper paper: nothing to show, the graphics card is let go");
        self.gpu_gone();
    }

    /// Everything on the card goes with it.
    fn gpu_gone(&mut self) {
        self.card.store(false, Ordering::Release);
        self.unloaded.clear();
        for s in &mut self.screens {
            s.from = None;
            s.to = None;
            s.plates = None;
        }
        self.thawed.clear();
        self.kept.clear();
        self.ready.clear();
        // Next and Previous are made ready again with the next card.
        self.to_ready.lost();
        self.preview = None;
        self.paper.gpu_gone();
        self.fx = None;
        self.gpu = None;
        self.reconcile_due = true;
    }

    /// Pictures to make ready ahead: each on every screen, as a change to it
    /// would show it.
    fn prepare(&mut self, paths: Vec<String>) {
        self.masks_fresh();
        // The card isn't made for what may never be asked for.
        if self.gpu.is_none() && !self.picker {
            self.to_ready.later(paths);
            return;
        }
        if !self.gpu_now() {
            return;
        }
        if self.monitors.is_empty() {
            self.read_shell();
        }
        let rects: Vec<Rect> = self.monitors.iter().map(|(_, r)| *r).collect();
        let fit = self.fit_wanted();
        let mut jobs = Vec::new();
        let mut wanted: Vec<String> = Vec::new();
        for path in paths.iter().filter(|p| !p.starts_with("we:") && std::path::Path::new(p).is_file()) {
            wanted.push(path.clone());
            for rect in &rects {
                if !self.ready.iter().any(|m| m.is_for(path, *rect, fit)) && !jobs.iter().any(|j: &ready::Job| ready::same(&j.path, path) && j.rect == *rect) {
                    jobs.push(ready::Job { path: path.clone(), fit, rect: *rect, all: rects.clone(), quality: nightsky_win::picture::Quality::Fast });
                }
            }
        }
        // What isn't asked for any more is let go.
        self.ready.retain(|m| wanted.iter().any(|w| ready::same(w, &m.path)));
        self.to_ready.made(wanted);
        let _ = self.ahead.send(jobs);
    }

    /// At rest with a card there: what was asked for without one is made ready.
    fn catch_up(&mut self) {
        let quiet = self.quiet();
        if let Some(paths) = self.to_ready.due(self.gpu.is_some(), quiet) {
            self.prepare(paths);
        }
    }

    /// A picture made ahead came back.
    fn made_ahead(&mut self, made: ready::Back) {
        match made {
            // The card went meanwhile.
            _ if self.gpu.is_none() => {}
            // Made with a mask since chosen or forgotten.
            Ok(m) if m.masks != mask::generation() => {}
            Ok(m) if self.to_ready.paths.iter().any(|p| ready::same(p, &m.path)) && self.monitors.iter().any(|(_, r)| *r == m.rect) => {
                self.unloaded.retain(|u| !(u.rect == m.rect && u.fit == m.fit && ready::same(&u.path, &m.path)));
                self.unloaded.push(m);
                self.at_rest();
            }
            Ok(_) => {}
            Err((job, why)) => crate::log::info(format!("wallpaper: {} wasn't made ahead ({why})", job.path)),
        }
    }

    /// Pictures made or kept with a mask from before a cutout was chosen or
    /// forgotten are let go: the next change makes them afresh.
    fn masks_fresh(&mut self) {
        let now = mask::generation();
        self.ready.retain(|m| m.masks == now);
        self.unloaded.retain(|d| d.masks == now);
        if self.masks_at != now {
            self.masks_at = now;
            self.kept.clear();
        }
    }

    /// At rest: pictures made ahead go on the card (on this thread, so the
    /// driver can give their staging memory back), and it is given back.
    fn at_rest(&mut self) {
        if self.machine.busy() || self.preview.is_some() {
            return;
        }
        let Some(gpu) = self.gpu.as_ref() else { return };
        for d in self.unloaded.drain(..) {
            match d.on(gpu) {
                Ok(m) => {
                    self.ready.retain(|r| !r.is_for(&m.path, m.rect, m.fit));
                    self.ready.push(m);
                }
                Err(why) => crate::log::info(format!("wallpaper: a picture wasn't made ahead ({why})")),
            }
        }
        gpu.trim();
        self.paper_status();
    }

    /// What each screen's paper shows, for `nightsky status`.
    fn paper_status(&self) {
        let list = self
            .paper
            .sheets
            .iter()
            .map(|s| match &s.shows {
                Shows::Nothing => "nothing (Windows draws)".to_string(),
                Shows::Clear => "see-through (Wallpaper Engine)".to_string(),
                Shows::Moving => "a transition".to_string(),
                Shows::Still { fit, sharp, .. } => format!("a still ({}{})", fit.name(), if *sharp { ", sharp" } else { "" }),
            })
            .collect();
        if let Ok(mut s) = self.status.lock() {
            s.paper = list;
        }
    }

    /// The picture kept for `monitor` if it is `shown` (Windows' own name for
    /// it: an exact copy counts as its original).
    fn kept_for(&self, monitor: &str, shown: &str) -> Option<&Kept> {
        let original = bake::original(shown);
        let copy = !ready::same(&original, shown);
        self.kept.iter().find(|k| nightsky_win::wallpaper::same_screen(&k.monitor, monitor) && ready::same(&k.path, &original) && (copy || k.fit == self.shell_fit || k.fit == self.usual_wanted()))
    }

    /// The picture the paper shows on `monitor` now, as kept.
    fn kept_on(&self, monitor: &str, rect: Rect) -> Option<&Kept> {
        self.kept.iter().find(|k| nightsky_win::wallpaper::same_screen(&k.monitor, monitor) && k.rect == rect)
    }

    fn decode(&mut self, r: &Request) {
        if r.id < RECONCILE_IDS
            && let Ok(mut s) = self.status.lock()
        {
            (s.first_frame_ms, s.first_frame_by, s.held, s.live) = (None, None, None, None);
        }
        self.masks_fresh();
        let _ = self.gpu_now();
        if self.monitors.is_empty() {
            self.read_shell();
        }
        let every = self.monitors.clone();
        let rects: Vec<Rect> = every.iter().map(|(_, r)| *r).collect();
        let ids: Vec<String> = every.iter().map(|(m, _)| m.clone()).collect();
        let wanted = self.playing(r.id).and_then(|p| p.screens);
        let all: Vec<(String, Rect)> = targets(&ids, wanted.as_deref()).into_iter().map(|i| every[i].clone()).collect();
        if all.is_empty() && wanted.is_some() {
            self.step(Event::DecodeFailed(r.id, "That screen isn't there any more".into()));
            return;
        }
        // What Windows shows now is drawn with its own fit (a copy: Fill).
        let shown_fit = self.shell_fit;
        let new_fit = self.fit_wanted();
        let playing = self.playing(r.id);
        // A Wallpaper Engine item's still is made first when it isn't yet.
        let make = playing.as_ref().and_then(|p| p.plan.target.as_ref().map(|_| crate::wallpaper::engine_still::Source::from_json(&p.facts["target"]))).flatten();
        let frozen = self.frozen && self.screens.len() == all.len();
        if frozen && self.screens.iter().any(|s| s.seen_through) {
            self.machine.open_late();
        }
        if !frozen {
            self.screens = all.iter().map(|(monitor, rect)| Screen::new(monitor.clone(), *rect)).collect();
        }
        let fast = nightsky_win::picture::Quality::Fast;
        let mut jobs = Vec::new();
        let mut shown = Vec::new();
        let mut key = None;
        self.new_facts = None;
        for (i, (monitor, rect)) in all.iter().enumerate() {
            let plan = playing.as_ref().and_then(|p| p.plan.screens.iter().find(|s| nightsky_win::wallpaper::same_screen(&s.monitor, monitor)).cloned());
            // Into a Wallpaper Engine item that opens here: the paper goes
            // see-through as the transition ends.
            let into_live = playing.as_ref().is_some_and(|p| p.plan.target.is_some() && p.plan.step == Some(live::Step::First)) && plan.as_ref().is_some_and(|s| s.location.is_some());
            if let Some(s) = self.screens.get_mut(i) {
                s.to_clear = into_live;
                s.plates = None;
            }
            // The new picture: made ahead, else decoded now.
            match self.ready.iter().find(|m| m.is_for(&r.path, *rect, new_fit)) {
                Some(m) => {
                    if let Some(s) = self.screens.get_mut(i) {
                        s.to = Some(m.picture.clone());
                        s.to_place = Some(m.place);
                        s.to_of = Some((r.path.clone(), new_fit));
                    }
                    let at = (rect.x.round() as i32, rect.y.round() as i32, rect.w.round() as i32, rect.h.round() as i32);
                    shown.push(Shown { screen: monitor.clone(), rect: at, pixels: m.sample.pixels.clone(), width: m.sample.width, height: m.sample.height, place: m.place });
                    key = key.or(m.key);
                    self.new_facts = Some((r.id, m.facts.clone()));
                }
                None => {
                    self.steps.mark("new not ready");
                    jobs.push(Job { screen: i, new: true, path: r.path.clone(), fit: new_fit, rect: *rect, all: rects.clone(), make: make.clone(), quality: fast });
                }
            }
            if frozen || r.instant() {
                continue;
            }
            if plan.as_ref().is_some_and(|s| s.live_from) {
                // Out of a live item: its frame now, held on the paper as the
                // old side; else it plays on under a see-through old side.
                let held = self.hold_live(monitor, *rect);
                if let Ok(mut st) = self.status.lock() {
                    st.held = Some(held.is_some());
                }
                if let Some(s) = self.screens.get_mut(i) {
                    match held {
                        Some(picture) => {
                            s.from = Some(picture);
                            s.from_place = Some(Place { dst: Rect::new(0.0, 0.0, rect.w.round(), rect.h.round()), tile: false });
                        }
                        None => {
                            s.from_clear = true;
                            self.machine.open_late();
                        }
                    }
                }
                continue;
            }
            // The old picture: what the paper shows here, kept; else what
            // Windows shows, kept or made ahead or decoded now.
            if let Some(k) = self.kept_on(monitor, *rect).filter(|_| self.paper.sheets.iter().any(|s| nightsky_win::wallpaper::same_screen(&s.monitor, monitor) && matches!(s.shows, Shows::Still { .. })))
            {
                let (picture, place) = (k.picture.clone(), k.place);
                if let Some(s) = self.screens.get_mut(i) {
                    s.from = Some(picture);
                    s.from_place = Some(place);
                }
                continue;
            }
            let item = playing.as_ref().and_then(|p| item_on(&p.facts, monitor));
            if let Some(v) = item {
                let path = v["still"].as_str().unwrap_or_default().to_string();
                jobs.push(Job { screen: i, new: false, path, fit: Fit::Fill, rect: *rect, all: rects.clone(), make: crate::wallpaper::engine_still::Source::from_json(&v), quality: fast });
            } else if let Some(old) = nightsky_win::wallpaper::current_on(monitor).map(|p| p.trim_end_matches('\0').to_string()).filter(|p| !p.is_empty()) {
                let have = self.kept_for(monitor, &old).map(|k| (k.picture.clone(), k.place)).or_else(|| self.ready.iter().find(|m| m.is_for(&old, *rect, shown_fit)).map(|m| (m.picture.clone(), m.place)));
                match have {
                    Some((picture, place)) => {
                        if let Some(s) = self.screens.get_mut(i) {
                            s.from = Some(picture);
                            s.from_place = Some(place);
                        }
                    }
                    None => {
                        self.steps.mark("old not kept");
                        jobs.push(Job { screen: i, new: false, path: old, fit: shown_fit, rect: *rect, all: rects.clone(), make: None, quality: fast });
                    }
                }
            }
        }
        self.shown.retain(|(i, _)| *i >= r.id);
        self.shown.push((r.id, shown));
        self.keys.retain(|(i, _)| *i >= r.id);
        self.keys.push((r.id, key));
        if jobs.is_empty() {
            // Everything was ready: decoded as soon as the machine's commands are done.
            self.ready_now = Some(r.id);
        } else {
            let _ = self.decode.send((r.id, jobs));
        }
    }

    fn decoded(&mut self, id: u64, opened: Vec<work::Opened>, failed: Option<String>, key: Option<Key>) {
        if let Some(why) = failed {
            self.step(Event::DecodeFailed(id, why));
            return;
        }
        let Some(cur) = self.machine.current().filter(|c| c.id == id).cloned() else { return };
        self.steps.mark("ready");
        let new_fit = self.fit_wanted();
        let more: Vec<Shown> = opened
            .iter()
            .filter(|o| o.new)
            .filter_map(|o| {
                let s = self.screens.get(o.screen)?;
                let sample = o.sample.as_ref()?;
                Some(Shown { screen: s.monitor.clone(), rect: s.at(), pixels: sample.pixels.clone(), width: sample.width, height: sample.height, place: o.place })
            })
            .collect();
        if let Some((_, list)) = self.shown.iter_mut().find(|(i, _)| *i == id) {
            list.extend(more);
        }
        if let Some((_, k)) = self.keys.iter_mut().find(|(i, _)| *i == id) {
            *k = k.or(key);
        }
        if let Some(o) = opened.iter().find(|o| o.new) {
            self.new_facts = Some((id, o.picture.facts.clone()));
        }
        let facts = self.new_facts.as_ref().filter(|(i, _)| *i == id).map(|(_, f)| f.clone());
        let exact = facts.and_then(|f| self.exact_needed(&cur.path, &f));
        if self.gpu_now()
            && let Some(gpu) = &self.gpu
        {
            for o in opened {
                let Some(s) = self.screens.get_mut(o.screen) else { continue };
                let Ok(mut p) = gpu.picture(&o.picture.pixels, o.picture.width, o.picture.height) else { continue };
                if let Some(m) = &o.mask {
                    gpu.give_mask(&mut p, m);
                }
                if o.new {
                    s.to = Some(p);
                    s.to_place = Some(o.place);
                    s.to_of = Some((cur.path.clone(), new_fit));
                } else {
                    s.from = Some(p);
                    s.from_place = Some(o.place);
                }
            }
        }
        if let Some(why) = exact {
            self.bake_start(&cur, why);
        }
        self.step(Event::Decoded(id));
    }

    /// The fit a new picture gets: its own (from its This wallpaper page),
    /// else the usual one.
    fn fit_wanted(&self) -> Fit {
        self.own_fit.unwrap_or_else(|| self.usual_wanted())
    }

    /// The fit a picture with none of its own gets: the user's, else what
    /// Windows had before a picture's own fit replaced it, else before any
    /// copy (shown with Fill) took over, else Windows' own.
    fn usual_wanted(&self) -> Fit {
        self.look.fit.or(self.usual_fit).or(self.before_fit).unwrap_or(self.shell_fit)
    }

    /// Why Windows can't show this picture exactly, if it can't.
    fn exact_needed(&self, path: &str, facts: &nightsky_win::picture::Facts) -> Option<fit::Bake> {
        let f = fit::Facts { turned: facts.orientation > 1, profile: facts.profile, odd_format: fit::odd_format(path) };
        let screens: Vec<fit::Screen> = self.screens.iter().map(|s| fit::Screen { rect: s.rect, dpi: 96 }).collect();
        let fits = vec![self.fit_wanted(); screens.len().max(1)];
        fit::bake(self.look.exact, f, &fits, &screens)
    }

    /// Windows can't show the new picture exactly: a copy is drawn for each
    /// screen from its own HighQualityCubic decode, on a helper of its own,
    /// and Windows is told once it is (the transition plays meanwhile).
    fn bake_start(&mut self, cur: &Request, why: fit::Bake) {
        crate::log::info(format!("wallpaper: an exact copy is given to Windows ({why:?})"));
        let rects: Vec<Rect> = self.screens.iter().map(|s| s.rect).collect();
        let all = self.monitors.iter().map(|(_, r)| *r).collect::<Vec<_>>();
        let fit = self.fit_wanted();
        let jobs = rects.iter().enumerate().map(|(i, r)| Job { screen: i, new: true, path: cur.path.clone(), fit, rect: *r, all: all.clone(), make: None, quality: nightsky_win::picture::Quality::Exact }).collect();
        self.baking = Some((cur.id, rects));
        // A set held for a copy before this one is for a change gone by.
        self.held_set = None;
        self.bakes.retain(|(i, _)| *i >= cur.id);
        let _ = self.exact.send((cur.id, jobs));
    }

    /// The exact decode came back: each screen's frame is drawn offscreen,
    /// for the shell helper to write as the copy Windows is given.
    fn baked(&mut self, id: u64, opened: Vec<work::Opened>, failed: Option<String>) {
        let Some((bid, rects)) = self.baking.take() else { return };
        if bid != id {
            self.baking = Some((bid, rects));
            return;
        }
        self.steps.mark("copy made");
        let fill = self.look.fill.unwrap_or(self.fill);
        let mut frames = Vec::new();
        if let (None, Some(gpu)) = (failed, self.gpu.as_mut()) {
            for (i, rect) in rects.iter().enumerate() {
                let size = (rect.w.max(1.0) as u32, rect.h.max(1.0) as u32);
                let Some(o) = opened.iter().find(|o| o.screen == i) else { break };
                let Ok(picture) = gpu.picture(&o.picture.pixels, o.picture.width, o.picture.height) else { break };
                let u = uniforms(size, 1.0, None, Some(&o.place), fill, fill, &self.look, 0.0, 0.0, (0.5, 0.5), 1.0);
                let Ok(canvas) = gpu.canvas(size) else { break };
                if gpu.draw_into(&canvas, "fade", &u, None, Some(&picture)).is_err() {
                    break;
                }
                let Ok(pixels) = gpu.read(&canvas) else { break };
                frames.push((pixels, size.0, size.1));
            }
        }
        let original = self.machine.current().filter(|c| c.id == id).map(|c| c.path.clone()).or_else(|| self.held_set.as_ref().filter(|r| r.id == id).map(|r| r.path.clone()));
        if frames.len() == rects.len()
            && let Some(original) = original
        {
            // The fit to go back to: never a picture's own, which Windows may show now.
            let fit_now = Some(if self.own_fit.is_some() || self.usual_fit.is_some() { self.usual_wanted() } else { self.shell_fit }.name().to_string());
            self.bakes.push((id, bake::Baked { original, fit_now, frames, id }));
        }
        if let Some(r) = self.held_set.take() {
            if r.id == id {
                self.set(&r);
            } else {
                self.held_set = Some(r);
            }
        }
    }

    fn started(&mut self, id: u64) {
        if self.started_id == Some(id) {
            return;
        }
        self.started_id = Some(id);
        let seconds = self.machine.current().filter(|c| c.id == id).map_or(0.0, |c| c.duration);
        let key = self.keys.iter().find(|(i, _)| *i == id).and_then(|(_, k)| *k);
        let playing = self.playing(id);
        let path = playing.map(|p| p.path).or_else(|| self.machine.current().map(|c| c.path.clone())).unwrap_or_default();
        let shown = self.shown.iter().position(|(i, _)| *i == id).map(|at| self.shown.remove(at).1).unwrap_or_default();
        let main = shown.iter().any(|s| (s.rect.0, s.rect.1) == (0, 0));
        // A look that follows the wallpaper is drawn in this from now on.
        if let (true, Some(key), Some(file)) = (main, key, self.machine.current().filter(|c| c.id == id).map(|c| c.path.clone())) {
            crate::vibe::colours::turning_to(&file, key, seconds);
        }
        (self.says)(Says::Started { id, seconds, main, path, shown });
    }

    /// Progress 0 of change `id` on every screen it goes to: drawn, then the
    /// windows shown (those hidden till now), then once every one shows it
    /// and the compositor has drawn it, the clock starts.
    fn prime(&mut self, id: u64) {
        self.first = None;
        self.drawing = Some(id);
        self.frozen = false;
        self.thawed.clear();
        self.last_p = 0.0;
        if !self.can_play() {
            self.step(Event::Primed(id));
            return;
        }
        let turns = self.machine.current().is_some_and(|c| c.blends && c.engine == Some(live::Step::After));
        let live = self.screens.iter().find(|s| s.from_clear || s.to_clear || turns).map(|s| (s.rect.w.round() as u32, s.rect.h.round() as u32));
        if let (Some(gpu), Some(fx), Some(p)) = (self.gpu.as_ref(), self.fx.as_mut(), self.playing.iter().find(|p| p.id == id))
            && let Effect::Skwd(name) = p.how.effect
            && let Err(e) = fx.prepare(gpu.context(), name, live)
        {
            crate::log::info(format!("wallpaper: the {name} transition not readied ({e})"));
        }
        self.frame(0.0, true);
        self.steps.mark("first frame presented");
        self.priming = Some(id);
        self.prime_check();
    }

    /// The transition into an item has ended on its still: the paper keeps
    /// it, and is ready to fade from it to the item drawing underneath.
    fn wake_under(&mut self, id: u64) {
        let Some(play) = self.playing.iter_mut().find(|p| p.id == id) else { return };
        play.waking = true;
        let refused = play.refused;
        for s in &mut self.screens {
            s.live = 0.0;
            s.from = s.to.take();
            s.from_place = s.to_place.take();
            s.from_clear = false;
            s.to_clear = true;
            s.plates = None;
        }
        if refused {
            self.stay_still();
        }
        // From 0, or on from how far the transition had it.
        self.frame(self.machine.progress(), false);
    }

    /// Wallpaper Engine didn't take the item: its still stays, fading to itself.
    fn stay_still(&mut self) {
        for s in &mut self.screens {
            s.to = s.from.clone();
            s.to_place = s.from_place;
            s.to_clear = false;
            s.plates = None;
        }
    }

    /// Whether every sheet of the change shows its first frame: then the
    /// clock starts.
    fn prime_check(&mut self) {
        let Some(id) = self.priming else { return };
        if self.machine.stage() != machine::Stage::Priming || self.machine.current().is_none_or(|c| c.id != id) {
            // The cap started the clock, or another change came.
            self.priming = None;
            return;
        }
        let shown = self.screens.iter().all(|s| sheet_of(&self.paper, &s.monitor, s.rect).and_then(|i| self.paper.sheets[i].window()).is_some_and(visible));
        if !shown {
            return;
        }
        if let Some(gpu) = &self.gpu {
            gpu.flush();
        }
        self.priming = None;
        self.step(Event::Primed(id));
    }

    /// Draws every screen of the change at progress `p` and presents it
    /// (`first`: waits for a buffer, and the window shows once drawn).
    fn frame(&mut self, p: f64, first: bool) {
        let Some(id) = self.drawing else { return };
        let Some(play) = self.playing(id) else { return };
        let seconds = play.asked.elapsed().as_secs_f32();
        let fill = self.look.fill.unwrap_or(self.fill);
        let live = if play.refused { 0.0 } else { self.machine.live_share() as f32 };
        let (Some(gpu), Some(fx)) = (self.gpu.as_mut(), self.fx.as_mut()) else { return };
        self.last_p = p;
        let mut presented = Vec::new();
        for s in &mut self.screens {
            s.live = live;
            let Some(i) = sheet_of(&self.paper, &s.monitor, s.rect) else { continue };
            let sheet = &mut self.paper.sheets[i];
            let size = sheet.size();
            let Some(cover) = sheet.cover() else { continue };
            let Some(rtv) = cover.view().cloned() else { continue };
            #[cfg(test)]
            let (mut timed, card) = {
                pace::Timed::collect(gpu.context());
                (pace::Frame { begun: pace::now(), seen: cover.seen(), ..Default::default() }, pace::Timed::begin(gpu.context()))
            };
            if let Err(e) = render(gpu, fx, s, &play.draws(), p, &rtv, size, fill, &self.look, seconds) {
                crate::log::info(format!("wallpaper frame: {e}"));
                continue;
            }
            #[cfg(test)]
            let held = {
                if let Some(c) = &card {
                    c.end(gpu.context());
                }
                timed.drawn = pace::now();
                cover.skipped
            };
            if let Err(e) = cover.present(first) {
                crate::log::info(format!("wallpaper frame: {e}"));
                continue;
            }
            #[cfg(test)]
            if i == 0 {
                pace::log(pace::Frame { put: pace::now(), skipped: cover.skipped != held, number: cover.number(), ..timed });
                if let Some(c) = card {
                    c.keep(cover.number());
                }
            }
            sheet.shows = Shows::Moving;
            presented.push(i);
        }
        for i in presented {
            self.paper.presented(i);
        }
    }

    /// The transition is over: each screen keeps its new still (or goes
    /// see-through where Wallpaper Engine plays now).
    fn land(&mut self, id: u64) {
        self.priming = None;
        self.drawing = None;
        self.frozen = false;
        self.thawed.clear();
        if self.started_id != Some(id) {
            self.started(id);
        }
        let fill = self.look.fill.unwrap_or(self.fill);
        let usable = self.paper.usable() && self.gpu.is_some();
        let away = usable && self.other_live;
        let mut kept = Vec::new();
        let screens = std::mem::take(&mut self.screens);
        for s in screens {
            let i = sheet_of(&self.paper, &s.monitor, s.rect);
            if s.to_clear || s.live >= 1.0 {
                if let Some(i) = i {
                    self.paper.conceal(i, Shows::Clear);
                }
                continue;
            }
            let (Some(picture), Some(place), Some((file, fit))) = (s.to, s.to_place, s.to_of) else { continue };
            let k = Kept { monitor: s.monitor.clone(), rect: s.rect, path: file, fit, picture, place };
            if let (true, Some(i)) = (usable && !away, i) {
                self.show_still(i, &k, fill);
            } else if let Some(i) = i {
                self.paper.conceal(i, Shows::Nothing);
            }
            kept.push(k);
        }
        for k in kept {
            self.kept.retain(|o| !nightsky_win::wallpaper::same_screen(&o.monitor, &k.monitor));
            self.kept.push(k);
        }
    }

    /// Sheet `i` shows a kept picture as a still.
    fn show_still(&mut self, i: usize, k: &Kept, fill: u32) {
        let Some(gpu) = self.gpu.as_mut() else { return };
        let Some(sheet) = self.paper.sheets.get_mut(i) else { return };
        let size = sheet.size();
        let Some(cover) = sheet.cover() else { return };
        let Some(rtv) = cover.view().cloned() else { return };
        if let Err(e) = draw_still(gpu, &rtv, size, &k.picture, &k.place, fill, &self.look).and_then(|()| cover.present(true)) {
            crate::log::info(format!("wallpaper still: {e}"));
            return;
        }
        sheet.shows = Shows::Still { path: k.path.clone(), fit: k.fit, sharp: false };
        self.paper.presented(i);
    }

    /// Our own frame as it is becomes the old picture of what comes next.
    fn freeze(&mut self) {
        let Some(id) = self.drawing else { return };
        let Some(play) = self.playing(id) else { return };
        let fill = self.look.fill.unwrap_or(self.fill);
        // On the item's still: the next item opens under it.
        let p = if play.waking { 0.0 } else { self.last_p };
        let seconds = play.asked.elapsed().as_secs_f32();
        let (Some(gpu), Some(fx)) = (self.gpu.as_mut(), self.fx.as_mut()) else { return };
        self.thawed.clear();
        for s in &mut self.screens {
            if let (Some(picture), Some(place), Some((path, fit))) = (s.to.clone(), s.to_place, s.to_of.clone())
                && !s.to_clear
            {
                self.thawed.push(Kept { monitor: s.monitor.clone(), rect: s.rect, path, fit, picture, place });
            }
            let size = (s.rect.w.round().max(1.0) as u32, s.rect.h.round().max(1.0) as u32);
            s.live = 0.0;
            s.seen_through |= s.from_clear || (s.to_clear && !play.waking);
            let Ok(canvas) = gpu.canvas(size) else { continue };
            let Ok(rtv) = canvas.target(gpu) else { continue };
            if render(gpu, fx, s, &play.draws(), p, &rtv, size, fill, &self.look, seconds).is_ok() {
                s.from = Some(canvas);
                s.from_place = Some(Place { dst: Rect::new(0.0, 0.0, f64::from(size.0), f64::from(size.1)), tile: false });
                s.from_clear = false;
                s.to = None;
                s.to_place = None;
                s.to_of = None;
                s.plates = None;
            }
        }
        self.frozen = true;
        self.drawing = None;
        self.steps.mark("frozen");
    }

    /// The change after a frozen one failed: the paper shows the frozen
    /// change's new pictures, as if it had landed.
    fn unfreeze(&mut self) {
        self.frozen = false;
        self.screens.clear();
        // What the frozen change went to may be playing under it.
        self.reconcile_due = true;
        let fill = self.look.fill.unwrap_or(self.fill);
        for k in std::mem::take(&mut self.thawed) {
            if let Some(i) = sheet_of(&self.paper, &k.monitor, k.rect) {
                self.show_still(i, &k, fill);
            }
            self.kept.retain(|o| !nightsky_win::wallpaper::same_screen(&o.monitor, &k.monitor));
            self.kept.push(k);
        }
    }

    /// At rest: the paper shows what the desktop should, screen by screen:
    /// see-through where Wallpaper Engine (or another live wallpaper, a
    /// slideshow, a solid colour) is, else Windows' picture as a still.
    fn reconcile(&mut self) {
        if self.machine.busy() || self.preview.is_some() || !self.asking.is_empty() || self.waiting.is_some() {
            self.reconcile_due = true;
            return;
        }
        self.reconcile_due = false;
        // What Windows says is the picture before ours until it names ours.
        if !self.settled && self.set_from.is_some_and(|at| at.elapsed() < SETTLE) {
            self.reconcile_due = true;
            return;
        }
        if self.gpu.as_ref().is_some_and(Gpu::lost) {
            self.gpu_gone();
            self.reconcile_due = false;
        }
        if !self.paper.usable() || self.gpu_failed {
            self.paper.hide();
            return;
        }
        // Without Wallpaper Engine's facts a screen it plays on can't be told.
        let facts = match &self.facts {
            Some(f) => f.clone(),
            None if engine_runs() => {
                self.reconcile_due = true;
                return;
            }
            None => Value::Null,
        };
        let engine = live::Facts::from_json(&facts).with_asked(&self.asked, self.now());
        let (slideshow, remote) = nightsky_win::wallpaper::status();
        self.lively = crate::wallpaper::lively::running();
        self.lively_at = Instant::now() + LIVELY_POLL;
        self.other_live = crate::wallpaper::live::host_up() || self.lively;
        let away = slideshow || remote || self.other_live;
        let mut jobs = Vec::new();
        let mut wants = Vec::new();
        let all: Vec<Rect> = self.monitors.iter().map(|(_, r)| *r).collect();
        let fill = self.look.fill.unwrap_or(self.fill);
        let plays = |s: &paper::Sheet| facts["running"].as_bool().unwrap_or(false) && engine.shown_on(&s.monitor).live();
        let holds = self.hold_for_engine(&plays);
        for i in 0..self.paper.sheets.len() {
            let (monitor, rect) = (self.paper.sheets[i].monitor.clone(), self.paper.sheets[i].rect);
            if plays(&self.paper.sheets[i]) {
                // A still on its way here would land over what plays.
                if let Some((_, wants)) = &mut self.reconciling {
                    wants.retain(|w| w.0 != i);
                }
                if !(holds && matches!(self.paper.sheets[i].shows, Shows::Still { .. })) {
                    self.paper.conceal(i, Shows::Clear);
                }
                continue;
            }
            let current = nightsky_win::wallpaper::current_on(&monitor).map(|p| p.trim_end_matches('\0').to_string()).filter(|p| !p.is_empty() && std::path::Path::new(p).is_file());
            let Some(current) = current.filter(|_| !away) else {
                self.paper.conceal(i, Shows::Nothing);
                continue;
            };
            let original = bake::original(&current);
            let copy = !ready::same(&original, &current);
            let fit = if copy { Fit::Fill } else { self.shell_fit };
            if let Shows::Still { path, fit: f, .. } = &self.paper.sheets[i].shows
                && ready::same(path, &original)
                && (copy || *f == fit || self.kept_for(&monitor, &current).is_some())
            {
                continue;
            }
            // A still to show: only now is the card needed.
            if !self.gpu_now() {
                self.paper.hide();
                return;
            }
            if let Some(k) = self.kept_for(&monitor, &current).filter(|k| k.rect == rect).cloned() {
                self.show_still(i, &k, fill);
                continue;
            }
            jobs.push(Job { screen: i, new: true, path: current.clone(), fit, rect, all: all.clone(), make: None, quality: nightsky_win::picture::Quality::Fast });
            wants.push((i, original, fit));
        }
        if !jobs.is_empty() {
            self.reconcile_id += 1;
            let id = RECONCILE_IDS + self.reconcile_id;
            self.reconciling = Some((id, wants));
            let _ = self.decode.send((id, jobs));
        }
        self.paper_status();
    }

    /// Whether the stills over a Wallpaper Engine that has just started stay
    /// for now; if so, the wall looks again shortly.
    fn hold_for_engine(&mut self, plays: &dyn Fn(&paper::Sheet) -> bool) -> bool {
        let now = self.now();
        let Some(started) = &mut self.engine_started else { return false };
        let mut covered = self.paper.sheets.iter().filter(|s| plays(s) && matches!(s.shows, Shows::Still { .. })).peekable();
        let waits = covered.peek().is_some()
            && !started.drawn(
                covered.all(|s| {
                    let (x, y, w, h) = s.at();
                    we::plays_at((x + w / 2, y + h / 2))
                }),
                now,
            );
        if waits {
            self.reconcile_due = true;
            self.poll_at = Instant::now() + STARTED_POLL;
        } else {
            self.engine_started = None;
        }
        waits
    }

    /// What Windows shows came back decoded: each sheet shows it.
    fn reconciled(&mut self, id: u64, opened: Vec<work::Opened>) {
        // Asked for again since: the newer one is on its way.
        if self.reconciling.as_ref().is_none_or(|(asked, _)| *asked != id) {
            return;
        }
        let Some((_, wants)) = self.reconciling.take() else { return };
        if self.machine.busy() || self.preview.is_some() {
            self.reconcile_due = true;
            return;
        }
        let fill = self.look.fill.unwrap_or(self.fill);
        for o in opened {
            let Some((i, path, fit)) = wants.iter().find(|w| w.0 == o.screen).cloned() else { continue };
            let Some(gpu) = self.gpu.as_ref() else { return };
            let Ok(mut picture) = gpu.picture(&o.picture.pixels, o.picture.width, o.picture.height) else { continue };
            if let Some(m) = &o.mask {
                gpu.give_mask(&mut picture, m);
            }
            let Some(sheet) = self.paper.sheets.get(i) else { continue };
            let k = Kept { monitor: sheet.monitor.clone(), rect: sheet.rect, path, fit, picture, place: o.place };
            self.show_still(i, &k, fill);
            self.kept.retain(|x| !nightsky_win::wallpaper::same_screen(&x.monitor, &k.monitor));
            self.kept.push(k);
        }
        self.steps.mark("paper matches Windows");
        self.paper_status();
    }

    /// At rest, every couple of seconds: did something else change the
    /// wallpaper (Windows' copy was rewritten) or the screens?
    fn poll(&mut self) {
        self.poll_at = Instant::now() + POLL;
        if self.machine.busy() || self.preview.is_some() {
            return;
        }
        // Another live wallpaper host (looked for here: a process scan is
        // too slow for the end of a change).
        let now = Instant::now();
        if now >= self.lively_at {
            self.lively_at = now + LIVELY_POLL;
            self.lively = crate::wallpaper::lively::running();
        }
        let other = crate::wallpaper::live::host_up() || self.lively;
        if other != self.other_live {
            self.other_live = other;
            self.reconcile_due = true;
        }
        // Wallpaper Engine writes nothing when it starts or stops, and at
        // sign-in it often starts after us: what it plays is read again, or
        // our still would lie over it. (While it runs this is one look at
        // one process.)
        if self.facts.as_ref().is_some_and(|f| f["running"].as_bool().unwrap_or(false) != engine_runs()) {
            self.read_facts();
        }
        let layout = displays();
        if layout != self.layout {
            self.read_shell();
            self.reconcile_due = true;
        }
        let drawn = nightsky_win::wallpaper::transcoded();
        if drawn.changed_since(&self.drawn) {
            self.drawn = drawn;
            // Windows' fit or colour may have changed with it.
            self.read_shell();
            self.reconcile_due = true;
        }
        if self.reconcile_due {
            self.reconcile();
        }
        self.card_rests(now);
    }

    /// What the paper's host said.
    fn layer_note(&mut self, note: Note) {
        match note {
            Note::Placed(children) => {
                if self.gpu_failed {
                    return;
                }
                self.paper.placed(&children);
                if let Some(gpu) = &self.gpu {
                    self.paper.wake(gpu);
                }
                // New windows (made, or after an Explorer restart) show
                // nothing until drawn.
                if self.paper.sheets.iter().any(|s| s.shows == Shows::Nothing && s.window().is_some()) {
                    self.reconcile_due = true;
                    self.reconcile();
                }
            }
            Note::Lost => {
                self.paper.lost();
                self.steps.mark("paper lost with Explorer");
            }
            Note::NoDesktop | Note::Stalled { .. } => {
                crate::log::info(format!("wallpaper paper: the desktop layer went ({note:?}); Windows draws the wallpaper"));
                self.paper.bad = true;
                self.paper.hide();
                // A change under way is Windows' now.
                if self.machine.busy() {
                    self.step(Event::Abrupt);
                }
            }
            Note::Answering => {
                self.paper.bad = false;
                self.reconcile_due = true;
                self.reconcile();
            }
            Note::Displays => {
                if !self.machine.busy() {
                    self.read_shell();
                    self.reconcile_due = true;
                    self.reconcile();
                }
            }
            Note::Pointer { .. } => {}
        }
    }

    /// Calls Wallpaper Engine for change `id`, then waits for it to draw.
    fn call_engine(&mut self, id: u64) {
        let Some(p) = self.playing(id) else {
            self.step(Event::LiveReleased(id));
            return;
        };
        let (calls, opens, closes) = calls_for(&p.plan, &p.facts);
        if calls.is_empty() {
            self.step(Event::LiveReleased(id));
            return;
        }
        let now = self.now();
        // Our own calls count over the file until it catches up.
        let mut told: Vec<(String, live::Shown)> = closes.iter().map(|(m, _)| (m.clone(), live::Shown::Still)).collect();
        if let Some(t) = &p.plan.target {
            told.extend(opens.iter().map(|(m, _, _)| (m.clone(), live::Shown::Engine { id: t.id.clone(), kind: t.kind })));
        }
        let named = live::Facts::from_json(self.facts.as_ref().unwrap_or(&p.facts));
        live::called(&mut self.asked, &named, told, now);
        let rules: Vec<(String, live::Rule)> = p.plan.screens.iter().filter(|s| opens.iter().any(|o| o.0 == s.monitor)).filter_map(|s| Some((s.monitor.clone(), s.rule?))).collect();
        let hold = live::Hold::new(now, &rules, &closes.iter().map(|c| c.0.clone()).collect::<Vec<_>>());
        let hooks = if hold.wants_windows() && rules.iter().any(|(_, r)| r.window().is_some()) { we::Hooks::start() } else { None };
        let rects = self.monitors.iter().map(|(m, r)| (m.clone(), (r.x, r.y, r.w, r.h))).collect();
        let what = p.plan.target.as_ref().map_or_else(|| "close".to_string(), |t| format!("open {} ({})", t.id, t.kind.name()));
        if let Ok(mut s) = self.status.lock() {
            s.live = Some(LiveStatus { what, rules: rules.iter().map(|(_, r)| r.name()).collect(), ..LiveStatus::default() });
        }
        self.steps.mark("engine called");
        self.waiting = Some(Waiting { id, hold, opens, closes, rects, hooks, called: Instant::now(), gone_frame: None });
        if self.we.send(we::Want::Call { id, calls }).is_err() {
            self.live_done(live::Signal::Cap, Some("the helper is gone".into()));
        }
    }

    /// The wait on Wallpaper Engine is over.
    fn live_done(&mut self, signal: live::Signal, refused: Option<String>) {
        let Some(w) = self.waiting.take() else { return };
        let _ = self.we.send(we::Want::Rest);
        if refused.is_some() {
            // Never called: what the file says is what plays.
            self.asked.retain(|a| !w.opens.iter().map(|o| &o.0).chain(w.closes.iter().map(|c| &c.0)).any(|m| nightsky_win::wallpaper::same_screen(m, &a.monitor)));
        }
        self.steps.mark(match signal {
            live::Signal::ConfigWindow => "engine drew (config+window)",
            live::Signal::Config => "engine drew (config)",
            live::Signal::Cap => "engine cap",
            live::Signal::Closed => "engine closed",
        });
        if let Ok(mut s) = self.status.lock()
            && let Some(l) = s.live.as_mut()
        {
            l.released_by = Some(signal.name());
            l.hold_ms = Some(w.called.elapsed().as_millis() as u64);
            l.refused = refused.clone();
        }
        if refused.is_some()
            && let Some(p) = self.playing.iter_mut().find(|p| p.id == w.id)
        {
            p.refused = true;
        }
        if refused.is_some() && self.machine.stage() == machine::Stage::Waking && self.machine.current().is_some_and(|c| c.id == w.id) {
            self.stay_still();
        }
        match self.first.as_mut() {
            // Its window is there: the probes say when it draws.
            Some((id, f, _)) if *id == w.id && refused.is_none() => f.gate(),
            _ => self.step(Event::LiveReleased(w.id)),
        }
        // Landed before it drew: the still goes now.
        if !self.machine.busy() {
            self.reconcile_due = true;
            self.reconcile();
        }
    }

    /// Out of a live item on a screen: its frame now, from the capture, if
    /// the paper is see-through there and no icons would come with it.
    fn hold_live(&mut self, monitor: &str, rect: Rect) -> Option<Picture> {
        let i = sheet_of(&self.paper, monitor, rect)?;
        if !self.can_play() || matches!(self.paper.sheets[i].shows, Shows::Still { .. } | Shows::Moving) || capture::icons_shown() {
            return None;
        }
        // A capture of its own: one kept from before holds a frame from then.
        self.watch = None;
        self.watch_now()?;
        let (gpu, watch) = (self.gpu.as_ref()?, self.watch.as_mut()?);
        watch.wait(80);
        watch.drain();
        let at = (rect.x.round() as i32, rect.y.round() as i32, rect.w.round() as i32, rect.h.round() as i32);
        let held = watch.hold(gpu, at);
        self.steps.mark(if held.is_some() { "live frame held" } else { "no live frame" });
        held
    }

    /// The capture of the desktop layer, started if it isn't.
    fn watch_now(&mut self) -> Option<()> {
        if self.watch.is_none() {
            let gpu = self.gpu.as_ref()?;
            match capture::Watch::start(gpu) {
                Ok(w) => self.watch = Some(w),
                Err(e) => {
                    crate::log::info(format!("wallpaper: no capture of the desktop ({e})"));
                    return None;
                }
            }
            self.steps.mark("capture started");
        }
        Some(())
    }

    /// Into an item, before Wallpaper Engine is called: the paper shows the
    /// old side with four see-through probes on the first screen it opens
    /// on, shown and composed, and the first-frame rule starts.
    fn probe_for(&mut self, id: u64) {
        self.first = None;
        if !self.can_play() {
            return;
        }
        let Some(play) = self.playing(id) else { return };
        let fill = self.look.fill.unwrap_or(self.fill);
        let mut probed = None;
        let mut shown = Vec::new();
        {
            let (Some(gpu), Some(fx)) = (self.gpu.as_mut(), self.fx.as_mut()) else { return };
            for s in self.screens.iter_mut().filter(|s| s.to_clear) {
                let Some(i) = sheet_of(&self.paper, &s.monitor, s.rect) else { continue };
                let sheet = &mut self.paper.sheets[i];
                let size = sheet.size();
                let Some(cover) = sheet.cover() else { continue };
                let Some(rtv) = cover.view().cloned() else { continue };
                let holes = if probed.is_none() { capture::probes(size) } else { Vec::new() };
                let drawn = render(gpu, fx, s, &play.how, 0.0, &rtv, size, fill, &self.look, 0.0).and_then(|()| gpu.holes(&rtv, &holes)).and_then(|()| cover.present(true));
                if drawn.is_err() {
                    continue;
                }
                sheet.shows = Shows::Moving;
                shown.push(i);
                if probed.is_none() && !holes.is_empty() {
                    probed = Some((s.at(), s.from_clear));
                }
            }
        }
        for i in &shown {
            self.paper.presented(*i);
        }
        let Some((at, from_live)) = probed else { return };
        // Shown (a hidden sheet waits for its window) and composed.
        let until = Instant::now() + Duration::from_millis(150);
        while Instant::now() < until && !shown.iter().all(|i| self.paper.sheets[*i].window().is_some_and(visible)) {
            std::thread::sleep(Duration::from_millis(2));
        }
        if let Some(gpu) = &self.gpu {
            gpu.flush();
        }
        if self.watch_now().is_none() {
            return;
        }
        let now = self.now();
        let (Some(gpu), Some(watch)) = (self.gpu.as_ref(), self.watch.as_mut()) else { return };
        watch.wait(60);
        watch.drain();
        // Into an item from a still: what the probes show now is Windows'
        // picture. From another item: the gap after its window comes.
        let before = if from_live { None } else { watch.probe(gpu, at).map(|(s, _)| s) };
        if !from_live && before.is_none() {
            return;
        }
        self.first = Some((id, capture::FirstFrame::new(now, first_frame_limit(&play.plan), before), at));
        self.steps.mark("probes open");
    }

    /// Each frame while holding for Wallpaper Engine: what the probes see.
    fn probe_tick(&mut self) {
        let Some((id, at)) = self.first.as_ref().map(|(id, _, at)| (*id, *at)) else { return };
        if self.machine.stage() != machine::Stage::Holding || self.machine.current().is_none_or(|c| c.id != id) {
            self.first = None;
            return;
        }
        let now = self.now();
        let (Some(gpu), Some(watch)) = (self.gpu.as_ref(), self.watch.as_mut()) else { return };
        watch.drain();
        let Some((samples, fresh)) = watch.probe(gpu, at) else { return };
        let Some((_, f, _)) = self.first.as_mut() else { return };
        // A sample counts once per frame (a frame that stays is one sample),
        // but the cap counts on the clock.
        let seen = if fresh { f.sample(&samples, now) } else { f.sample(&[], now) };
        if seen == capture::Seen::Waiting {
            return;
        }
        let since = f.since();
        if let Ok(mut s) = self.status.lock() {
            s.first_frame_ms = Some(((now - since) * 1000.0).max(0.0) as u64);
            s.first_frame_by = Some(if seen == capture::Seen::Drawn { "probes" } else { "cap" });
        }
        self.steps.mark(if seen == capture::Seen::Drawn { "engine's first frame" } else { "engine cap (probes)" });
        self.first = None;
        if self.waiting.as_ref().is_some_and(|w| w.id == id) {
            // Its signals came late or not at all: the wait is over anyway.
            self.waiting = None;
            let _ = self.we.send(we::Want::Rest);
        }
        self.step(Event::LiveReleased(id));
    }

    fn live_seen(&mut self, what: String) {
        let Some(w) = &self.waiting else { return };
        let ms = w.called.elapsed().as_millis() as u64;
        if let Ok(mut s) = self.status.lock()
            && let Some(l) = s.live.as_mut()
            && l.seen.len() < 16
        {
            l.seen.push((what, ms));
        }
    }

    /// What the Wallpaper Engine helper said.
    fn we_heard(&mut self, said: we::Said) {
        match said {
            we::Said::Facts { id, facts } => {
                #[cfg(test)]
                let facts = {
                    let mut facts = facts;
                    if let Some(told) = stand_in_test::engine() {
                        facts = told;
                    }
                    if tests::NO_ENGINE.load(Ordering::Relaxed) {
                        // A live test never touches your Wallpaper Engine: as if it didn't run.
                        facts["running"] = Value::Bool(false);
                    }
                    facts
                };
                // Facts read with no item in mind are kept for the next change.
                if facts["target"].is_null() {
                    let now = self.now();
                    live::read_again(&mut self.asked, &live::Facts::from_json(&facts), now);
                    let changed = self.facts.as_ref().is_none_or(|f| f["screens"] != facts["screens"] || f["running"] != facts["running"]);
                    let turned = self.facts.as_ref().is_some_and(|f| f["running"] != facts["running"]);
                    self.facts = Some(facts.clone());
                    if turned {
                        let runs = facts["running"] == true;
                        crate::log::info(format!("wallpaper: Wallpaper Engine {}", if runs { "started" } else { "stopped" }));
                        self.engine_started = runs.then(|| live::Started::new(now));
                        (self.says)(Says::Engine);
                    }
                    if changed || self.reconcile_due {
                        self.reconcile_due = true;
                        self.reconcile();
                    }
                }
                if let Some(a) = self.asking.iter_mut().find(|a| a.id == id) {
                    a.facts = Some(facts);
                }
            }
            we::Said::Called { id, refused } => {
                if self.waiting.as_ref().is_some_and(|w| w.id == id)
                    && let Some(why) = refused
                {
                    crate::log::info(format!("wallpaper: Wallpaper Engine wasn't called: {why}"));
                    self.live_done(live::Signal::Cap, Some(why));
                }
            }
            we::Said::Config(selected) => {
                let now = self.now();
                let Some(w) = self.waiting.as_mut() else { return };
                let mut seen = Vec::new();
                for (monitor, location, key) in &w.opens {
                    if selected.get(location).is_some_and(|f| crate::wallpaper::engine::item_key(f) == *key) {
                        w.hold.config(monitor, now);
                        seen.push(format!("config names it on {location}"));
                    }
                }
                for (monitor, location) in &w.closes {
                    if !selected.contains_key(location) && w.hold.closing().iter().any(|m| m == monitor) {
                        w.hold.gone(monitor, now);
                        seen.push(format!("config lets go of {location}"));
                    }
                }
                for s in seen {
                    self.live_seen(s);
                }
            }
        }
    }

    /// One look at the wait on Wallpaper Engine, each frame.
    fn live_tick(&mut self) {
        let now = self.now();
        let Some(w) = self.waiting.as_mut() else { return };
        let mut seen = Vec::new();
        if let Some(h) = &w.hooks {
            for shown in h.take() {
                let only = (w.opens.len() == 1).then(|| w.opens[0].0.clone());
                if let Some(m) = we::screen_at(&w.rects, shown.centre).or(only) {
                    let at = now - shown.at.elapsed().as_secs_f64();
                    w.hold.window(&m, &shown.class, at);
                    seen.push(format!("{} shown", shown.class));
                }
            }
        }
        // Windows' own picture is drawn two frames after the last close.
        if w.closes.iter().all(|(m, _)| !w.hold.closing().contains(m)) && !w.closes.is_empty() && w.gone_frame.is_none() {
            w.gone_frame = composed().or(Some(0));
        }
        let flushed = w.gone_frame.is_some_and(|f| composed().is_none_or(|now| now >= f + 2));
        if !w.hold.wants_windows() {
            w.hooks = None;
        }
        let released = w.hold.release(now, flushed);
        for s in seen {
            self.live_seen(s);
        }
        if let Some(signal) = released {
            self.live_done(signal, None);
        }
    }

    /// A preview: its pictures decoded first, nothing shown until they are.
    fn preview_start(&mut self, id: u64, ask: preview::Ask) {
        self.preview_end();
        // Nothing plays over a change under way.
        if self.machine.busy() || self.gpu_failed {
            return;
        }
        let moment = self.moment_now();
        let asked = ask.effect.map_or_else(|| self.look.effect.clone(), Effect::name);
        let Some(how) = how_for(&self.playable(asked), &self.look, &moment, nanos(), &self.lately, id, (0.5, 0.5)) else { return };
        let (rect, fit) = match &ask.place {
            preview::Place::Screen { rect, .. } => (Rect::new(f64::from(rect.0), f64::from(rect.1), f64::from(rect.2), f64::from(rect.3)), self.fit_wanted()),
            preview::Place::Card { w, h } => (Rect::new(0.0, 0.0, f64::from(*w), f64::from(*h)), Fit::Fill),
        };
        let mut jobs = vec![Job { screen: 0, new: true, path: ask.to.clone(), fit, rect, all: vec![rect], make: None, quality: nightsky_win::picture::Quality::Fast }];
        if let Some(from) = &ask.from {
            let shown_fit = if matches!(ask.place, preview::Place::Card { .. }) { Fit::Fill } else { self.shell_fit };
            jobs.push(Job { screen: 0, new: false, path: from.clone(), fit: shown_fit, rect, all: vec![rect], make: None, quality: nightsky_win::picture::Quality::Fast });
        }
        self.preview = Some(Previewing { id, ask, how, there: None, back: None, sheet: None, canvas: None, since: None, sent: None });
        let _ = self.decode.send((id, jobs));
    }

    /// The preview ends: the paper shows what it showed before.
    fn preview_end(&mut self) {
        let Some(p) = self.preview.take() else { return };
        if let Some((i, was)) = p.sheet {
            let fill = self.look.fill.unwrap_or(self.fill);
            let monitor = self.paper.sheets.get(i).map(|s| (s.monitor.clone(), s.rect));
            let kept = monitor.and_then(|(m, r)| self.kept_on(&m, r).cloned());
            match (was, kept) {
                (Shows::Still { .. }, Some(k)) => self.show_still(i, &k, fill),
                (Shows::Clear, _) => self.paper.conceal(i, Shows::Clear),
                _ => {
                    self.paper.conceal(i, Shows::Nothing);
                    self.reconcile_due = true;
                }
            }
        }
        self.at_rest();
    }

    fn preview_decoded(&mut self, opened: Vec<work::Opened>, failed: Option<String>) {
        if failed.is_some() || !self.gpu_now() {
            self.preview = None;
            return;
        }
        let (Some(gpu), Some(p)) = (self.gpu.as_ref(), self.preview.as_mut()) else { return };
        // Readied first, so the first play doesn't start with a hitch.
        if let (Some(fx), Effect::Skwd(name)) = (self.fx.as_mut(), p.how.effect)
            && let Err(e) = fx.prepare(gpu.context(), name, None)
        {
            crate::log::info(format!("wallpaper: the {name} transition not readied ({e})"));
        }
        let (rect, monitor) = match &p.ask.place {
            preview::Place::Screen { monitor, rect } => (Rect::new(f64::from(rect.0), f64::from(rect.1), f64::from(rect.2), f64::from(rect.3)), monitor.clone()),
            preview::Place::Card { w, h } => (Rect::new(0.0, 0.0, f64::from(*w), f64::from(*h)), String::new()),
        };
        let mut there = Screen::new(monitor.clone(), rect);
        for o in opened {
            let Ok(mut pic) = gpu.picture(&o.picture.pixels, o.picture.width, o.picture.height) else { continue };
            if let Some(m) = &o.mask {
                gpu.give_mask(&mut pic, m);
            }
            if o.new {
                there.to = Some(pic);
                there.to_place = Some(o.place);
            } else {
                there.from = Some(pic);
                there.from_place = Some(o.place);
            }
        }
        if there.to.is_none() {
            self.preview = None;
            return;
        }
        let mut back = Screen::new(monitor.clone(), rect);
        back.from = there.to.clone();
        back.from_place = there.to_place;
        back.to = there.from.clone();
        back.to_place = there.from_place;
        p.there = Some(there);
        p.back = Some(back);
        match p.ask.place.clone() {
            preview::Place::Screen { .. } => {
                // On the paper, behind everything.
                let Some(i) = self.paper.sheets.iter().position(|s| nightsky_win::wallpaper::same_screen(&s.monitor, &monitor)).filter(|_| self.paper.usable()) else {
                    self.preview = None;
                    return;
                };
                p.sheet = Some((i, self.paper.sheets[i].shows.clone()));
            }
            preview::Place::Card { w, h } => match gpu.canvas((w, h)) {
                Ok(c) => p.canvas = Some(c),
                Err(_) => {
                    self.preview = None;
                    return;
                }
            },
        }
        p.since = Some(Instant::now());
        self.preview_draw();
    }

    /// The preview's frame now: on the paper, or read back for its card.
    fn preview_draw(&mut self) {
        let fill = self.look.fill.unwrap_or(self.fill);
        let (Some(gpu), Some(fx), Some(p)) = (self.gpu.as_mut(), self.fx.as_mut(), self.preview.as_mut()) else { return };
        let Some(since) = p.since else { return };
        let t = since.elapsed().as_secs_f64();
        let (raw, back) = preview::lap(t, p.how.seconds.max(0.05), preview::REST);
        let how = p.how;
        let Some(screen) = (if back { p.back.as_mut() } else { p.there.as_mut() }) else { return };
        if let Some((i, _)) = p.sheet {
            let Some(sheet) = self.paper.sheets.get_mut(i) else { return };
            let size = sheet.size();
            let Some(cover) = sheet.cover() else { return };
            let Some(rtv) = cover.view().cloned() else { return };
            if let Err(e) = render(gpu, fx, screen, &how, raw, &rtv, size, fill, &self.look, t as f32).and_then(|()| cover.present(false)) {
                crate::log::info(format!("wallpaper preview frame: {e}"));
                return;
            }
            sheet.shows = Shows::Moving;
            self.paper.presented(i);
            return;
        }
        if p.sent.is_some_and(|at| at.elapsed().as_secs_f64() < 1.0 / preview::MINI_FPS) {
            return;
        }
        let Some(canvas) = p.canvas.as_ref() else { return };
        let size = canvas.size;
        let Ok(rtv) = canvas.target(gpu) else { return };
        if render(gpu, fx, screen, &how, raw, &rtv, size, fill, &self.look, t as f32).is_ok()
            && let Ok(pixels) = gpu.read(canvas)
        {
            p.sent = Some(Instant::now());
            (self.says)(Says::PreviewFrame { id: p.id, pixels, width: size.0, height: size.1 });
        }
    }

    fn heard(&mut self, h: Heard) {
        match h {
            Heard::Decoded { id, opened, failed, .. } if self.preview.as_ref().is_some_and(|p| p.id == id) => self.preview_decoded(opened, failed),
            Heard::Decoded { id, opened, failed, .. } if id > RECONCILE_IDS => {
                if failed.is_none() {
                    self.reconciled(id, opened);
                } else {
                    self.reconciling = None;
                }
            }
            Heard::Decoded { id, opened, failed, key } => self.decoded(id, opened, failed, key),
            Heard::Set { id, ok } => {
                self.steps.mark(if ok { "set returned" } else { "set refused" });
                if !ok && self.set_id == Some(id) {
                    self.settled = true;
                }
                self.step(Event::Set { id, ok });
            }
            Heard::Named { id } if self.set_id == Some(id) => {
                self.steps.mark("Windows named it");
                self.settled = true;
                if let Ok(mut s) = self.status.lock() {
                    s.hold_ms = self.set_from.map(|at| at.elapsed().as_millis() as u64);
                }
            }
            Heard::Transcoded { id } if self.set_id == Some(id) => {
                self.steps.mark("Windows drew it");
                // Our own change: not news for the poll.
                self.drawn = nightsky_win::wallpaper::transcoded();
            }
            _ => {}
        }
    }

    fn tick(&mut self) {
        self.start_asked();
        self.live_tick();
        self.probe_tick();
        self.prime_check();
        self.step(Event::Tick);
        self.preview_draw();
        if matches!(self.machine.stage(), machine::Stage::Animating | machine::Stage::Revealing) && self.drawing.is_some() {
            let p = self.machine.progress();
            self.frame(p, false);
        }
    }
}

fn run(orders: Receiver<Order>, look: Look, says: Sink, thread: Arc<AtomicU32>, shell_ready: Arc<AtomicBool>, status: Arc<Mutex<Status>>, up: Sender<()>) {
    use windows::Win32::System::Threading::{GetCurrentThreadId, INFINITE};
    let mut msg = MSG::default();
    // SAFETY: makes this thread's queue, so messages can be posted to it.
    unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE);
        thread.store(GetCurrentThreadId(), Ordering::Release);
    }
    // SAFETY: COM for the shell's wallpaper object; this thread reads its messages.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let id = thread.load(Ordering::Acquire);
    let waker: work::Wake = Arc::new(move || wake(id));
    let (decode, decoded) = work::decoder("nightsky-wall-decode", waker.clone());
    let (exact, exact_heard) = work::decoder("nightsky-wall-exact", waker.clone());
    let (shell, shell_heard) = work::shell(waker.clone());
    let card = Arc::new(AtomicBool::new(false));
    let (ahead, ahead_heard) = ready::preparer(card.clone(), waker.clone());
    let (layer_tx, layer_rx) = channel();
    let (we_tx, we_said) = we::helper(waker);
    let paper = Paper::start(move |note| {
        if layer_tx.send(note).is_ok() {
            wake(id);
        }
    });
    if paper.bad {
        crate::log::info("wallpaper paper: no desktop layer; Windows draws the wallpaper and changes are set at once");
    }
    let _ = up.send(());
    crate::island::motion::set_feel(look.motion, look.calm);
    let pacer = Pacer::new();
    let mut state = State {
        look,
        says,
        machine: Machine::new(),
        clock: Instant::now(),
        gpu: None,
        gpu_failed: false,
        gpu_failed_at: Instant::now(),
        fx: None,
        paper,
        layer_rx,
        screens: Vec::new(),
        decode,
        decoded,
        shell,
        shell_heard,
        playing: Vec::new(),
        lately: Vec::new(),
        keys: Vec::new(),
        shown: Vec::new(),
        bakes: Vec::new(),
        set_id: None,
        settled: true,
        set_from: None,
        shell_ready,
        status,
        steps: Steps::default(),
        thread_id: id,
        preview: None,
        we: we_tx,
        we_said,
        asking: std::collections::VecDeque::new(),
        asked: Vec::new(),
        waiting: None,
        facts: None,
        monitors: Vec::new(),
        shell_fit: Fit::Fill,
        before_fit: None,
        own_fit: None,
        usual_fit: None,
        fill: 0,
        card,
        needed_at: Instant::now(),
        picker: false,
        masks_at: mask::generation(),
        unloaded: Vec::new(),
        ahead,
        ahead_heard,
        ready: Vec::new(),
        to_ready: ready::Ahead::default(),
        kept: Vec::new(),
        exact,
        exact_heard,
        baking: None,
        held_set: None,
        new_facts: None,
        ready_now: None,
        priming: None,
        drawing: None,
        last_p: 0.0,
        clock_at: None,
        frozen: false,
        thawed: Vec::new(),
        started_id: None,
        poll_at: Instant::now() + POLL,
        drawn: nightsky_win::wallpaper::transcoded(),
        layout: Vec::new(),
        reconciling: None,
        reconcile_id: 0,
        reconcile_due: true,
        watch: None,
        first: None,
        other_live: other_live(),
        lively: crate::wallpaper::lively::running(),
        lively_at: Instant::now() + LIVELY_POLL,
        engine_started: None,
    };
    // What the first change needs, read now rather than at the press; the
    // paper's windows are asked for (hidden until drawn) and show Windows'
    // picture once Wallpaper Engine's facts say where it plays.
    state.read_shell();
    state.read_facts();
    let _ = state.thread_id;
    let mut frame_at: Option<Instant> = None;
    loop {
        // SAFETY: this thread's own queue.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return;
                }
                windows::Win32::UI::WindowsAndMessaging::DispatchMessageW(&msg);
            }
        }
        for order in orders.try_iter() {
            if let Order::Look(look) = &order {
                crate::island::motion::set_feel(look.motion, look.calm);
            }
            state.order(order);
        }
        while let Ok(h) = state.decoded.try_recv() {
            state.heard(h);
        }
        while let Ok(h) = state.exact_heard.try_recv() {
            if let Heard::Decoded { id, opened, failed, .. } = h {
                state.baked(id, opened, failed);
            }
        }
        while let Ok(h) = state.shell_heard.try_recv() {
            state.heard(h);
        }
        while let Ok(note) = state.layer_rx.try_recv() {
            state.layer_note(note);
        }
        while let Ok(said) = state.we_said.try_recv() {
            state.we_heard(said);
        }
        while let Ok(made) = state.ahead_heard.try_recv() {
            state.made_ahead(made);
        }
        let now = Instant::now();
        if frame_at.is_none_or(|at| now >= at) {
            state.tick();
            frame_at = None;
        }
        if state.machine.busy() || state.preview.is_some() || !state.asking.is_empty() || state.waiting.is_some() || state.priming.is_some() || state.first.is_some() {
            let at = *frame_at.get_or_insert_with(|| pacer.next(Instant::now(), 0.0));
            pacer.wait_until(at);
            continue;
        }
        frame_at = None;
        if now >= state.poll_at {
            state.poll();
        }
        state.catch_up();
        // Nothing wakes this thread at rest but a message or the poll.
        let wait = state.poll_at.saturating_duration_since(Instant::now()).as_millis().clamp(1, u128::from(INFINITE - 1)) as u32;
        // SAFETY: waits on this thread's queue.
        unsafe {
            MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

#[cfg(test)]
#[path = "wall_tests.rs"]
pub(crate) mod tests;
