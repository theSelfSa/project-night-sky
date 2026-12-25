//! The desk's own thread, `nightsky-desk`: the widgets on every screen, drawn
//! through classic DirectComposition with the island's shared software
//! renderer. A screen has one window for all of them over the wallpaper, that
//! clicks pass through; each widget is a layer in it, moved and faded without
//! being drawn again. Over the desktop's icons each has a window that shows
//! nothing and takes the pointer, only as large as the widget itself: a click
//! beside a widget is the desktop's. They are Progman's children from [`desktop_layer::Host`], whose window thread only
//! pumps messages.
//!
//! What is on a screen, where and how, is one [`Editing`]'s: the desktop, the
//! editor and the settings app all show and change that one list, and
//! [`store`] keeps it. A worker ([`reader`]) reads each screen's picture; the
//! widgets take their places and colours from it, and ride its changes.
//!
//! Nothing ticks at rest: the thread sleeps until the clock's next minute
//! (its next second only while seconds are in sight), a message, or the feed
//! changing. What a widget shows is collected only while one that needs it is
//! in sight. A screen covered by a maximized or full-screen window, a locked
//! session or a display that's off draws nothing. Which widgets are in sight
//! is worked out afresh each time the thread wakes ([`State::look`]), never
//! remembered by whoever changed it: one that comes into sight, for whatever
//! reason, is drawn as it is now and moves on from there.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightsky_theme::Motion;
use nightsky_widgets::Rect;
use nightsky_widgets::board::Item;
use nightsky_widgets::edit::{Do, Done, Editing};
use nightsky_widgets::file::{File, shape_of};
use nightsky_widgets::kinds::{Kind, Need};
use nightsky_widgets::options::{Click, Hover, Look};
use nightsky_widgets::picture::Picture;
use nightsky_widgets::tone::Tone;
use nightsky_win::desktop_layer::{self, Child, Host, Layer, Note, Wanted};
use nightsky_win::locale::Local;
use nightsky_win::stats::Load;
use serde_json::{Value, json};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, IDCompositionDevice, IDCompositionEffectGroup, IDCompositionTarget, IDCompositionVisual};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostThreadMessageW, QS_ALLINPUT, RegisterClassW, TranslateMessage,
    WINDOW_EX_STYLE, WM_APP, WM_LBUTTONUP, WM_MOUSEMOVE, WM_POWERBROADCAST, WM_QUIT, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMECHANGE, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_POPUP,
};
use windows::core::{Interface, w};
use windows_numerics::Matrix3x2;

use super::feed::{self, Feed};
use super::glide::{self, Glide};
use super::pc::{self, Pc};
use super::pen::Hit;
use super::reader::{self, Fill, Found, Job, Reading, Source, Task};
use super::scene::{self, Pass, Shown, Stock};
use super::show::{self, Facts};
use super::store::{self, Was};
use super::whole::Sizes;
use super::{cutout, overlay, read, time};
use crate::island::gfx::{self, Gfx, Offscreen, rect};
use crate::island::mass::Move;
use crate::island::pacer::Pacer;
use crate::island::spectrum::{self, BANDS, Spectrum};
use crate::wall::fit;

mod editor;
mod say;
#[cfg(test)]
mod on_time;

/// Everything the desk is told from the settings and the theme.
#[derive(Clone)]
pub struct Settings {
    pub on: bool,
    /// What the settings said of widgets before there was one list of them.
    pub was: Was,
    pub curtain_at_start: bool,
    /// The theme's highlight, for the editor's frames.
    pub accent: u32,
    pub motion: Motion,
    pub calm: bool,
    /// The weather's city (none: where this PC seems to be).
    pub city: String,
    /// Lyrics come this many seconds later than their times.
    pub lyrics_offset: f64,
    /// A calendar link is set.
    pub calendar_set: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { on: true, was: Was { on: vec!["clock".into()], ..Was::default() }, curtain_at_start: false, accent: 0x7FC4FF, motion: Motion::Snap, calm: false, city: String::new(), lyrics_offset: 0.0, calendar_set: false }
    }
}

/// Who has the desktop to themselves for a while.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aside {
    Idle,
    Lock,
}

/// Takes the answer to something asked of the desk.
pub type Reply = Box<dyn FnOnce(Value) + Send>;

/// What the settings app and the editor's side panel ask.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Everything that is on the screens.
    List,
    /// Does something to a screen's desktop: the one named, else the one
    /// being edited, else the main screen's.
    Do { screen: Option<String>, what: Do },
    /// Chooses a widget, or none, in the editor.
    Choose { screen: Option<String>, id: Option<u64> },
    /// The widgets act as they would, without frames, or can be edited again.
    Try(bool),
    /// The next click on the wallpaper gives this option its colour, for one
    /// widget or for all.
    Dip { key: String, id: Option<u64> },
    /// The editor closes, from the side panel.
    Close,
    /// What there is to choose from: widgets, options, ready-made desktops.
    Kinds,
    Save { screen: Option<String>, name: String },
    Load { screen: Option<String>, name: String },
    Forget { name: String },
    /// Their file was written by someone else: they're read from it again.
    Reload,
    /// A widget, a ready-made or a saved desktop as it looks on the
    /// wallpaper now, as a PNG.
    Picture { of: Of, size: (u32, u32) },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    Kind(String),
    /// A ready-made background, or a typeface, on this widget, or on a clock.
    Preset { name: String, id: Option<u64> },
    Face { name: String, id: Option<u64> },
    Ready(String),
    Saved(String),
    /// The screen as it is.
    Now,
}

enum Order {
    Settings(Box<Settings>),
    Started { seconds: f64, path: String, shown: Vec<crate::wall::Shown> },
    Landed,
    Repaint,
    Edit,
    Curtain(Option<bool>),
    /// The idle screen is up, with a clock of its own.
    Aside(Aside, bool),
    Covered(Vec<isize>),
    Displays,
    Power,
    Device { name: String, connected: bool, battery: Option<u8> },
    Ask(Ask, Reply),
}

/// Told, on the desk's thread, that the widgets, the editor or what's chosen
/// changed, with what makes the list of everything on the screens. It must
/// return at once.
type Told = Box<dyn Fn(&dyn Fn() -> Value) + Send>;

/// A handle to the desk thread.
#[derive(Clone)]
pub struct Desk {
    orders: Sender<Order>,
    thread: Arc<AtomicU32>,
    status: Arc<Mutex<Value>>,
    counts: Arc<Counts>,
    /// What the widgets there need, a bit for each [`Need`].
    needs: Arc<AtomicU32>,
    told: Arc<Mutex<Option<Told>>>,
    /// The covered screens last told, so the same news doesn't wake the thread.
    covered: Arc<Mutex<Vec<isize>>>,
}

const WM_DESK: u32 = WM_APP + 0x61;

fn wake(thread: u32) {
    if thread != 0 {
        // SAFETY: a message to the desk thread's own queue.
        let _ = unsafe { PostThreadMessageW(thread, WM_DESK, WPARAM(0), LPARAM(0)) };
    }
}

fn bit(n: Need) -> u32 {
    1 << n as u32
}

impl Desk {
    pub fn start(settings: Settings) -> Self {
        Self::start_in(settings, store::dir())
    }

    /// As [`Desk::start`], keeping the widgets in `dir`.
    pub fn start_in(settings: Settings, dir: PathBuf) -> Self {
        let (orders, heard) = channel();
        let desk = Self { orders, thread: Arc::default(), status: Arc::new(Mutex::new(json!({ "on": settings.on }))), counts: Arc::default(), needs: Arc::default(), told: Arc::default(), covered: Arc::default() };
        let (ready, started) = channel();
        let shared = Shared { thread: desk.thread.clone(), status: desk.status.clone(), counts: desk.counts.clone(), needs: desk.needs.clone(), told: desk.told.clone() };
        let spawned = std::thread::Builder::new().name("nightsky-desk".into()).spawn(move || run(heard, settings, dir, shared, ready));
        if spawned.is_ok() {
            let _ = started.recv_timeout(Duration::from_secs(2));
        }
        desk
    }

    fn send(&self, order: Order) {
        if self.orders.send(order).is_ok() {
            wake(self.thread.load(Ordering::Acquire));
        }
    }

    pub fn update(&self, settings: Settings) {
        self.send(Order::Settings(Box::new(settings)));
    }

    /// A wallpaper change began: each screen's new picture, `seconds` long.
    pub fn started(&self, seconds: f64, path: String, shown: Vec<crate::wall::Shown>) {
        self.send(Order::Started { seconds, path, shown });
    }

    /// The change landed.
    pub fn landed(&self) {
        self.send(Order::Landed);
    }

    /// The wallpaper changed by other means (Windows, Wallpaper Engine).
    pub fn repaint(&self) {
        self.send(Order::Repaint);
    }

    /// Opens the editor, or brings it forward.
    pub fn edit(&self) {
        self.send(Order::Edit);
    }

    /// The privacy curtain: on, off, or turned over.
    pub fn curtain(&self, on: Option<bool>) {
        self.send(Order::Curtain(on));
    }

    /// The widgets go while the idle screen or the lock screen has the desktop,
    /// and come back when neither does.
    pub fn step_aside(&self, who: Aside, on: bool) {
        self.send(Order::Aside(who, on));
    }

    /// The screens (monitor handles) a maximized or full-screen window covers.
    pub fn covered(&self, screens: Vec<isize>) {
        if let Ok(mut last) = self.covered.lock() {
            if *last == screens {
                return;
            }
            last.clone_from(&screens);
        }
        self.send(Order::Covered(screens));
    }

    /// The screens changed.
    pub fn displays(&self) {
        self.send(Order::Displays);
    }

    /// The charger or the battery changed.
    pub fn power(&self) {
        self.send(Order::Power);
    }

    /// A Bluetooth device came or went, or its battery changed.
    pub fn device(&self, name: String, connected: bool, battery: Option<u8>) {
        self.send(Order::Device { name, connected, battery });
    }

    /// Asks something; the answer comes on the desk's thread.
    pub fn ask(&self, what: Ask, reply: impl FnOnce(Value) + Send + 'static) {
        self.send(Order::Ask(what, Box::new(reply)));
    }

    /// Whether a widget that needs this is on a screen.
    pub fn needs(&self, n: Need) -> bool {
        self.needs.load(Ordering::Acquire) & bit(n) != 0
    }

    /// Who is told when the widgets change.
    pub fn on_change(&self, told: impl Fn(&dyn Fn() -> Value) + Send + 'static) {
        if let Ok(mut t) = self.told.lock() {
            *t = Some(Box::new(told));
        }
    }

    pub fn status_json(&self) -> Value {
        let mut status = self.status.lock().map(|s| s.clone()).unwrap_or(Value::Null);
        // The rest is as last written; these say whether the thread lives.
        status["wakes"] = json!(self.counts.wakes.load(Ordering::Relaxed));
        status["draws"] = json!(self.counts.draws.load(Ordering::Relaxed));
        status
    }
}

impl Drop for Desk {
    /// The thread ends, and its windows and the desktop layer go with it.
    fn drop(&mut self) {
        let thread = self.thread.load(Ordering::Acquire);
        if thread != 0 {
            // SAFETY: a message to the desk thread's own queue.
            let _ = unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// What the desk's thread shares with its handles.
#[derive(Default)]
struct Shared {
    thread: Arc<AtomicU32>,
    status: Arc<Mutex<Value>>,
    counts: Arc<Counts>,
    needs: Arc<AtomicU32>,
    told: Arc<Mutex<Option<Told>>>,
}

/// How often the thread has woken, and widgets drawn on the desktop: at rest,
/// about once a minute, or once a second while seconds are in sight.
#[derive(Default)]
struct Counts {
    wakes: AtomicU64,
    draws: AtomicU64,
}

/// What happened on the desk thread's own windows (the ear, the editor),
/// queued by their window procedures and handled after the messages.
pub(super) enum Heard {
    TimeChanged,
    Locale,
    /// The PC slept: waits don't count that time, so what was due is late.
    Woke,
    Display(bool),
    Locked(bool),
    Editor(overlay::Input),
}

thread_local! {
    static HEARD: RefCell<Vec<Heard>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn heard(h: Heard) {
    HEARD.with(|q| q.borrow_mut().push(h));
}

const WTS_SESSION_LOCK: usize = 7;
const WTS_SESSION_UNLOCK: usize = 8;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
const PBT_POWERSETTINGCHANGE: usize = 0x8013;

unsafe extern "system" fn ear(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match message {
        WM_TIMECHANGE => heard(Heard::TimeChanged),
        WM_SETTINGCHANGE => heard(Heard::Locale),
        WM_WTSSESSION_CHANGE if wp.0 == WTS_SESSION_LOCK => heard(Heard::Locked(true)),
        WM_WTSSESSION_CHANGE if wp.0 == WTS_SESSION_UNLOCK => heard(Heard::Locked(false)),
        WM_POWERBROADCAST if wp.0 == PBT_APMRESUMEAUTOMATIC => heard(Heard::Woke),
        WM_POWERBROADCAST if wp.0 == PBT_POWERSETTINGCHANGE => {
            if let Some(on) = nightsky_win::power::display_event(lp.0) {
                heard(Heard::Display(on));
            }
            return LRESULT(1);
        }
        _ => {}
    }
    // SAFETY: our own window.
    unsafe { DefWindowProcW(hwnd, message, wp, lp) }
}

/// A hidden window of the desk thread's: told when the time, the locale,
/// the session's lock or the display changes.
fn make_ear() -> Option<HWND> {
    // SAFETY: our own class and window on this thread.
    unsafe {
        let module = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok()?;
        let class = WNDCLASSW { lpfnWndProc: Some(ear), hInstance: module.into(), lpszClassName: w!("NightSkyDeskEar"), ..Default::default() };
        RegisterClassW(&class);
        let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("NightSkyDeskEar"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None).ok()?;
        nightsky_win::power::watch_display_and_session(h.0 as isize);
        Some(h)
    }
}

/// `%LOCALAPPDATA%\Project Night Sky\fonts`: fonts used without installing them.
pub fn fonts_dir() -> PathBuf {
    crate::paths::local_dir().join("fonts")
}

fn font_files() -> Vec<PathBuf> {
    let Ok(list) = std::fs::read_dir(fonts_dir()) else { return Vec::new() };
    let mut out: Vec<PathBuf> = list
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc" | "otc")))
        .collect();
    out.sort();
    out
}

/// The window all of a screen's widgets show in.
struct Sheet {
    hwnd: isize,
    generation: u32,
    made: Option<Made>,
}

struct Made {
    _target: IDCompositionTarget,
    root: IDCompositionVisual,
    /// The widgets in it, back to front.
    order: Vec<u64>,
}

/// A widget's drawing: a layer of its screen's window.
struct Surface {
    gfx: Gfx,
    visual: IDCompositionVisual,
    /// How much of it shows, without drawing it again.
    fade: IDCompositionEffectGroup,
    faded: f32,
    /// How large it is, and where, in the window's pixels.
    size: (u32, u32),
    at: (f32, f32),
    /// A frame has been presented: it may show.
    drawn: bool,
}

/// Something that goes from one value to another in a while.
#[derive(Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    at: f64,
}

/// How long a widget takes to come or go under the pointer, or by its rule.
const FADE_MS: f64 = 180.0;

impl Fade {
    fn still(v: f32) -> Self {
        Self { from: v, to: v, at: f64::MIN / 2.0 }
    }

    fn now(&self, now: f64) -> f32 {
        let t = ((now - self.at) / FADE_MS).clamp(0.0, 1.0) as f32;
        self.from + (self.to - self.from) * t * (2.0 - t)
    }

    fn go(&mut self, to: f32, now: f64, calm: bool) {
        if to != self.to {
            *self = if calm { Self::still(to) } else { Self { from: self.now(now), to, at: now } };
        }
    }

    fn moving(&self, now: f64) -> bool {
        self.from != self.to && now - self.at < FADE_MS
    }
}

/// One widget on one screen, in the screen's pixels.
struct Widget {
    key: u64,
    is: Shown,
    glide: Glide,
    /// The colours it fades from, since when, over how long.
    from: Tone,
    colour_at: f64,
    colour_mv: Move,
    fade: Fade,
    /// The pointer is over it.
    over: bool,
    /// Someone can see it, as last looked.
    seen: bool,
    surface: Option<Surface>,
    /// What's under the content, for a widget that's drawn often.
    kept: Option<ID2D1Bitmap1>,
    /// It needs drawing.
    dirty: bool,
    /// It was on its way when last looked at.
    way: bool,
    /// Where its drawing is, on the virtual screen, and the window that takes
    /// the pointer.
    window: desktop_layer::Rect,
    hit: desktop_layer::Rect,
    hit_hwnd: isize,
    hits: Vec<(Hit, [f32; 4])>,
}

impl Widget {
    fn new(is: Shown, screen: &str) -> Self {
        Self {
            key: key_of(screen, is.id),
            glide: Glide::still(is.rect),
            from: is.tone.clone(),
            is,
            colour_at: 0.0,
            colour_mv: glide::move_for(0.0, Motion::Snap, true),
            fade: Fade::still(1.0),
            over: false,
            seen: false,
            surface: None,
            kept: None,
            dirty: true,
            way: false,
            window: desktop_layer::Rect::default(),
            hit: desktop_layer::Rect::default(),
            hit_hwnd: 0,
            hits: Vec::new(),
        }
    }

    fn colouring(&self, now: f64) -> bool {
        now - self.colour_at < f64::from(self.colour_mv.ms)
    }

    fn tone(&self, now: f64) -> Tone {
        if self.colouring(now) { self.from.toward(&self.is.tone, self.colour_mv.at((now - self.colour_at) as f32)) } else { self.is.tone.clone() }
    }

    fn moving(&self, now: f64) -> bool {
        !self.glide.settled(now) || self.colouring(now)
    }

    /// It is drawn many times a minute, so what's under its content is kept.
    fn often(&self) -> bool {
        self.is.kind.group == "Sound" || ticks(&self.is)
    }

    /// The pointer does something on it (every widget opens the editor).
    fn takes_pointer(&self) -> bool {
        !self.is.look.through && (self.fade.to > 0.0 || self.is.look.hover == Hover::Only)
    }
}

/// It shows seconds.
fn ticks(w: &Shown) -> bool {
    w.look.seconds && w.kind.has.contains(&"seconds")
}

/// What the curtain hides in it is one's own.
fn hides(k: &Kind) -> bool {
    matches!(k.group, "Music" | "Your day") || k.id == "date/month"
}

/// The bit that tells a widget's pointer window from its screen's window.
const HIT: u64 = 1 << 62;
/// No widget has this number: with it, the key is the screen's window's.
const SHEET: u64 = 0;

fn key_of(screen: &str, id: u64) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in screen.bytes().chain(*b"|").chain(id.to_le_bytes()) {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    h >> 2
}

/// One screen.
pub(super) struct Screen {
    pub id: String,
    monitor: isize,
    pub rect: (i32, i32, i32, i32),
    pub scale: f32,
    /// Its pixels to a scene unit.
    pub per: f32,
    pub edit: Editing,
    pub reading: Option<Arc<Reading>>,
    /// Why there's none, if it failed.
    unread: Option<String>,
    stock: Stock,
    /// What it was last read from.
    source: Option<Source>,
    /// Back to front.
    widgets: Vec<Widget>,
    sheet: Option<Sheet>,
}

impl Screen {
    fn size(&self) -> (f32, f32) {
        (self.rect.2 as f32, self.rect.3 as f32)
    }

    /// Its picture was read, or couldn't be: only then do widgets show, so
    /// none is seen where it isn't going to stay.
    fn known(&self) -> bool {
        self.reading.is_some() || self.unread.is_some()
    }

    fn shape(&self) -> &'static str {
        shape_of(self.rect.2 as f32, self.rect.3 as f32)
    }

    /// Everything on it as it's drawn, back to front.
    pub fn all(&self) -> Vec<Shown> {
        let b = &self.edit.board;
        let mut out: Vec<Shown> = (0..b.items.len()).filter_map(|i| Shown::of(b, i, self.per, self.scale)).collect();
        out.sort_by_key(|w| !w.behind);
        out
    }
}

/// What widgets may show, as last told.
pub(super) struct Known {
    pub feed: Feed,
    pub pc: Pc,
    h24: bool,
    monday: bool,
    pub lyrics_offset: f64,
    pub calendar_set: bool,
    /// The curtain is drawn over what is one's own.
    private: bool,
    /// Battery saver: no seconds.
    saver: bool,
}

impl Known {
    pub fn facts(&self, levels: [f32; BANDS]) -> Facts<'_> {
        Facts {
            local: time::local(),
            unix: time::unix(),
            instant: time::instant(),
            h24: self.h24,
            monday: self.monday,
            feed: &self.feed,
            pc: &self.pc,
            levels,
            art: None,
            lyrics_offset: self.lyrics_offset,
            calendar_set: self.calendar_set,
            private: self.private,
            saver: self.saver,
        }
    }

    fn locale(&mut self) {
        self.h24 = nightsky_win::locale::hour24();
        self.monday = nightsky_win::locale::first_weekday() == 1;
    }
}

/// The bars heard from the app that plays.
struct Sound {
    app: String,
    pid: Option<u32>,
    from: Spectrum,
    /// As last drawn.
    levels: [f32; BANDS],
}

/// Hands a reading of the PC's counters to the desk's thread.
type LastLoad = Arc<Mutex<Option<Load>>>;

/// What the thread hears from and starts outside itself. A test has its own,
/// so that it runs the same turns without a desktop, a network or a wait.
struct Ties {
    layer: fn(Sender<Note>, u32) -> Option<Host>,
    feed: fn() -> Feed,
    /// Has the weather fetched, when it's time to.
    sky: fn(&str),
    load: fn(Duration, pc::Told) -> pc::Watching,
    saver: fn() -> bool,
    power: fn() -> Option<pc::Power>,
    /// Listens to an app, by its media session's id.
    sound: fn(&str) -> (Option<u32>, Spectrum),
    /// Whether a cutout was chosen or forgotten since it was last asked.
    cutout: fn() -> bool,
}

impl Ties {
    fn windows() -> Self {
        Self {
            layer: |tx, thread| {
                Host::start("desk", move |note| {
                    if tx.send(note).is_ok() {
                        wake(thread);
                    }
                })
            },
            feed: feed::now,
            sky: super::sky::follow,
            load: |every, told| pc::watch(every, told),
            saver: nightsky_win::power::saver_on,
            power: pc::power,
            sound: |app| {
                let pid = nightsky_win::loopback::process_of_app(app);
                (pid, Spectrum::start_for(pid))
            },
            cutout: cutout::take_changed,
        }
    }
}

/// When the thread turns again if nothing happens.
enum Rest {
    /// At the screen's next frame: something moves.
    Frame,
    Until(Option<Instant>),
}

pub(super) struct State {
    pub settings: Settings,
    pub file: File,
    dir: PathBuf,
    save_at: Option<Instant>,
    pub screens: Vec<Screen>,
    host: Option<Host>,
    notes: Receiver<Note>,
    note_tx: Sender<Note>,
    shared: Shared,
    dcomp: Option<IDCompositionDevice>,
    jobs: Sender<Task>,
    found: Receiver<Found>,
    /// Pictures panels are filled with, read or being read (none yet).
    pub fills: BTreeMap<String, Fill>,
    wanted: Vec<Wanted>,
    /// The idle screen is up, or the lock screen has the desktop behind it.
    aside_idle: bool,
    aside_lock: bool,
    curtain: bool,
    curtain_at: f64,
    covered: Vec<isize>,
    locked: bool,
    display_on: bool,
    pub known: Known,
    /// Measures widgets, and makes their pictures.
    pub ruler: Offscreen,
    clock0: Instant,
    /// When the clock next changes, and what plays next moves on.
    tick_at: Instant,
    song_at: Option<Instant>,
    /// The clock changes each second: seconds were in sight as it was set.
    ticking: bool,
    /// The minute the widgets show, with its day: a sleep or a change of zone
    /// may end at the same minute of another hour.
    minute: Option<Local>,
    /// Something couldn't be drawn: it's tried again then.
    again_at: Option<Instant>,
    pub editor: Option<overlay::Overlay>,
    /// Closed, but over the screens until the desktop under it is drawn.
    closing: Option<(overlay::Overlay, Instant)>,
    /// Closed editors' pages, kept until the keyboard has gone back.
    leaving: Vec<overlay::Leaving>,
    pub fonts: Vec<String>,
    /// The change of wallpaper under way: since when, and its seconds.
    change: Option<(f64, f64)>,
    /// It was closed from the side panel, which has the keyboard.
    by_panel: bool,
    /// What the gallery's pictures are drawn with, while it's looked at.
    tiles: Option<say::Tiles>,
    /// A change's new pictures, read once it lands.
    waiting: Vec<Job>,
    /// When a landing's pictures were sent to be read.
    read_landed: Option<Instant>,
    sound: Option<Sound>,
    load: LastLoad,
    meters: Option<(pc::Watching, Duration)>,
    /// When the status was last written, so a running spectrum's is fresh.
    published: std::cell::Cell<Instant>,
    /// Something the settings app shows changed.
    news: bool,
    was_moving: bool,
    was_busy: bool,
    ties: Ties,
}

/// The curtain takes this long: what it hides goes, and comes back changed.
const CURTAIN_MS: f64 = 320.0;
/// A repaint this soon after a landing is the landing's own.
const LANDED_REPAINT: Duration = Duration::from_millis(1500);
/// A change that never says it landed (it failed) is over this long after
/// its end.
const CHANGE_SLACK_MS: f64 = 3000.0;
/// How long a move takes when no transition sets it (a picture changed by
/// other means, a mask arriving late).
const DEFAULT_SECONDS: f64 = 0.6;
/// And when widgets make room for one another.
const ROOM_SECONDS: f64 = 0.35;
/// Changes are written once they pause this long.
const SAVE_AFTER: Duration = Duration::from_millis(400);
/// A closed editor waits for the desktop under it at most this long.
const CLOSE_WAIT: Duration = Duration::from_millis(500);
/// How often the PC's meters move, and on battery saver.
const METERS: (Duration, Duration) = (Duration::from_secs(2), Duration::from_secs(10));
/// What couldn't be drawn is tried again after this long.
const AGAIN: Duration = Duration::from_secs(1);
/// Faded out under the pointer, this much is left.
const FAINT: f32 = 0.06;

fn run(orders: Receiver<Order>, settings: Settings, dir: PathBuf, shared: Shared, ready: Sender<()>) {
    use windows::Win32::Storage::FileSystem::{FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindFirstChangeNotificationW, FindNextChangeNotification};
    use windows::Win32::System::Threading::{GetCurrentThreadId, INFINITE};
    let mut msg = MSG::default();
    // SAFETY: makes this thread's queue, so messages can be posted to it.
    let id = unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE);
        GetCurrentThreadId()
    };
    shared.thread.store(id, Ordering::Release);
    // SAFETY: COM for composition and the shell on this thread.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let _ = ready.send(());
    let ruler = match Offscreen::new(8, 8, 1.0) {
        Ok(r) => r,
        Err(e) => {
            crate::log::warn(format!("desk: nothing to draw with, so no widgets ({e})"));
            return;
        }
    };
    let (jobs, found) = reader::reader(move || wake(id));
    let (note_tx, notes) = channel();
    let _ear = make_ear();
    let _ = std::fs::create_dir_all(fonts_dir());
    // SAFETY: a change handle on our own folder, closed when the process ends.
    let watch = unsafe { FindFirstChangeNotificationW(&windows::core::HSTRING::from(fonts_dir().as_os_str()), false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE).ok() };
    feed::on_change(move || wake(id));
    cutout::on_change(move || wake(id));
    crate::island::motion::set_feel(settings.motion, settings.calm);
    let mut state = State::new(settings, dir, shared, (note_tx, notes), (jobs, found), ruler, Ties::windows());
    state.locked = nightsky_win::power::session_locked();
    state.fonts = gfx::set_user_fonts(&font_files());
    state.screens_changed();
    let pacer = Pacer::new();
    loop {
        // SAFETY: this thread's own queue.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    state.write(true);
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if let Some(handle) = watch
            // SAFETY: a plain wait on our own handle, not blocking.
            && unsafe { windows::Win32::System::Threading::WaitForSingleObject(handle, 0) } == windows::Win32::Foundation::WAIT_OBJECT_0
        {
            // SAFETY: our own handle.
            let _ = unsafe { FindNextChangeNotification(handle) };
            state.fonts = gfx::set_user_fonts(&font_files());
            state.refresh(|_| true);
            state.news = true;
        }
        let timeout = match state.turn(&orders) {
            Rest::Frame => {
                pacer.wait_until(pacer.next(Instant::now(), 0.0));
                continue;
            }
            Rest::Until(Some(at)) => at.saturating_duration_since(Instant::now()).as_millis().clamp(1, u128::from(u32::MAX - 1)) as u32,
            Rest::Until(None) => INFINITE,
        };
        let handles: Vec<HANDLE> = watch.map(|h| HANDLE(h.0)).into_iter().collect();
        // SAFETY: waits on this thread's queue and our own handle.
        unsafe {
            MsgWaitForMultipleObjectsEx(Some(&handles), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

impl State {
    fn new(settings: Settings, dir: PathBuf, shared: Shared, (note_tx, notes): (Sender<Note>, Receiver<Note>), (jobs, found): (Sender<Task>, Receiver<Found>), ruler: Offscreen, ties: Ties) -> Self {
        let (now, curtain) = (time::instant(), settings.curtain_at_start);
        let mut known = Known { feed: (ties.feed)(), pc: Pc::default(), h24: true, monday: true, lyrics_offset: settings.lyrics_offset, calendar_set: settings.calendar_set, private: curtain, saver: (ties.saver)() };
        known.locale();
        Self {
            file: store::load(&dir, &settings.was, &sizes_now()),
            dir,
            save_at: None,
            known,
            settings,
            screens: Vec::new(),
            host: None,
            notes,
            note_tx,
            shared,
            dcomp: None,
            jobs,
            found,
            fills: BTreeMap::new(),
            wanted: Vec::new(),
            aside_idle: false,
            aside_lock: false,
            curtain,
            curtain_at: f64::MIN / 2.0,
            covered: Vec::new(),
            locked: false,
            display_on: true,
            ruler,
            clock0: now,
            tick_at: now,
            song_at: None,
            ticking: false,
            minute: None,
            again_at: None,
            editor: None,
            closing: None,
            leaving: Vec::new(),
            fonts: Vec::new(),
            change: None,
            by_panel: false,
            tiles: None,
            waiting: Vec::new(),
            read_landed: None,
            sound: None,
            load: Arc::default(),
            meters: None,
            published: std::cell::Cell::new(now),
            news: false,
            was_moving: false,
            was_busy: false,
            ties,
        }
    }

    /// One turn of the thread, after its messages: takes in what happened,
    /// draws what that changed, and says when there's more to do.
    fn turn(&mut self, orders: &Receiver<Order>) -> Rest {
        self.shared.counts.wakes.fetch_add(1, Ordering::Relaxed);
        let mut told = false;
        for order in orders.try_iter() {
            self.order(order);
            told = true;
        }
        while let Ok(note) = self.notes.try_recv() {
            self.note(note);
        }
        while let Ok(f) = self.found.try_recv() {
            match f {
                Found::Read(d) => self.read_done(d),
                Found::Fill(f) => self.filled(f),
            }
        }
        for h in HEARD.with(|q| std::mem::take(&mut *q.borrow_mut())) {
            self.heard(h);
            told = true;
        }
        // A cutout chosen or forgotten: the pictures are read again with it.
        if (self.ties.cutout)() && self.settings.on {
            self.read_again();
        }
        // A change that never landed (it failed): its pictures aren't shown.
        if let Some((at, seconds)) = self.change
            && self.now_ms() > at + seconds * 1000.0 + CHANGE_SLACK_MS
        {
            self.change = None;
            self.waiting.clear();
            self.screens.iter_mut().for_each(|s| s.stock.arrived());
            self.dirty_all();
        }
        let fed = (self.ties.feed)();
        if fed.generation != self.known.feed.generation {
            self.fed(fed);
            told = true;
        }
        let now = time::instant();
        self.leaving.retain(|l| !l.done(now));
        self.tiles.take_if(|t| now.saturating_duration_since(t.used) >= say::TILES);
        self.word_over();
        self.write(false);
        self.draw_curtain();
        self.look();
        // Seconds that come into sight don't wait for the minute.
        if now >= self.tick_at || self.seconds_in_sight() && !self.ticking {
            self.tick();
        }
        self.follow();
        self.frame();
        self.close_when_drawn();
        let moving = self.moving();
        if self.was_moving && !moving {
            // What was on its way is there: drawn once more, as it stays.
            self.frame();
        }
        self.was_moving = moving;
        // `nightsky status` follows: what was asked, and all of it done.
        let busy = moving || self.undrawn();
        if told || self.news || (self.was_busy && !busy) {
            self.publish();
        }
        if std::mem::take(&mut self.news)
            && let Ok(t) = self.shared.told.lock()
            && let Some(t) = t.as_ref()
        {
            t(&|| self.list());
        }
        self.was_busy = busy;
        if moving { Rest::Frame } else { Rest::Until(self.next_wake()) }
    }

    pub fn now_ms(&self) -> f64 {
        time::instant().saturating_duration_since(self.clock0).as_secs_f64() * 1000.0
    }

    fn still(&self) -> bool {
        self.settings.calm || self.known.saver
    }

    fn move_for(&self, seconds: f64) -> Move {
        glide::move_for(seconds, self.settings.motion, self.still())
    }

    fn order(&mut self, order: Order) {
        match order {
            Order::Settings(s) => self.set(*s),
            Order::Started { seconds, path, shown } => {
                if !self.settings.on {
                    return;
                }
                self.ride_glass(&shown);
                // The new pictures are read once the change has landed, so
                // the reading never competes with the transition.
                self.change = Some((self.now_ms(), seconds));
                self.waiting = shown
                    .into_iter()
                    .map(|s| Job { screen: s.screen.clone(), size: (s.rect.2 as f32, s.rect.3 as f32), source: Source::Pixels { pixels: s.pixels, width: s.width, height: s.height, place: s.place, original: path.clone() } })
                    .collect();
            }
            Order::Landed => {
                self.change = None;
                // Whatever still moves lands with the picture; a widget
                // behind the subject goes behind now the picture is there.
                let now = self.now_ms();
                for w in self.screens.iter_mut().flat_map(|s| &mut s.widgets) {
                    if w.is.behind || !w.glide.settled(now) {
                        w.glide.snap(w.glide.target());
                        w.dirty = true;
                    }
                }
                // Now the new pictures are read, from what the wall decoded.
                let waiting = std::mem::take(&mut self.waiting);
                if !waiting.is_empty() {
                    self.read_landed = Some(time::instant());
                }
                for job in waiting {
                    if let Some(screen) = self.screens.iter_mut().find(|x| x.id == job.screen) {
                        screen.source = Some(job.source.clone());
                    }
                    let _ = self.jobs.send(Task::Read(job));
                }
            }
            Order::Repaint => {
                // The repaint that follows a landing is the same picture,
                // already being read.
                let just_landed = self.read_landed.take().is_some_and(|at| time::instant().saturating_duration_since(at) < LANDED_REPAINT);
                if self.settings.on && !just_landed {
                    self.read_all();
                }
            }
            Order::Edit => self.open_editor(None),
            Order::Curtain(on) => {
                let on = on.unwrap_or(!self.curtain);
                if on != self.curtain {
                    self.curtain = on;
                    self.curtain_at = self.now_ms();
                    self.news = true;
                }
            }
            Order::Aside(who, on) => match who {
                Aside::Idle => self.aside_idle = on,
                Aside::Lock => self.aside_lock = on,
            },
            Order::Covered(list) => self.covered = list,
            Order::Displays => self.screens_changed(),
            Order::Power => {
                self.read_saver();
                self.known.pc.power = (self.ties.power)();
                self.refresh(|i| i.kind.needs(Need::Battery));
            }
            Order::Device { name, connected, battery } => {
                self.known.pc.device(&name, connected, battery);
                self.refresh(|i| i.kind.needs(Need::Devices));
            }
            Order::Ask(what, reply) => {
                let answer = self.answer(what);
                reply(answer);
            }
        }
    }

    fn set(&mut self, s: Settings) {
        let was_on = self.settings.on;
        crate::island::motion::set_feel(s.motion, s.calm);
        self.settings = s;
        (self.known.lyrics_offset, self.known.calendar_set) = (self.settings.lyrics_offset, self.settings.calendar_set);
        if self.settings.on != was_on {
            self.news = true;
            if self.settings.on {
                self.screens_changed();
            } else {
                self.close_editor();
                self.closing.take().map(|(o, _)| o.close(false)).into_iter().flatten().for_each(|l| self.leaving.push(l));
                self.clear();
            }
        }
        self.read_saver();
        self.refresh(|i| !i.kind.needs.is_empty());
        self.tick_at = time::instant();
    }

    /// Seconds go in battery saver, and come back after it, whoever sees
    /// first that it changed.
    fn read_saver(&mut self) {
        let saver = (self.ties.saver)();
        if saver != self.known.saver {
            self.known.saver = saver;
            self.refresh(|i| i.look.seconds);
        }
    }

    /// The screens as they are now: kept by id, their pictures read again.
    fn screens_changed(&mut self) {
        if !self.settings.on {
            return;
        }
        let bars = crate::island::dock_bars();
        let mut next = Vec::new();
        for m in nightsky_win::wallpaper::monitors() {
            let (x, y, w, h) = m.rect;
            let monitor = monitor_at(m.rect);
            let scale = scale_of(monitor);
            let per = nightsky_widgets::unit(w as f32, h as f32);
            let size = (w as f32 / per, h as f32 / per);
            // The dock's bar on this screen is kept clear.
            let keep_off: Vec<Rect> = bars.iter().filter(|(s, _)| *s == monitor).map(|(_, (l, t, r, b))| Rect::new((l - x) as f32 / per, (t - y) as f32 / per, (r - l) as f32 / per, (b - t) as f32 / per)).collect();
            let facts = self.known.facts([0.0; BANDS]);
            let measure = Sizes { g: self.ruler.gfx(), facts: &facts };
            let old = self.screens.iter().position(|s| s.id == m.id).map(|i| self.screens.remove(i));
            let screen = match old {
                Some(mut s) => {
                    if s.edit.board.size != size || s.edit.board.keep_off != keep_off {
                        s.edit.outside(|b| b.resize(size, keep_off, &measure));
                    }
                    if s.rect != (x, y, w, h) || s.scale != scale {
                        s.stock = Stock::default();
                        s.widgets.iter_mut().for_each(|w| w.surface = None);
                    }
                    (s.monitor, s.rect, s.scale, s.per) = (monitor, (x, y, w, h), scale, per);
                    s
                }
                None => {
                    let kept = self.file.of(&m.id, shape_of(w as f32, h as f32));
                    let edit = Editing::new(size, Arc::new(Picture::flat([24.0, 22.0, 30.0])), keep_off, &kept, &measure);
                    Screen { id: m.id, monitor, rect: (x, y, w, h), scale, per, edit, reading: None, unread: None, stock: Stock::default(), source: None, widgets: Vec::new(), sheet: None }
                }
            };
            next.push(screen);
        }
        self.screens = next;
        self.fill_panels();
        self.read_all();
        (0..self.screens.len()).for_each(|i| self.sync(i, None));
        self.news = true;
    }

    /// Asks for every screen's picture to be read again.
    fn read_all(&mut self) {
        let all: Vec<fit::Rect> = self.screens.iter().map(|s| fit::Rect::new(f64::from(s.rect.0), f64::from(s.rect.1), f64::from(s.rect.2), f64::from(s.rect.3))).collect();
        for (i, s) in self.screens.iter_mut().enumerate() {
            let source = Source::Now { rect: all[i], all: all.clone() };
            s.source = Some(source.clone());
            let _ = self.jobs.send(Task::Read(Job { screen: s.id.clone(), size: s.size(), source }));
        }
    }

    /// Asks for every screen's picture to be read again from what it was
    /// last read from (a cutout was chosen or forgotten).
    fn read_again(&mut self) {
        if self.screens.iter().any(|s| s.source.is_none()) {
            self.read_all();
            return;
        }
        for s in &self.screens {
            if let Some(source) = s.source.clone() {
                let _ = self.jobs.send(Task::Read(Job { screen: s.id.clone(), size: s.size(), source }));
            }
        }
    }

    fn read_done(&mut self, d: reader::Done) {
        let Some(i) = self.screens.iter().position(|s| s.id == d.screen) else { return };
        let s = &mut self.screens[i];
        s.unread = d.why;
        let Some(r) = d.reading else {
            // Nothing is known of what's there: they stand where they would
            // on a plain ground.
            if s.reading.is_none() {
                let facts = self.known.facts([0.0; BANDS]);
                let picture = s.edit.board.picture.clone();
                s.edit.outside(|b| b.paper(picture, &Sizes { g: self.ruler.gfx(), facts: &facts }));
                self.sync(i, None);
                self.news = true;
            }
            return;
        };
        // Landed and read: the glass is the reading's from here. (One that
        // couldn't be read keeps the glass the change ended on, and a late
        // reading of the picture before doesn't end the next change's.)
        if self.change.is_none() {
            s.stock.arrived();
        }
        if s.reading.as_ref().is_some_and(|old| Arc::ptr_eq(old, &r)) {
            return;
        }
        let first = s.reading.is_none();
        let picture = r.picture.clone();
        s.reading = Some(r);
        let facts = self.known.facts([0.0; BANDS]);
        let measure = Sizes { g: self.ruler.gfx(), facts: &facts };
        s.edit.outside(|b| b.paper(picture, &measure));
        // A read for a change under way moves on the change's time, from now
        // to its end; any other moves on the default time.
        let left = self.change.map_or(DEFAULT_SECONDS, |(at, seconds)| (seconds - (self.now_ms() - at) / 1000.0).max(0.25));
        let mv = (!first).then(|| self.move_for(left));
        self.sync(i, mv);
        self.dirty_screen(i);
        self.news = true;
    }

    /// The pictures panels are filled with: read once, let go when no panel
    /// has them.
    fn fill_panels(&mut self) {
        let want: Vec<String> = self.screens.iter().flat_map(|s| &s.edit.board.items).filter(|i| i.look.back == nightsky_widgets::options::Back::Picture && !i.look.picture.is_empty()).map(|i| i.look.picture.clone()).collect();
        self.fills.retain(|p, _| want.contains(p));
        for p in want {
            if !self.fills.contains_key(&p) {
                self.fills.insert(p.clone(), Fill { path: p.clone(), got: None });
                let _ = self.jobs.send(Task::Fill(p));
            }
        }
    }

    fn filled(&mut self, f: Fill) {
        if let Some((_, _, _, own)) = &f.got {
            for s in &mut self.screens {
                s.edit.outside(|b| {
                    b.fills.insert(f.path.clone(), *own);
                    b.colour();
                });
            }
        }
        self.fills.insert(f.path.clone(), f);
        self.sync_all(ROOM_SECONDS);
        self.dirty_all();
        self.news = true;
    }

    fn heard(&mut self, h: Heard) {
        match h {
            // Whatever was due may be long past, or further off than it was.
            Heard::TimeChanged | Heard::Woke => self.tick_at = time::instant(),
            Heard::Locale => {
                self.known.locale();
                self.minute = None;
                self.tick_at = time::instant();
            }
            Heard::Display(on) => {
                super::idle::dark(!on);
                self.display_on = on;
            }
            Heard::Locked(locked) => {
                if locked {
                    super::idle::away();
                }
                self.locked = locked;
            }
            Heard::Editor(input) => self.editor_input(input),
        }
    }

    /// Every widget gone, the windows with them; the list stays.
    fn clear(&mut self) {
        self.write(true);
        self.screens.clear();
        self.fills.clear();
        self.wanted.clear();
        self.host = None;
        self.dcomp = None;
    }

    /// Nothing is drawn on screen `i` now.
    fn paused(&self, i: usize) -> bool {
        self.locked || !self.display_on || self.screens.get(i).is_some_and(|s| self.covered.contains(&s.monitor))
    }

    /// Whether screen `i`'s widgets can be seen, on the desktop or in the
    /// editor over it.
    fn in_sight(&self, i: usize) -> bool {
        !self.aside() && if self.editor.is_some() { !self.locked && self.display_on } else { !self.paused(i) }
    }

    /// Looks which widgets can be seen now. One that couldn't be, and now
    /// can, shows what it last did: it's drawn as it is now.
    fn look(&mut self) {
        let hour = time::local().hour;
        let playing = self.known.feed.playing.as_ref().is_some_and(|p| p.playing);
        let (now, still, editing) = (self.now_ms(), self.still(), self.editor.is_some());
        let sight: Vec<bool> = (0..self.screens.len()).map(|i| self.in_sight(i)).collect();
        let mut came = Vec::new();
        for (s, sight) in self.screens.iter_mut().zip(sight) {
            for w in &mut s.widgets {
                let l = &w.is.look;
                let over = w.over && !l.through;
                let to = match l.hover {
                    _ if !l.shows(hour, playing) => 0.0,
                    Hover::Fade if over => FAINT,
                    Hover::Only if !over && !l.through => 0.0,
                    _ => 1.0,
                };
                w.fade.go(to, now, still);
                let seen = sight && (editing || w.fade.to > 0.0);
                if seen && !w.seen {
                    w.kept = None;
                    came.push(w.is.id);
                }
                w.seen = seen;
            }
        }
        if !came.is_empty() {
            // The song went on meanwhile, and its words are wider or not.
            self.song_at = None;
            self.refresh(|i| i.kind.needs(Need::Lyrics) && came.contains(&i.id));
            self.mark(|w| came.contains(&w.id));
        }
    }

    fn seconds_in_sight(&self) -> bool {
        !self.known.saver && self.screens.iter().flat_map(|s| &s.widgets).any(|w| w.seen && ticks(&w.is))
    }

    fn aside(&self) -> bool {
        self.aside_idle || self.aside_lock
    }

    /// How much of what the curtain hides or uncovers shows, on its way.
    fn curtain_shows(&self) -> f32 {
        let t = (self.now_ms() - self.curtain_at) / CURTAIN_MS;
        if self.still() || t >= 1.0 { 1.0 } else { (1.0 - 2.0 * t).abs() as f32 }
    }

    fn curtain_moving(&self) -> bool {
        !self.still() && self.now_ms() - self.curtain_at < CURTAIN_MS
    }

    /// Half way, while nothing of it shows, what's one's own is taken away
    /// or put back.
    fn draw_curtain(&mut self) {
        if self.known.private != self.curtain && (self.still() || self.now_ms() - self.curtain_at >= CURTAIN_MS / 2.0) {
            self.known.private = self.curtain;
            self.refresh(|i| hides(i.kind));
        }
    }

    fn dirty_all(&mut self) {
        (0..self.screens.len()).for_each(|i| self.dirty_screen(i));
    }

    fn dirty_screen(&mut self, i: usize) {
        if let Some(s) = self.screens.get_mut(i) {
            for w in &mut s.widgets {
                (w.dirty, w.kept) = (true, None);
            }
        }
        if let Some(p) = self.editor.as_mut().and_then(|o| o.pages.get_mut(i)) {
            p.stale = true;
        }
    }

    /// The widgets `which` says are drawn again.
    fn mark(&mut self, which: impl Fn(&Shown) -> bool) {
        for (i, s) in self.screens.iter_mut().enumerate() {
            for w in s.widgets.iter_mut().filter(|w| which(&w.is)) {
                w.dirty = true;
                if let Some(p) = self.editor.as_mut().and_then(|o| o.pages.get_mut(i)) {
                    p.again(w.is.id);
                }
            }
        }
    }

    /// What the widgets `which` says show changed: they're measured and drawn
    /// again, and the others make room.
    fn refresh(&mut self, which: impl Fn(&Item) -> bool) {
        let facts = self.known.facts([0.0; BANDS]);
        let measure = Sizes { g: self.ruler.gfx(), facts: &facts };
        let mut marked = false;
        for (i, s) in self.screens.iter_mut().enumerate() {
            let ids: Vec<u64> = s.edit.board.items.iter().filter(|i| which(i)).map(|i| i.id).collect();
            if ids.is_empty() {
                continue;
            }
            s.edit.outside(|b| b.refresh(|i| ids.contains(&i.id), &measure));
            for w in s.widgets.iter_mut().filter(|w| ids.contains(&w.is.id)) {
                w.dirty = true;
            }
            if let Some(p) = self.editor.as_mut().and_then(|o| o.pages.get_mut(i)) {
                ids.iter().for_each(|id| p.again(*id));
            }
            marked = true;
        }
        if marked {
            self.sync_all(ROOM_SECONDS);
        }
    }

    fn sync_all(&mut self, seconds: f64) {
        let mv = self.move_for(seconds);
        (0..self.screens.len()).for_each(|i| self.sync(i, Some(mv)));
    }

    /// Brings screen `i`'s windows in line with its list. `mv` takes them
    /// there; none puts them there at once.
    fn sync(&mut self, i: usize, mv: Option<Move>) {
        let now = self.now_ms();
        let s = &mut self.screens[i];
        let mut old = std::mem::take(&mut s.widgets);
        for is in s.all() {
            let Some(at) = old.iter().position(|w| w.is.id == is.id) else {
                s.widgets.push(Widget::new(is, &s.id));
                continue;
            };
            let mut w = old.remove(at);
            if is != w.is {
                (w.dirty, w.kept) = (true, None);
                let same_size = (w.is.rect.w, w.is.rect.h) == (is.rect.w, is.rect.h);
                match mv {
                    Some(mv) if same_size && w.surface.is_some() => w.glide.to(is.rect, now, mv),
                    _ => w.glide.snap(is.rect),
                }
                if is.tone != w.is.tone {
                    w.from = w.tone(now);
                    w.colour_at = now;
                    w.colour_mv = mv.filter(|_| w.surface.is_some()).unwrap_or(glide::move_for(0.0, Motion::Snap, true));
                }
                w.is = is;
            }
            s.widgets.push(w);
        }
        if let Some(p) = self.editor.as_mut().and_then(|o| o.pages.get_mut(i)) {
            p.dirty = true;
        }
    }

    /// Something on screen `i` was changed: shown at once, or on its way for
    /// `seconds`; and, where it's to `keep`, written down and told.
    fn changed(&mut self, i: usize, keep: bool, seconds: Option<f64>) {
        if keep {
            let s = &self.screens[i];
            self.file.keep(&s.id, s.shape(), s.edit.desktop());
            self.save_at = Some(time::instant() + SAVE_AFTER);
            self.news = true;
        }
        self.fill_panels();
        let mv = seconds.map(|s| self.move_for(s));
        self.sync(i, mv);
    }

    fn write(&mut self, now: bool) {
        if self.save_at.is_some_and(|at| now || time::instant() >= at) {
            self.save_at = None;
            if let Err(e) = store::save(&self.dir, &self.file) {
                crate::log::warn(format!("desk: widgets not saved ({e})"));
            }
        }
    }

    /// Does one thing to screen `i`'s widgets.
    fn act(&mut self, i: usize, what: Do) -> Done {
        let facts = self.known.facts([0.0; BANDS]);
        // A slider being dragged shows at once; the rest finds its place.
        let held = matches!(what, Do::Set { hold: true, .. } | Do::Zoom { hold: true, .. });
        let done = self.screens[i].edit.act(what, &Sizes { g: self.ruler.gfx(), facts: &facts });
        if done.no.is_none() {
            self.changed(i, done.changed, (!held).then_some(ROOM_SECONDS));
            // Whether a style can be pasted is told too.
            self.news |= !held;
        }
        done
    }

    /// When the thread must wake, with nothing told.
    fn next_wake(&self) -> Option<Instant> {
        let now = time::instant();
        let any = self.screens.iter().any(|s| !s.widgets.is_empty());
        let mut at: Vec<Instant> = any.then_some(self.tick_at).into_iter().chain(self.save_at).chain(self.song_at).chain(self.again_at).chain(self.word_until()).chain(self.tiles.as_ref().map(|t| t.used + say::TILES)).collect();
        if let Some((start, seconds)) = self.change {
            at.push(now + Duration::from_secs_f64((start + seconds * 1000.0 + CHANGE_SLACK_MS - self.now_ms()).max(1.0) / 1000.0));
        }
        if !self.leaving.is_empty() || self.closing.is_some() {
            at.push(now + overlay::LEAVE_LOOK);
        }
        if let Some(s) = &self.sound {
            at.push(now + if s.levels.iter().all(|l| *l == 0.0) { spectrum::QUIET } else { spectrum::EVERY });
        }
        at.into_iter().min()
    }

    /// The feed changed: the widgets showing what changed are drawn again.
    fn fed(&mut self, fed: Feed) {
        let old = std::mem::replace(&mut self.known.feed, fed);
        let new = &self.known.feed;
        let track = |f: &Feed| f.playing.as_ref().map(|p| (p.title.clone(), p.artist.clone(), p.playing, p.app_id.clone(), p.art.as_ref().map(Arc::as_ptr)));
        let place = |f: &Feed| f.playing.as_ref().map(|p| (p.position.map(|s| s as i64), p.read));
        let music = track(&old) != track(new) || place(&old) != place(new) || old.lyrics.as_ref().map(Arc::as_ptr) != new.lyrics.as_ref().map(Arc::as_ptr);
        let (sky, meetings) = (old.sky.asked() != new.sky.asked(), old.meetings != new.meetings);
        if music {
            self.song_at = None;
        }
        let quiet = |i: &Item| i.kind.needs(Need::Sound);
        self.refresh(|i| (music && i.kind.needs(Need::Music) && !quiet(i)) || (sky && i.kind.needs(Need::Weather)) || (meetings && (i.kind.needs(Need::Meetings) || i.kind.id == "date/month")));
    }

    /// What the widgets in sight need, a bit for each.
    fn needed(&self) -> u32 {
        if !self.settings.on || self.aside() {
            return 0;
        }
        let mut n = 0;
        // All of them are seen in the editor.
        let editing = self.editor.is_some();
        for (_, s) in self.screens.iter().enumerate().filter(|(i, _)| self.in_sight(*i)) {
            for w in s.widgets.iter().filter(|w| editing || w.fade.to > 0.0 || w.is.look.hover == Hover::Only) {
                n |= w.is.kind.needs.iter().fold(0, |a, x| a | bit(*x));
            }
        }
        n
    }

    /// Collects what the widgets in sight need, and lets go of the rest.
    fn follow(&mut self) {
        let playing = self.known.feed.playing.as_ref().filter(|p| p.playing).map(|p| p.app_id.clone());
        let need = self.needed();
        // Kept while a list has them, in sight or not: who collects these
        // asks now and then.
        let listed = self.screens.iter().flat_map(|s| &s.widgets).fold(0, |a, w| w.is.kind.needs.iter().fold(a, |a, x| a | bit(*x)));
        self.shared.needs.store(listed, Ordering::Release);

        // The bars: while music plays with them in sight, from the app that
        // plays it; never in battery saver or behind the curtain.
        let want = playing.filter(|_| need & bit(Need::Sound) != 0 && !self.known.saver && !self.curtain);
        if self.sound.as_ref().map(|s| &s.app) != want.as_ref() {
            if self.sound.take().is_some() {
                // They fall to the floor.
                self.mark(|w| w.kind.needs(Need::Sound));
            }
            if let Some(app) = want {
                let (pid, from) = (self.ties.sound)(&app);
                self.sound = Some(Sound { app, pid, from, levels: [0.0; BANDS] });
            }
            self.publish();
        }
        if let Some(s) = &mut self.sound {
            let levels = s.from.levels();
            // In silence there's nothing to draw.
            if levels != s.levels {
                s.levels = levels;
                self.mark(|w| w.kind.needs(Need::Sound));
            }
            // `nightsky status` sees what it hears, twice a second.
            if time::instant().saturating_duration_since(self.published.get()) >= Duration::from_millis(500) {
                self.publish();
            }
        }

        if need & bit(Need::Weather) != 0 {
            (self.ties.sky)(&self.settings.city);
        }

        let busy = need & (bit(Need::Meters) | bit(Need::Network)) != 0;
        let every = if self.known.saver { METERS.1 } else { METERS.0 };
        if busy && self.meters.as_ref().is_none_or(|(_, e)| *e != every) {
            let (to, thread) = (self.load.clone(), self.shared.thread.load(Ordering::Acquire));
            let told = move |l: Option<Load>| {
                *to.lock().unwrap_or_else(|p| p.into_inner()) = l;
                wake(thread);
            };
            self.meters = Some(((self.ties.load)(every, Box::new(told)), every));
            self.known.pc.disk = pc::disk_full();
        } else if !busy {
            self.meters = None;
        }
        let load = self.load.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(l) = load {
            self.known.pc.read(l);
            self.refresh(|i| i.kind.needs(Need::Meters) || i.kind.needs(Need::Network));
        }
        if need & bit(Need::Battery) != 0 && self.known.pc.power.is_none() {
            self.known.pc.power = (self.ties.power)();
            if self.known.pc.power.is_some() {
                self.refresh(|i| i.kind.needs(Need::Battery));
            }
        }

        // The next line sung, the song's line a step on.
        if need & bit(Need::Music) != 0 {
            if self.song_at.is_some_and(|at| time::instant() >= at) {
                self.song_at = None;
                self.refresh(|i| matches!(i.kind.id, "music/words" | "music/title"));
            }
            if self.song_at.is_none() {
                let facts = self.known.facts([0.0; BANDS]);
                self.song_at = self.screens.iter().flat_map(|s| &s.widgets).filter(|w| w.seen).filter_map(|w| show::moves_in(w.is.kind, &facts)).min().map(|d| facts.instant + d);
            }
        } else {
            self.song_at = None;
        }
    }

    /// How far the change under way is, eased as skwd's fade is.
    fn change_at(&self) -> f32 {
        let Some((at, seconds)) = self.change else { return 1.0 };
        let t = ((self.now_ms() - at) / (seconds * 1000.0).max(1.0)).clamp(0.0, 1.0) as f32;
        t * t * (3.0 - 2.0 * t)
    }

    /// A change is under way and its glass still goes with it.
    fn glass_riding(&self) -> bool {
        self.change.is_some_and(|(at, seconds)| self.now_ms() < at + seconds * 1000.0 + 50.0)
    }

    /// A change starts: the new pictures' glass, for the screens whose
    /// widgets show glass. A sixteenth of a screen's pixels at most, from
    /// what the wall has decoded.
    fn ride_glass(&mut self, shown: &[crate::wall::Shown]) {
        if self.known.saver {
            return;
        }
        let was = self.change_at();
        let fill = nightsky_win::wallpaper::background().unwrap_or(0);
        for s in &mut self.screens {
            let Some(new) = shown.iter().find(|n| n.screen == s.id) else { continue };
            if !s.widgets.iter().any(|w| scene::softness(&w.is.look).is_some()) {
                continue;
            }
            let size = read::canvas_size(s.rect.2 as f32, s.rect.3 as f32);
            let canvas = read::canvas(&new.pixels, new.width, new.height, &new.place, (s.rect.2 as f32, s.rect.3 as f32), size, fill);
            s.stock.ride(self.ruler.gfx(), &canvas, size, was);
        }
    }

    /// Something is moving: frames are paced to the screen.
    fn moving(&self) -> bool {
        let now = self.now_ms();
        let riding = self.glass_riding();
        self.curtain_moving()
            || self.pages_moving(now)
            || self.editor.is_none()
                && self.screens.iter().enumerate().any(|(i, s)| self.in_sight(i) && ((riding && s.stock.riding()) || s.widgets.iter().any(|w| w.moving(now) || w.fade.moving(now))))
    }

    /// A widget in sight waits for its window, or to be drawn.
    fn undrawn(&self) -> bool {
        self.settings.on && self.editor.is_none() && self.screens.iter().enumerate().any(|(i, s)| self.in_sight(i) && s.widgets.iter().any(|w| w.dirty && w.fade.to > 0.0))
    }

    /// The time moved on.
    fn tick(&mut self) {
        self.read_saver();
        let t = time::local();
        let minute = Some(Local { second: 0, ms: 0, ..t });
        if minute != self.minute {
            self.minute = minute;
            let disk = self.meters.as_ref().and_then(|_| pc::disk_full());
            let filled = disk != std::mem::replace(&mut self.known.pc.disk, disk);
            if self.known.pc.power.is_some() {
                self.known.pc.power = (self.ties.power)();
            }
            self.refresh(|i| [Need::Time, Need::Weather, Need::Meetings, Need::Battery].iter().any(|n| i.kind.needs(*n)) || filled && i.kind.needs(Need::Meters));
        }
        self.ticking = self.seconds_in_sight();
        if self.ticking {
            self.mark(ticks);
        }
        self.tick_at = time::instant() + Duration::from_millis(u64::from(t.ms_to_next(self.ticking)));
    }
}

pub(super) fn monitor_at(r: (i32, i32, i32, i32)) -> isize {
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromRect};
    let rect = corners(r);
    // SAFETY: a plain query.
    unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) }.0 as isize
}

fn scale_of(monitor: isize) -> f32 {
    use windows::Win32::Graphics::Gdi::HMONITOR;
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let (mut x, mut y) = (96u32, 96u32);
    // SAFETY: fills locals.
    let _ = unsafe { GetDpiForMonitor(HMONITOR(monitor as *mut _), MDT_EFFECTIVE_DPI, &mut x, &mut y) };
    x.max(48) as f32 / 96.0
}

/// `r`, in a screen's pixels, on the virtual screen.
fn onto(r: &Rect, screen: (i32, i32, i32, i32)) -> desktop_layer::Rect {
    desktop_layer::Rect { x: screen.0 + r.x.floor() as i32, y: screen.1 + r.y.floor() as i32, w: r.w.ceil().max(1.0) as i32, h: r.h.ceil().max(1.0) as i32 }
}

/// The screens' sizes in DIPs, by id.
/// A place given as x, y, width and height, by its corners.
fn corners((x, y, w, h): (i32, i32, i32, i32)) -> windows::Win32::Foundation::RECT {
    windows::Win32::Foundation::RECT { left: x, top: y, right: x + w, bottom: y + h }
}

#[test]
fn a_second_screen_has_its_own_corners() {
    let at = |r| {
        let c = corners(r);
        (c.left, c.top, c.right, c.bottom)
    };
    assert_eq!(at((2560, 200, 1920, 1080)), (2560, 200, 4480, 1280), "to the right");
    assert_eq!(at((-1920, -300, 1920, 1080)), (-1920, -300, 0, 780), "to the left, higher up");
}

fn sizes_now() -> BTreeMap<String, (f32, f32)> {
    let size = |r: (i32, i32, i32, i32)| {
        let k = scale_of(monitor_at(r));
        (r.2 as f32 / k, r.3 as f32 / k)
    };
    nightsky_win::wallpaper::monitors().into_iter().map(|m| (m.id, size(m.rect))).collect()
}

impl State {
    /// The widgets as they are in the file now: a backup put it there.
    fn load_again(&mut self) {
        self.save_at = None;
        self.file = store::load(&self.dir, &self.settings.was, &sizes_now());
        let facts = self.known.facts([0.0; BANDS]);
        let measure = Sizes { g: self.ruler.gfx(), facts: &facts };
        for s in &mut self.screens {
            s.edit.load(&self.file.of(&s.id, s.shape()), &measure);
            s.edit.forget();
        }
        self.fill_panels();
        self.sync_all(ROOM_SECONDS);
        self.news = true;
    }

    /// Asks for the windows the widgets need, then draws what changed.
    fn frame(&mut self) {
        if !self.settings.on {
            return;
        }
        self.ask_windows();
        self.again_at = None;
        if self.editor.is_some() {
            self.draw_pages();
            return;
        }
        let now = self.now_ms();
        let (riding, into, covered) = (self.glass_riding(), self.change_at(), self.change.is_none());
        let curtain = self.curtain_shows();
        let facts = self.known.facts(self.sound.as_ref().map_or([0.0; BANDS], |s| s.levels));
        let (mut lost, mut first, mut failed) = (false, false, false);
        for i in 0..self.screens.len() {
            if !self.in_sight(i) || !self.screens[i].known() {
                continue;
            }
            let s = &mut self.screens[i];
            let Some(sheet) = s.sheet.as_mut() else { continue };
            if sheet.made.is_none() {
                match make_sheet(&mut self.dcomp, self.ruler.gfx(), sheet.hwnd) {
                    Ok(m) => sheet.made = Some(m),
                    Err(e) => {
                        crate::log::warn(format!("desk: widgets have no window to show in ({e})"));
                        failed = true;
                        continue;
                    }
                }
            }
            let (Some(made), Some(device)) = (sheet.made.as_mut(), self.dcomp.as_ref()) else { continue };
            let size = (s.rect.2 as f32, s.rect.3 as f32);
            let rides = riding && s.stock.riding();
            if s.widgets.iter().any(|w| w.dirty || w.moving(now)) {
                s.stock.fit(self.ruler.gfx(), s.widgets.iter().map(|w| &w.is), s.reading.as_deref(), &self.fills, self.known.feed.playing.as_ref(), size);
            }
            let (srect, scale) = (s.rect, s.scale);
            let mut moved = false;
            for w in &mut s.widgets {
                let (moving, colouring) = (w.moving(now), w.colouring(now));
                let opacity = if colouring { w.tone(now).opacity } else { w.is.tone.opacity };
                let alpha = opacity * w.fade.now(now) * if hides(w.is.kind) { curtain } else { 1.0 };
                // Where it lands, it's drawn as it stays.
                if std::mem::replace(&mut w.way, moving) && !moving {
                    w.dirty = true;
                }
                let middle = w.glide.at(now).centre();
                let mut area = w.is.area(&w.is.tone, middle, scale);
                if colouring {
                    // Room for either tone's shade.
                    area = area.with(&w.is.area(&w.from, middle, scale));
                }
                let (cw, ch) = (area.w.max(1.0) as u32, area.h.max(1.0) as u32);
                let hidden = w.fade.to <= 0.0 && !w.fade.moving(now);
                if let Some(f) = w.surface.as_mut() {
                    moved |= f.fade_to(alpha);
                }
                // One that's gone is drawn when it comes back.
                if hidden {
                    continue;
                }
                let fits = w.surface.as_ref().is_some_and(|f| f.size == (cw, ch));
                if w.dirty || !fits || colouring || (moving || rides) && s.stock.stands(&w.is) {
                    if w.surface.is_none() {
                        match make_surface(device, (cw, ch), scale) {
                            Ok(f) => {
                                w.surface = Some(f);
                                made.order.clear();
                            }
                            Err(e) => {
                                crate::log::warn(format!("desk: a widget's drawing wasn't made ({e})"));
                                failed = true;
                                continue;
                            }
                        }
                    }
                    let tone = w.tone(now);
                    let often = w.often();
                    let Some(f) = w.surface.as_mut() else { continue };
                    if !fits {
                        w.kept = None;
                        if f.gfx.resize(cw, ch, scale).is_err() {
                            w.surface = None;
                            lost = true;
                            continue;
                        }
                        f.size = (cw, ch);
                    }
                    let own = w.is.area(&tone, middle, scale);
                    let by = ((own.x - area.x) / scale, (own.y - area.y) / scale);
                    let pass = Pass { facts: &facts, stock: &s.stock, tone: &tone, into, covered, at: (own.x, own.y) };
                    if moving || rides {
                        w.kept = None;
                    }
                    f.gfx.begin();
                    let mut hits = Vec::new();
                    f.gfx.nested(|g| {
                        if by == (0.0, 0.0) {
                            hits = scene::draw(g, &w.is, &pass, (often && !moving && !rides).then_some(&mut w.kept));
                            return;
                        }
                        // Its colours are on their way: it has the room of both.
                        let (dw, dh) = (own.w / scale, own.h / scale);
                        if let Some(b) = g.offscreen(dw, dh, |g| hits = scene::draw(g, &w.is, &pass, None)) {
                            g.transform(Matrix3x2::identity());
                            g.picture(&b, rect(by.0, by.1, dw, dh), 1.0);
                        }
                    });
                    match f.gfx.end() {
                        Ok(()) => {
                            self.shared.counts.draws.fetch_add(1, Ordering::Relaxed);
                            first |= !std::mem::replace(&mut f.drawn, true);
                            (w.dirty, w.hits) = (false, hits);
                        }
                        Err(e) => {
                            crate::log::warn(format!("desk: a widget wasn't drawn ({e}); made again"));
                            lost = true;
                            continue;
                        }
                    }
                }
                w.window = onto(&area, srect);
                // On whole pixels at rest, between them on its way.
                let at = if moving { (middle.0 - area.w / 2.0, middle.1 - area.h / 2.0) } else { (area.x, area.y) };
                if let Some(f) = w.surface.as_mut() {
                    moved |= f.move_to(at);
                }
            }
            moved |= made.fill(&s.widgets);
            if moved {
                // SAFETY: our own composition, on this thread.
                let _ = unsafe { device.Commit() };
            }
        }
        if lost {
            self.renderer_lost();
        }
        // Nothing else may wake the thread for a while.
        if lost || failed {
            self.again_at = Some(time::instant() + AGAIN);
        }
        if first {
            // Windows show once their first frame is up.
            self.ask_windows();
        }
    }

    /// Everything made with the renderer is made again.
    fn renderer_lost(&mut self) {
        gfx::poison();
        if let Ok(r) = Offscreen::new(8, 8, 1.0) {
            self.ruler = r;
        }
        self.dcomp = None;
        self.wanted.clear();
        for s in &mut self.screens {
            s.stock = Stock::default();
            for w in &mut s.widgets {
                (w.surface, w.kept, w.dirty) = (None, None, true);
            }
            if let Some(sheet) = &mut s.sheet {
                sheet.made = None;
            }
        }
    }

    /// Asks for the windows the widgets need now.
    fn ask_windows(&mut self) {
        let aside = self.aside();
        let mut wanted = Vec::new();
        for s in &mut self.screens {
            if s.widgets.is_empty() {
                s.sheet = None;
                continue;
            }
            // Windows show once there's something drawn in them.
            let drawn = |w: &Widget| w.surface.as_ref().is_some_and(|f| f.drawn);
            wanted.push(Wanted { key: key_of(&s.id, SHEET), rect: desktop_layer::Rect { x: s.rect.0, y: s.rect.1, w: s.rect.2, h: s.rect.3 }, layer: Layer::Through, visible: !aside && s.widgets.iter().any(drawn) });
            for w in &mut s.widgets {
                w.hit = onto(&w.glide.target(), s.rect);
                if w.takes_pointer() {
                    wanted.push(Wanted { key: w.key | HIT, rect: w.hit, layer: Layer::AboveIcons, visible: !aside && drawn(w) });
                }
            }
        }
        if wanted == self.wanted {
            return;
        }
        if self.host.is_none() && !wanted.is_empty() {
            self.host = (self.ties.layer)(self.note_tx.clone(), self.shared.thread.load(Ordering::Acquire));
            if self.host.is_none() {
                crate::log::warn("desk: no desktop layer; widgets can't show");
            }
        }
        if let Some(host) = &self.host {
            host.want(wanted.clone());
        }
        self.wanted = wanted;
    }

    /// What the desktop layer said.
    fn note(&mut self, note: Note) {
        match note {
            Note::Placed(children) => children.into_iter().for_each(|c| self.placed(c)),
            Note::Lost | Note::NoDesktop => {
                self.screens.iter_mut().for_each(|s| s.sheet = None);
                self.wanted.clear();
            }
            Note::Displays => self.screens_changed(),
            Note::Stalled { ms } => crate::log::warn(format!("desk: the desktop layer's thread stalled {ms} ms")),
            Note::Answering => {}
            Note::Pointer { key, message, x, y } => self.pointer(key & !HIT, message, x, y),
        }
    }

    /// A window is on the desktop.
    fn placed(&mut self, c: Child) {
        for s in &mut self.screens {
            if c.key == key_of(&s.id, SHEET) {
                if s.sheet.as_ref().is_none_or(|h| (h.hwnd, h.generation) != (c.hwnd, c.generation)) {
                    s.sheet = Some(Sheet { hwnd: c.hwnd, generation: c.generation, made: None });
                }
                return;
            }
            if let Some(w) = s.widgets.iter_mut().find(|w| w.key | HIT == c.key) {
                w.hit_hwnd = c.hwnd;
                return;
            }
        }
    }

    /// The pointer on a widget: over it, the right button (the editor, with
    /// it chosen), or a click.
    fn pointer(&mut self, key: u64, message: u32, x: i32, y: i32) {
        let Some((i, j)) = self.screens.iter().enumerate().find_map(|(i, s)| s.widgets.iter().position(|w| w.key == key).map(|j| (i, j))) else { return };
        let s = &mut self.screens[i];
        let w = &mut s.widgets[j];
        match message {
            WM_MOUSEMOVE => w.over = true,
            desktop_layer::WM_MOUSELEAVE => w.over = false,
            WM_RBUTTONUP => {
                let id = w.is.id;
                self.open_editor(Some((i, id)));
            }
            WM_LBUTTONUP if !self.curtain => {
                let at = ((w.hit.x + x - w.window.x) as f32 / s.scale, (w.hit.y + y - w.window.y) as f32 / s.scale);
                let hit = w.is.whole(&w.is.tone).hit(&w.hits, at);
                let (id, look) = (w.is.id, w.is.look.clone());
                self.click(i, id, hit, &look, true);
            }
            _ => {}
        }
    }

    /// A click on a widget: on a part of it that does something, else what
    /// was chosen for it. Says what it opens, if it opens something; while
    /// it's only tried, saying so is all.
    fn click(&mut self, i: usize, id: u64, hit: Option<Hit>, look: &Look, really: bool) -> Option<String> {
        use crate::island::MediaCommand;
        match hit {
            Some(Hit::Play) => feed::ask(feed::Ask::Media(MediaCommand::Toggle)),
            Some(Hit::Previous) => feed::ask(feed::Ask::Media(MediaCommand::Previous)),
            Some(Hit::Next) => feed::ask(feed::Ask::Media(MediaCommand::Next)),
            Some(Hit::Join) => {
                let link = show::joins(&self.known.facts([0.0; BANDS])).and_then(|m| m.link.clone())?;
                if !really {
                    return Some("This joins the meeting".into());
                }
                feed::ask(feed::Ask::Open(link));
            }
            Some(Hit::Tick(n)) => {
                let list: Vec<Value> = look.list.iter().enumerate().map(|(k, (t, on))| json!([t, *on != (k == n)])).collect();
                self.act(i, Do::Set { id: Some(id), key: "list".into(), value: json!(list), hold: false });
            }
            None => match look.click {
                Click::Own => {}
                Click::Music => feed::ask(feed::Ask::Media(MediaCommand::Toggle)),
                Click::App | Click::Web | Click::File => {
                    let to = look.to.trim();
                    if really && !to.is_empty() {
                        feed::ask(feed::Ask::Run { what: look.click, to: to.into() });
                    } else if !really {
                        return Some(if to.is_empty() { "Nothing is chosen for it to open".into() } else { format!("This opens {to}") });
                    }
                }
            },
        }
        None
    }

    /// What `nightsky status` says of the desk.
    fn publish(&self) {
        let now = self.now_ms();
        let px = |r: &desktop_layer::Rect| json!([r.x, r.y, r.w, r.h]);
        let screens: Vec<Value> = self
            .screens
            .iter()
            .map(|s| {
                let widgets: Vec<Value> = s
                    .widgets
                    .iter()
                    .map(|w| {
                        let r = w.glide.target();
                        json!({
                            "id": w.is.id,
                            "widget": w.is.kind.id,
                            "rect": [r.x.round(), r.y.round(), r.w.round(), r.h.round()],
                            "contrast": (w.is.tone.contrast * 100.0).round() / 100.0,
                            "ink": format!("#{:06X}", nightsky_widgets::colour::packed(w.is.tone.ink)),
                            "shade": (w.is.tone.back * 100.0).round() / 100.0,
                            "behind": w.is.behind,
                            "shown": w.surface.as_ref().is_some_and(|f| f.drawn),
                            "alpha": w.fade.to,
                            "over": w.over,
                            "hwnd": s.sheet.as_ref().map(|h| h.hwnd),
                            "pointer": w.hit_hwnd,
                            "window": px(&w.window),
                            "hit": px(&w.hit),
                            "moving": w.moving(now) || w.dirty || w.fade.moving(now),
                        })
                    })
                    .collect();
                let reading = s.reading.as_ref().map(|r| json!({ "key": r.key.split('|').next().unwrap_or(""), "ms": r.ms, "still": r.still, "scenery": r.scenery, "subject_pixels": r.subject.is_some() }));
                json!({ "screen": s.id, "rect": [s.rect.0, s.rect.1, s.rect.2, s.rect.3], "scale": s.scale, "read": reading, "unread": s.unread, "widgets": widgets })
            })
            .collect();
        let value = json!({
            "on": self.settings.on,
            "curtain": self.curtain,
            "editing": self.editor.is_some(),
            "locked": self.locked,
            "display_on": self.display_on,
            "saver": self.known.saver,
            "covered": self.covered.len(),
            "fonts": self.fonts,
            "layer": self.host.is_some(),
            "screens": screens,
            "saved": self.file.saved.len(),
            "playing": self.known.feed.playing.as_ref().map(|p| json!({ "title": p.title, "app": p.app_id, "playing": p.playing, "art": p.art.is_some() })),
            "lyrics": self.known.feed.lyrics.is_some(),
            "spectrum": self.sound.as_ref().map(|s| json!({ "app": s.app, "pid": s.pid, "whole_output": s.pid.is_none(), "peak": (s.levels.iter().fold(0.0f32, |a, b| a.max(*b)) * 100.0).round() / 100.0 })),
            "meters": self.meters.is_some(),
            "weather": match &self.known.feed.sky {
                feed::Sky::Unknown => json!("not asked"),
                feed::Sky::Got { forecast, at } => json!({ "place": forecast.place, "temp_c": forecast.temp_c, "hours": forecast.hours.len(), "age_s": time::instant().saturating_duration_since(*at).as_secs() }),
                feed::Sky::Failed { last, at } => json!({ "failed_s_ago": time::instant().saturating_duration_since(*at).as_secs(), "kept": last.is_some() }),
            },
            "meetings": self.known.feed.meetings.len(),
        });
        if let Ok(mut s) = self.shared.status.lock() {
            *s = value;
        }
        self.published.set(time::instant());
    }
}

impl Surface {
    /// Shows this much of it; says whether that's a change.
    fn fade_to(&mut self, alpha: f32) -> bool {
        if (alpha - self.faded).abs() < 0.002 {
            return false;
        }
        // SAFETY: our own composition, on this thread.
        let _ = unsafe { self.fade.SetOpacity2(alpha.clamp(0.0, 1.0)) };
        self.faded = alpha;
        true
    }

    /// Puts it there; says whether that's a change.
    fn move_to(&mut self, at: (f32, f32)) -> bool {
        if at == self.at {
            return false;
        }
        // SAFETY: our own composition, on this thread.
        unsafe {
            let _ = self.visual.SetOffsetX2(at.0);
            let _ = self.visual.SetOffsetY2(at.1);
        }
        self.at = at;
        true
    }
}

impl Made {
    /// Holds just these, back to front; says whether that's a change.
    fn fill(&mut self, widgets: &[Widget]) -> bool {
        let there = || widgets.iter().filter_map(|w| Some((w.key, &w.surface.as_ref().filter(|f| f.drawn)?.visual)));
        if there().map(|(k, _)| k).eq(self.order.iter().copied()) {
            return false;
        }
        // SAFETY: our own composition, on this thread.
        unsafe {
            let _ = self.root.RemoveAllVisuals();
            let mut below: Option<&IDCompositionVisual> = None;
            for (_, v) in there() {
                let _ = self.root.AddVisual(v, true, below);
                below = Some(v);
            }
        }
        self.order = there().map(|(k, _)| k).collect();
        true
    }
}

/// What widgets show through in a window: made on the layer's thread, which
/// any thread of the process may give its content.
fn make_sheet(dcomp: &mut Option<IDCompositionDevice>, g: &Gfx, hwnd: isize) -> windows::core::Result<Made> {
    if dcomp.is_none() {
        let dxgi = g.dxgi_device()?;
        // SAFETY: a composition device on this thread, for our own windows.
        *dcomp = Some(unsafe { DCompositionCreateDevice::<_, IDCompositionDevice>(&dxgi)? });
    }
    let device = dcomp.as_ref().ok_or(windows::Win32::Foundation::E_FAIL)?;
    // SAFETY: a target for our own window.
    unsafe {
        let target = device.CreateTargetForHwnd(HWND(hwnd as *mut _), true)?;
        let root = device.CreateVisual()?;
        target.SetRoot(&root)?;
        device.Commit()?;
        Ok(Made { _target: target, root, order: Vec::new() })
    }
}

/// A widget's drawing: a swapchain on the shared renderer, in a layer of its
/// own.
fn make_surface(device: &IDCompositionDevice, size: (u32, u32), scale: f32) -> windows::core::Result<Surface> {
    let gfx = Gfx::for_composition(size.0, size.1, scale, false)?;
    let swapchain = gfx.swapchain().ok_or(windows::Win32::Foundation::E_FAIL)?;
    // SAFETY: a layer of our own, its content our swapchain.
    unsafe {
        let visual = device.CreateVisual()?;
        let fade = device.CreateEffectGroup()?;
        visual.SetContent(swapchain)?;
        visual.SetEffect(&fade.cast::<windows::Win32::Graphics::DirectComposition::IDCompositionEffect>()?)?;
        Ok(Surface { gfx, visual, fade, faded: 1.0, size, at: (0.0, 0.0), drawn: false })
    }
}
