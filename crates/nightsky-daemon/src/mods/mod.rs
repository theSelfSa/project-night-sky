//! Mods: `%APPDATA%\Project Night Sky\mods\<id>\` (`mod.toml`, `main.luau` and any
//! `lib\*.luau` it requires), each in its own sandboxed Luau VM, all on one
//! worker thread that starts with the first mod turned on. A mod registers
//! handlers for events with `nightsky.on` and calls only what its granted
//! permissions put in its `nightsky` table (`api.rs`).
//!
//! Events come from the daemon's own sources (the UI thread, the media worker,
//! the overlay host) as [`Event`]s, through a gate that keeps each kind to its
//! rate (`Gate`), then into each listening mod's queue. The worker sleeps on its
//! channel until a job comes or the next thing is due (a mod's timer, a held
//! event, a store to write, a busy mod's pause ending): nothing runs at rest.
//!
//! Each mod has its own budgets (a call's time, memory, posts a second, its
//! share of the processor) and strikes; what one mod does never stops Project Night Sky
//! or another mod. How mods work is in `docs/MODS.md`.

mod api;
pub mod overlay;
mod store;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightsky_engine::Config;
use nightsky_engine::mods::{Manifest, Version, toml};
use mlua::{Function, Lua, MultiValue, Table, Thread, ThreadStatus, Value as LuaValue};
use serde_json::{Value, json};

use crate::{log, paths};
use store::Store;

/// Running `main.luau` and its `start`.
const LOAD_BUDGET: Duration = Duration::from_secs(1);
/// One event handler or timer.
const EVENT_BUDGET: Duration = Duration::from_millis(250);
/// A `command` (bound to a key, the knob or a wheel), waits included, as scripts have.
const COMMAND_BUDGET: Duration = Duration::from_secs(10);
/// `stop`; dropped anyway after it.
const STOP_BUDGET: Duration = Duration::from_millis(250);
/// Errors that stop a mod for the session, and the window they count in.
const STRIKES: usize = 5;
const STRIKE_WINDOW: Duration = Duration::from_secs(60);
/// A mod that spends more than `CPU_MOST` of `CPU_WINDOW` running (20%) is
/// paused for `BUSY_PAUSE`.
const CPU_WINDOW: Duration = Duration::from_secs(5);
const CPU_MOST: Duration = Duration::from_secs(1);
const BUSY_PAUSE: Duration = Duration::from_secs(10);
/// Events waiting for one mod.
const MOST_QUEUED: usize = 256;

/// Every event a mod may register for, and the permission it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Start,
    Stop,
    Settings,
    Focus,
    WindowOpened,
    WindowClosed,
    WindowMoved,
    Desktop,
    Media,
    Power,
    Sleep,
    Wake,
    Lock,
    Unlock,
    Network,
    Theme,
    Hotkey,
    Command,
    Dial,
    ActivityAction,
    OverlayClick,
}

pub const EVENTS: [(Kind, &str, Option<&str>); 21] = [
    (Kind::Start, "start", None),
    (Kind::Stop, "stop", None),
    (Kind::Settings, "settings", None),
    (Kind::Focus, "focus", Some("windows.read")),
    (Kind::WindowOpened, "window_opened", Some("windows.read")),
    (Kind::WindowClosed, "window_closed", Some("windows.read")),
    (Kind::WindowMoved, "window_moved", Some("windows.read")),
    (Kind::Desktop, "desktop", None),
    (Kind::Media, "media", Some("media")),
    (Kind::Power, "power", None),
    (Kind::Sleep, "sleep", None),
    (Kind::Wake, "wake", None),
    (Kind::Lock, "lock", None),
    (Kind::Unlock, "unlock", None),
    (Kind::Network, "network", None),
    (Kind::Theme, "theme", None),
    (Kind::Hotkey, "hotkey", Some("input.hotkeys")),
    (Kind::Command, "command", None),
    (Kind::Dial, "dial", Some("input.dial")),
    (Kind::ActivityAction, "activity_action", Some("island")),
    (Kind::OverlayClick, "overlay_click", Some("overlay")),
];

impl Kind {
    pub fn bit(self) -> u32 {
        1 << (self as u32)
    }

    pub fn name(self) -> &'static str {
        EVENTS.iter().find(|(k, ..)| *k == self).map_or("", |(_, n, _)| n)
    }

    fn of(name: &str) -> Option<(Kind, Option<&'static str>)> {
        EVENTS.iter().find(|(_, n, _)| *n == name).map(|(k, _, p)| (*k, *p))
    }
}

/// The window in front, as the `focus` event gives it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FocusEvent {
    pub id: isize,
    pub exe: String,
    pub program: String,
    pub title: String,
    pub class: String,
    pub url: String,
    pub game: bool,
    pub fullscreen: bool,
}

/// A window that opened, or is listed by `nightsky.windows.list()`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowInfo {
    pub id: isize,
    pub exe: String,
    pub program: String,
    pub title: String,
    pub class: String,
    pub at: (i32, i32, i32, i32),
    /// "normal", "maximized" or "minimized".
    pub state: &'static str,
    pub monitor: u32,
    /// Its desktop, from 1; 0 when Windows won't say.
    pub desktop: u32,
}

/// What plays now, as `media` and `nightsky.media()` give it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaNow {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub position: Option<f64>,
    pub duration: Option<f64>,
}

/// What happened, for the mods that listen.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Focus(FocusEvent),
    WindowOpened(WindowInfo),
    WindowClosed { id: isize, exe: String },
    WindowMoved(WindowInfo),
    /// The desktop in front, from 1.
    Desktop { index: usize, id: String, name: String, count: usize },
    /// None: nothing plays or is paused.
    Media(Option<MediaNow>),
    Power { on_charger: Option<bool>, percent: Option<u8>, saver: bool },
    Sleep,
    Wake,
    Lock,
    Unlock,
    Network { connected: bool, kind: &'static str },
    Theme { dark: bool, accent: String },
    /// For one mod: its hotkey field `key` was pressed.
    Hotkey { to: String, key: String },
    /// For one mod: `mod:<id>:<name>[:input]` ran.
    Command { to: String, name: String, input: Option<String> },
    Dial { control: &'static str, pressed: bool, right: bool },
    /// For one mod: a button named `name` on its activity `id`.
    ActivityAction { to: String, id: String, name: String },
    /// For one mod: a click in a region of its overlay.
    OverlayClick { to: String, overlay: u32, region: String, x: f32, y: f32 },
}

fn window_json(w: &WindowInfo) -> Value {
    json!({ "id": w.id, "exe": w.exe, "program": w.program, "title": w.title, "class": w.class, "x": w.at.0, "y": w.at.1, "w": w.at.2, "h": w.at.3, "state": w.state, "monitor": w.monitor, "desktop": w.desktop })
}

pub fn media_json(m: Option<&MediaNow>) -> Value {
    match m {
        Some(m) => json!({ "app": m.app, "title": m.title, "artist": m.artist, "album": m.album, "playing": m.playing, "position": m.position, "duration": m.duration }),
        None => json!({ "app": "", "title": "", "artist": "", "album": "", "playing": false }),
    }
}

impl Event {
    pub fn kind(&self) -> Kind {
        match self {
            Event::Focus(_) => Kind::Focus,
            Event::WindowOpened(_) => Kind::WindowOpened,
            Event::WindowClosed { .. } => Kind::WindowClosed,
            Event::WindowMoved(_) => Kind::WindowMoved,
            Event::Desktop { .. } => Kind::Desktop,
            Event::Media(_) => Kind::Media,
            Event::Power { .. } => Kind::Power,
            Event::Sleep => Kind::Sleep,
            Event::Wake => Kind::Wake,
            Event::Lock => Kind::Lock,
            Event::Unlock => Kind::Unlock,
            Event::Network { .. } => Kind::Network,
            Event::Theme { .. } => Kind::Theme,
            Event::Hotkey { .. } => Kind::Hotkey,
            Event::Command { .. } => Kind::Command,
            Event::Dial { .. } => Kind::Dial,
            Event::ActivityAction { .. } => Kind::ActivityAction,
            Event::OverlayClick { .. } => Kind::OverlayClick,
        }
    }

    /// The one mod it's for, when it's for one.
    pub fn to(&self) -> Option<&str> {
        match self {
            Event::Hotkey { to, .. } | Event::Command { to, .. } | Event::ActivityAction { to, .. } | Event::OverlayClick { to, .. } => Some(to),
            _ => None,
        }
    }

    /// What its handler gets.
    pub fn payload(&self) -> Value {
        match self {
            Event::Focus(f) => json!({ "id": f.id, "exe": f.exe, "program": f.program, "title": f.title, "class": f.class, "url": f.url, "game": f.game, "fullscreen": f.fullscreen }),
            Event::WindowOpened(w) => json!({ "id": w.id, "exe": w.exe, "program": w.program, "title": w.title, "class": w.class }),
            Event::WindowClosed { id, exe } => json!({ "id": id, "exe": exe }),
            Event::WindowMoved(w) => json!({ "id": w.id, "exe": w.exe, "x": w.at.0, "y": w.at.1, "w": w.at.2, "h": w.at.3, "state": w.state, "monitor": w.monitor }),
            Event::Desktop { index, id, name, count } => json!({ "index": index, "id": id, "name": name, "count": count }),
            Event::Media(m) => media_json(m.as_ref()),
            Event::Power { on_charger, percent, saver } => json!({ "on_charger": on_charger, "percent": percent, "saver": saver }),
            Event::Sleep | Event::Wake | Event::Lock | Event::Unlock => json!({}),
            Event::Network { connected, kind } => json!({ "connected": connected, "kind": kind }),
            Event::Theme { dark, accent } => json!({ "mode": if *dark { "dark" } else { "light" }, "accent": accent }),
            Event::Hotkey { key, .. } => json!({ "key": key }),
            Event::Command { name, input, .. } => {
                // A knob's turn is -1 or +1; other input is text.
                let input = match input.as_deref().map(|i| i.trim_start_matches('+').parse::<f64>()) {
                    Some(Ok(n)) => json!(n),
                    _ => json!(input),
                };
                json!({ "name": name, "input": input })
            }
            Event::Dial { control, pressed, right } => json!({ "control": control, "pressed": pressed, "right": right }),
            Event::ActivityAction { id, name, .. } => json!({ "id": id, "name": name }),
            Event::OverlayClick { overlay, region, x, y, .. } => json!({ "overlay": overlay, "region": region, "x": x, "y": y }),
        }
    }

    /// Events with the same key replace each other while waiting: only the
    /// latest focus, media or place of a window counts.
    fn latest_wins(&self) -> Option<String> {
        match self {
            Event::Focus(_) => Some("focus".into()),
            Event::Media(_) => Some("media".into()),
            Event::WindowMoved(w) => Some(format!("moved:{}", w.id)),
            _ => None,
        }
    }
}

/// Keeps each kind of event to its rate, before any mod sees it: the latest
/// focus at most 20 a second, media 4 a second, each window's moves one per
/// 100 ms (all latest-wins, held for their turn); 50 windows opened or closed
/// a second and 60 dial events, past which they're counted as `dropped` on the
/// next one; and news that only matters on a change (desktop, power, network,
/// theme) only when it changed.
#[derive(Default)]
struct Gate {
    last: HashMap<String, Instant>,
    held: HashMap<String, (Instant, Event)>,
    seconds: HashMap<Kind, (Instant, u32, u32)>,
    said: HashMap<Kind, Value>,
}

impl Gate {
    fn interval(e: &Event) -> Option<Duration> {
        match e {
            Event::Focus(_) => Some(Duration::from_millis(50)),
            Event::Media(_) => Some(Duration::from_millis(250)),
            Event::WindowMoved(_) => Some(Duration::from_millis(100)),
            _ => None,
        }
    }

    fn per_second(kind: Kind) -> Option<u32> {
        match kind {
            Kind::WindowOpened | Kind::WindowClosed => Some(50),
            Kind::Dial => Some(60),
            _ => None,
        }
    }

    /// What may go on now, with how many of its kind were dropped before it.
    fn admit(&mut self, e: Event, now: Instant) -> Option<(Event, u32)> {
        let kind = e.kind();
        if matches!(kind, Kind::Desktop | Kind::Power | Kind::Network | Kind::Theme) {
            let payload = e.payload();
            if self.said.get(&kind) == Some(&payload) {
                return None;
            }
            self.said.insert(kind, payload);
        }
        if let (Some(key), Some(every)) = (e.latest_wins(), Self::interval(&e)) {
            let due = self.last.get(&key).map(|at| *at + every);
            if due.is_some_and(|due| now < due) {
                self.held.insert(key, (due.unwrap_or(now), e));
                return None;
            }
            self.held.remove(&key);
            self.last.insert(key, now);
            if self.last.len() > 512 {
                self.last.retain(|_, at| now.saturating_duration_since(*at) < Duration::from_secs(1));
            }
            return Some((e, 0));
        }
        if let Some(most) = Self::per_second(kind) {
            let (since, count, dropped) = self.seconds.entry(kind).or_insert((now, 0, 0));
            if now.saturating_duration_since(*since) >= Duration::from_secs(1) {
                *since = now;
                *count = 0;
            }
            *count += 1;
            if *count > most {
                *dropped += 1;
                return None;
            }
            return Some((e, std::mem::take(dropped)));
        }
        Some((e, 0))
    }

    /// Held events whose turn has come.
    fn due(&mut self, now: Instant) -> Vec<Event> {
        let keys: Vec<String> = self.held.iter().filter(|(_, (at, _))| *at <= now).map(|(k, _)| k.clone()).collect();
        let mut out = Vec::new();
        for key in keys {
            if let Some((_, e)) = self.held.remove(&key) {
                self.last.insert(key, now);
                out.push(e);
            }
        }
        out
    }

    fn next_due(&self) -> Option<Instant> {
        self.held.values().map(|(at, _)| *at).min()
    }
}

/// What a window id is, to a mod that wants to touch it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Gone,
    /// One of Project Night Sky's own windows: never touched.
    Ours,
    /// Runs as administrator: only activating and closing are known to work.
    Admin,
    Fine,
}

/// What a mod's functions read, from the daemon or, in tests, made up.
pub struct Reads {
    pub focus: Box<dyn Fn() -> FocusEvent + Send + Sync>,
    pub windows: Box<dyn Fn() -> Vec<WindowInfo> + Send + Sync>,
    pub media: Box<dyn Fn() -> Option<MediaNow> + Send + Sync>,
    pub check: Box<dyn Fn(isize) -> Check + Send + Sync>,
    /// A window's frame on screen, in pixels.
    pub frame: Box<dyn Fn(isize) -> Option<Frame> + Send + Sync>,
    /// A window as `window_opened` and `window_moved` tell it; None when it's
    /// gone or isn't a top-level window someone sees.
    pub describe: Box<dyn Fn(isize) -> Option<WindowInfo> + Send + Sync>,
}

/// A window's place and size: x, y, width, height.
pub type Frame = (i32, i32, i32, i32);
/// Sends a message for the app, with the mod's id.
pub type Post = Box<dyn Fn(&str, Value) + Send + Sync>;

/// Where what mods do goes.
pub struct Outlets {
    /// A message for the app (`notify`, `chip`, `activity`, `run`,
    /// `mod_window`, `mod_glass`, `mods_listen`), with the mod's id.
    pub post: Post,
    /// An order for the overlay host.
    pub draw: Box<dyn Fn(overlay::Order) + Send + Sync>,
    pub reads: Reads,
    /// `%LOCALAPPDATA%\Project Night Sky\mods`: each mod's `store.json` is in a folder of its own here.
    pub store_root: PathBuf,
}

/// What a mod running needs to know of the rest of Project Night Sky's settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Context {
    pub glass_on: bool,
    /// Apps with Glass's inside layer switched on by the user.
    pub glass_inside: Vec<String>,
}

impl Context {
    pub fn of(config: &Config) -> Self {
        Self { glass_on: config.glass.on, glass_inside: config.glass.apps.iter().filter(|(_, r)| r.inside == Some(true)).map(|(app, _)| app.clone()).collect() }
    }
}

/// A mod that should be running, read and checked.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub manifest: Manifest,
    pub source: String,
    /// Its other `.luau` files, by their path in its folder, for `require`.
    pub files: Vec<(String, String)>,
    /// What the user granted that the manifest asks for.
    pub granted: Vec<String>,
    /// Its settings, defaults filled in, each checked against the schema.
    pub settings: toml::Table,
    /// Changes when any of its files does.
    pub stamp: u64,
}

impl Wanted {
    fn has(&self, permission: &str) -> bool {
        self.granted.iter().any(|g| g == permission)
    }
}

enum Job {
    Sync(Vec<Wanted>, Context),
    Event(Event),
    /// "Start again" for a mod its strikes stopped, or one that couldn't start.
    Restart(String),
}

pub fn folder() -> PathBuf {
    paths::config_dir().join("mods")
}

/// The window in front, kept up by the app for `nightsky.focus()`.
pub static FRONT: Mutex<Option<FocusEvent>> = Mutex::new(None);

/// Hands events to the mods' thread from any thread (the media worker, the overlay host).
#[derive(Clone)]
pub struct Sink {
    tx: Sender<Job>,
    listening: Arc<AtomicU32>,
}

impl Sink {
    pub fn send(&self, e: Event) {
        if wanted_now(&e, &self.listening) {
            let _ = self.tx.send(Job::Event(e));
        }
    }
}

/// Whether anything running would hear it. Sleep, wake, lock and unlock
/// always go: they pause and resume every mod's timers.
fn wanted_now(e: &Event, listening: &AtomicU32) -> bool {
    e.to().is_some() || matches!(e, Event::Sleep | Event::Wake | Event::Lock | Event::Unlock) || listening.load(Ordering::Acquire) & e.kind().bit() != 0
}

/// The way in for sources on other threads (media, network, window moves,
/// the window procedure), once the mods' thread runs.
static SINK: Mutex<Option<Sink>> = Mutex::new(None);

/// Hands an event to the mods listening for it, from any thread.
pub fn tell(e: Event) {
    if let Some(sink) = SINK.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        sink.send(e);
    }
}

pub struct Mods {
    out: Arc<Outlets>,
    jobs: Option<Sender<Job>>,
    /// The worker was started again after its thread went (once at most).
    restarted: bool,
    /// Every event any running mod listens to, a bit each.
    listening: Arc<AtomicU32>,
    status: Arc<Mutex<Value>>,
    /// Hotkeys wanted: (mod, its field, the combination).
    hotkeys: Vec<(String, String, String)>,
    last: Option<(Vec<Wanted>, Context)>,
}

impl Mods {
    pub fn new(out: Outlets) -> Self {
        Self { out: Arc::new(out), jobs: None, restarted: false, listening: Arc::new(AtomicU32::new(0)), status: Arc::new(Mutex::new(json!({ "mods": [] }))), hotkeys: Vec::new(), last: None }
    }

    /// Reads the mods turned on in `config` from the mods folder and hands
    /// them to the worker, which loads, reloads, updates or stops each.
    pub fn sync(&mut self, config: &Config) {
        let wanted = wanted(&folder(), config);
        self.hotkeys = wanted
            .iter()
            .filter(|w| w.has("input.hotkeys"))
            .flat_map(|w| nightsky_engine::mods::trigger_keys(&w.manifest, &w.settings).into_iter().map(|(key, combo)| (w.manifest.id.clone(), key, combo)))
            .collect();
        if wanted.is_empty() && self.jobs.is_none() {
            return;
        }
        let context = Context::of(config);
        self.last = Some((wanted.clone(), context.clone()));
        self.job(Job::Sync(wanted, context));
    }

    /// Hands an event to the mods listening for it; nothing is sent when none is.
    pub fn send(&mut self, e: Event) {
        if self.jobs.is_some() && wanted_now(&e, &self.listening) {
            self.job(Job::Event(e));
        }
    }

    pub fn wants(&self, kind: Kind) -> bool {
        self.listening.load(Ordering::Acquire) & kind.bit() != 0
    }

    /// Each mod running, stopped or busy, and its last error, for Settings.
    pub fn status(&self) -> Value {
        self.status.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub fn hotkeys(&self) -> &[(String, String, String)] {
        &self.hotkeys
    }

    /// `mod:<id>:<name>[:input]` ran (a key, the knob, a wheel, an activity's
    /// button): the mod's `command`, or its `activity_action`.
    pub fn command(&mut self, arg: &str) -> bool {
        match command_event(arg) {
            Some(e) if self.jobs.is_some() => {
                self.send(e);
                true
            }
            _ => false,
        }
    }

    pub fn restart(&mut self, id: &str) {
        if self.jobs.is_some() {
            self.job(Job::Restart(id.to_string()));
        }
    }

    fn job(&mut self, job: Job) {
        if self.jobs.is_none() && !self.spawn() {
            return;
        }
        if self.jobs.as_ref().is_some_and(|jobs| jobs.send(job).is_err()) {
            // Should be impossible: every mistake a mod makes is an error, not a panic.
            log::warn("mods: the worker thread has gone");
            self.jobs = None;
            if !std::mem::replace(&mut self.restarted, true) && self.spawn() {
                log::warn("mods: the worker started again");
                if let Some((wanted, context)) = self.last.clone() {
                    if let Some(tx) = &self.jobs {
                        let _ = tx.send(Job::Sync(wanted, context));
                    }
                }
            } else {
                log::warn("mods stay off until Project Night Sky starts again");
                self.listening.store(0, Ordering::Release);
            }
        }
    }

    fn spawn(&mut self) -> bool {
        let (tx, rx) = channel();
        let (out, status, listening) = (self.out.clone(), self.status.clone(), self.listening.clone());
        if std::thread::Builder::new().name("nightsky-mods".into()).spawn(move || worker(rx, out, status, listening)).is_err() {
            log::warn("mods: the worker thread couldn't start; mods stay off");
            return false;
        }
        *SINK.lock().unwrap_or_else(|p| p.into_inner()) = Some(Sink { tx: tx.clone(), listening: self.listening.clone() });
        self.jobs = Some(tx);
        true
    }
}

/// The event `mod:<arg>` is: a command, or an activity's button.
fn command_event(arg: &str) -> Option<Event> {
    let (id, rest) = arg.split_once(':')?;
    if !nightsky_engine::mods::valid_id(id) {
        return None;
    }
    if let Some(button) = rest.strip_prefix("@activity\n") {
        let (activity, name) = button.split_once('\n')?;
        return Some(Event::ActivityAction { to: id.into(), id: activity.into(), name: name.into() });
    }
    let (name, input) = rest.split_once(':').map_or((rest, None), |(n, i)| (n, Some(i.to_string())));
    (!name.is_empty()).then(|| Event::Command { to: id.into(), name: name.into(), input })
}

/// The mods turned on, each read from its folder and checked. One that can't
/// run is logged and left out.
fn wanted(root: &Path, config: &Config) -> Vec<Wanted> {
    let here = Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0));
    let mut out = Vec::new();
    let mut ids: Vec<&String> = config.mods.iter().filter(|(_, e)| e.on).map(|(id, _)| id).collect();
    ids.sort();
    for id in ids {
        match read(root, id, &config.mods[id], here) {
            Ok(w) => out.push(w),
            Err(e) => log::warn(format!("mod {id} not started: {e}")),
        }
    }
    out
}

/// Every `.luau` file in a mod's folder but `main.luau`, by its path there,
/// within the limits a mod has.
fn luau_files(dir: &Path) -> Result<Vec<(String, String)>, String> {
    let mut found = Vec::new();
    let mut walk = vec![(dir.to_path_buf(), String::new(), 0usize)];
    while let Some((at, prefix, depth)) = walk.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let path = format!("{prefix}{name}");
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() && depth < 3 {
                walk.push((entry.path(), format!("{path}/"), depth + 1));
            } else if kind.is_file() && path.to_ascii_lowercase().ends_with(".luau") && path != "main.luau" {
                if nightsky_engine::mods::inner_path(&path).is_err() {
                    continue;
                }
                let size = entry.metadata().map_or(0, |m| m.len());
                if size > nightsky_engine::mods::MOST_FILE_BYTES {
                    return Err(format!("{path} is over 1 MB"));
                }
                found.push((path, std::fs::read_to_string(entry.path()).map_err(|e| format!("{name}: {e}"))?));
            }
        }
    }
    if found.iter().map(|(_, s)| s.len() as u64).sum::<u64>() > nightsky_engine::mods::MOST_FOLDER_BYTES {
        return Err("its Luau is more than 4 MB".into());
    }
    found.sort();
    Ok(found)
}

fn read(root: &Path, id: &str, entry: &nightsky_engine::ModEntry, here: Version) -> Result<Wanted, String> {
    if !nightsky_engine::mods::valid_id(id) {
        return Err("not a mod id".into());
    }
    let dir = root.join(id);
    let text = std::fs::read_to_string(dir.join("mod.toml")).map_err(|e| format!("no mod.toml ({e})"))?;
    let manifest = Manifest::parse(&text, id).map_err(|problems| problems.join("; "))?;
    manifest.compatible(here)?;
    let source = std::fs::read_to_string(dir.join("main.luau")).map_err(|e| format!("no main.luau ({e})"))?;
    if source.len() as u64 > nightsky_engine::mods::MOST_FILE_BYTES {
        return Err("main.luau is over 1 MB".into());
    }
    let files = luau_files(&dir)?;
    let resolved = manifest.values(Some(&entry.settings));
    for note in &resolved.notes {
        log::warn(format!("mod {id} setting {note}"));
    }
    let mut hash = DefaultHasher::new();
    (&text, &source, &files).hash(&mut hash);
    let granted = entry.granted.iter().filter(|g| manifest.permissions.contains(g)).cloned().collect();
    Ok(Wanted { manifest, source, files, granted, settings: resolved.values, stamp: hash.finish() })
}

/// A live timer of a mod's, or a command waiting in `nightsky.wait`.
struct Timer {
    id: u64,
    due: Instant,
    every: Option<Duration>,
    fire: Fire,
}

/// What a timer does when it's due.
#[derive(Clone)]
enum Fire {
    Call(Function),
    /// Resumes a waiting command, which must end by `deadline`.
    Resume { thread: Thread, deadline: Instant },
}

/// An overlay a mod has open, as its functions see it.
struct OverlayState {
    n: u32,
    spec: overlay::Spec,
    shapes: Vec<overlay::Prim>,
    regions: Vec<overlay::Region>,
    presents: (Instant, u32),
}

/// What a mod's functions share with the host.
struct ModState {
    id: String,
    manifest: Manifest,
    deadline: Cell<Instant>,
    /// The command coroutine running now: `nightsky.wait` may yield it.
    command: RefCell<Option<Thread>>,
    /// Events it has handlers for, a bit each.
    listens: Cell<u32>,
    timers: RefCell<Vec<Timer>>,
    next_timer: Cell<u64>,
    store: RefCell<Store>,
    overlays: RefCell<Vec<OverlayState>>,
    next_overlay: Cell<u32>,
    windows_pace: Cell<(Instant, u32)>,
    /// Apps it asked Glass about, cleared when it stops.
    glass: RefCell<BTreeSet<String>>,
    context: RefCell<Context>,
    settings: RefCell<toml::Table>,
}

impl ModState {
    fn now_listens(&self, lua: &Lua) {
        let mut bits = 0;
        if let Ok(handlers) = lua.named_registry_value::<Table>(api::HANDLERS) {
            for (kind, name, _) in EVENTS {
                if handlers.get::<Option<Function>>(name).ok().flatten().is_some() {
                    bits |= kind.bit();
                }
            }
        }
        self.listens.set(bits);
    }
}

struct Running {
    wanted: Wanted,
    lua: Lua,
    st: Rc<ModState>,
    strikes: Vec<Instant>,
    /// Stopped for this session after too many errors, with the first line of
    /// the last; a change to its files, Start again, or off and on starts it again.
    stopped: Option<String>,
    queue: VecDeque<(Event, u32)>,
    /// Events dropped from a full queue, told on the next one.
    dropped: u32,
    /// Time spent running, by when it ended, over the last few seconds.
    cpu: VecDeque<(Instant, Duration)>,
    busy_until: Option<Instant>,
    errors: u32,
    last_error: Option<String>,
}

impl Drop for Running {
    fn drop(&mut self) {
        // Timers hold the mod's functions; nothing of its VM outlives it.
        self.st.timers.borrow_mut().clear();
    }
}

impl Running {
    fn id(&self) -> &str {
        &self.wanted.manifest.id
    }

    fn busy(&self, now: Instant) -> bool {
        self.busy_until.is_some_and(|until| now < until)
    }

    /// Runs `f` within `budget`, and counts the time against its share.
    fn run(&mut self, budget: Duration, f: impl FnOnce(&Lua) -> mlua::Result<()>) -> Result<(), String> {
        let started = Instant::now();
        self.st.deadline.set(started + budget);
        let result = f(&self.lua);
        let end = Instant::now();
        let spent = end.saturating_duration_since(started);
        self.cpu.push_back((end, spent));
        while self.cpu.front().is_some_and(|(at, _)| end.saturating_duration_since(*at) > CPU_WINDOW) {
            self.cpu.pop_front();
        }
        if self.cpu.iter().map(|(_, d)| *d).sum::<Duration>() > CPU_MOST && !self.busy(end) {
            log::warn(format!("mod {} used more than its share of the processor; paused for {} s", self.id(), BUSY_PAUSE.as_secs()));
            self.busy_until = Some(end + BUSY_PAUSE);
            self.cpu.clear();
        }
        // Its handlers may have changed.
        self.st.now_listens(&self.lua);
        result.map_err(|e| brief(&e))
    }

    /// Calls the mod's handler for `event`, if it has one.
    fn call(&mut self, event: &str, budget: Duration, payload: &Value) -> Result<(), String> {
        if self.stopped.is_some() {
            return Ok(());
        }
        let handler = self.lua.named_registry_value::<Table>(api::HANDLERS).and_then(|h| h.get::<Option<Function>>(event)).map_err(|e| e.to_string())?;
        let Some(handler) = handler else { return Ok(()) };
        let payload = payload.clone();
        self.run(budget, move |lua| {
            let arg = store::to_lua(lua, &payload)?;
            handler.call::<()>(arg)
        })
    }

    /// Starts the mod's `command` handler as a coroutine, so `nightsky.wait`
    /// can yield it while other mods go on.
    fn command(&mut self, payload: &Value) -> Result<(), String> {
        if self.stopped.is_some() {
            return Ok(());
        }
        let handler = self.lua.named_registry_value::<Table>(api::HANDLERS).and_then(|h| h.get::<Option<Function>>("command")).map_err(|e| e.to_string())?;
        let Some(handler) = handler else { return Ok(()) };
        let thread = self.lua.create_thread(handler).map_err(|e| e.to_string())?;
        self.resume(thread, Instant::now() + COMMAND_BUDGET, Some(payload))
    }

    /// Runs a command's coroutine until it ends, fails or waits; a wait goes
    /// in its timers, to be resumed when it's up.
    fn resume(&mut self, thread: Thread, deadline: Instant, payload: Option<&Value>) -> Result<(), String> {
        *self.st.command.borrow_mut() = Some(thread.clone());
        let mut yielded = MultiValue::new();
        let running = thread.clone();
        let result = self.run(deadline.saturating_duration_since(Instant::now()), |lua| {
            let args = match payload {
                Some(p) => MultiValue::from_vec(vec![store::to_lua(lua, p)?]),
                None => MultiValue::new(),
            };
            yielded = running.resume::<MultiValue>(args)?;
            Ok(())
        });
        *self.st.command.borrow_mut() = None;
        result?;
        if !matches!(thread.status(), ThreadStatus::Resumable) {
            return Ok(());
        }
        let mut values = yielded.into_iter();
        let ms = match (values.next(), values.next()) {
            (Some(LuaValue::LightUserData(mark)), Some(LuaValue::Number(ms))) if mark == api::wait_mark() => ms,
            (Some(LuaValue::LightUserData(mark)), Some(LuaValue::Integer(ms))) if mark == api::wait_mark() => ms as f64,
            _ => return Err("a command can't yield, except through nightsky.wait".into()),
        };
        let id = self.st.next_timer.get();
        self.st.next_timer.set(id + 1);
        let due = Instant::now() + Duration::from_millis(ms.clamp(0.0, api::MOST_WAIT_MS as f64) as u64);
        self.st.timers.borrow_mut().push(Timer { id, due, every: None, fire: Fire::Resume { thread, deadline } });
        Ok(())
    }

    /// One error: logged and kept for Settings; the fifth within a minute stops the mod.
    fn strike(&mut self, what: &str, error: &str, out: &Outlets) {
        log::warn(format!("mod {} ({what}): {error}", self.id()));
        let first = error.lines().next().unwrap_or_default().to_string();
        self.errors += 1;
        self.last_error = Some(first.clone());
        let now = Instant::now();
        self.strikes.retain(|at| now.saturating_duration_since(*at) < STRIKE_WINDOW);
        self.strikes.push(now);
        if self.strikes.len() >= STRIKES && self.stopped.is_none() {
            log::warn(format!("mod {} stopped after {STRIKES} errors in a minute", self.id()));
            (out.post)(self.id(), json!({ "op": "notify", "title": format!("Mod {} stopped", self.wanted.manifest.name), "text": first }));
            self.stopped = Some(first);
            self.queue.clear();
            self.let_go(out);
        }
    }

    /// Everything it holds outside its VM goes: timers, overlays, Glass
    /// requests; its store is written.
    fn let_go(&mut self, out: &Outlets) {
        self.st.timers.borrow_mut().clear();
        if !self.st.overlays.borrow().is_empty() {
            self.st.overlays.borrow_mut().clear();
            (out.draw)(overlay::Order::CloseAll { id: self.id().to_string() });
        }
        if !self.st.glass.borrow().is_empty() {
            self.st.glass.borrow_mut().clear();
            (out.post)(self.id(), json!({ "op": "mod_glass", "do": "clear_all" }));
        }
        self.st.store.borrow_mut().write();
    }

    fn stop(mut self, reason: &str, out: &Outlets) {
        if self.stopped.is_none()
            && let Err(e) = self.call("stop", STOP_BUDGET, &json!({ "reason": reason }))
        {
            log::warn(format!("mod {} (stop): {e}", self.id()));
        }
        self.let_go(out);
    }

    fn enqueue(&mut self, e: Event, dropped: u32) {
        if let Some(key) = e.latest_wins()
            && let Some(at) = self.queue.iter().position(|(q, _)| q.latest_wins().as_deref() == Some(key.as_str()))
        {
            self.queue[at] = (e, dropped);
            return;
        }
        if self.queue.len() >= MOST_QUEUED {
            // Room is made by the oldest of a kind only the latest of counts; else this one goes.
            match self.queue.iter().position(|(q, _)| q.latest_wins().is_some()) {
                Some(at) => {
                    self.queue.remove(at);
                }
                None => {
                    self.dropped += 1 + dropped;
                    return;
                }
            }
        }
        self.queue.push_back((e, dropped));
    }

    /// When it next needs the worker: a timer, its store, or the end of a pause.
    fn next_due(&self, asleep: bool) -> Option<Instant> {
        let timers = if asleep || self.stopped.is_some() { None } else { self.st.timers.borrow().iter().map(|t| t.due).min() };
        let timers = match self.busy_until {
            Some(until) => timers.map(|t| t.max(until)).or((!self.queue.is_empty()).then_some(until)),
            None => timers,
        };
        [timers, self.st.store.borrow().due()].into_iter().flatten().min()
    }
}

/// The thread every mod runs on.
struct Host {
    running: Vec<Running>,
    /// Mods that couldn't start, kept for Start again: (what was wanted, why).
    failed: Vec<(Wanted, String)>,
    out: Arc<Outlets>,
    context: Context,
    gate: Gate,
    sleeping: bool,
    locked: bool,
    status: Arc<Mutex<Value>>,
    listening: Arc<AtomicU32>,
    /// Windows' programs by id, so `window_closed` can say what closed.
    known: HashMap<isize, String>,
}

fn worker(jobs: Receiver<Job>, out: Arc<Outlets>, status: Arc<Mutex<Value>>, listening: Arc<AtomicU32>) {
    // SAFETY: COM for this thread only, for what mods read of windows (their desktop).
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    let mut host = Host { running: Vec::new(), failed: Vec::new(), out, context: Context::default(), gate: Gate::default(), sleeping: false, locked: false, status, listening, known: HashMap::new() };
    loop {
        let now = Instant::now();
        let first = match host.next_due() {
            None => jobs.recv().ok(),
            Some(due) => match jobs.recv_timeout(due.saturating_duration_since(now)) {
                Ok(job) => Some(job),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
        };
        let waited = first.is_none() && host.next_due().is_none();
        if waited {
            break;
        }
        for job in first.into_iter().chain(jobs.try_iter()) {
            host.job(job);
        }
        host.turn(Instant::now());
    }
    let out = host.out.clone();
    for r in host.running.drain(..) {
        r.stop("quit", &out);
    }
}

impl Host {
    fn job(&mut self, job: Job) {
        let now = Instant::now();
        match job {
            Job::Sync(wanted, context) => self.sync(wanted, context),
            Job::Restart(id) => self.restart(&id),
            Job::Event(e) => {
                match e {
                    Event::Sleep => self.sleeping = true,
                    Event::Wake => self.sleeping = false,
                    Event::Lock => self.locked = true,
                    Event::Unlock => self.locked = false,
                    _ => {}
                }
                if let Some((e, dropped)) = self.gate.admit(e, now) {
                    self.deliver(e, dropped);
                }
            }
        }
    }

    /// One turn after jobs came or something fell due: held events, queues,
    /// timers, stores, and what Settings and the app are told.
    fn turn(&mut self, now: Instant) {
        for e in self.gate.due(now) {
            self.deliver(e, 0);
        }
        self.drain(now);
        self.timers(now);
        for r in &self.running {
            if r.st.store.borrow().due().is_some_and(|due| due <= now) {
                r.st.store.borrow_mut().write();
            }
        }
        self.publish(now);
    }

    fn asleep(&self) -> bool {
        self.sleeping || self.locked
    }

    fn next_due(&self) -> Option<Instant> {
        let asleep = self.asleep();
        self.running.iter().filter_map(|r| r.next_due(asleep)).chain(self.gate.next_due()).min()
    }

    fn deliver(&mut self, e: Event, dropped: u32) {
        let kind = e.kind();
        let bit = kind.bit();
        if !self.running.iter().any(|r| r.stopped.is_none() && r.st.listens.get() & bit != 0) {
            return;
        }
        // Sources send a window's id alone; it's read here, after the gate,
        // off the UI thread. A closed window can't be read: its program is
        // what it was when it was seen.
        let e = match e {
            Event::WindowOpened(w) | Event::WindowMoved(w) if w.exe.is_empty() => {
                let Some(found) = (self.out.reads.describe)(w.id) else { return };
                self.known.insert(found.id, found.exe.clone());
                if kind == Kind::WindowOpened { Event::WindowOpened(found) } else { Event::WindowMoved(found) }
            }
            Event::WindowClosed { id, exe } if exe.is_empty() => Event::WindowClosed { id, exe: self.known.remove(&id).unwrap_or_default() },
            e => e,
        };
        for r in self.running.iter_mut() {
            if r.stopped.is_some() || r.st.listens.get() & bit == 0 || e.to().is_some_and(|to| to != r.id()) {
                continue;
            }
            r.enqueue(e.clone(), dropped);
        }
    }

    fn drain(&mut self, now: Instant) {
        let out = self.out.clone();
        for r in self.running.iter_mut() {
            while r.stopped.is_none() && !r.busy(now) {
                let Some((e, dropped)) = r.queue.pop_front() else { break };
                let mut payload = e.payload();
                let lost = dropped + std::mem::take(&mut r.dropped);
                if lost > 0 {
                    payload["dropped"] = json!(lost);
                }
                let kind = e.kind();
                let done = if kind == Kind::Command { r.command(&payload) } else { r.call(kind.name(), EVENT_BUDGET, &payload) };
                if let Err(error) = done {
                    r.strike(kind.name(), &error, &out);
                }
            }
        }
    }

    fn timers(&mut self, now: Instant) {
        if self.asleep() {
            return;
        }
        let out = self.out.clone();
        for r in self.running.iter_mut() {
            if r.stopped.is_some() || r.busy(now) {
                continue;
            }
            let due: Vec<(u64, Fire)> = {
                let mut timers = r.st.timers.borrow_mut();
                let due: Vec<(u64, Fire)> = timers.iter().filter(|t| t.due <= now).map(|t| (t.id, t.fire.clone())).collect();
                timers.retain_mut(|t| {
                    if t.due > now {
                        return true;
                    }
                    match t.every {
                        Some(every) => {
                            t.due = (t.due + every).max(now + every / 2);
                            true
                        }
                        None => false,
                    }
                });
                due
            };
            for (_, fire) in due {
                if r.stopped.is_some() || r.busy(now) {
                    break;
                }
                let (what, done) = match fire {
                    Fire::Call(f) => ("timer", r.run(EVENT_BUDGET, move |_| f.call::<()>(()))),
                    // Asleep or locked past its deadline: it ends where it waited.
                    Fire::Resume { deadline, .. } if deadline <= now => {
                        log::info(format!("mod {}: a command's wait outlasted its 10 s, so it ended there", r.id()));
                        continue;
                    }
                    Fire::Resume { thread, deadline } => ("command", r.resume(thread, deadline, None)),
                };
                if let Err(error) = done {
                    r.strike(what, &error, &out);
                }
            }
        }
    }

    /// Brings what runs in line with what's wanted.
    fn sync(&mut self, wanted: Vec<Wanted>, context: Context) {
        let out = self.out.clone();
        let context_changed = context != self.context;
        self.context = context.clone();
        self.failed.retain(|(w, _)| wanted.iter().any(|x| x.manifest.id == w.manifest.id && x.stamp == w.stamp && x.granted == w.granted));
        // Off, or gone.
        let mut kept = Vec::new();
        for r in self.running.drain(..) {
            if wanted.iter().any(|w| w.manifest.id == r.id()) {
                kept.push(r);
            } else {
                log::info(format!("mod {} off", r.id()));
                r.stop("off", &out);
            }
        }
        self.running = kept;
        for w in wanted {
            if self.failed.iter().any(|(f, _)| f.manifest.id == w.manifest.id) {
                continue;
            }
            let at = self.running.iter().position(|r| r.id() == w.manifest.id);
            if let Some(i) = at {
                let r = &mut self.running[i];
                if r.wanted.stamp == w.stamp && r.wanted.granted == w.granted {
                    if context_changed {
                        *r.st.context.borrow_mut() = context.clone();
                    }
                    if r.wanted.settings != w.settings {
                        let changed: Vec<String> = w.settings.iter().filter(|(k, v)| r.wanted.settings.get(*k) != Some(v)).map(|(k, _)| k.clone()).collect();
                        r.wanted.settings = w.settings.clone();
                        if let Err(e) = new_settings(r, &changed) {
                            r.strike("settings", &e, &out);
                        }
                    }
                    continue;
                }
                self.running.remove(i).stop("reload", &out);
            }
            self.start(w);
        }
    }

    fn start(&mut self, w: Wanted) {
        let (id, name) = (w.manifest.id.clone(), w.manifest.name.clone());
        match load(w.clone(), &self.out, &self.context) {
            Ok(r) => {
                log::info(format!("mod {id} started"));
                self.running.push(r);
            }
            Err(e) => {
                log::warn(format!("mod {id} couldn't start: {e}"));
                (self.out.post)(&id, json!({ "op": "notify", "title": format!("Mod {name} couldn't start"), "text": e.lines().next().unwrap_or_default() }));
                self.failed.push((w, e));
            }
        }
    }

    fn restart(&mut self, id: &str) {
        if let Some(at) = self.running.iter().position(|r| r.id() == id && r.stopped.is_some()) {
            let r = self.running.remove(at);
            let w = r.wanted.clone();
            drop(r);
            self.start(w);
        } else if let Some(at) = self.failed.iter().position(|(w, _)| w.manifest.id == id) {
            let (w, _) = self.failed.remove(at);
            self.start(w);
        }
    }

    /// Settings' view of every mod, and the events anyone listens to.
    fn publish(&mut self, now: Instant) {
        let mut list: Vec<Value> = self
            .running
            .iter()
            .map(|r| {
                let state = if r.stopped.is_some() {
                    "stopped"
                } else if r.busy(now) {
                    "busy"
                } else {
                    "running"
                };
                let listens: Vec<&str> = EVENTS.iter().filter(|(k, ..)| r.st.listens.get() & k.bit() != 0).map(|(_, n, _)| *n).collect();
                json!({ "id": r.id(), "state": state, "error": r.stopped.clone().or_else(|| r.last_error.clone()), "errors": r.errors, "listens": listens, "store_bytes": r.st.store.borrow().bytes(), "overlays": r.st.overlays.borrow().len(), "timers": r.st.timers.borrow().len() })
            })
            .collect();
        list.extend(self.failed.iter().map(|(w, e)| json!({ "id": w.manifest.id, "state": "failed", "error": e.lines().next().unwrap_or_default(), "errors": 1 })));
        *self.status.lock().unwrap_or_else(|p| p.into_inner()) = json!({ "mods": list });
        let bits = self.running.iter().filter(|r| r.stopped.is_none()).fold(0, |bits, r| bits | r.st.listens.get());
        let was = self.listening.load(Ordering::Acquire);
        if bits & Kind::WindowClosed.bit() != 0 && was & Kind::WindowClosed.bit() == 0 {
            self.known = (self.out.reads.windows)().into_iter().map(|w| (w.id, w.exe)).collect();
        } else if bits & Kind::WindowClosed.bit() == 0 {
            self.known.clear();
        }
        if self.listening.swap(bits, Ordering::AcqRel) != bits {
            (self.out.post)("", json!({ "op": "mods_listen", "bits": bits }));
        }
    }
}

/// Puts the new values in `nightsky.settings` and tells the mod which changed.
fn new_settings(r: &mut Running, changed: &[String]) -> Result<(), String> {
    *r.st.settings.borrow_mut() = r.wanted.settings.clone();
    let nightsky: Table = r.lua.named_registry_value(api::NIGHTSKY).map_err(|e| e.to_string())?;
    let settings = api::settings_table(&r.lua, &r.wanted.settings).map_err(|e| e.to_string())?;
    nightsky.set_readonly(false);
    let set = nightsky.set("settings", settings);
    nightsky.set_readonly(true);
    set.map_err(|e| e.to_string())?;
    r.call("settings", EVENT_BUDGET, &json!({ "changed": changed }))
}

/// An error as one line the user can act on: what went wrong, and where in the
/// mod. An error from one of Project Night Sky's functions has no line of its own; the
/// traceback says where the mod called it.
fn brief(e: &mlua::Error) -> String {
    let (mut cause, mut trace) = (e, None);
    while let mlua::Error::CallbackError { cause: inner, traceback } = cause {
        trace = Some(traceback.as_str());
        cause = inner;
    }
    let text = match cause {
        mlua::Error::RuntimeError(m) => m.clone(),
        mlua::Error::MemoryError(_) => "not enough memory".into(),
        other => other.to_string(),
    };
    let text = text.lines().next().unwrap_or_default().to_string();
    match trace.and_then(where_in) {
        Some(at) if !text.contains(".luau:") => format!("{at}: {text}"),
        _ => text,
    }
}

/// The first `<file>.luau:<line>` in a traceback.
fn where_in(traceback: &str) -> Option<String> {
    traceback.lines().map(str::trim).find_map(|l| {
        let end = l.find(".luau:")? + ".luau:".len();
        let digits: String = l[end..].chars().take_while(char::is_ascii_digit).collect();
        (!digits.is_empty()).then(|| format!("{}{digits}", &l[..end]))
    })
}

/// A fresh sandboxed VM with the `nightsky` table this mod's grants allow; runs
/// `main.luau` and then the mod's `start`.
fn load(w: Wanted, out: &Arc<Outlets>, context: &Context) -> Result<Running, String> {
    let lua = Lua::new();
    let id = w.manifest.id.clone();
    let st = Rc::new(ModState {
        id: id.clone(),
        manifest: w.manifest.clone(),
        deadline: Cell::new(Instant::now() + LOAD_BUDGET),
        command: RefCell::new(None),
        listens: Cell::new(0),
        timers: RefCell::new(Vec::new()),
        next_timer: Cell::new(1),
        store: RefCell::new(Store::open(Some(out.store_root.join(&id).join("store.json")))),
        overlays: RefCell::new(Vec::new()),
        next_overlay: Cell::new(1),
        windows_pace: Cell::new((Instant::now(), 0)),
        glass: RefCell::new(BTreeSet::new()),
        context: RefCell::new(context.clone()),
        settings: RefCell::new(w.settings.clone()),
    });
    api::build(&lua, &w, &st, out).map_err(|e| e.to_string())?;
    let mut r = Running { wanted: w, lua, st, strikes: Vec::new(), stopped: None, queue: VecDeque::new(), dropped: 0, cpu: VecDeque::new(), busy_until: None, errors: 0, last_error: None };
    let source = r.wanted.source.clone();
    let loaded = r.run(LOAD_BUDGET, |lua| lua.load(source.as_str()).set_name(format!("={id}/main.luau")).exec());
    let started = loaded.and_then(|_| r.call("start", LOAD_BUDGET, &json!({})));
    if let Err(e) = started {
        r.let_go(out);
        return Err(e);
    }
    Ok(r)
}
