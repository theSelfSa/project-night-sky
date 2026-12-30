//! Windows of our own on the desktop: children of Progman, the shell window
//! that holds the wallpaper and the icons. Live wallpapers, the wallpaper
//! switcher's covers and desktop widgets all sit here.
//!
//! What the spikes on build 26300 proved (`spikes-desktop.md`):
//! - The desktop is the "raised desktop": Progman has no redirection
//!   bitmap, and its children are, top to bottom, `SHELLDLL_DefView` (the
//!   icons, full screen) and the wallpaper `WorkerW`, which must stay last.
//! - A child placed **below DefView** sits under the icons, and Explorer keeps
//!   the desktop's clicks and right-click menu. A child **above DefView** sits
//!   over the icons and takes its own clicks. Both draw at full rate, and both
//!   stay through Win+D.
//! - A top-level window above Progman is hidden by Win+D, and nothing can stop
//!   that, so this module never makes one.
//! - A child owned by another process joins its input queue to Explorer's
//!   desktop thread. A window thread here that stops pumping hangs the
//!   desktop as soon as someone clicks it. So the window thread only pumps
//!   messages and moves windows: every call that waits on Explorer runs on a
//!   second thread, the watch thread, with `SMTO_ABORTIFHUNG` and a timeout,
//!   and the watch thread pings the window thread while children exist.
//! - When Explorer restarts, our children die with Progman. A new Progman and
//!   DefView appear about 260 ms later; message `0x052C` then takes up to
//!   ~400 ms; the children are back about 0.7 s after the loss.
//!   `TaskbarCreated` comes 2.6 s after the loss (twice), far too late to wait
//!   for, so it only wakes a search that had given up.
//!
//! Drawing is the owner's: each child is a `WS_EX_NOREDIRECTIONBITMAP`
//! window, meant for a DirectComposition target made on the owner's render
//! thread (`CreateTargetForHwnd` works from any thread of the process). In
//! a hang the no-redirection windows stayed on screen while layered ones
//! vanished, and they need no manifest.
//!
//! Positions are physical pixels on the virtual screen; each window's thread
//! is per-monitor aware, like Explorer.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{ScreenToClient, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_HOSTING_BEHAVIOR_MIXED, SetThreadDpiAwarenessContext, SetThreadDpiHostingBehavior};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW, GW_CHILD, GW_HWNDNEXT, GWL_EXSTYLE, GWL_STYLE, GWLP_USERDATA, GetMessageW,
    GetParent, GetPropW, GetShellWindow, GetWindow, GetWindowLongPtrW, HWND_BOTTOM, HWND_TOP, IsWindow, KillTimer, MA_NOACTIVATE, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SMTO_ABORTIFHUNG, SMTO_NORMAL, SW_HIDE, SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SendMessageTimeoutW, SetParent, SetPropW, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindowAsync, TranslateMessage, WM_APP,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_CHILD, WS_EX_NOACTIVATE, WS_EX_NOPARENTNOTIFY, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WINDOW_STYLE, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

/// Where a window sits among the desktop's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layer {
    /// Under the icons, over the wallpaper: Explorer keeps every click and its
    /// desktop menu. For wallpapers and the switcher's covers.
    BelowIcons,
    /// Under the icons too, but over every wallpaper and cover, also those of
    /// other hosts and processes: a widget clicks pass through.
    Through,
    /// Over the icons: the window gets its own clicks (no desktop menu there).
    /// For widgets and anything clickable.
    AboveIcons,
}

/// A rectangle in physical pixels on the virtual screen: left, top, width, height.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// One window the owner wants on the desktop, under its own key (a screen's
/// id, a widget's): the same key keeps the same window as it moves. The list
/// is back to front: of two in the same layer the later lies over the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub key: u64,
    pub rect: Rect,
    pub layer: Layer,
    /// Shown. Owners show a window once its first frame is presented, so it
    /// never flashes empty.
    pub visible: bool,
}

/// A window as placed: draw into `hwnd`. `generation` changes whenever the
/// window is made again (after an Explorer restart), so a renderer knows to
/// make its target again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Child {
    pub key: u64,
    pub hwnd: isize,
    pub rect: Rect,
    pub layer: Layer,
    pub generation: u32,
}

/// What the host tells its owner. The callback runs on the host's window or
/// watch thread, so it must return at once: send to a channel, set a flag.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// The windows now on the desktop (after any change: placed, re-made, moved).
    Placed(Vec<Child>),
    /// Explorer's desktop went away; the windows went with it. They come back
    /// by themselves when a new desktop appears.
    Lost,
    /// No desktop came back within the search time (Explorer gone or
    /// replaced). The search wakes again on `TaskbarCreated`.
    NoDesktop,
    /// The displays changed: the owner should send new rectangles.
    Displays,
    /// The window thread stopped answering for longer than the stall limit.
    /// The children were hidden where possible; an out-of-process host should
    /// exit (its windows die with it, which frees Explorer at once).
    Stalled { ms: u64 },
    /// The window thread answers again after a stall.
    Answering,
    /// A click on an above-icons window, or the pointer coming over it
    /// (`WM_MOUSEMOVE`, once) and leaving it (`WM_MOUSELEAVE`): (key,
    /// message, x, y in the window's own pixels).
    Pointer { key: u64, message: u32, x: i32, y: i32 },
}

/// How long the window thread may take to answer a ping before it counts as
/// stalled (~250 ms).
pub const STALL_MS: u64 = 250;
/// How often the watch thread pings while windows exist.
const PING_MS: u64 = 100;
/// The same once nothing has been asked of the desktop for `SETTLED`: a still
/// desktop has nothing to get stuck on, and ten looks a second add up.
const REST_PING_MS: u64 = 1000;
const SETTLED: Duration = Duration::from_secs(5);
/// How often the window thread looks for a desktop after losing it.
const SEARCH_MS: u32 = 50;
/// How long it looks before giving up until `TaskbarCreated`.
const SEARCH_FOR_MS: u64 = 30_000;
/// How long `0x052C` may take (it took 380 ms when measured).
const PREPARE_TIMEOUT_MS: u32 = 2000;
/// Progman's message that makes sure the wallpaper `WorkerW` exists.
const PREPARE_MESSAGE: u32 = 0x052C;

const WM_CMD: u32 = WM_APP + 0x41;
const WM_PING: u32 = WM_APP + 0x42;
const WM_PREPARED: u32 = WM_APP + 0x43;
const WM_QUIT_HOST: u32 = WM_APP + 0x44;
const WM_STALL_TEST: u32 = WM_APP + 0x45;
const TIMER_SEARCH: usize = 1;

/// The search for the desktop, as a pure state machine, so the restart path
/// can be tested without Explorer.
pub mod machine {
    /// Where the host is.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Phase {
        /// Nothing wanted: no windows, no search.
        Idle,
        /// Looking for Progman and DefView, every `SEARCH_MS`, since `since`.
        /// `gone` is the Progman that was lost (not to be taken again).
        Searching { since: u64, gone: isize },
        /// Gave up searching; waits for `TaskbarCreated` or a new want.
        Dormant { gone: isize },
        /// `0x052C` sent to this Progman on the watch thread.
        Preparing { progman: isize },
        /// Windows placed under this Progman.
        Ready { progman: isize },
    }

    /// What happened.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Input {
        /// The owner wants windows (true) or none (false).
        Wanted(bool),
        /// A look at the shell: Progman and DefView (0 for missing), and
        /// whether Progman already holds the wallpaper's `WorkerW`.
        Look { progman: isize, defview: isize, worker: bool },
        /// The watch thread finished `0x052C` for this Progman.
        Prepared { progman: isize, ok: bool },
        /// One of our windows was destroyed by someone else (its parent died).
        Lost,
        /// Explorer's taskbar was (re)made.
        TaskbarCreated,
    }

    /// What to do.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Do {
        /// Look now, then every search interval.
        Search,
        StopSearch,
        /// Send `0x052C` to this Progman on the watch thread.
        Prepare(isize),
        /// Make or move every wanted window under this Progman.
        Place(isize),
        /// Destroy all our windows.
        Clear,
        /// Tell the owner the desktop went away.
        TellLost,
        /// Tell the owner the search gave up.
        TellNoDesktop,
    }

    #[derive(Clone, Debug)]
    pub struct Machine {
        pub phase: Phase,
        pub search_for: u64,
    }

    impl Machine {
        pub fn new(search_for: u64) -> Self {
            Self { phase: Phase::Idle, search_for }
        }

        /// One step: `now` is in milliseconds on any steady clock.
        pub fn step(&mut self, input: Input, now: u64) -> Vec<Do> {
            use Do::*;
            use Phase::*;
            match (self.phase, input) {
                (_, Input::Wanted(false)) => {
                    let was = self.phase;
                    self.phase = Idle;
                    match was {
                        Idle => vec![],
                        Searching { .. } => vec![StopSearch, Clear],
                        _ => vec![Clear],
                    }
                }
                (Idle, Input::Wanted(true)) => {
                    self.phase = Searching { since: now, gone: 0 };
                    vec![Search]
                }
                (Ready { progman }, Input::Wanted(true)) => vec![Place(progman)],
                (Dormant { gone }, Input::Wanted(true)) | (Dormant { gone }, Input::TaskbarCreated) => {
                    self.phase = Searching { since: now, gone };
                    vec![Search]
                }
                (_, Input::Wanted(true)) => vec![],
                (Searching { since, gone }, Input::Look { progman, defview, worker }) => {
                    if progman != 0 && defview != 0 && progman != gone && worker {
                        // `0x052C` only when the WorkerW is missing: sent to a
                        // desktop that has one it can make Explorer redo it.
                        self.phase = Ready { progman };
                        vec![StopSearch, Place(progman)]
                    } else if progman != 0 && defview != 0 && progman != gone {
                        self.phase = Preparing { progman };
                        vec![StopSearch, Prepare(progman)]
                    } else if now.saturating_sub(since) >= self.search_for {
                        self.phase = Dormant { gone };
                        vec![StopSearch, TellNoDesktop]
                    } else {
                        vec![]
                    }
                }
                (_, Input::Look { .. }) => vec![],
                // A failed or slow 0x052C still places: DefView is there, and
                // the windows go relative to it, not to the WorkerW.
                (Preparing { progman }, Input::Prepared { progman: p, .. }) if p == progman => {
                    self.phase = Ready { progman };
                    vec![Place(progman)]
                }
                (_, Input::Prepared { .. }) => vec![],
                (Ready { progman }, Input::Lost) | (Preparing { progman }, Input::Lost) => {
                    self.phase = Searching { since: now, gone: progman };
                    vec![TellLost, Search]
                }
                (_, Input::Lost) => vec![],
                // The taskbar came back: if our Progman still stands nothing
                // happened to us (Project Night Sky's own taskbar work also sends it).
                (Ready { .. }, Input::TaskbarCreated) | (Preparing { .. }, Input::TaskbarCreated) | (Idle, Input::TaskbarCreated) => vec![],
                (Searching { gone, .. }, Input::TaskbarCreated) => {
                    self.phase = Searching { since: now, gone };
                    vec![]
                }
            }
        }
    }
}

/// What a window among Progman's children is, for checking their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sibling {
    DefView,
    WorkerW,
    Ours(Layer),
    Other,
}

/// Whether Progman's children (top first) are in the right order: every
/// above-icons window before DefView, every below-icons window after it, and
/// the wallpaper WorkerW last of all.
pub fn order_ok(children: &[Sibling]) -> bool {
    let Some(dv) = children.iter().position(|c| *c == Sibling::DefView) else { return false };
    let worker_last = match children.iter().rposition(|c| *c == Sibling::WorkerW) {
        Some(i) => children[i + 1..].iter().all(|c| matches!(c, Sibling::Other)),
        None => true,
    };
    let worker_after_ours = children.iter().rposition(|c| matches!(c, Sibling::Ours(_))).is_none_or(|last| {
        children.iter().rposition(|c| *c == Sibling::WorkerW).is_none_or(|w| w > last)
    });
    let sides = children.iter().enumerate().all(|(i, c)| match c {
        Sibling::Ours(Layer::AboveIcons) => i < dv,
        Sibling::Ours(Layer::BelowIcons | Layer::Through) => i > dv,
        _ => true,
    });
    worker_last && worker_after_ours && sides
}

/// A screen rectangle in Progman's client pixels, given where Progman's
/// client area starts on the screen (the virtual screen's corner, which is
/// negative when a screen sits left of or above the main one).
pub fn to_parent(rect: Rect, parent_origin: (i32, i32)) -> Rect {
    Rect { x: rect.x - parent_origin.0, y: rect.y - parent_origin.1, ..rect }
}

/// The desktop windows' host: a window thread and a watch thread.
pub struct Host {
    shared: Arc<Shared>,
    window_thread: u32,
    threads: Vec<std::thread::JoinHandle<()>>,
}

type Notify = Box<dyn Fn(Note) + Send + Sync>;

struct Shared {
    notify: Notify,
    wanted: Mutex<Vec<Wanted>>,
    /// Read by owners; the window thread holds it only to replace the list.
    placed: Mutex<Vec<Child>>,
    /// The last ping the window thread answered.
    ping_answered: AtomicU64,
    /// The window thread's hidden top-level window.
    ear: AtomicIsize,
    /// How many children are shown (the watch thread pings only then: a
    /// window kept hidden for later costs nothing at rest).
    live: AtomicU32,
    stalled: AtomicBool,
    quit: AtomicBool,
    watch: Mutex<Option<Sender<Job>>>,
    finder: fn() -> (isize, isize),
}

enum Job {
    Prepare(isize),
    CheckOrder(isize),
    Wake,
}

impl Host {
    /// Starts the threads. `name` names them (and the window class);
    /// `notify` hears every [`Note`]. Nothing is placed until [`Host::want`].
    pub fn start(name: &str, notify: impl Fn(Note) + Send + Sync + 'static) -> Option<Host> {
        Self::start_with(name, find_shell, notify)
    }

    /// As [`Host::start`], with another way to find the desktop: tests use a
    /// stand-in desktop made of their own windows.
    pub fn start_with(name: &str, finder: fn() -> (isize, isize), notify: impl Fn(Note) + Send + Sync + 'static) -> Option<Host> {
        let (watch_tx, watch_rx) = mpsc::channel();
        let shared = Arc::new(Shared {
            notify: Box::new(notify),
            wanted: Mutex::new(Vec::new()),
            placed: Mutex::new(Vec::new()),
            ping_answered: AtomicU64::new(0),
            ear: AtomicIsize::new(0),
            live: AtomicU32::new(0),
            stalled: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            watch: Mutex::new(Some(watch_tx)),
            finder,
        });
        let (id_tx, id_rx) = mpsc::channel();
        let class = format!("NightSkyDesk.{name}");
        let s = shared.clone();
        let window = std::thread::Builder::new().name(format!("nightsky-desk-{name}")).spawn(move || window_thread(s, class, id_tx)).ok()?;
        let thread = id_rx.recv_timeout(Duration::from_secs(5)).ok()??;
        let s = shared.clone();
        let watch = std::thread::Builder::new().name(format!("nightsky-desk-watch-{name}")).spawn(move || watch_thread(s, watch_rx)).ok()?;
        Some(Host { shared, window_thread: thread, threads: vec![window, watch] })
    }

    /// The windows wanted now; those missing are made, those gone destroyed.
    /// An empty list destroys every window and stops looking for the desktop.
    pub fn want(&self, wanted: Vec<Wanted>) {
        *lock(&self.shared.wanted) = wanted;
        self.post(WM_CMD);
    }

    /// The windows as last placed.
    pub fn children(&self) -> Vec<Child> {
        lock(&self.shared.placed).clone()
    }

    /// The window thread's id (for tests that need to see it answer).
    pub fn window_thread(&self) -> u32 {
        self.window_thread
    }

    /// Tests only: the window thread stops pumping for `ms`, as a bug would.
    #[doc(hidden)]
    pub fn stall_for_test(&self, ms: u32) {
        let ear = self.shared.ear.load(Ordering::Acquire);
        // SAFETY: posting to our own window.
        let _ = unsafe { PostMessageW(Some(hwnd(ear)), WM_STALL_TEST, WPARAM(ms as usize), LPARAM(0)) };
    }

    fn post(&self, message: u32) {
        let ear = self.shared.ear.load(Ordering::Acquire);
        if ear != 0 {
            // SAFETY: posting to our own window; a dead handle just fails.
            let _ = unsafe { PostMessageW(Some(hwnd(ear)), message, WPARAM(0), LPARAM(0)) };
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Release);
        self.post(WM_QUIT_HOST);
        if let Some(tx) = lock(&self.shared.watch).take() {
            let _ = tx.send(Job::Wake);
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn hwnd(v: isize) -> HWND {
    HWND(v as *mut c_void)
}

fn now_ms(start: Instant) -> u64 {
    start.elapsed().as_millis() as u64
}

/// The shell's desktop windows now: Progman and DefView, whichever holds it
/// (0 for missing). Neither call sends a message.
pub fn find_shell() -> (isize, isize) {
    // SAFETY: plain window lookups; no messages are sent.
    unsafe {
        let progman = GetShellWindow();
        if progman.0.is_null() {
            return (0, 0);
        }
        let defview = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None).unwrap_or_default();
        (progman.0 as isize, defview.0 as isize)
    }
}

/// The wallpaper's `WorkerW` among Progman's children (0 when missing). No
/// message is sent.
pub fn worker_of(progman: isize) -> isize {
    // SAFETY: a plain window lookup.
    unsafe { FindWindowExW(Some(hwnd(progman)), None, w!("WorkerW"), None).map_or(0, |w| w.0 as isize) }
}

/// Progman's children, top first, as kinds; `ours` names our own windows.
fn siblings(progman: HWND, ours: &HashMap<isize, Layer>) -> (Vec<Sibling>, isize) {
    let mut out = Vec::new();
    let mut worker = 0;
    // SAFETY: walks Progman's child list; no messages are sent.
    unsafe {
        let mut c = GetWindow(progman, GW_CHILD).unwrap_or_default();
        let mut n = 0;
        while !c.0.is_null() && n < 256 {
            let kind = if let Some(layer) = ours.get(&(c.0 as isize)) {
                Sibling::Ours(*layer)
            } else {
                match crate::focus::class(c.0 as isize).as_str() {
                    "SHELLDLL_DefView" => Sibling::DefView,
                    "WorkerW" => {
                        worker = c.0 as isize;
                        Sibling::WorkerW
                    }
                    _ => Sibling::Other,
                }
            };
            out.push(kind);
            c = GetWindow(c, GW_HWNDNEXT).unwrap_or_default();
            n += 1;
        }
    }
    (out, worker)
}

/// Each child window's state, kept on the window thread only.
struct Made {
    hwnd: isize,
    want: Wanted,
    generation: u32,
}

/// The window thread's own state (a raw pointer to it lives in the ear's
/// user data, read only on this thread).
struct Desk {
    shared: Arc<Shared>,
    class: HSTRING,
    machine: machine::Machine,
    start: Instant,
    made: HashMap<u64, Made>,
    generation: u32,
    taskbar_created: u32,
    /// True while we destroy our own windows (their WM_DESTROY isn't a loss).
    clearing: bool,
    ear: HWND,
}

/// `WM_MOUSELEAVE`, which the crate files with the controls.
pub const WM_MOUSELEAVE: u32 = 0x02A3;
/// The window of ours the pointer is over.
static OVER: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static DESK: std::cell::RefCell<Option<Box<Desk>>> = const { std::cell::RefCell::new(None) };
}

fn window_thread(shared: Arc<Shared>, class: String, id_tx: Sender<Option<u32>>) {
    // SAFETY: setting this thread's own DPI awareness, registering a class and
    // making a hidden top-level window that only this thread owns.
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // SetParent refuses (ERROR_INVALID_STATE) a parent of another DPI
        // awareness unless this thread allows mixed hosting. Explorer is
        // per-monitor aware like us; this keeps it working if it ever isn't.
        let _ = SetThreadDpiHostingBehavior(DPI_HOSTING_BEHAVIOR_MIXED);
        let Ok(module) = GetModuleHandleW(None) else {
            let _ = id_tx.send(None);
            return;
        };
        let class_name = HSTRING::from(class);
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: module.into(), lpszClassName: PCWSTR(class_name.as_ptr()), ..Default::default() };
        RegisterClassW(&wc);
        // A hidden top-level window: children never get broadcasts such as
        // TaskbarCreated and WM_DISPLAYCHANGE, and a message-only window
        // doesn't either.
        let ear = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, PCWSTR(class_name.as_ptr()), w!("Project Night Sky desktop"), WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None);
        let Ok(ear) = ear else {
            let _ = id_tx.send(None);
            return;
        };
        shared.ear.store(ear.0 as isize, Ordering::Release);
        let desk = Desk {
            shared: shared.clone(),
            class: class_name,
            machine: machine::Machine::new(SEARCH_FOR_MS),
            start: Instant::now(),
            made: HashMap::new(),
            generation: 0,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            clearing: false,
            ear,
        };
        DESK.with(|d| *d.borrow_mut() = Some(Box::new(desk)));
        let _ = id_tx.send(Some(GetCurrentThreadId()));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        DESK.with(|d| d.borrow_mut().take());
    }
}

/// Runs `f` on this thread's desk, if it is free (not already borrowed by an
/// outer message: a nested message just waits for the next one).
fn with_desk<R>(f: impl FnOnce(&mut Desk) -> R) -> Option<R> {
    DESK.with(|d| d.try_borrow_mut().ok().and_then(|mut d| d.as_mut().map(|d| f(d))))
}

unsafe extern "system" fn wndproc(hw: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Our children: the key and layer live in their user data.
    // SAFETY: reading our own window's user data.
    let key = unsafe { GetWindowLongPtrW(hw, GWLP_USERDATA) };
    let is_child = key != 0;
    match message {
        WM_MOUSEACTIVATE if is_child => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            // SAFETY: nothing is painted with GDI; mark it done.
            let _ = unsafe { ValidateRect(Some(hw), None) };
            LRESULT(0)
        }
        WM_MOUSEMOVE if is_child && OVER.swap(hw.0 as isize, Ordering::AcqRel) == hw.0 as isize => LRESULT(0),
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MOUSEMOVE | WM_MOUSELEAVE | WM_MOUSEWHEEL if is_child => {
            if message == WM_MOUSEMOVE {
                let mut ask = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hw, dwHoverTime: 0 };
                // SAFETY: asks to be told when the pointer leaves our own window.
                let _ = unsafe { TrackMouseEvent(&mut ask) };
            } else if message == WM_MOUSELEAVE {
                let _ = OVER.compare_exchange(hw.0 as isize, 0, Ordering::AcqRel, Ordering::Acquire);
            }
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            with_desk(|d| (d.shared.notify)(Note::Pointer { key: key as u64 - 1, message, x, y }));
            LRESULT(0)
        }
        WM_DESTROY if is_child => {
            with_desk(|d| {
                let gone = d.made.iter().find(|(_, m)| m.hwnd == hw.0 as isize).map(|(k, _)| *k);
                if let Some(k) = gone {
                    d.made.remove(&k);
                }
                d.shared.live.store(d.shown(), Ordering::Release);
                if !d.clearing && gone.is_some() && !d.shared.quit.load(Ordering::Acquire) {
                    // Not by us: the parent died (Explorer restarting).
                    let now = now_ms(d.start);
                    let todo = d.machine.step(machine::Input::Lost, now);
                    d.run(todo);
                }
            });
            LRESULT(0)
        }
        WM_NCDESTROY => {
            // SAFETY: our own window.
            unsafe { DefWindowProcW(hw, message, wp, lp) }
        }
        WM_CMD => {
            with_desk(|d| {
                let any = !lock(&d.shared.wanted).is_empty();
                let now = now_ms(d.start);
                let todo = d.machine.step(machine::Input::Wanted(any), now);
                d.run(todo);
            });
            LRESULT(0)
        }
        WM_PING => {
            with_desk(|d| d.shared.ping_answered.store(wp.0 as u64, Ordering::Release));
            LRESULT(0)
        }
        WM_PREPARED => {
            with_desk(|d| {
                let now = now_ms(d.start);
                let todo = d.machine.step(machine::Input::Prepared { progman: lp.0, ok: wp.0 != 0 }, now);
                d.run(todo);
            });
            LRESULT(0)
        }
        WM_STALL_TEST => {
            std::thread::sleep(Duration::from_millis(wp.0 as u64));
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_SEARCH => {
            with_desk(|d| {
                let (progman, defview) = (d.shared.finder)();
                let worker = progman != 0 && worker_of(progman) != 0;
                let now = now_ms(d.start);
                let todo = d.machine.step(machine::Input::Look { progman, defview, worker }, now);
                d.run(todo);
            });
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            with_desk(|d| (d.shared.notify)(Note::Displays));
            // SAFETY: our own window.
            unsafe { DefWindowProcW(hw, message, wp, lp) }
        }
        WM_QUIT_HOST => {
            with_desk(|d| {
                d.clear();
                // SAFETY: our own windows.
                unsafe {
                    let _ = KillTimer(Some(d.ear), TIMER_SEARCH);
                    let _ = DestroyWindow(d.ear);
                }
            });
            // SAFETY: ends this thread's loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => {
            let taskbar = with_desk(|d| d.taskbar_created).unwrap_or(0);
            if taskbar != 0 && message == taskbar {
                with_desk(|d| {
                    let now = now_ms(d.start);
                    let todo = d.machine.step(machine::Input::TaskbarCreated, now);
                    d.run(todo);
                });
            }
            // SAFETY: our own window.
            unsafe { DefWindowProcW(hw, message, wp, lp) }
        }
    }
}

impl Desk {
    fn run(&mut self, todo: Vec<machine::Do>) {
        use machine::Do;
        for d in todo {
            match d {
                Do::Search => {
                    // SAFETY: a timer on our own window; a look right away too.
                    unsafe {
                        SetTimer(Some(self.ear), TIMER_SEARCH, SEARCH_MS, None);
                        let _ = PostMessageW(Some(self.ear), WM_TIMER, WPARAM(TIMER_SEARCH), LPARAM(0));
                    }
                }
                Do::StopSearch => {
                    // SAFETY: our own timer.
                    let _ = unsafe { KillTimer(Some(self.ear), TIMER_SEARCH) };
                }
                Do::Prepare(progman) => self.watch(Job::Prepare(progman)),
                Do::Place(progman) => self.place(progman),
                Do::Clear => self.clear(),
                Do::TellLost => {
                    *lock(&self.shared.placed) = Vec::new();
                    (self.shared.notify)(Note::Lost);
                }
                Do::TellNoDesktop => (self.shared.notify)(Note::NoDesktop),
            }
        }
    }

    fn watch(&self, job: Job) {
        if let Some(tx) = lock(&self.shared.watch).as_ref() {
            let _ = tx.send(job);
        }
    }

    /// How many of our windows are shown.
    fn shown(&self) -> u32 {
        self.made.values().filter(|m| m.want.visible).count() as u32
    }

    /// Destroys every window of ours.
    fn clear(&mut self) {
        self.clearing = true;
        let all: Vec<isize> = self.made.values().map(|m| m.hwnd).collect();
        for h in all {
            // SAFETY: our own windows, on their own thread. WS_EX_NOPARENTNOTIFY
            // keeps DestroyWindow from sending anything to Progman.
            let _ = unsafe { DestroyWindow(hwnd(h)) };
        }
        self.made.clear();
        self.clearing = false;
        self.shared.live.store(0, Ordering::Release);
        *lock(&self.shared.placed) = Vec::new();
    }

    /// Makes, moves or destroys windows to match what is wanted.
    fn place(&mut self, progman: isize) {
        let wanted = lock(&self.shared.wanted).clone();
        let parent = hwnd(progman);
        // SAFETY: a lookup on Progman; no message is sent.
        let defview = unsafe { FindWindowExW(Some(parent), None, w!("SHELLDLL_DefView"), None).unwrap_or_default() };
        // Progman's client corner on the screen (pure arithmetic in user32).
        let mut origin = POINT { x: 0, y: 0 };
        // SAFETY: converts a point; Progman's rectangle is read, nothing is sent.
        unsafe {
            let _ = ScreenToClient(parent, &mut origin);
        }
        let origin = (-origin.x, -origin.y);
        // Gone from the list: destroy.
        let keys: Vec<u64> = self.made.keys().copied().collect();
        self.clearing = true;
        for k in keys {
            if !wanted.iter().any(|w| w.key == k) {
                if let Some(m) = self.made.remove(&k) {
                    // SAFETY: our own window.
                    let _ = unsafe { DestroyWindow(hwnd(m.hwnd)) };
                }
            }
        }
        self.clearing = false;
        for want in &wanted {
            let r = to_parent(want.rect, origin);
            let fresh = match self.made.get(&want.key) {
                // SAFETY: checks a handle.
                Some(m) => !unsafe { IsWindow(Some(hwnd(m.hwnd))) }.as_bool() || unsafe { GetParent(hwnd(m.hwnd)) }.unwrap_or_default() != parent || m.want.layer != want.layer,
                None => true,
            };
            if fresh {
                if let Some(old) = self.made.remove(&want.key) {
                    self.clearing = true;
                    // SAFETY: our own window.
                    let _ = unsafe { DestroyWindow(hwnd(old.hwnd)) };
                    self.clearing = false;
                }
                match self.make(want, r, parent, defview) {
                    Some(h) => {
                        self.generation = self.generation.wrapping_add(1);
                        self.made.insert(want.key, Made { hwnd: h, want: *want, generation: self.generation });
                    }
                    None => continue,
                }
            } else if let Some(m) = self.made.get_mut(&want.key) {
                if m.want != *want {
                    let flags = SWP_NOACTIVATE | if want.visible { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
                    // SAFETY: moves our own window; its z-order stays.
                    let _ = unsafe { SetWindowPos(hwnd(m.hwnd), None, r.x, r.y, r.w, r.h, flags | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER) };
                    m.want = *want;
                }
            }
        }
        self.stack(&wanted, parent, defview);
        self.shared.live.store(self.shown(), Ordering::Release);
        let mut list: Vec<Child> = self.made.values().map(|m| Child { key: m.want.key, hwnd: m.hwnd, rect: m.want.rect, layer: m.want.layer, generation: m.generation }).collect();
        list.sort_by_key(|c| c.key);
        let before = std::mem::replace(&mut *lock(&self.shared.placed), list.clone());
        if !list.is_empty() {
            self.watch(Job::CheckOrder(progman));
        }
        // Only a change is news: an owner answering `Placed` with `want`
        // (showing a window, say) must not set off another `Placed`.
        if list != before || list.is_empty() {
            (self.shared.notify)(Note::Placed(list));
        }
    }

    /// Puts the windows of each layer in the order they're listed, touching
    /// only layers that aren't in it already.
    fn stack(&self, wanted: &[Wanted], parent: HWND, defview: HWND) {
        let now: Vec<isize> = children_of(parent);
        for layer in [Layer::AboveIcons, Layer::Through] {
            let mine: Vec<isize> = wanted.iter().filter(|w| w.layer == layer).filter_map(|w| self.made.get(&w.key)).map(|m| m.hwnd).collect();
            // Top first, as Windows lists them.
            let there: Vec<isize> = now.iter().copied().filter(|h| mine.contains(h)).collect();
            if mine.len() < 2 || there.iter().eq(mine.iter().rev()) {
                continue;
            }
            let after = if layer == Layer::AboveIcons { HWND_TOP } else { defview };
            for h in mine {
                // SAFETY: our own windows; each goes to the front of its layer.
                let _ = unsafe { SetWindowPos(hwnd(h), Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
            }
        }
    }

    /// One child: made as a top-level window first, then turned into a child
    /// (style before `SetParent`, as the order matters), then put on its side
    /// of DefView.
    fn make(&self, want: &Wanted, r: Rect, parent: HWND, defview: HWND) -> Option<isize> {
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_NOPARENTNOTIFY;
        // SAFETY: our own class and window on our own thread; the parent is
        // Explorer's Progman, as the module's notes explain.
        unsafe {
            let module = GetModuleHandleW(None).ok()?;
            let h = CreateWindowExW(ex, PCWSTR(self.class.as_ptr()), w!(""), WS_POPUP, r.x, r.y, r.w.max(1), r.h.max(1), None, None, Some(module.into()), None);
            let h = h.ok()?;
            SetWindowLongPtrW(h, GWLP_USERDATA, want.key as isize + 1);
            SetWindowLongPtrW(h, GWL_STYLE, CHILD_STYLE.0 as isize);
            let ex_now = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex_now | WS_EX_NOPARENTNOTIFY.0 as isize);
            if SetParent(h, Some(parent)).is_err() {
                let _ = DestroyWindow(h);
                return None;
            }
            // Once a child: Windows gives every top-level window
            // WS_CLIPSIBLINGS back, whatever style is set on it.
            SetWindowLongPtrW(h, GWL_STYLE, CHILD_STYLE.0 as isize);
            let after = match want.layer {
                // Straight under DefView, or under the widgets there, keeps it
                // above the WorkerW.
                Layer::BelowIcons if !defview.0.is_null() => under_widgets(parent, defview),
                Layer::Through if !defview.0.is_null() => {
                    let _ = SetPropW(h, THROUGH, Some(windows::Win32::Foundation::HANDLE(std::ptr::without_provenance_mut(1))));
                    defview
                }
                Layer::BelowIcons | Layer::Through => HWND_BOTTOM,
                Layer::AboveIcons => HWND_TOP,
            };
            let show = if want.visible { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
            if SetWindowPos(h, Some(after), r.x, r.y, r.w, r.h, SWP_NOACTIVATE | SWP_FRAMECHANGED | show).is_err() {
                let _ = DestroyWindow(h);
                return None;
            }
            Some(h.0 as isize)
        }
    }
}

/// A child's style: never clipped to its siblings. It would be cut out under
/// the whole rectangle of every widget's window over it, and Windows' own
/// wallpaper would show through a widget that is see-through there (round a
/// rounded plate, behind glass, on a panel) while the window here shows
/// something else. The compositor lays the widget over it instead.
const CHILD_STYLE: WINDOW_STYLE = WS_CHILD;

/// On every window of the `Through` layer, so that a wallpaper's host, in
/// this process or another, knows to go under it.
const THROUGH: PCWSTR = w!("NightSky.Through");

/// Progman's children, top first.
fn children_of(parent: HWND) -> Vec<isize> {
    let mut out = Vec::new();
    // SAFETY: walks a child list; no messages are sent.
    unsafe {
        let mut c = GetWindow(parent, GW_CHILD).unwrap_or_default();
        while !c.0.is_null() && out.len() < 512 {
            out.push(c.0 as isize);
            c = GetWindow(c, GW_HWNDNEXT).unwrap_or_default();
        }
    }
    out
}

/// The window a wallpaper goes straight under: the lowest widget under the
/// icons, or the icons themselves.
fn under_widgets(parent: HWND, defview: HWND) -> HWND {
    // SAFETY: reads a property by name; none is a null handle.
    children_of(parent).into_iter().rfind(|h| !unsafe { GetPropW(hwnd(*h), THROUGH) }.0.is_null()).map_or(defview, hwnd)
}

fn watch_thread(shared: Arc<Shared>, rx: Receiver<Job>) {
    let mut seq: u64 = 0;
    let mut sent_at: Option<Instant> = None;
    let mut asked = Instant::now();
    loop {
        if shared.quit.load(Ordering::Acquire) {
            return;
        }
        // Pings only while windows exist: nothing ticks at rest.
        let live = shared.live.load(Ordering::Acquire) > 0;
        let job = if live {
            let quick = asked.elapsed() < SETTLED || shared.stalled.load(Ordering::Acquire);
            match rx.recv_timeout(Duration::from_millis(if quick { PING_MS } else { REST_PING_MS })) {
                Ok(j) => Some(j),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            sent_at = None;
            match rx.recv() {
                Ok(j) => Some(j),
                Err(_) => return,
            }
        };
        if job.is_some() {
            asked = Instant::now();
        }
        match job {
            Some(Job::Prepare(progman)) => {
                let mut result = 0usize;
                // SAFETY: a timed send to Explorer's Progman; it can't hang us
                // past the timeout, and a hung Explorer returns at once.
                let ok = unsafe { SendMessageTimeoutW(hwnd(progman), PREPARE_MESSAGE, WPARAM(0xD), LPARAM(1), SMTO_NORMAL | SMTO_ABORTIFHUNG, PREPARE_TIMEOUT_MS, Some(&mut result)) };
                let ear = shared.ear.load(Ordering::Acquire);
                // SAFETY: posting to our own window.
                let _ = unsafe { PostMessageW(Some(hwnd(ear)), WM_PREPARED, WPARAM((ok.0 != 0) as usize), LPARAM(progman)) };
            }
            Some(Job::CheckOrder(progman)) => fix_order(&shared, progman),
            Some(Job::Wake) | None => {}
        }
        if !live {
            continue;
        }
        // The ping: the last one answered in time, or the window thread stalls.
        let answered = shared.ping_answered.load(Ordering::Acquire);
        if let Some(at) = sent_at {
            let late = at.elapsed().as_millis() as u64;
            if answered < seq && late > STALL_MS {
                if !shared.stalled.swap(true, Ordering::AcqRel) {
                    hide_all(&shared);
                    (shared.notify)(Note::Stalled { ms: late });
                }
                continue;
            }
            if answered >= seq && shared.stalled.swap(false, Ordering::AcqRel) {
                (shared.notify)(Note::Answering);
            }
        }
        if answered >= seq || sent_at.is_none() {
            seq += 1;
            sent_at = Some(Instant::now());
            let ear = shared.ear.load(Ordering::Acquire);
            // SAFETY: posting to our own window.
            let _ = unsafe { PostMessageW(Some(hwnd(ear)), WM_PING, WPARAM(seq as usize), LPARAM(0)) };
        }
    }
}

/// On a stall: asks every child to hide. The request is posted, so it can't
/// block this thread; it lands when the window thread runs again. The owner
/// hears `Stalled` too and does what only it can (a host process exits).
fn hide_all(shared: &Shared) {
    for c in lock(&shared.placed).iter() {
        // SAFETY: an asynchronous request on our own window.
        let _ = unsafe { ShowWindowAsync(hwnd(c.hwnd), SW_HIDE) };
    }
}

/// Puts the wallpaper WorkerW back last if something moved it, from the watch
/// thread, asynchronously, so a busy Explorer never blocks anyone.
fn fix_order(shared: &Shared, progman: isize) {
    let ours: HashMap<isize, Layer> = lock(&shared.placed).iter().map(|c| (c.hwnd, c.layer)).collect();
    let (order, worker) = siblings(hwnd(progman), &ours);
    if order_ok(&order) || worker == 0 {
        return;
    }
    // SAFETY: an asynchronous z-order request on Explorer's WorkerW.
    unsafe {
        let _ = SetWindowPos(hwnd(worker), Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    }
}

#[cfg(test)]
mod tests {
    use super::machine::{Do, Input, Machine, Phase};
    use super::*;

    #[test]
    fn no_window_is_clipped_to_its_siblings() {
        use windows::Win32::UI::WindowsAndMessaging::WS_CLIPSIBLINGS;
        assert_eq!(CHILD_STYLE & WS_CLIPSIBLINGS, WINDOW_STYLE(0), "it would be cut out under every widget over it");
    }

    #[test]
    fn a_restart_finds_the_new_desktop_without_taskbar_created() {
        let mut m = Machine::new(SEARCH_FOR_MS);
        assert_eq!(m.step(Input::Wanted(true), 0), vec![Do::Search]);
        assert_eq!(m.step(Input::Look { progman: 10, defview: 11, worker: false }, 5), vec![Do::StopSearch, Do::Prepare(10)]);
        assert_eq!(m.step(Input::Prepared { progman: 10, ok: true }, 400), vec![Do::Place(10)]);
        assert_eq!(m.phase, Phase::Ready { progman: 10 });
        // Explorer restarts: our windows die with Progman.
        assert_eq!(m.step(Input::Lost, 1000), vec![Do::TellLost, Do::Search]);
        // While the old Progman is still found it isn't taken again.
        assert_eq!(m.step(Input::Look { progman: 10, defview: 11, worker: false }, 1010), vec![]);
        assert_eq!(m.step(Input::Look { progman: 0, defview: 0, worker: false }, 1100), vec![]);
        // ~260 ms later the new one is there, DefView too.
        assert_eq!(m.step(Input::Look { progman: 20, defview: 0, worker: false }, 1250), vec![]);
        assert_eq!(m.step(Input::Look { progman: 20, defview: 21, worker: false }, 1260), vec![Do::StopSearch, Do::Prepare(20)]);
        // An answer about another Progman is ignored.
        assert_eq!(m.step(Input::Prepared { progman: 10, ok: true }, 1300), vec![]);
        // 0x052C took 380 ms; placed ~0.65 s after the loss.
        assert_eq!(m.step(Input::Prepared { progman: 20, ok: true }, 1640), vec![Do::Place(20)]);
        // TaskbarCreated 2.6 s later changes nothing.
        assert_eq!(m.step(Input::TaskbarCreated, 3600), vec![]);
        assert_eq!(m.phase, Phase::Ready { progman: 20 });
    }

    #[test]
    fn a_desktop_with_its_worker_is_placed_on_without_0x052c() {
        let mut m = Machine::new(SEARCH_FOR_MS);
        m.step(Input::Wanted(true), 0);
        assert_eq!(m.step(Input::Look { progman: 7, defview: 8, worker: true }, 1), vec![Do::StopSearch, Do::Place(7)]);
        assert_eq!(m.phase, Phase::Ready { progman: 7 });
        // After a restart the new desktop has none yet: then it is sent.
        assert_eq!(m.step(Input::Lost, 10), vec![Do::TellLost, Do::Search]);
        assert_eq!(m.step(Input::Look { progman: 9, defview: 10, worker: false }, 300), vec![Do::StopSearch, Do::Prepare(9)]);
    }

    #[test]
    fn a_slow_or_failed_prepare_still_places() {
        let mut m = Machine::new(SEARCH_FOR_MS);
        m.step(Input::Wanted(true), 0);
        m.step(Input::Look { progman: 1, defview: 2, worker: false }, 1);
        assert_eq!(m.step(Input::Prepared { progman: 1, ok: false }, 2001), vec![Do::Place(1)]);
    }

    #[test]
    fn the_search_gives_up_and_taskbar_created_wakes_it() {
        let mut m = Machine::new(30_000);
        m.step(Input::Wanted(true), 0);
        assert_eq!(m.step(Input::Look { progman: 0, defview: 0, worker: false }, 29_999), vec![]);
        assert_eq!(m.step(Input::Look { progman: 0, defview: 0, worker: false }, 30_000), vec![Do::StopSearch, Do::TellNoDesktop]);
        assert!(matches!(m.phase, Phase::Dormant { .. }));
        assert_eq!(m.step(Input::TaskbarCreated, 60_000), vec![Do::Search]);
        assert_eq!(m.step(Input::Look { progman: 5, defview: 6, worker: false }, 60_050), vec![Do::StopSearch, Do::Prepare(5)]);
    }

    #[test]
    fn wanting_nothing_clears_and_stops() {
        let mut m = Machine::new(SEARCH_FOR_MS);
        m.step(Input::Wanted(true), 0);
        assert_eq!(m.step(Input::Wanted(false), 10), vec![Do::StopSearch, Do::Clear]);
        assert_eq!(m.phase, Phase::Idle);
        assert_eq!(m.step(Input::Wanted(false), 20), vec![]);
        // A loss after clearing is nothing.
        assert_eq!(m.step(Input::Lost, 30), vec![]);
    }

    #[test]
    fn new_wants_while_ready_place_again() {
        let mut m = Machine::new(SEARCH_FOR_MS);
        m.step(Input::Wanted(true), 0);
        m.step(Input::Look { progman: 1, defview: 2, worker: false }, 1);
        m.step(Input::Prepared { progman: 1, ok: true }, 2);
        assert_eq!(m.step(Input::Wanted(true), 3), vec![Do::Place(1)]);
    }

    #[test]
    fn a_loss_while_preparing_searches_again() {
        let mut m = Machine::new(SEARCH_FOR_MS);
        m.step(Input::Wanted(true), 0);
        m.step(Input::Look { progman: 1, defview: 2, worker: false }, 1);
        assert_eq!(m.step(Input::Lost, 2), vec![Do::TellLost, Do::Search]);
        assert_eq!(m.phase, Phase::Searching { since: 2, gone: 1 });
    }

    #[test]
    fn the_order_rule() {
        use Sibling::*;
        let a = Ours(Layer::AboveIcons);
        let b = Ours(Layer::BelowIcons);
        assert!(order_ok(&[a, DefView, b, WorkerW]));
        assert!(order_ok(&[DefView, b, b, WorkerW]));
        assert!(order_ok(&[a, a, DefView, WorkerW]));
        assert!(order_ok(&[DefView, WorkerW]));
        // The WorkerW above ours hides ours.
        assert!(!order_ok(&[DefView, WorkerW, b]));
        // A below-icons window above DefView covers the icons.
        assert!(!order_ok(&[b, DefView, WorkerW]));
        assert!(!order_ok(&[DefView, a, WorkerW]));
        // No DefView: not the desktop we know.
        assert!(!order_ok(&[b, WorkerW]));
        // Explorer's other children may follow the WorkerW.
        assert!(order_ok(&[DefView, b, WorkerW, Other]));
    }

    #[test]
    fn screens_left_of_the_main_one_have_negative_corners() {
        // The virtual screen starts at (-1920, -200): Progman's client (0, 0).
        let r = Rect { x: -1920, y: 0, w: 1920, h: 1080 };
        assert_eq!(to_parent(r, (-1920, -200)), Rect { x: 0, y: 200, w: 1920, h: 1080 });
        let main = Rect { x: 0, y: 0, w: 2560, h: 1600 };
        assert_eq!(to_parent(main, (-1920, -200)), Rect { x: 1920, y: 200, w: 2560, h: 1600 });
    }
}
