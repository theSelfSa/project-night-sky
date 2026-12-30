//! Window motion: other apps' windows minimized into the dock and back,
//! closed into dust, and let go after a drag, all done from outside them.
//!
//! It runs on a thread of its own, `nightsky-fly`, which sleeps at rest: then
//! the only things heard are windows minimizing and coming back, and drags
//! starting and ending, which are rare. While something flies it draws at
//! the screen's rate on overlays of its own that never take a click.
//!
//! Windhawk's windows-animations mod plays its own minimize, restore and
//! close inside every app; while it's on, Project Night Sky's are held off, and so are
//! the glide and snap while its slick-window-arrangement is. Windhawk's
//! settings are only read, and watched for a change.

mod arrange;
pub(super) mod docks;
#[cfg(test)]
mod dust;
mod flight;
mod genie;
mod glide;
mod gpu;
mod grab;
mod shift;
mod shifting;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightsky_engine::{CloseEffect, MinimizeEffect};
use nightsky_win::window_motion::{self as wm, Event, Happened, Rect, SLICK_ARRANGEMENT, WINDOWS_ANIMATIONS, WindhawkWatch};
use serde_json::{Value, json};
use windows::Win32::Foundation::{LPARAM, RECT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostThreadMessageW, QS_ALLINPUT, WM_APP, WM_QUIT};

use super::dock::DockShow;
use super::{Island, Show};
use super::mass::{Class, Move, Weight};
use super::motion;
use super::pacer::Pacer;
use flight::{Effect, Flight, Way};
use gpu::Gpu;
use grab::{Grab, Grabber, StandIn};

/// Wakes the fly thread: something was sent to it.
const WM_FLY: u32 = WM_APP + 0x51;

/// How windows move, from `[motion]` and the feel.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub minimize: MinimizeEffect,
    pub close: CloseEffect,
    pub minimize_ms: f32,
    pub close_ms: f32,
    /// A dissolving window's specks, in pixels at 100%.
    pub dust: f32,
    pub glide: bool,
    /// The snap's reach in pixels at 100% (0: none).
    pub snap: u32,
    /// Held keys that stop a snap.
    pub snap_keys: arrange::Keys,
    /// A side dragged near an edge snaps to it too.
    pub snap_resize: bool,
    /// An outline shows where a dragged window would snap.
    pub snap_outline: bool,
    /// A thrown window snaps where it rests.
    pub slide_snap: bool,
    /// How quickly a thrown window slows (per second).
    pub slowdown: f32,
    /// Calm: nothing flies or glides; a snap lands at once.
    pub calm: bool,
    /// Maximize, un-maximize, snaps and moves between screens morph.
    pub morph: bool,
    pub morph_ms: f32,
    /// Windows rise as they open.
    pub open: bool,
    pub open_ms: f32,
    /// Windows brought to the front by Project Night Sky arrive.
    pub switch: bool,
    pub switch_ms: f32,
    /// The theme's motion: the feel glides take.
    pub motion: nightsky_theme::Motion,
}

impl Settings {
    pub fn of(config: &nightsky_engine::Config, calm: bool, motion: nightsky_theme::Motion) -> Self {
        let m = &config.motion;
        Self {
            minimize: m.minimize_effect(),
            close: m.close_effect(),
            minimize_ms: m.minimize_time() as f32,
            close_ms: m.close_time() as f32,
            dust: m.dust_px() as f32,
            glide: m.glide,
            snap: m.snap_px(),
            snap_keys: {
                let (ctrl, alt, shift) = m.snap_off_keys();
                arrange::Keys { ctrl, alt, shift }
            },
            snap_resize: m.snap_resize,
            snap_outline: m.snap_outline,
            slide_snap: m.slide_snap,
            slowdown: m.slowdown_rate() as f32,
            morph: m.morph_on(),
            morph_ms: m.morph_time() as f32,
            open: m.open_on(),
            open_ms: m.open_time() as f32,
            switch: m.switch_on(),
            switch_ms: m.switch_time() as f32,
            calm,
            motion,
        }
    }
}

/// What Windhawk has on that would do the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Held {
    animations: bool,
    slick: bool,
}

/// For checks run where Windhawk can't enter: its mods don't hold anything there.
#[cfg(test)]
pub(super) static WINDHAWK_UNSEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// For checks: only windows of this process fly (0: any). A check never
/// flies, or takes a picture of, anyone else's window.
#[cfg(test)]
pub(super) static ONLY_PROCESS: AtomicU32 = AtomicU32::new(0);

/// For checks: only this window flies, as well (0: any of that process).
/// A UWP app's frame shares its process with every other UWP app's.
#[cfg(test)]
pub(super) static ONLY_WINDOW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Whether a window let go of may snap to `hwnd`: any here, and in a
/// check only the check's own windows.
fn may_snap_to(hwnd: isize) -> bool {
    #[cfg(test)]
    {
        let only = ONLY_PROCESS.load(Ordering::Acquire);
        let of = wm::process_of(hwnd);
        if only != 0 && of != only && of != std::process::id() {
            return false;
        }
        let window = ONLY_WINDOW.load(Ordering::Acquire);
        if window != 0 && hwnd != window && of != std::process::id() {
            return false;
        }
    }
    let _ = hwnd;
    true
}

/// The edges you can see that `hwnd` may snap to on its screen.
fn snap_edges(hwnd: isize) -> wm::Edges {
    let mut edges = wm::seen_edges(hwnd);
    edges.upright.retain(|(h, _)| may_snap_to(*h));
    edges.level.retain(|(h, _)| may_snap_to(*h));
    edges
}

/// For checks: the check's own tool windows fly too (the installed Project Night Sky
/// leaves tool windows alone, so only the check's fly thread moves them).
#[cfg(test)]
pub(super) static TOOLS_FLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether `hwnd` may fly here.
fn may_fly(hwnd: isize) -> bool {
    #[cfg(test)]
    {
        let only = ONLY_PROCESS.load(Ordering::Acquire);
        if only != 0 && wm::process_of(hwnd) != only {
            return false;
        }
        if only != 0 && TOOLS_FLY.load(Ordering::Acquire) {
            // SAFETY: a plain query.
            return unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(windows::Win32::Foundation::HWND(hwnd as *mut _)) }.as_bool();
        }
        let window = ONLY_WINDOW.load(Ordering::Acquire);
        if window != 0 && hwnd != window {
            return false;
        }
    }
    wm::seen(hwnd)
}

impl Held {
    fn now() -> Self {
        #[cfg(test)]
        if WINDHAWK_UNSEEN.load(Ordering::Acquire) {
            return Self::default();
        }
        Self { animations: wm::windhawk_on(WINDOWS_ANIMATIONS), slick: wm::windhawk_on(SLICK_ARRANGEMENT) }
    }
}

/// What each effect does now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct On {
    minimize: Option<Effect>,
    close: Option<Effect>,
    glide: bool,
    snap: bool,
    morph: bool,
    open: bool,
    arrive: bool,
}

/// The effects on, from the settings and what Windhawk has on.
fn on(s: &Settings, held: Held) -> On {
    let flies = !s.calm && !held.animations;
    On {
        morph: s.morph && flies,
        open: s.open && flies,
        arrive: s.switch && flies,
        minimize: match s.minimize {
            MinimizeEffect::Genie if flies => Some(Effect::Genie),
            MinimizeEffect::Scale if flies => Some(Effect::Scale),
            MinimizeEffect::Swell if flies => Some(Effect::Swell),
            MinimizeEffect::Random if flies => Some(Effect::Random),
            _ => None,
        },
        close: match s.close {
            CloseEffect::Dissolve if flies => Some(Effect::Dissolve),
            CloseEffect::Fade if flies => Some(Effect::Fade),
            CloseEffect::Shatter if flies => Some(Effect::Shatter),
            CloseEffect::Tv if flies => Some(Effect::Tv),
            CloseEffect::Random if flies => Some(Effect::Random),
            _ => None,
        },
        glide: s.glide && !s.calm && !held.slick,
        snap: s.snap > 0 && !held.slick,
    }
}

/// What `nightsky status` says of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    on: On,
    held: Held,
    calm: bool,
    /// The graphics card is ready for a flight.
    ready: bool,
    flights: u64,
    /// The last flight's first frame: how long after it was asked (or the
    /// window went), and its longest frame, in ms.
    first_ms: Option<f32>,
    worst_ms: Option<f32>,
    /// Its longest frame of Project Night Sky's own work, less its waits on DWM (which
    /// pauses for tens of ms as a window changes size or state).
    own_ms: Option<f32>,
    /// Windows hidden while their picture moves, now.
    hidden: usize,
    /// The process that shows them again if Project Night Sky stops is running.
    guard: bool,
    shifts: u64,
    last_shift: Option<shifting::Done>,
    /// The last flight: its frames, the worst one's parts, frames skipped,
    /// and where it landed against where it was going.
    last_flight: Option<Value>,
    /// How many times the snap outline came up, and where it shows now.
    outlines: u64,
    outline: Option<Rect>,
    /// The last snap of a window let go of.
    last_snap: Option<Value>,
}

impl Status {
    pub fn json(&self) -> Value {
        let name = |e: Option<Effect>| match e {
            Some(Effect::Genie) => "genie",
            Some(Effect::Scale) => "scale",
            Some(Effect::Dissolve) => "dissolve",
            Some(Effect::Fade) => "fade",
            Some(Effect::Swell) => "swell",
            Some(Effect::Shatter) => "shatter",
            Some(Effect::Tv) => "tv",
            Some(Effect::Random) => "random",
            None => "off",
        };
        let mut held_by = Vec::new();
        if self.held.animations {
            held_by.push(format!("Windhawk {WINDOWS_ANIMATIONS}"));
        }
        if self.held.slick {
            held_by.push(format!("Windhawk {SLICK_ARRANGEMENT}"));
        }
        if self.calm {
            held_by.push("calm motion".into());
        }
        json!({
            "minimize": name(self.on.minimize),
            "close": name(self.on.close),
            "glide": self.on.glide,
            "snap": self.on.snap,
            "morph": if self.on.morph { "morph" } else { "off" },
            "open": if self.on.open { "rise" } else { "off" },
            "switch": if self.on.arrive { "arrive" } else { "off" },
            "held_by": held_by,
            "ready": self.ready,
            "flights": self.flights,
            "first_frame_ms": self.first_ms,
            "worst_frame_ms": self.worst_ms,
            "worst_own_frame_ms": self.own_ms,
            "hidden": self.hidden,
            "guard": self.guard,
            "shifts": self.shifts,
            "last_shift": self.last_shift.as_ref().map(shifting::Done::json),
            "last_flight": self.last_flight,
            "outlines": self.outlines,
            "outline": self.outline.map(|r| [r.left, r.top, r.right, r.bottom]),
            "last_snap": self.last_snap,
        })
    }
}

/// What the fly thread takes over when it's asked, for asks from any thread.
static TAKES: AtomicU8 = AtomicU8::new(0);
const TAKES_MINIMIZE: u8 = 1;
const TAKES_CLOSE: u8 = 2;
const TAKES_PLACE: u8 = 4;
const TAKES_MORPH: u8 = 8;
const TAKES_ARRIVE: u8 = 16;
/// Not an ask: windows opening are heard, so a launch is worth telling.
const TAKES_OPEN: u8 = 32;

/// What the fly thread is sent.
enum Order {
    Settings(Settings),
    /// Project Night Sky minimizes this window (asked then): it flies into its icon.
    Minimize(isize, Instant),
    /// Project Night Sky brings this minimized window back: it flies out of its icon
    /// and comes up as it lands.
    Restore(isize, Instant),
    /// Project Night Sky is about to close this window: its picture is wanted first, and
    /// the sender is told when it's in.
    Close(isize, Arc<Reply>),
    /// A close heard before it happens (an X button, a menu, Alt+F4,
    /// Ctrl+W), or Alt.
    Caught(wm::Caught),
    /// Project Night Sky moves and sizes this window (the whole window, as
    /// `SetWindowPos` takes it): it glides there.
    Place(isize, Rect),
    /// Project Night Sky changes this window's size (asked then): its picture morphs
    /// while it changes hidden.
    Morph(isize, wm::Change, Instant),
    /// Project Night Sky brings this window (not minimized) to the front: it arrives.
    Arrive(isize, Instant),
    /// A window dragged with Win held: from here, or let go of (put back,
    /// if false) now.
    Dragged(nightsky_win::win_drag::Told, Instant),
    /// The dock started the app on this icon (its key, and its program's
    /// path when known): its first window comes out of the icon.
    Launched(String, Option<String>, Instant),
    /// For checks: this window was dragged along these places (ms since
    /// the first, left, top, as heard while it moved; it's at the last now)
    /// and let go of now, with Alt held or not. The same release as a real
    /// drag's, with no input.
    #[cfg(test)]
    Released(isize, Vec<(f32, f32, f32)>, bool),
}

/// A handle to the fly thread.
#[derive(Clone)]
pub struct Fly {
    orders: Sender<Order>,
    thread: Arc<AtomicU32>,
    status: Arc<Mutex<Status>>,
}

impl Fly {
    pub fn start(settings: Settings, island: Island) -> Self {
        Self::start_with(settings, Box::new(move |show| island.show(Show::Dock(show))))
    }

    /// Started, with `hit` told of each window flying to or from a dock
    /// (`DockShow::Lift`) and of each that lands in its icon (`DockShow::Hit`).
    fn start_with(settings: Settings, hit: Hit) -> Self {
        let (orders, heard) = channel();
        let thread = Arc::new(AtomicU32::new(0));
        let status = Arc::new(Mutex::new(Status::default()));
        let fly = Self { orders, thread: thread.clone(), status: status.clone() };
        let (ready, started) = channel();
        let again = fly.orders.clone();
        let spawned = std::thread::Builder::new().name("nightsky-fly".into()).spawn(move || run(heard, again, settings, hit, status, thread, ready));
        if spawned.is_ok() {
            let _ = started.recv_timeout(Duration::from_secs(2));
        }
        // Window code anywhere in Project Night Sky asks here first.
        let taker = fly.clone();
        wm::set_sink(Some(Box::new(move |ask| taker.take(ask))));
        fly
    }

    /// An ask from window code on any thread: taken when its effect is on,
    /// and then done by the fly thread, flight or not.
    fn take(&self, ask: wm::Ask) -> bool {
        let takes = TAKES.load(Ordering::Acquire);
        let order = match ask {
            wm::Ask::Minimize(hwnd) if takes & TAKES_MINIMIZE != 0 => Order::Minimize(hwnd, Instant::now()),
            wm::Ask::Restore(hwnd) if takes & TAKES_MINIMIZE != 0 => Order::Restore(hwnd, Instant::now()),
            wm::Ask::Place(hwnd, to) if takes & (TAKES_PLACE | TAKES_MORPH) != 0 => Order::Place(hwnd, to),
            wm::Ask::Morph(hwnd, change) if takes & TAKES_MORPH != 0 => Order::Morph(hwnd, change, Instant::now()),
            wm::Ask::Arrive(hwnd) if takes & TAKES_ARRIVE != 0 => Order::Arrive(hwnd, Instant::now()),
            wm::Ask::Close(hwnd) if takes & TAKES_CLOSE != 0 => {
                // The close waits for the picture, 60 ms at most.
                let Some(reply) = Reply::new() else { return false };
                if self.orders.send(Order::Close(hwnd, reply.clone())).is_err() {
                    return false;
                }
                wake(self.thread.load(Ordering::Acquire));
                return reply.wait(CLOSE_WAIT);
            }
            _ => return false,
        };
        if self.orders.send(order).is_err() {
            return false;
        }
        wake(self.thread.load(Ordering::Acquire));
        true
    }

    fn send(&self, order: Order) {
        if self.orders.send(order).is_ok() {
            wake(self.thread.load(Ordering::Acquire));
        }
    }

    /// For checks: `hwnd` let go of after a drag along `samples` (ms since
    /// the first, left, top), with Alt held or not.
    #[cfg(test)]
    pub fn released(&self, hwnd: isize, samples: Vec<(f32, f32, f32)>, alt: bool) {
        self.send(Order::Released(hwnd, samples, alt));
    }

    /// The dock started the app on icon `key` (`program`: its path, when
    /// known): its first window opens out of the icon.
    pub fn launched(&self, key: String, program: Option<String>) {
        if TAKES.load(Ordering::Acquire) & TAKES_OPEN != 0 {
            self.send(Order::Launched(key, program.map(|p| p.to_lowercase()), Instant::now()));
        }
    }

    /// What tells window motion of windows dragged with Win held: they snap
    /// and glide as any others do.
    pub fn drags(&self) -> Arc<dyn Fn(nightsky_win::win_drag::Told) + Send + Sync> {
        let (orders, thread) = (Mutex::new(self.orders.clone()), self.thread.clone());
        Arc::new(move |told| {
            let _ = orders.lock().unwrap_or_else(|p| p.into_inner()).send(Order::Dragged(told, Instant::now()));
            wake(thread.load(Ordering::Acquire));
        })
    }

    /// New settings (a reload).
    pub fn update(&self, settings: Settings) {
        self.send(Order::Settings(settings));
    }

    /// What `nightsky status` says of it.
    pub fn status_json(&self) -> Value {
        self.status.lock().map(|s| s.json()).unwrap_or(Value::Null)
    }
}

/// Tells a close waiting on its window's picture that it's in, to the
/// millisecond: Windows' ordinary waits end on its 15.6 ms tick, so this
/// waits with a high-resolution timer.
pub(super) struct Reply(isize);

impl Reply {
    fn new() -> Option<Arc<Self>> {
        use windows::Win32::System::Threading::CreateEventW;
        // SAFETY: an unnamed event, owned here and closed on drop.
        let event = unsafe { CreateEventW(None, true, false, None) }.ok()?;
        Some(Arc::new(Self(event.0 as isize)))
    }

    fn set(&self) {
        // SAFETY: our own event, alive while this is.
        let _ = unsafe { windows::Win32::System::Threading::SetEvent(windows::Win32::Foundation::HANDLE(self.0 as *mut _)) };
    }

    /// Waits for it to be set, `limit` at most; true if it was.
    fn wait(&self, limit: Duration) -> bool {
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::Threading::{CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer, TIMER_ALL_ACCESS, WaitForMultipleObjects, WaitForSingleObject};
        let event = HANDLE(self.0 as *mut _);
        // SAFETY: our own event and a timer made, waited on and closed here.
        unsafe {
            let Ok(timer) = CreateWaitableTimerExW(None, windows::core::PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0) else {
                return WaitForSingleObject(event, limit.as_millis() as u32) == WAIT_OBJECT_0;
            };
            // Relative, in 100 ns.
            let due = -(limit.as_nanos() as i64 / 100);
            let set = SetWaitableTimer(timer, &due, 0, None, None, false).is_ok();
            let done = WaitForMultipleObjects(&[event, timer], false, if set { INFINITE } else { limit.as_millis() as u32 }) == WAIT_OBJECT_0;
            let _ = CloseHandle(timer);
            done
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        // SAFETY: our own event, closed once.
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(windows::Win32::Foundation::HANDLE(self.0 as *mut _)) };
    }
}

fn wake(thread: u32) {
    if thread != 0 {
        // SAFETY: a message to the fly thread's own queue.
        let _ = unsafe { PostThreadMessageW(thread, WM_FLY, WPARAM(0), LPARAM(0)) };
    }
}

/// How long after the graphics card couldn't be had it's asked for again.
const GPU_AGAIN: Duration = Duration::from_secs(30);

/// The fly thread's own state.
struct State {
    settings: Settings,
    held: Held,
    on: On,
    gpu: Option<Gpu>,
    /// When the graphics card last couldn't be had, to ask again a while after.
    no_gpu: Option<Instant>,
    grabber: Option<Grabber>,
    grabs: (Sender<Grab>, Receiver<Grab>),
    /// Stand-ins being captured, by the grab's number.
    stand_ins: HashMap<u64, (isize, StandIn)>,
    next_grab: u64,
    flights: Vec<Flying>,
    flown: u64,
    /// The last flight's first frame and longest frame, in ms.
    timings: (Option<f32>, Option<f32>),
    last_flight: Option<Value>,
    /// Windows Project Night Sky minimized itself, and when: their own minimize
    /// notice is no news.
    minimizing: HashMap<isize, Instant>,
    hit: Hit,
    /// Its own queue, for the close catches to send to.
    orders: Sender<Order>,
    /// What's heard before it happens: X buttons and Alt+F4, and presses
    /// and keys that change a window's size.
    catching: wm::Catching,
    /// Hides windows while their pictures move, and writes them down for
    /// the guard. Made while anything that hides is on.
    hider: Option<nightsky_win::hide::Hider>,
    /// The process that shows them again if this one dies.
    guard: Option<std::process::Child>,
    /// Morphs, openings and arrivals.
    sh: shifting::Shifting,
    /// Closes heard before they happen, each with its window's picture.
    closing: Vec<Closing>,
    /// Windows gliding on their own.
    glides: Vec<glide::Glide>,
    /// The window being dragged, while it is.
    drag: Option<Drag>,
    /// Where a dragged window would snap, drawn while it's dragged.
    outline: Option<arrange::Outline>,
    last_snap: Option<Value>,
    /// How many windows let go of have snapped.
    snaps: u64,
    status: Arc<Mutex<Status>>,
    thread: u32,
}

/// A window being dragged: where it started, and where it was as it went
/// (ms since the start, left, top), heard while it moves.
struct Drag {
    hwnd: isize,
    /// Where you saw it at the start.
    start_seen: Rect,
    /// The edges it may snap to on its screen (that screen), once wanted.
    edges: Option<(isize, wm::Edges)>,
    since: Instant,
    samples: Vec<(f32, f32, f32)>,
    /// Dragged with Win held: Windows' own snapping isn't there for it.
    ours: bool,
    /// Its moves, heard (none for a check's drag, told its moves).
    _moving: Option<wm::Hooks>,
}

impl Drag {
    fn of(hwnd: isize, at: Instant) -> Option<Self> {
        use windows::Win32::UI::WindowsAndMessaging::IsZoomed;
        // SAFETY: a plain query.
        if unsafe { IsZoomed(windows::Win32::Foundation::HWND(hwnd as *mut _)) }.as_bool() {
            return None;
        }
        let start = wm::outer(hwnd)?;
        let start_seen = wm::visible(hwnd)?;
        Some(Self { hwnd, start_seen, edges: None, since: at, samples: vec![(0.0, start.left as f32, start.top as f32)], ours: false, _moving: Some(wm::watch_moving(wm::process_of(hwnd), false)) })
    }

    fn heard(&mut self, at: Instant) {
        if let Some(r) = wm::outer(self.hwnd) {
            self.samples.push((at.saturating_duration_since(self.since).as_secs_f32() * 1000.0, r.left as f32, r.top as f32));
        }
    }
}

/// Told of a window flying to or from a dock, and landing in its icon.
type Hit = Box<dyn Fn(DockShow) + Send>;

/// A flight, and what happens as it lands.
struct Flying {
    flight: Flight,
    then: Then,
    /// Landed, and held on its last frame until the window shows, or this.
    held_until: Option<Instant>,
}

enum Then {
    /// Into its app's icon (none: there's none) on the dock of this screen.
    Docked(Option<String>, isize),
    /// The window comes up as it lands.
    Restore,
    /// The window, back already (its app brought it back) and hidden while
    /// it flew, shows again as it lands.
    Reveal(Option<nightsky_win::hide::Hidden>),
    /// A closed window's picture, gone.
    Gone,
}

/// A close heard before it happens: the window's picture, taken now, plays
/// if the window then goes.
struct Closing {
    hwnd: isize,
    /// Where it was as you saw it, and that part of its picture.
    at: Rect,
    part: RECT,
    scale: f32,
    screen: Rect,
    since: Instant,
    /// A close was asked for (not just Alt down): its process's hides and
    /// ends are heard, and it plays if this window goes.
    heard: Option<wm::Hooks>,
    grab: Option<u64>,
    picture: Option<gpu::Picture>,
    /// It went, before its picture came.
    went: Option<Instant>,
    /// Project Night Sky's own close, waiting for the picture.
    reply: Option<Arc<Reply>>,
}

/// Where a window that may close is as you see it, its screen, and that
/// part of its picture. None for one that fills its screen, which just goes.
fn place_of(hwnd: isize) -> Option<(Rect, Rect, RECT)> {
    let ((_, screen, _), at, outer) = (wm::screen_of(hwnd)?, wm::visible(hwnd)?, wm::outer(hwnd)?);
    (!wm::full_screen(hwnd, at, screen)).then(|| (at, screen, RECT { left: at.left - outer.left, top: at.top - outer.top, right: at.right - outer.left, bottom: at.bottom - outer.top }))
}

impl Closing {
    /// Its picture is in, or never will be: a close waiting on it goes ahead.
    fn answer(&mut self) {
        if let Some(reply) = self.reply.take() {
            reply.set();
        }
    }

    /// Whether a close asked for now needs a new picture: one was asked for
    /// before, long enough ago for the window to look different.
    fn again(&self, now: Instant) -> bool {
        self.heard.is_some() && self.went.is_none() && self.grab.is_none() && now.saturating_duration_since(self.since) > ASKED_AGAIN
    }

    /// Whether it's done with: its close cancelled, F4 never came, or it
    /// went and its picture never did.
    fn stale(&self, now: Instant) -> bool {
        let age = now.saturating_duration_since(self.since);
        match (&self.heard, self.went) {
            (_, Some(went)) => now.saturating_duration_since(went) > LATE_PICTURE,
            (Some(_), None) => age > CLOSE_GOES,
            (None, None) => age > ALT_KEEP,
        }
    }

    /// When it goes stale.
    fn stale_at(&self) -> Instant {
        match (&self.heard, self.went) {
            (_, Some(went)) => went + LATE_PICTURE,
            (Some(_), None) => self.since + CLOSE_GOES,
            (None, None) => self.since + ALT_KEEP,
        }
    }
}

/// How long Project Night Sky's own close waits for the window's picture, at most. It
/// goes ahead the moment the picture is in, 15 to 25 ms as a rule, and a
/// frame or two later when the screen's timing falls badly: at 24 ms, one
/// close in three or four gave up just before and played nothing.
const CLOSE_WAIT: Duration = Duration::from_millis(60);
/// How long after a close is asked for the window may go and still play:
/// later, the close was cancelled (a "Save?" answered no).
const CLOSE_GOES: Duration = Duration::from_secs(2);
/// How long a picture taken as Alt went down waits for F4.
const ALT_KEEP: Duration = Duration::from_secs(5);
/// How long a window that went before its picture came waits for it.
const LATE_PICTURE: Duration = Duration::from_millis(100);
/// How old a close's picture may be when the close is asked for again.
const ASKED_AGAIN: Duration = Duration::from_millis(300);
/// How long a restored window's picture waits for the window, at most.
const HOLD: Duration = Duration::from_millis(250);
/// How long after Project Night Sky minimizes a window its own notice is still expected.
const EXPECT: Duration = Duration::from_secs(1);

/// What `nightsky status` says of a flight that has landed: its frames, the
/// worst one and its parts, frames skipped, and, for the shapes that go into
/// an icon or come out of it, where the last frame was against where it
/// was going (screen pixels).
fn landing(f: &Flight) -> Value {
    let target = if f.way == Way::Out { f.to } else { f.from };
    let rect = |r: Rect| [r.left, r.top, r.right, r.bottom];
    json!({
        "effect": format!("{:?}", f.effect).to_lowercase(),
        "to": if f.way == Way::Out { "icon" } else { "window" },
        "frames": f.frames,
        "worst_frame_ms": f.worst_ms,
        "worst_own_frame_ms": f.worst_own_ms,
        "worst_parts_ms": { "draw": f.worst_parts[0], "present": f.worst_parts[1], "thumbnail": f.worst_parts[2] },
        "skipped": f.overlay.skipped.get(),
        "target": rect(target),
        "last_quad": f.last,
        "off_px": f.last.map(|q| shifting::off(q, target)),
    })
}

impl State {
    fn new(settings: Settings, hit: Hit, orders: Sender<Order>, status: Arc<Mutex<Status>>, thread: u32) -> Self {
        let mut state = Self {
            settings,
            held: Held::now(),
            on: On::default(),
            gpu: None,
            no_gpu: None,
            grabber: None,
            grabs: channel(),
            stand_ins: HashMap::new(),
            next_grab: 1,
            flights: Vec::new(),
            flown: 0,
            timings: (None, None),
            last_flight: None,
            minimizing: HashMap::new(),
            hit,
            orders,
            catching: wm::Catching::default(),
            hider: None,
            guard: None,
            sh: shifting::Shifting::default(),
            closing: Vec::new(),
            glides: Vec::new(),
            drag: None,
            outline: None,
            last_snap: None,
            snaps: 0,
            status,
            thread,
        };
        state.settle();
        state
    }

    /// Works out what's on after a change, and readies the graphics card
    /// for it (or lets it go).
    fn settle(&mut self) {
        motion::set_feel(self.settings.motion, self.settings.calm);
        self.on = on(&self.settings, self.held);
        let hides = self.on.morph || self.on.open || self.on.arrive;
        let wants_gpu = self.on.minimize.is_some() || self.on.close.is_some() || hides;
        if wants_gpu && self.gpu.is_none() {
            match Gpu::new() {
                Ok(gpu) => {
                    let (done, thread) = (self.grabs.0.clone(), self.thread);
                    let grabber = Grabber::start(&gpu.capture, done, move || wake(thread));
                    // Windows' capture is slow the first time, by some 20 ms:
                    // a grab of nothing now, so a close's picture is in
                    // before the close goes ahead.
                    if let Some(blank) = StandIn::blank() {
                        grabber.ask(self.next_grab, &blank);
                        self.stand_ins.insert(self.next_grab, (0, blank));
                        self.next_grab += 1;
                    }
                    self.grabber = Some(grabber);
                    self.gpu = Some(gpu);
                    self.no_gpu = None;
                }
                Err(e) => {
                    if self.no_gpu.replace(Instant::now()).is_none() {
                        crate::log::warn(format!("window effects: no graphics device: {e}"));
                    }
                }
            }
        } else if !wants_gpu && self.flights.is_empty() && self.sh.idle() {
            self.grabber = None;
            self.gpu = None;
        }
        let ready = self.gpu.is_some();
        self.settle_hider(hides && ready);
        let hiding = self.hider.as_ref().is_some_and(nightsky_win::hide::Hider::ready);
        let minimize = self.on.minimize.is_some() && ready;
        let close = self.on.close.is_some() && ready;
        let morph = self.on.morph && hiding;
        let arrive = self.on.arrive && hiding;
        let open = self.on.open && hiding;
        let place = if self.on.glide { TAKES_PLACE } else { 0 };
        let flag = |on: bool, bit: u8| if on { bit } else { 0 };
        TAKES.store(flag(minimize, TAKES_MINIMIZE) | flag(close, TAKES_CLOSE) | place | flag(morph, TAKES_MORPH) | flag(arrive, TAKES_ARRIVE) | flag(open, TAKES_OPEN), Ordering::Release);
        docks::want(minimize || open);
        let catching = wm::Catching { closes: close, changes: morph };
        if catching != self.catching {
            self.catching = catching;
            if catching.closes || catching.changes {
                let (orders, thread) = (self.orders.clone(), self.thread);
                wm::catch(
                    Some(Box::new(move |caught| {
                        if orders.send(Order::Caught(caught)).is_ok() {
                            wake(thread);
                        }
                    })),
                    catching,
                );
            } else {
                wm::catch(None, catching);
            }
            if !close {
                self.closing.clear();
            }
        }
        self.sh.listen(morph, open);
        self.publish();
    }

    /// Makes the hider (and starts its guard) while anything hides, and
    /// lets them go when nothing does and nothing is hidden.
    fn settle_hider(&mut self, wanted: bool) {
        if wanted && self.hider.is_none() {
            let (path, name) = shifting::table();
            let hider = nightsky_win::hide::Hider::new(&path, &name);
            // What a run before this one left hidden (it died, and so did
            // its guard) shows again first.
            let swept = hider.sweep();
            if swept > 0 {
                crate::log::warn(format!("window effects: {swept} window(s) an earlier run hid were shown again"));
            }
            if !hider.ready() {
                crate::log::warn("window effects: no table for hidden windows, so nothing morphs, opens or arrives");
            }
            self.hider = Some(hider);
            self.guard = shifting::start_guard();
        } else if !wanted && self.hider.is_some() && self.sh.idle() {
            if let Some(hider) = &self.hider {
                hider.sweep();
            }
            self.hider = None;
            if let Some(mut guard) = self.guard.take() {
                let _ = guard.kill();
                let _ = guard.wait();
            }
        }
    }

    fn publish(&self) {
        if let Ok(mut status) = self.status.lock() {
            *status = Status {
                on: self.on,
                held: self.held,
                calm: self.settings.calm,
                ready: self.gpu.is_some(),
                flights: self.flown,
                first_ms: self.timings.0,
                worst_ms: self.timings.1,
                own_ms: self.last_flight.as_ref().and_then(|l| l["worst_own_frame_ms"].as_f64()).map(|v| v as f32),
                hidden: self.hider.as_ref().and_then(|h| h.table()).map_or(0, |t| t.hidden()),
                guard: self.guard.is_some(),
                shifts: self.sh.count,
                last_shift: self.sh.done.clone(),
                last_flight: self.last_flight.clone(),
                outlines: self.outline.as_ref().map_or(0, |o| o.shown),
                outline: self.outline.as_ref().and_then(|o| o.at),
                last_snap: self.last_snap.clone(),
            };
        }
    }

    /// The graphics card was reset, or couldn't be had a while ago: it's made
    /// again before the next window moves. Never mid-flight.
    fn renew(&mut self) {
        let lost = self.gpu.as_ref().is_some_and(Gpu::lost);
        let again = self.gpu.is_none() && self.no_gpu.is_some_and(|at| at.elapsed() > GPU_AGAIN);
        if !(lost || again) || !self.flights.is_empty() || !self.sh.idle() {
            return;
        }
        if lost {
            crate::log::info("window effects: the graphics card was reset; made again");
            for c in &mut self.closing {
                c.answer();
            }
            self.closing.clear();
            self.stand_ins.clear();
            self.outline = None;
            self.grabber = None;
            self.gpu = None;
        }
        self.settle();
    }

    fn order(&mut self, order: Order) {
        self.renew();
        match order {
            Order::Settings(settings) => {
                if settings != self.settings {
                    self.settings = settings;
                    self.settle();
                }
            }
            Order::Minimize(hwnd, asked) => self.minimize(hwnd, asked, true),
            Order::Restore(hwnd, asked) => self.restore(hwnd, asked),
            Order::Close(hwnd, reply) => self.catch_close(hwnd, true, Some(reply)),
            Order::Place(hwnd, to) => self.place(hwnd, to),
            Order::Morph(hwnd, change, asked) => self.morph_ours(hwnd, change, asked),
            Order::Arrive(hwnd, asked) => self.arrive(hwnd, asked),
            Order::Dragged(nightsky_win::win_drag::Told::Began(hwnd), at) => {
                self.event(Event { what: Happened::MoveSizeStart, hwnd, at });
                // Windows doesn't snap this one to the screen's edges, so
                // it's followed whatever else is on.
                if self.drag.is_none() && may_fly(hwnd) {
                    self.drag = Drag::of(hwnd, at);
                }
                if let Some(d) = self.drag.as_mut() {
                    d.ours = true;
                }
            }
            Order::Dragged(nightsky_win::win_drag::Told::Ended(hwnd, kept), at) => {
                if !kept {
                    self.drag = None;
                    self.hide_outline();
                }
                self.event(Event { what: Happened::MoveSizeEnd, hwnd, at });
            }
            Order::Launched(key, program, at) => self.sh.launched(key, program, at),
            Order::Caught(wm::Caught::Press(hwnd, _) | wm::Caught::MaxHover(hwnd) | wm::Caught::WinDown(hwnd)) => self.pre_grab(hwnd, false),
            Order::Caught(wm::Caught::CloseButton(hwnd) | wm::Caught::CloseKeys(hwnd) | wm::Caught::AltF4(hwnd)) => self.catch_close(hwnd, true, None),
            // Alt alone: the window in front may be closed with F4 a moment
            // later, too soon after for a picture, so it's taken now.
            Order::Caught(wm::Caught::AltDown(hwnd)) => self.catch_close(hwnd, false, None),
            Order::Caught(wm::Caught::AltUp) => self.closing.retain(|c| c.heard.is_some()),
            #[cfg(test)]
            Order::Released(hwnd, samples, alt) => {
                let (Some(outer), Some(&(last, _, _)), Some(&(_, x, y))) = (wm::outer(hwnd), samples.last(), samples.first()) else { return };
                let now = Instant::now();
                let since = now.checked_sub(std::time::Duration::from_secs_f32(last / 1000.0)).unwrap_or(now);
                let start = outer.moved(x as i32 - outer.left, y as i32 - outer.top);
                let start_seen = wm::visible(hwnd).unwrap_or(outer).moved(start.left - outer.left, start.top - outer.top);
                self.released(Drag { hwnd, start_seen, edges: None, since, samples, ours: false, _moving: None }, now, alt, None);
            }
        }
    }

    /// A close of `hwnd` is coming (`asked`), or may (Alt went down): its
    /// picture is taken now, and its process's hides and ends are heard.
    fn catch_close(&mut self, hwnd: isize, asked: bool, reply: Option<Arc<Reply>>) {
        use windows::Win32::UI::WindowsAndMessaging::IsIconic;
        if let Some(i) = self.closing.iter().position(|c| c.hwnd == hwnd) {
            // Asked again a while after (a "Save?" in between, another tab
            // closed): a new picture, and the old one until it's in.
            if asked && reply.is_none() && self.closing[i].again(Instant::now()) {
                if let Some((at, _, part)) = place_of(hwnd) {
                    let moved = self.closing[i].at != at;
                    let grab = self.grab(hwnd, part);
                    let c = &mut self.closing[i];
                    if moved {
                        c.picture = None;
                    }
                    (c.at, c.part, c.grab, c.since) = (at, part, grab, Instant::now());
                }
                return;
            }
            let c = &mut self.closing[i];
            if asked && c.heard.is_none() {
                c.heard = Some(wm::watch_closing(wm::process_of(hwnd), false));
                c.since = Instant::now();
            }
            c.reply = reply.or(c.reply.take());
            if c.picture.is_some() || c.grab.is_none() {
                c.answer();
            }
            return;
        }
        let answer = |reply: Option<Arc<Reply>>| {
            if let Some(reply) = reply {
                reply.set();
            }
        };
        // SAFETY: a plain query.
        let minimized = unsafe { IsIconic(windows::Win32::Foundation::HWND(hwnd as *mut _)) }.as_bool();
        if self.on.close.is_none() || minimized || !may_fly(hwnd) {
            return answer(reply);
        }
        let Some((at, screen, part)) = place_of(hwnd) else { return answer(reply) };
        let Some(grab) = self.grab(hwnd, part) else { return answer(reply) };
        let heard = asked.then(|| wm::watch_closing(wm::process_of(hwnd), false));
        self.closing.push(Closing { hwnd, at, part, scale: wm::scale_of(hwnd), screen, since: Instant::now(), heard, grab: Some(grab), picture: None, went: None, reply });
    }

    /// A window whose close was heard went: its picture plays where it was.
    fn closed(&mut self, mut c: Closing) {
        let (Some(effect), Some(picture)) = (self.on.close.map(|e| e.picked(&flight::CLOSES)), c.picture.take()) else { return };
        let Some(gpu) = self.gpu.as_ref() else { return };
        let Some(mut flight) = Flight::new(gpu, c.hwnd, effect, Way::Out, c.at, c.at, c.part, self.settings.close_ms, c.scale, c.screen, self.settings.dust) else { return };
        flight.with_picture(picture);
        flight.start(gpu);
        self.timings = (Some(c.went.unwrap_or(c.since).elapsed().as_secs_f32() * 1000.0), None);
        self.last_flight = None;
        self.flights.push(Flying { flight, then: Then::Gone, held_until: None });
        self.flown += 1;
        self.publish();
    }

    /// `hwnd` minimizes into its icon: asked by Project Night Sky (`ours`, the window
    /// still showing: the picture covers it before it goes), or the window
    /// went by itself (its own button, Win+Down) and its last picture flies.
    fn minimize(&mut self, hwnd: isize, asked: Instant, ours: bool) {
        self.flights.retain(|f| f.flight.hwnd != hwnd);
        // Many at once (Show desktop, Win+M): the first few fly, the rest go
        // at once.
        let crowded = !ours && !self.sh.group_room(asked);
        let flying = match self.on.minimize {
            Some(effect) if may_fly(hwnd) && !crowded => self.launch(hwnd, effect, Way::Out, ours),
            _ => None,
        };
        let Some(mut flying) = flying else {
            if ours {
                nightsky_win::window::minimize_now(hwnd);
            }
            return;
        };
        if let Some(gpu) = &self.gpu {
            flying.flight.start(gpu);
        }
        // SAFETY: waits for DWM to put the frame up.
        let _ = unsafe { windows::Win32::Graphics::Dwm::DwmFlush() };
        self.timings = (Some(asked.elapsed().as_secs_f32() * 1000.0), None);
        self.last_flight = None;
        if ours {
            // Up over the window: now it can go.
            self.minimizing.insert(hwnd, Instant::now());
            nightsky_win::window::minimize_now(hwnd);
        }
        self.flights.push(flying);
        self.flown += 1;
        self.publish();
    }

    /// Project Night Sky brings `hwnd` back from minimized: its picture rises out of
    /// its icon, and the window comes up as it lands.
    fn restore(&mut self, hwnd: isize, asked: Instant) {
        self.flights.retain(|f| f.flight.hwnd != hwnd);
        // Its notice of coming back is no news.
        self.sh.restoring.insert(hwnd, asked);
        let flying = match self.on.minimize {
            Some(effect) if may_fly(hwnd) => self.launch(hwnd, effect, Way::In, false),
            _ => None,
        };
        let Some(mut flying) = flying else {
            nightsky_win::focus::bring_forward_now(hwnd);
            return;
        };
        if let Some(gpu) = &self.gpu {
            flying.flight.start(gpu);
        }
        // SAFETY: waits for DWM to put the frame up.
        let _ = unsafe { windows::Win32::Graphics::Dwm::DwmFlush() };
        self.timings = (Some(asked.elapsed().as_secs_f32() * 1000.0), None);
        self.last_flight = None;
        self.flights.push(flying);
        self.flown += 1;
        self.publish();
    }

    /// A flight of `hwnd` between where it is (or was) and its icon, ready
    /// to start: none when it can't be shown at once, or the window has its
    /// screen to itself (a game, full screen). Its dock comes up for it if
    /// it was away. With no icon for it, it scales into the middle of the
    /// dock; on a screen with no dock, into the bottom middle.
    fn launch(&mut self, hwnd: isize, effect: Effect, way: Way, showing: bool) -> Option<Flying> {
        let effect = effect.picked(&flight::MINIMIZES);
        let (monitor, screen, work) = wm::screen_of(hwnd)?;
        let (from, part) = if showing {
            let (seen, outer) = (wm::visible(hwnd)?, wm::outer(hwnd)?);
            (seen, RECT { left: seen.left - outer.left, top: seen.top - outer.top, right: seen.right - outer.left, bottom: seen.bottom - outer.top })
        } else {
            wm::minimized_place(hwnd)?
        };
        if wm::full_screen(hwnd, from, screen) {
            return None;
        }
        let scale = wm::scale_of(hwnd);
        let (key, to, effect, docked) = match docks::icon_for(hwnd, monitor) {
            Some((Some(key), at)) => (Some(key), at, effect, true),
            Some((None, middle)) => (None, middle, Effect::Scale, true),
            None => (None, docks::no_icon(work, scale), Effect::Scale, false),
        };
        let flight = Flight::new(self.gpu.as_ref()?, hwnd, effect, way, from, to, part, self.settings.minimize_ms, scale, screen, self.settings.dust)?;
        // No thumbnail: nothing could show at once, so nothing flies.
        if !flight.can_show() {
            return None;
        }
        if effect == Effect::Genie {
            self.grab(hwnd, part);
        }
        if docked {
            (self.hit)(DockShow::Lift(monitor, Duration::from_secs_f32(self.settings.minimize_ms / 1000.0)));
        }
        let then = match way {
            Way::Out => Then::Docked(key, monitor),
            Way::In => Then::Restore,
        };
        Some(Flying { flight, then, held_until: None })
    }

    /// Windhawk's mods changed.
    fn windhawk_changed(&mut self) {
        let held = Held::now();
        if held != self.held {
            self.held = held;
            self.settle();
        }
    }

    fn event(&mut self, event: Event) {
        self.renew();
        let now = Instant::now();
        self.minimizing.retain(|_, at| now.duration_since(*at) < EXPECT);
        match event.what {
            Happened::MinimizeStart => {
                // Project Night Sky's own minimize is already flying.
                if self.minimizing.remove(&event.hwnd).is_none() {
                    self.minimize(event.hwnd, event.at, false);
                }
            }
            Happened::Hide | Happened::Destroy => {
                let Some(i) = self.closing.iter().position(|c| c.hwnd == event.hwnd && c.heard.is_some() && c.went.is_none()) else { return };
                // Moved or resized since its picture was taken: the picture is
                // stale, so nothing plays.
                if event.what == Happened::Hide && wm::visible(event.hwnd).is_some_and(|r| r != self.closing[i].at) {
                    self.closing.remove(i);
                    return;
                }
                let mut c = self.closing.remove(i);
                c.went = Some(event.at);
                if c.picture.is_some() {
                    self.closed(c);
                } else {
                    // Its picture is on its way: it plays as it comes.
                    self.closing.push(c);
                }
            }
            Happened::MinimizeEnd => {
                // A restored window shows: its picture can go a frame later.
                let mut ours = self.sh.restoring.remove(&event.hwnd).is_some_and(|at| now.duration_since(at) < EXPECT);
                for f in &mut self.flights {
                    if f.flight.hwnd == event.hwnd && f.held_until.is_some() {
                        f.held_until = Some(now + Duration::from_millis(8));
                    }
                    ours |= f.flight.hwnd == event.hwnd;
                }
                self.sh.came_back(event.hwnd);
                if !ours {
                    self.restored_by_app(event.hwnd, event.at);
                }
            }
            Happened::MoveSizeStart => {
                // Grabbed again: it's yours.
                self.glides.retain(|g| g.hwnd != event.hwnd);
                self.drag = None;
                self.hide_outline();
                if (self.on.glide || self.on.snap) && may_fly(event.hwnd) {
                    self.drag = Drag::of(event.hwnd, event.at);
                }
                if self.on.morph {
                    self.sh.drag_started(event.hwnd);
                    self.pre_grab(event.hwnd, true);
                }
            }
            Happened::Moved => {
                if let Some(d) = self.drag.as_mut().filter(|d| d.hwnd == event.hwnd) {
                    d.heard(event.at);
                    self.preview();
                }
                if self.on.morph {
                    self.front_moved(event.hwnd, event.at);
                }
            }
            Happened::MoveSizeEnd => {
                if let Some(d) = self.drag.take_if(|d| d.hwnd == event.hwnd) {
                    self.hide_outline();
                    self.released(d, event.at, self.settings.snap_keys.held(), arrange::pointer());
                }
                self.sh.drag_ended(event.hwnd);
            }
            Happened::Foreground => {
                if self.on.morph {
                    self.sh.front(event.hwnd);
                }
            }
            Happened::Uncloaked => self.uncloaked(event.hwnd),
            Happened::Shown => {
                if self.on.open {
                    self.opened(event.hwnd, event.at);
                }
                // Some apps bring a window forward before it shows (File
                // Explorer does, 120 ms before): heard in front while it
                // couldn't be watched, it's the one in front only now.
                if self.on.morph && wm::foreground() == event.hwnd {
                    self.sh.front(event.hwnd);
                }
            }
        }
    }

    /// The feel glides take: the theme's, and Calm's none.
    fn glide_weight(&self) -> Weight {
        Weight::of(self.settings.motion, self.settings.calm)
    }

    /// The edges the dragged window may snap to on the screen it's on now,
    /// worked out once for that screen (nothing else moves while it's held).
    fn drag_edges(&mut self) -> Option<&wm::Edges> {
        let d = self.drag.as_mut()?;
        let (monitor, ..) = wm::screen_of(d.hwnd)?;
        if d.edges.as_ref().is_none_or(|(m, _)| *m != monitor) {
            d.edges = Some((monitor, snap_edges(d.hwnd)));
        }
        d.edges.as_ref().map(|(_, e)| e)
    }

    /// The window being dragged moved: the outline shows where it would
    /// snap if let go now, or goes. None while a key that stops snapping is
    /// held, or where Windows' own snapping takes it.
    fn preview(&mut self) {
        let Some((hwnd, start_seen, ours)) = self.drag.as_ref().map(|d| (d.hwnd, d.start_seen, d.ours)) else { return };
        let free = self.settings.snap_keys.held();
        let zone = if ours && !free { arrange::pointer().and_then(arrange::zone) } else { None };
        let wanted = self.on.snap && self.settings.snap_outline && !free && (ours || !arrange::pointer().is_some_and(wm::windows_snapping));
        let scale = wm::scale_of(hwnd);
        let reach = (self.settings.snap as f32 * scale).round() as i32;
        let sizing = self.settings.snap_resize;
        let was = self.outline.as_ref().and_then(|o| o.at);
        let to = match (wanted, wm::visible(hwnd)) {
            (true, Some(seen)) => match arrange::grip(start_seen, seen) {
                Some(arrange::Grip::Move) if zone.is_some() => zone.map(|z| z.1),
                Some(grip) => self.drag_edges().and_then(|edges| arrange::target(grip, seen, edges, reach, sizing)),
                None => None,
            },
            _ => None,
        };
        match to {
            Some(r) => {
                if self.outline.is_none() {
                    self.outline = arrange::Outline::new();
                }
                if let Some(o) = self.outline.as_mut() {
                    o.show(r, scale);
                }
            }
            None => self.hide_outline(),
        }
        if self.outline.as_ref().and_then(|o| o.at) != was {
            self.publish();
        }
    }

    fn hide_outline(&mut self) {
        if let Some(o) = self.outline.as_mut() {
            o.hide();
        }
    }

    /// A window was let go of after a drag: thrown on, snapped to an edge,
    /// or left where it is; one sized has the sides that were dragged
    /// snapped. Never while `keys` (that stop a snap) are held, and never
    /// where Windows' own snapping took it (the pointer, at `pointer`, on an
    /// edge of the screen, or its Snap bar showing; it maximized, or both
    /// sides of it moved).
    fn released(&mut self, mut d: Drag, at: Instant, keys: bool, pointer: Option<(i32, i32)>) {
        let Some(end) = wm::outer(d.hwnd) else { return };
        if wm::zoomed(d.hwnd) || !d.ours && pointer.is_some_and(wm::windows_snapping) {
            return;
        }
        let Some(seen) = wm::visible(d.hwnd) else { return };
        let Some(grip) = arrange::grip(d.start_seen, seen) else { return };
        if d.ours && grip == arrange::Grip::Move && !keys {
            if let Some((change, _)) = pointer.and_then(arrange::zone) {
                if self.on.morph {
                    self.morph_ours(d.hwnd, change, at);
                } else {
                    change.apply(d.hwnd);
                }
                return;
            }
        }
        let scale = wm::scale_of(d.hwnd);
        let snapping = self.on.snap && !keys;
        let reach = if snapping { (self.settings.snap as f32 * scale).round() as i32 } else { 0 };
        let hwnd = d.hwnd;
        let edges = match d.edges.take() {
            Some((_, e)) => e,
            None if snapping => snap_edges(hwnd),
            None => wm::Edges::default(),
        };
        let rect = |r: Rect| [r.left, r.top, r.right, r.bottom];
        if let arrange::Grip::Size(_) = grip {
            let Some(r) = arrange::target(grip, seen, &edges, reach, self.settings.snap_resize) else { return };
            let to = arrange::outer_for(end, seen, r);
            self.snaps += 1;
            self.last_snap = Some(json!({ "kind": "resize", "from": rect(seen), "to": rect(r), "n": self.snaps }));
            if self.on.morph {
                self.morph_ours(hwnd, wm::Change::Outer(to), at);
            } else {
                glide::Glide::new(hwnd, end, to, glide::Pace::Slide(self.settings.slowdown), at).land();
            }
            self.publish();
            return;
        }
        d.samples.push((at.saturating_duration_since(d.since).as_secs_f32() * 1000.0, end.left as f32, end.top as f32));
        let speed = glide::release_speed(&d.samples);
        let upright: Vec<wm::Line> = edges.upright.iter().map(|(_, l)| *l).collect();
        let level: Vec<wm::Line> = edges.level.iter().map(|(_, l)| *l).collect();
        let work = if edges.work.width() > 0 { edges.work } else { wm::screen_of(hwnd).map_or(seen, |(_, _, w)| w) };
        let feel = glide::Feel { glide: self.on.glide, friction: self.settings.slowdown, snap_thrown: self.settings.slide_snap };
        let Some((r, thrown)) = glide::landing(seen, speed, scale, feel, &upright, &level, work, reach) else { return };
        self.snaps += 1;
        self.last_snap = Some(json!({ "kind": if thrown { "thrown" } else { "move" }, "from": rect(seen), "to": rect(r), "n": self.snaps }));
        let to = end.moved(r.left - seen.left, r.top - seen.top);
        let pace = if thrown { glide::Pace::Slide(self.settings.slowdown) } else { glide::Pace::Move(Move::with(Class::Medium, Class::Medium.snap_ms(), self.glide_weight())) };
        self.glide(hwnd, end, to, pace);
        self.publish();
    }

    /// Project Night Sky moves and sizes `hwnd` to `to` (the whole window): it glides
    /// there, sized at once; with its size changing and morphs on, it
    /// morphs there instead.
    fn place(&mut self, hwnd: isize, to: Rect) {
        let Some(from) = wm::outer(hwnd) else { return };
        if self.on.morph && (from.width() != to.width() || from.height() != to.height()) {
            return self.morph_ours(hwnd, wm::Change::Outer(to), Instant::now());
        }
        let pace = glide::Pace::Move(Move::with(Class::Medium, Class::Medium.snap_ms(), self.glide_weight()));
        self.glide(hwnd, from, to, pace);
    }

    /// Glides `hwnd` from `from` to `to`; with glides off (or Calm), it's
    /// put there at once.
    fn glide(&mut self, hwnd: isize, from: Rect, to: Rect, pace: glide::Pace) {
        self.glides.retain(|g| g.hwnd != hwnd);
        let now = Instant::now();
        let mut g = glide::Glide::new(hwnd, from, to, pace, now);
        let at_once = !self.on.glide || !may_fly(hwnd) || matches!(pace, glide::Pace::Move(m) if m.ms <= 0.0);
        if at_once {
            g.land();
            return;
        }
        if g.step(now) {
            self.glides.push(g);
        }
    }

    /// Asks for a picture of `hwnd`'s `part` for its flight.
    fn grab(&mut self, hwnd: isize, part: RECT) -> Option<u64> {
        let grabber = self.grabber.as_ref()?;
        let stand_in = StandIn::of(hwnd, part)?;
        let id = self.next_grab;
        self.next_grab += 1;
        grabber.ask(id, &stand_in);
        self.stand_ins.insert(id, (hwnd, stand_in));
        Some(id)
    }

    /// A picture came (or didn't): the flight of that window takes it.
    fn grabbed(&mut self, grabbed: Grab) {
        let id = match &grabbed {
            Ok(g) => g.id,
            Err(id) => *id,
        };
        // A capture is let go of before its stand-in: closing one whose window
        // is already gone can hang the thread that closes it.
        let Some((hwnd, stand_in)) = self.stand_ins.remove(&id) else { return };
        if hwnd == 0 {
            drop(grabbed);
            drop(stand_in);
            return;
        }
        let shown = grabbed.as_ref().is_ok_and(|g| g.shown);
        let picture = match (grabbed, self.gpu.as_ref()) {
            (Ok(grabbed), Some(gpu)) => gpu.picture(&grabbed.texture, grabbed.size.0, grabbed.size.1).ok(),
            _ => None,
        };
        drop(stand_in);
        // A close's picture: the close waiting on it goes ahead, and a window
        // that already went plays.
        if let Some(i) = self.closing.iter().position(|c| c.grab == Some(id)) {
            let c = &mut self.closing[i];
            c.grab = None;
            // A picture taken once the window went has nothing on it: the one
            // before it, if there was one, is still good.
            if let Some(picture) = picture.filter(|_| shown) {
                c.picture = Some(picture);
            }
            c.answer();
            if c.picture.is_none() {
                self.closing.remove(i);
            } else if c.went.is_some() {
                let c = self.closing.remove(i);
                self.closed(c);
            }
            return;
        }
        // A picture taken before a change, or one a morph waits on.
        let Some(picture) = self.shift_grabbed(id, shown, picture) else { return };
        if let Some(f) = self.flights.iter_mut().find(|f| f.flight.hwnd == hwnd && !f.flight.has_picture() && f.flight.landed.is_none()) {
            f.flight.with_picture(picture);
        }
    }

    /// Something is moving: frames are wanted at the screen's rate.
    fn busy(&self) -> bool {
        !self.flights.is_empty() || !self.glides.is_empty() || !self.sh.shifts.is_empty() || self.outlined()
    }

    /// Whether the snap outline shows for a window being dragged: looked
    /// at again every frame, since what stops a snap (a key pressed,
    /// Windows' Snap bar coming down) comes without the window moving.
    fn outlined(&self) -> bool {
        self.drag.is_some() && self.outline.as_ref().is_some_and(|o| o.at.is_some())
    }

    /// One frame of everything moving; what lands, lands.
    fn tick(&mut self, now: Instant) {
        if self.outlined() {
            self.preview();
        }
        self.glides.retain_mut(|g| g.step(now));
        self.tick_shifts(now);
        let Some(gpu) = self.gpu.as_ref() else {
            self.flights.clear();
            return;
        };
        let mut worst = None;
        let mut last = None;
        let hider = &mut self.hider;
        self.flights.retain_mut(|f| {
            if let Some(until) = f.held_until {
                return now < until;
            }
            if f.flight.draw(gpu, now) {
                return true;
            }
            worst = Some(f.flight.worst_ms);
            last = Some(landing(&f.flight));
            match &mut f.then {
                Then::Docked(key, screen) => {
                    if let Some(key) = key {
                        (self.hit)(DockShow::Hit(key.clone(), *screen));
                    }
                    false
                }
                Then::Restore => {
                    // The window comes up under its picture, which stays
                    // until it shows.
                    nightsky_win::focus::bring_forward_now(f.flight.hwnd);
                    f.held_until = Some(now + HOLD);
                    true
                }
                Then::Reveal(hidden) => {
                    if let (Some(hidden), Some(hider)) = (hidden.take(), hider.as_mut()) {
                        let hold = shifting::hold_for(&hidden);
                        hider.reveal(hidden);
                        f.held_until = Some(now + hold);
                        return true;
                    }
                    false
                }
                Then::Gone => false,
            }
        });
        if worst.is_some() {
            self.timings.1 = worst;
            self.last_flight = last;
            self.publish();
        }
    }

    /// How long it may sleep with nothing to do (none: until woken). The
    /// card is put to rest here, once it's time.
    fn sleep(&self) -> Option<Duration> {
        let now = Instant::now();
        let closes = self.closing.iter().map(|c| c.stale_at().saturating_duration_since(now)).min();
        let rests = self.gpu.as_ref().and_then(|g| g.rest_due(now));
        [closes, self.sh.sleep(now), rests].into_iter().flatten().min()
    }

    /// Lets go of closes that are done with.
    fn expire(&mut self, now: Instant) {
        self.closing.retain_mut(|c| {
            let stale = c.stale(now);
            if stale {
                c.answer();
            }
            !stale
        });
        self.expire_shifts(now);
    }
}

fn run(orders: Receiver<Order>, again: Sender<Order>, settings: Settings, hit: Hit, status: Arc<Mutex<Status>>, thread: Arc<AtomicU32>, ready: Sender<()>) {
    use windows::Win32::System::Threading::{GetCurrentThreadId, INFINITE};
    let mut msg = MSG::default();
    // SAFETY: makes this thread's queue, so messages can be posted to it.
    unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE);
        thread.store(GetCurrentThreadId(), Ordering::Release);
    }
    // SAFETY: COM for Explorer's views, which hide windows; this thread reads its
    // messages, as a single-threaded apartment must.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let _ = ready.send(());
    let pacer = Pacer::new();
    let _listening = wm::listen(false);
    let windhawk = WindhawkWatch::new();
    let mut state = State::new(settings, hit, again, status, thread.load(Ordering::Acquire));
    // When the next frame is due while anything moves. A message or event
    // that wakes the thread before then is read, and the frame still waits
    // for its refresh: one frame a refresh, not one a message.
    let mut frame_at: Option<Instant> = None;
    loop {
        // SAFETY: this thread's own queue; window events are heard as it's read.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return;
                }
                let _ = windows::Win32::UI::WindowsAndMessaging::TranslateMessage(&msg);
                windows::Win32::UI::WindowsAndMessaging::DispatchMessageW(&msg);
            }
        }
        for order in orders.try_iter() {
            state.order(order);
        }
        for event in shifting::once_each(wm::heard_now()) {
            state.event(event);
        }
        while let Ok(grabbed) = state.grabs.1.try_recv() {
            state.grabbed(grabbed);
        }
        if windhawk.as_ref().is_some_and(WindhawkWatch::changed) {
            state.windhawk_changed();
        }
        state.expire(Instant::now());
        let now = Instant::now();
        if frame_at.is_none_or(|at| now >= at) {
            state.tick(now);
            frame_at = None;
        }
        if state.busy() {
            let at = *frame_at.get_or_insert_with(|| pacer.next(Instant::now(), 0.0));
            pacer.wait_until(at);
            continue;
        }
        frame_at = None;
        let wait = state.sleep().map_or(INFINITE, |d| d.as_millis().clamp(1, u128::from(u32::MAX - 1)) as u32);
        let handles: Vec<_> = windhawk.iter().map(|w| w.event()).collect();
        // SAFETY: waits on this thread's queue and Windhawk's watch event.
        unsafe {
            MsgWaitForMultipleObjectsEx(if handles.is_empty() { None } else { Some(&handles) }, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

#[cfg(test)]
mod rule_tests {
    use super::*;

    fn settings() -> Settings {
        Settings { minimize: MinimizeEffect::Genie, close: CloseEffect::Dissolve, minimize_ms: 360.0, close_ms: 630.0, dust: 5.0, glide: true, snap: 25, snap_keys: arrange::Keys { alt: true, ..arrange::Keys::default() }, snap_resize: true, snap_outline: true, slide_snap: true, slowdown: glide::FRICTION, calm: false, morph: true, morph_ms: 250.0, open: true, open_ms: 200.0, switch: true, switch_ms: 200.0, motion: nightsky_theme::Motion::Snap }
    }

    #[test]
    fn windhawk_holds_off_what_it_does_itself() {
        let s = settings();
        let all = on(&s, Held::default());
        assert_eq!(all, On { minimize: Some(Effect::Genie), close: Some(Effect::Dissolve), glide: true, snap: true, morph: true, open: true, arrive: true });
        let animations = on(&s, Held { animations: true, slick: false });
        assert_eq!(animations, On { minimize: None, close: None, glide: true, snap: true, morph: false, open: false, arrive: false }, "windows-animations: no flights, morphs, openings or arrivals");
        let slick = on(&s, Held { animations: false, slick: true });
        assert_eq!(slick, On { minimize: Some(Effect::Genie), close: Some(Effect::Dissolve), glide: false, snap: false, morph: true, open: true, arrive: true }, "slick-window-arrangement: no glide or snap");
    }

    #[test]
    fn calm_flies_nothing_and_a_snap_lands_at_once() {
        let s = Settings { calm: true, ..settings() };
        assert_eq!(on(&s, Held::default()), On { minimize: None, close: None, glide: false, snap: true, ..On::default() });
        let s = Settings { minimize: MinimizeEffect::Scale, close: CloseEffect::Fade, ..settings() };
        assert_eq!(on(&s, Held::default()).minimize, Some(Effect::Scale));
        assert_eq!(on(&s, Held::default()).close, Some(Effect::Fade));
        let s = Settings { minimize: MinimizeEffect::Off, close: CloseEffect::Off, glide: false, snap: 0, morph: false, open: false, switch: false, ..settings() };
        assert_eq!(on(&s, Held::default()), On::default());
    }

    #[test]
    fn status_says_what_holds_it() {
        let status = Status { on: on(&settings(), Held { animations: true, slick: true }), held: Held { animations: true, slick: true }, calm: false, ready: false, flights: 0, first_ms: None, worst_ms: None, ..Status::default() };
        let json = status.json();
        assert_eq!(json["minimize"], "off");
        assert_eq!((json["morph"].as_str(), json["open"].as_str(), json["switch"].as_str()), (Some("off"), Some("off"), Some("off")), "held off by windows-animations");
        assert_eq!(json["held_by"], json!(["Windhawk windows-animations", "Windhawk slick-window-arrangement"]));
    }
}
