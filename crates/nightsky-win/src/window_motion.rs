//! Other apps' windows as Project Night Sky moves them from outside: what it's asked to
//! do to one (minimize, restore, close, place), the events that say an app
//! did it itself, the X button and Alt+F4 heard a moment before a window
//! closes, Windhawk's own window effects, and where a window let go snaps.
//!
//! Nothing here goes inside another program. A window is only watched, asked
//! the way its own title bar asks it, and moved the way Windows moves it.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, RwLock};
use std::time::Instant;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART,
    EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

/// A window's edges on screen, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub fn moved(&self, dx: i32, dy: i32) -> Self {
        Self::new(self.left + dx, self.top + dy, self.right + dx, self.bottom + dy)
    }

    pub fn is_empty(&self) -> bool {
        self.width() <= 0 || self.height() <= 0
    }
}

impl From<RECT> for Rect {
    fn from(r: RECT) -> Self {
        Self::new(r.left, r.top, r.right, r.bottom)
    }
}

/// What Project Night Sky is about to do to a window, asked of whoever moves windows
/// first. They answer whether they took it over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Minimize it: taken over, it flies into the dock and is minimized there.
    Minimize(isize),
    /// Bring it back from minimized: taken over, it flies out of the dock and
    /// is brought to the front as it lands.
    Restore(isize),
    /// It's about to be asked to close: its picture is taken first (the
    /// answer comes within 60 ms whatever happens), and if it goes it plays.
    Close(isize),
    /// Move and size it to this rectangle (the whole window, as `SetWindowPos`
    /// takes it): taken over, it glides there, or morphs when its size
    /// changes.
    Place(isize, Rect),
    /// Maximize it, bring it back from maximized, or put it somewhere new
    /// from maximized: taken over, its picture is taken first, then it
    /// changes hidden while its picture morphs to the new place.
    Morph(isize, Change),
    /// It's brought to the front by Project Night Sky's switcher or dock (not from
    /// minimized): taken over, it arrives, growing in and fading up.
    Arrive(isize),
}

/// A change of a window's place or size, done by whoever moves windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Maximize,
    /// Back from maximized.
    Restore,
    /// Back from maximized if it is, then to this whole-window rectangle.
    Outer(Rect),
    /// Back from maximized if it is, then what you see of it here.
    Seen(Rect),
}

impl Change {
    /// Does it: at once, without waiting for the window.
    pub fn apply(self, hwnd: isize) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{IsZoomed, SW_MAXIMIZE, SW_RESTORE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindowAsync};
        let window = HWND(hwnd as *mut _);
        // SAFETY: requests queued for the window's own thread.
        unsafe {
            match self {
                Change::Maximize => ShowWindowAsync(window, SW_MAXIMIZE).as_bool(),
                Change::Restore => ShowWindowAsync(window, SW_RESTORE).as_bool(),
                Change::Outer(r) | Change::Seen(r) => {
                    // Both queued for the window's thread, which does them in turn.
                    if IsZoomed(window).as_bool() {
                        let _ = ShowWindowAsync(window, SW_RESTORE);
                    }
                    let r = match self {
                        Change::Seen(r) => {
                            let (l, t, rr, b) = border_of(frame_of(hwnd));
                            Rect::new(r.left - l, r.top - t, r.right + rr, r.bottom + b)
                        }
                        _ => r,
                    };
                    SetWindowPos(window, None, r.left, r.top, r.width(), r.height(), SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS).is_ok()
                }
            }
        }
    }
}

type Sink = Box<dyn Fn(Ask) -> bool + Send + Sync>;

static SINK: RwLock<Option<Sink>> = RwLock::new(None);

/// Who moves windows; none: everything happens at once, as it always did.
pub fn set_sink(sink: Option<Sink>) {
    if let Ok(mut held) = SINK.write() {
        *held = sink;
    }
}

/// Asks whoever moves windows to take this over; false when nobody does.
pub(crate) fn ask(ask: Ask) -> bool {
    SINK.read().ok().and_then(|held| held.as_ref().map(|sink| sink(ask))).unwrap_or(false)
}

/// Whether a window is one of this program's own.
pub fn ours(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0u32;
    // SAFETY: a plain query; a stale handle gives 0.
    unsafe { GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid)) };
    pid == std::process::id()
}

// Windhawk.

/// Where Windhawk keeps its mods, under `HKLM`, only read.
pub const WINDHAWK_MODS: &str = r"SOFTWARE\Windhawk\Engine\Mods";
/// Windhawk's mod that plays its own minimize, restore and close.
pub const WINDOWS_ANIMATIONS: &str = "windows-animations";
/// Windhawk's mod that slides and snaps windows let go after a drag.
pub const SLICK_ARRANGEMENT: &str = "slick-window-arrangement";

/// Whether a Windhawk mod is installed and on: its key there, and not
/// switched off (`Disabled` is 1 when it is).
pub fn windhawk_on(name: &str) -> bool {
    let key = format!(r"{WINDHAWK_MODS}\{name}");
    mod_on(crate::registry::machine_has(&key), crate::registry::machine_dword(&key, "Disabled"))
}

/// A mod is on when it's installed and not switched off.
fn mod_on(installed: bool, disabled: Option<u32>) -> bool {
    installed && disabled.unwrap_or(0) == 0
}

/// Windhawk's mods key, watched: its event is set when anything under it
/// changes (a mod switched on or off), and stays set until [`Self::changed`]
/// has seen it: a wait on it elsewhere (the fly thread's idle wait) leaves
/// it set, so no change is used up there.
pub struct WindhawkWatch {
    key: windows::Win32::System::Registry::HKEY,
    event: HANDLE,
}

// SAFETY: a registry key handle and an event handle, both usable from any thread.
unsafe impl Send for WindhawkWatch {}

impl WindhawkWatch {
    /// None when Windhawk isn't installed: then there's nothing to watch.
    pub fn new() -> Option<Self> {
        Self::on(windows::Win32::System::Registry::HKEY_LOCAL_MACHINE, WINDHAWK_MODS)
    }

    /// A watch of `path` under `root`.
    fn on(root: windows::Win32::System::Registry::HKEY, path: &str) -> Option<Self> {
        use windows::Win32::Foundation::ERROR_SUCCESS;
        use windows::Win32::System::Registry::{HKEY, KEY_NOTIFY, KEY_READ, RegOpenKeyExW};
        use windows::Win32::System::Threading::CreateEventW;
        let mut key = HKEY::default();
        // SAFETY: opens a key and makes an event, both kept by the watch and closed on drop.
        unsafe {
            if RegOpenKeyExW(root, &windows::core::HSTRING::from(path), None, KEY_READ | KEY_NOTIFY, &mut key) != ERROR_SUCCESS {
                return None;
            }
            // Reset by hand, in `changed`.
            let Ok(event) = CreateEventW(None, true, false, None) else {
                let _ = windows::Win32::System::Registry::RegCloseKey(key);
                return None;
            };
            let watch = Self { key, event };
            watch.again();
            Some(watch)
        }
    }

    /// The event to wait on.
    pub fn event(&self) -> HANDLE {
        self.event
    }

    /// Whether something changed since last asked. The next change is
    /// watched for before this says so, so one made meanwhile isn't missed.
    pub fn changed(&self) -> bool {
        use windows::Win32::Foundation::WAIT_OBJECT_0;
        use windows::Win32::System::Threading::{ResetEvent, WaitForSingleObject};
        // SAFETY: our own event, not waited on.
        if unsafe { WaitForSingleObject(self.event, 0) } != WAIT_OBJECT_0 {
            return false;
        }
        // SAFETY: our own event.
        let _ = unsafe { ResetEvent(self.event) };
        self.again();
        true
    }

    /// Watches for the next change (one change sets the event once).
    fn again(&self) {
        use windows::Win32::System::Registry::{REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME, RegNotifyChangeKeyValue};
        // SAFETY: our own key and event; the thread asking stays (the fly thread).
        let _ = unsafe { RegNotifyChangeKeyValue(self.key, true, REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME, Some(self.event), true) };
    }
}

impl Drop for WindhawkWatch {
    fn drop(&mut self) {
        // SAFETY: handles made in `new`.
        unsafe {
            let _ = windows::Win32::System::Registry::RegCloseKey(self.key);
            let _ = windows::Win32::Foundation::CloseHandle(self.event);
        }
    }
}

// Window events.

/// What happened to a window, as Windows tells everyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Happened {
    MinimizeStart,
    MinimizeEnd,
    MoveSizeStart,
    MoveSizeEnd,
    Hide,
    Destroy,
    Moved,
    /// A window came to the front.
    Foreground,
    /// A window was shown (opened, or shown again).
    Shown,
    /// A window's cloak was lifted (by whoever).
    Uncloaked,
}

/// One event: what, to which window, and when it was heard.
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub what: Happened,
    pub hwnd: isize,
    pub at: Instant,
}

thread_local! {
    static HEARD: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn heard(_hook: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _thread: u32, _time: u32) {
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 || hwnd.is_invalid() {
        return;
    }
    let what = match event {
        EVENT_SYSTEM_MINIMIZESTART => Happened::MinimizeStart,
        EVENT_SYSTEM_MINIMIZEEND => Happened::MinimizeEnd,
        EVENT_SYSTEM_MOVESIZESTART => Happened::MoveSizeStart,
        EVENT_SYSTEM_MOVESIZEEND => Happened::MoveSizeEnd,
        EVENT_OBJECT_HIDE => Happened::Hide,
        EVENT_OBJECT_DESTROY => Happened::Destroy,
        EVENT_OBJECT_LOCATIONCHANGE => Happened::Moved,
        EVENT_SYSTEM_FOREGROUND => Happened::Foreground,
        EVENT_OBJECT_SHOW => Happened::Shown,
        EVENT_OBJECT_UNCLOAKED => Happened::Uncloaked,
        _ => return,
    };
    HEARD.with(|h| h.borrow_mut().push(Event { what, hwnd: hwnd.0 as isize, at: Instant::now() }));
}

/// Event hooks, taken off when dropped. They're heard on the thread that
/// set them, as it reads its messages: [`heard_now`] gives what came.
pub struct Hooks(Vec<HWINEVENTHOOK>);

impl Hooks {
    fn set(ranges: &[(u32, u32)], pid: u32, own: bool) -> Self {
        let flags = if own { WINEVENT_OUTOFCONTEXT } else { WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS };
        // SAFETY: out-of-context hooks into this thread's queue, taken off on drop.
        Self(ranges.iter().map(|&(from, to)| unsafe { SetWinEventHook(from, to, None, Some(heard), pid, 0, flags) }).filter(|h| !h.is_invalid()).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        for hook in self.0.drain(..) {
            // SAFETY: a hook set in `set`.
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }
}

/// What's heard at rest: windows minimizing and coming back, drags starting
/// and ending, and a window coming to the front. They're rare; nothing at
/// rest fires for every move. `own`: this program's own windows too (for
/// checks with windows of their own).
pub fn listen(own: bool) -> Hooks {
    Hooks::set(&[(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MINIMIZEEND)], 0, own)
}

/// Every window being shown, while windows open with an effect. Measured at 0.1
/// a second at rest, and filtered to top-level windows first thing.
pub fn watch_shows(own: bool) -> Hooks {
    // Uncloaks too: Windows lifts its brief cloak of a new window a few ms
    // in, and Project Night Sky's with it, which is cloaked again.
    Hooks::set(&[(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW), (EVENT_OBJECT_UNCLOAKED, EVENT_OBJECT_UNCLOAKED)], 0, own)
}

/// A window of process `pid` hiding or going, while a close is waited for.
pub fn watch_closing(pid: u32, own: bool) -> Hooks {
    Hooks::set(&[(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE)], pid, own)
}

/// Windows of process `pid` moving, while one is dragged.
pub fn watch_moving(pid: u32, own: bool) -> Hooks {
    Hooks::set(&[(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE)], pid, own)
}

/// What the hooks on this thread heard since last asked.
pub fn heard_now() -> Vec<Event> {
    HEARD.with(|h| std::mem::take(&mut *h.borrow_mut()))
}

/// The process a window is of (0: none).
pub fn process_of(hwnd: isize) -> u32 {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0u32;
    // SAFETY: a plain query.
    unsafe { GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid)) };
    pid
}

// Closes and changes heard before they happen.

/// A close or a change of size about to happen, heard as it's asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caught {
    /// A press on what may close a window: its X, whoever draws it, its
    /// icon (a double-click closes), or something in its menu.
    CloseButton(isize),
    /// Ctrl+W or Ctrl+Q, with this window in front: many apps close on them.
    CloseKeys(isize),
    /// Alt went down on its own, with this window in front: Alt+F4 may follow.
    AltDown(isize),
    /// Alt+F4, with this window in front.
    AltF4(isize),
    /// Alt came back up.
    AltUp,
    /// A press on a window's title bar (a drag or a double-click may
    /// follow) or its maximize button: what it pressed (`HTCAPTION`,
    /// `HTMAXBUTTON`).
    Press(isize, isize),
    /// The pointer came to rest on a window's maximize button: its Snap
    /// Layouts may be picked.
    MaxHover(isize),
    /// Win went down with this window in front: Win and an arrow may follow.
    WinDown(isize),
}

/// What's listened for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Catching {
    /// X buttons, menus, Alt, Alt+F4, Ctrl+W and Ctrl+Q.
    pub closes: bool,
    /// Title-bar and maximize-button presses, the maximize button hovered,
    /// and Win going down.
    pub changes: bool,
}

type CatchSink = Box<dyn Fn(Caught) + Send + Sync>;

static CATCH: RwLock<Option<CatchSink>> = RwLock::new(None);
static CLOSES: AtomicBool = AtomicBool::new(false);
static CHANGES: AtomicBool = AtomicBool::new(false);
/// The low-level mouse hook's thread (0: off).
static MOUSE_THREAD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Where a press (or a pause of the pointer, false) is sent to be
/// hit-tested, away from the hook.
static PRESSES: Mutex<Option<Sender<(POINT, bool)>>> = Mutex::new(None);
static ALT_HELD: AtomicBool = AtomicBool::new(false);
static WIN_HELD: AtomicBool = AtomicBool::new(false);
/// The window an Alt+F4 was last heard on, so a held F4's repeats say it once.
static LAST_F4: AtomicIsize = AtomicIsize::new(0);
/// When the pointer's place was last sent on (ms, the hook's clock).
static LAST_MOVE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// How often the pointer's place is asked about while it moves, at most:
/// a maximize button is hovered for far longer than this before Snap
/// Layouts show.
const MOVE_EVERY_MS: u32 = 60;

fn caught(what: Caught) {
    if let Ok(held) = CATCH.read() {
        if let Some(sink) = held.as_ref() {
            sink(what);
        }
    }
}

/// Starts or stops hearing what's asked for in `wants`: closes (presses on X
/// buttons, from a low-level mouse hook that only notes where a press went
/// down and hands it on, and Alt+F4, from the keyboard hook Project Night Sky already
/// runs), and changes of size a moment before they happen (title-bar and maximize-
/// button presses, the pointer pausing on a maximize button, Win going
/// down). Nothing is ever held: a press or a key goes on as it came.
pub fn catch(sink: Option<CatchSink>, wants: Catching) {
    let on = sink.is_some() && (wants.closes || wants.changes);
    CLOSES.store(on && wants.closes, Ordering::Relaxed);
    CHANGES.store(on && wants.changes, Ordering::Relaxed);
    if let Ok(mut held) = CATCH.write() {
        *held = if on { sink } else { None };
    }
    crate::alt_tab::set_close_keys(on);
    let running = MOUSE_THREAD.load(Ordering::Acquire);
    if !on {
        if running != 0 {
            MOUSE_THREAD.store(0, Ordering::Release);
            // SAFETY: asks the hook's thread to end.
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW(running, windows::Win32::UI::WindowsAndMessaging::WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
        if let Ok(mut presses) = PRESSES.lock() {
            *presses = None;
        }
        return;
    }
    if running != 0 {
        return;
    }
    let (tx, rx) = channel::<(POINT, bool)>();
    if let Ok(mut presses) = PRESSES.lock() {
        *presses = Some(tx);
    }
    let _ = std::thread::Builder::new().name("nightsky-close-hit".into()).spawn(move || {
        let mut hovered = 0isize;
        while let Ok(first) = rx.recv() {
            // Pauses of the pointer pile up behind a slow app: only the
            // latest counts, and every press.
            let mut asks = vec![first];
            asks.extend(rx.try_iter());
            let last_pause = asks.iter().rposition(|(_, press)| !press);
            for (i, (at, press)) in asks.into_iter().enumerate() {
                if !press && Some(i) != last_pause {
                    continue;
                }
                let Some((root, hit)) = part_at(at) else {
                    hovered = 0;
                    continue;
                };
                if press {
                    pressed_on(root, hit, at);
                } else {
                    hovered = rested_on(root, hit, hovered);
                }
            }
        }
    });
    let (ready, started) = channel();
    let spawned = std::thread::Builder::new().name("nightsky-close-catch".into()).spawn(move || {
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL};
        // SAFETY: the hook lives and ends on this thread, whose message loop runs it.
        unsafe {
            let module = GetModuleHandleW(None).ok();
            let Ok(hook) = SetWindowsHookExW(WH_MOUSE_LL, Some(pressed), module.map(Into::into), 0) else {
                let _ = ready.send(());
                return;
            };
            MOUSE_THREAD.store(GetCurrentThreadId(), Ordering::Release);
            let _ = ready.send(());
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
            let _ = UnhookWindowsHookEx(hook);
        }
    });
    if spawned.is_ok() {
        let _ = started.recv_timeout(std::time::Duration::from_secs(1));
    }
}

/// How far down a title bar an app draws itself reaches, at 96 DPI.
const DRAWN_BAR: f32 = 56.0;
/// How far in from the right its X may reach, and from the left (some put
/// it there, as on a Mac).
const DRAWN_X: (f32, f32) = (64.0, 32.0);
/// The part of that no other button of the bar reaches into.
const DRAWN_X_ALONE: f32 = 32.0;

/// Where a press is on a window that draws its whole frame itself, at 96
/// DPI: from its left, its right and its top, as you see it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drawn {
    left: f32,
    right: f32,
    top: f32,
}

/// What a press on `hit` of a window may lead to: whether it may close, and
/// the title-bar part it's as good as, if it may change size.
///
/// Most windows say which part is their X. One that draws its own frame
/// (Project Night Sky's, and many made with web pages) says "content" for all of it, so
/// for those (`drawn`) it's where the press is that counts. Guessing wrong
/// costs a picture nobody sees: nothing plays unless the window goes.
fn may_lead_to(hit: isize, drawn: Option<Drawn>) -> (bool, Option<isize>) {
    use windows::Win32::UI::WindowsAndMessaging::{HTCAPTION, HTCLIENT, HTCLOSE, HTMAXBUTTON, HTSYSMENU};
    const X: isize = HTCLOSE as isize;
    const ICON: isize = HTSYSMENU as isize;
    const MAX: isize = HTMAXBUTTON as isize;
    const BAR: isize = HTCAPTION as isize;
    const CONTENT: isize = HTCLIENT as isize;
    match (hit, drawn) {
        (X | ICON, _) => (true, None),
        (MAX | BAR, _) => (false, Some(hit)),
        (CONTENT, Some(at)) if (0.0..DRAWN_BAR).contains(&at.top) => {
            let closes = at.right < DRAWN_X.0 || at.left < DRAWN_X.1;
            (closes, (at.right >= DRAWN_X_ALONE).then_some(BAR))
        }
        _ => (false, None),
    }
}

/// Where `at` is on `root`, if that's near its top and it draws its own
/// frame: asked for the corner where every other window has its X, it says
/// that's content too.
fn drawn_at(root: isize, at: POINT) -> Option<Drawn> {
    use windows::Win32::UI::WindowsAndMessaging::HTCLIENT;
    let (seen, scale) = (visible(root)?, scale_of(root));
    let far = |px: i32| px as f32 / scale;
    let drawn = Drawn { left: far(at.x - seen.left), right: far(seen.right - at.x), top: far(at.y - seen.top) };
    if !(0.0..DRAWN_BAR).contains(&drawn.top) {
        return None;
    }
    let corner = POINT { x: seen.right - (22.0 * scale) as i32, y: seen.top + (15.0 * scale) as i32 };
    (hit_test(root, corner)? == HTCLIENT as isize).then_some(drawn)
}

/// Whether `hwnd` is an open menu (a window's, or one an app put up).
fn is_menu(hwnd: isize) -> bool {
    let mut name = [0u16; 16];
    // SAFETY: a plain query into a local buffer; a stale handle gives 0.
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(HWND(hwnd as *mut _), &mut name) };
    String::from_utf16_lossy(&name[..n.max(0) as usize]) == "#32768"
}

/// Says what a press at `at`, on `hit` of `root`, may lead to.
fn pressed_on(root: isize, hit: isize, at: POINT) {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, HTCLIENT};
    let (closes, changes) = (CLOSES.load(Ordering::Relaxed), CHANGES.load(Ordering::Relaxed));
    if is_menu(root) {
        // Close, Exit or anything else in it: it's the window in front's.
        if closes {
            // SAFETY: no arguments.
            caught(Caught::CloseButton(unsafe { GetForegroundWindow() }.0 as isize));
        }
        return;
    }
    let drawn = if hit == HTCLIENT as isize { drawn_at(root, at) } else { None };
    let (may_close, part) = may_lead_to(hit, drawn);
    if closes && may_close {
        caught(Caught::CloseButton(root));
    }
    if let Some(part) = part.filter(|_| changes) {
        caught(Caught::Press(root, part));
    }
}

/// The pointer rests on `hit` of `root`: the window whose maximize button
/// that is (0: none), said once.
fn rested_on(root: isize, hit: isize, hovered: isize) -> isize {
    use windows::Win32::UI::WindowsAndMessaging::HTMAXBUTTON;
    if !(CHANGES.load(Ordering::Relaxed) && hit == HTMAXBUTTON as isize) {
        return 0;
    }
    if hovered != root {
        caught(Caught::MaxHover(root));
    }
    root
}

unsafe extern "system" fn pressed(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, HC_ACTION, MSLLHOOKSTRUCT, WM_LBUTTONDOWN, WM_MOUSEMOVE};
    if code == HC_ACTION as i32 {
        let message = wparam.0 as u32;
        let press = message == WM_LBUTTONDOWN;
        // SAFETY: for HC_ACTION, `lparam` points at the event's details.
        let event = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let pause = message == WM_MOUSEMOVE && CHANGES.load(Ordering::Relaxed) && {
            let last = LAST_MOVE.load(Ordering::Relaxed);
            event.time.wrapping_sub(last) >= MOVE_EVERY_MS && LAST_MOVE.compare_exchange(last, event.time, Ordering::Relaxed, Ordering::Relaxed).is_ok()
        };
        if press || pause {
            if let Ok(presses) = PRESSES.try_lock() {
                if let Some(tx) = presses.as_ref() {
                    let _ = tx.send((event.pt, press));
                }
            }
        }
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// The window at `at` (its root) and what part of it is there, as the
/// window itself says (asked with a time limit, so a hung app holds
/// nothing). None over one of ours or nothing.
fn part_at(at: POINT) -> Option<(isize, isize)> {
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, HTCLIENT, HTTRANSPARENT, WindowFromPoint};
    // SAFETY: plain queries and a time-limited message to the window under the point.
    unsafe {
        let under = WindowFromPoint(at);
        if under.is_invalid() {
            return None;
        }
        let root = GetAncestor(under, GA_ROOT);
        if root.is_invalid() || ours(root.0 as isize) {
            return None;
        }
        let ask = |hwnd: HWND| hit_test(hwnd.0 as isize, at);
        let mut hit = ask(under)?;
        // A child (a title bar an app draws itself) may pass it to its window.
        if (hit == HTCLIENT as isize || hit == HTTRANSPARENT as isize) && under != root {
            hit = ask(root)?;
        }
        Some((root.0 as isize, hit))
    }
}

/// What part of `hwnd` is at `at` on screen (in this program's own
/// coordinates, the screen's real pixels), as the window itself says:
/// asked with a time limit, so a hung app holds nothing. An old app that
/// doesn't know the screen is scaled gets the point in its own smaller
/// coordinates: Windows changes it on the way (seen at 125%), so it's sent
/// as it is.
pub fn hit_test(hwnd: isize, at: POINT) -> Option<isize> {
    use windows::Win32::UI::WindowsAndMessaging::{SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT, SendMessageTimeoutW, WM_NCHITTEST};
    let point = LPARAM((((at.y as u16) as isize) << 16) | (at.x as u16) as isize);
    let mut answer = 0usize;
    // SAFETY: a time-limited message to a window; a stale one just fails.
    unsafe { (SendMessageTimeoutW(HWND(hwnd as *mut _), WM_NCHITTEST, WPARAM(0), point, SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT, 100, Some(&mut answer)).0 != 0).then_some(answer as isize) }
}

/// A key the keyboard hook heard, while closes or changes are caught: Alt
/// going down on its own, F4 with Alt, Alt coming up, W or Q with Ctrl, Win
/// going down. Never takes the key.
pub(crate) fn heard_key(vk: u16, down: bool, alt: bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_F4, VK_LMENU, VK_LWIN, VK_MENU, VK_RMENU, VK_RWIN};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let is_alt = [VK_MENU.0, VK_LMENU.0, VK_RMENU.0].contains(&vk);
    let is_win = vk == VK_LWIN.0 || vk == VK_RWIN.0;
    // SAFETY: no arguments.
    let front = || unsafe { GetForegroundWindow() }.0 as isize;
    if is_win {
        if !down {
            WIN_HELD.store(false, Ordering::Relaxed);
        } else if !WIN_HELD.swap(true, Ordering::Relaxed) && CHANGES.load(Ordering::Relaxed) {
            caught(Caught::WinDown(front()));
        }
        return;
    }
    if !CLOSES.load(Ordering::Relaxed) {
        return;
    }
    if is_alt && down {
        if !ALT_HELD.swap(true, Ordering::Relaxed) {
            LAST_F4.store(0, Ordering::Relaxed);
            caught(Caught::AltDown(front()));
        }
    } else if is_alt {
        ALT_HELD.store(false, Ordering::Relaxed);
        caught(Caught::AltUp);
    } else if vk == VK_F4.0 && down && alt {
        let hwnd = front();
        if LAST_F4.swap(hwnd, Ordering::Relaxed) != hwnd {
            caught(Caught::AltF4(hwnd));
        }
    } else if down && !alt && [u16::from(b'W'), u16::from(b'Q')].contains(&vk) {
        // Not with Alt: AltGr is Ctrl and Alt, and types @ on some keyboards.
        // SAFETY: a plain query of the keyboard.
        if unsafe { GetAsyncKeyState(i32::from(VK_CONTROL.0)) } < 0 {
            caught(Caught::CloseKeys(front()));
        }
    }
}

// Where a window goes.

/// A window as you see it, without its invisible resize border.
pub fn visible(hwnd: isize) -> Option<Rect> {
    use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    let mut r = RECT::default();
    // SAFETY: reads into a local rect.
    unsafe { DwmGetWindowAttribute(HWND(hwnd as *mut _), DWMWA_EXTENDED_FRAME_BOUNDS, (&mut r as *mut RECT).cast(), size_of::<RECT>() as u32) }.ok()?;
    let r = Rect::from(r);
    (!r.is_empty()).then_some(r)
}

/// A window's rectangle, invisible border and all.
pub fn outer(hwnd: isize) -> Option<Rect> {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let mut r = RECT::default();
    // SAFETY: reads into a local rect.
    unsafe { GetWindowRect(HWND(hwnd as *mut _), &mut r) }.ok()?;
    Some(Rect::from(r))
}

/// The screen a window is on: its whole area and its free area.
pub fn screen_of(hwnd: isize) -> Option<(isize, Rect, Rect)> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: monitor queries with an initialised out struct.
    unsafe {
        let monitor = MonitorFromWindow(HWND(hwnd as *mut _), MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).as_bool().then(|| (monitor.0 as isize, Rect::from(info.rcMonitor), Rect::from(info.rcWork)))
    }
}

/// Whether a window has its screen to itself (a game, a film, a browser in
/// full screen): it covers the whole screen (`seen`: where it is, or for a
/// minimized one where it comes back to), and isn't just maximized. A
/// maximized window covers it too when nothing keeps a part of it free (a
/// taskbar that hides, or none).
pub fn full_screen(hwnd: isize, seen: Rect, screen: Rect) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GWL_STYLE, GetWindowLongW, GetWindowPlacement, IsIconic, IsZoomed, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED};
    if !(seen.left <= screen.left && seen.top <= screen.top && seen.right >= screen.right && seen.bottom >= screen.bottom) {
        return false;
    }
    let window = HWND(hwnd as *mut _);
    let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: plain queries, the placement read into a local struct sized as told.
    let (maximized, style) = unsafe {
        let maximized = IsZoomed(window).as_bool() || (IsIconic(window).as_bool() && GetWindowPlacement(window, &mut place).is_ok() && place.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0);
        (maximized, GetWindowLongW(window, GWL_STYLE) as u32)
    };
    !(maximized && framed(style))
}

/// Whether a window's style gives it a frame: its title bar or its sizing
/// border. A program that takes the whole screen drops both (as Chrome's
/// full screen does); a maximized window keeps them.
fn framed(style: u32) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{WS_CAPTION, WS_THICKFRAME};
    style & WS_CAPTION.0 == WS_CAPTION.0 || style & WS_THICKFRAME.0 != 0
}

/// A restored place as Windows keeps it, in the free area's own
/// coordinates, on screen; a window that was maximized fills the free area.
pub fn on_screen(normal: Rect, maximized: bool, screen: Rect, work: Rect) -> Rect {
    if maximized {
        return work;
    }
    normal.moved(work.left - screen.left, work.top - screen.top)
}

/// A stretch of an edge you can see: `at` across it, from `from` to `to`
/// along it (a side's x and its top and bottom; a top's y and its left and
/// right).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub at: i32,
    pub from: i32,
    pub to: i32,
}

/// The edges a window may snap to on its screen: other windows' sides
/// (`upright`) and tops and bottoms (`level`) where you can see them, each
/// with its window, and the screen's free area.
#[derive(Clone, Debug, Default)]
pub struct Edges {
    pub upright: Vec<(isize, Line)>,
    pub level: Vec<(isize, Line)>,
    pub work: Rect,
}

/// Stretches shorter than this (pixels) are left out: a sliver between
/// two windows isn't an edge you'd aim for.
const SHORTEST: i32 = 8;

/// `from..to` less the stretches in `cut`, each `(from, to)`.
fn less(from: i32, to: i32, cut: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut left = vec![(from, to)];
    for &(c0, c1) in cut {
        left = left
            .into_iter()
            .flat_map(|(a, b)| {
                if c1 <= a || c0 >= b {
                    vec![(a, b)]
                } else {
                    [(a, c0.max(a)), (c1.min(b), b)].into_iter().filter(|(x, y)| y > x).collect()
                }
            })
            .collect();
    }
    left.retain(|(a, b)| b - a >= SHORTEST);
    left
}

/// The edges you can see of the windows in `stack` (top first, each as you
/// see it), `skip` (the one moving) left out of it: an edge under a window
/// above is hidden there. A window covering the whole free area `work` (a
/// maximized one, the desktop) hides what's under it but gives no edges.
pub fn seen_lines(stack: &[(isize, Rect)], skip: isize, work: Rect) -> Edges {
    let mut edges = Edges { work, ..Edges::default() };
    let full = |r: &Rect| r.left <= work.left && r.top <= work.top && r.right >= work.right && r.bottom >= work.bottom;
    let mut above: Vec<Rect> = Vec::new();
    for &(h, r) in stack {
        if h == skip {
            continue;
        }
        if !full(&r) {
            for x in [r.left, r.right] {
                let cut: Vec<(i32, i32)> = above.iter().filter(|a| a.left < x && x < a.right).map(|a| (a.top, a.bottom)).collect();
                edges.upright.extend(less(r.top, r.bottom, &cut).into_iter().map(|(from, to)| (h, Line { at: x, from, to })));
            }
            for y in [r.top, r.bottom] {
                let cut: Vec<(i32, i32)> = above.iter().filter(|a| a.top < y && y < a.bottom).map(|a| (a.left, a.right)).collect();
                edges.level.extend(less(r.left, r.right, &cut).into_iter().map(|(from, to)| (h, Line { at: y, from, to })));
            }
        }
        above.push(r);
    }
    edges
}

/// The windows showing on `hwnd`'s screen, top first, each as you see it
/// (`hwnd` among them), and that screen's free area.
pub fn stack_of(hwnd: isize) -> (Vec<(isize, Rect)>, Rect) {
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GWL_EXSTYLE, GetWindowLongW, IsIconic, IsWindowVisible, WS_EX_TOOLWINDOW};
    let Some((monitor, _, work)) = screen_of(hwnd) else { return (Vec::new(), Rect::default()) };
    struct Walk {
        monitor: isize,
        found: Vec<(isize, Rect)>,
    }
    unsafe extern "system" fn each(window: HWND, data: LPARAM) -> windows::core::BOOL {
        // SAFETY: `data` points at the walk below for the whole enumeration.
        let walk = unsafe { &mut *(data.0 as *mut Walk) };
        let h = window.0 as isize;
        // SAFETY: plain window queries.
        let shows = unsafe {
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
            IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() && cloaked == 0 && GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0 && !crate::focus::posing(window)
        };
        if shows && screen_of(h).is_some_and(|(m, ..)| m == walk.monitor) {
            if let Some(r) = visible(h) {
                walk.found.push((h, r));
            }
        }
        windows::core::BOOL(1)
    }
    let mut walk = Walk { monitor, found: Vec::new() };
    // SAFETY: the callback only touches `walk`, which outlives the call.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut walk as *mut Walk as isize));
    }
    (walk.found, work)
}

/// What a window moving or sized on its screen may snap to: the edges you
/// can see there of every other window, and the screen's free area.
pub fn seen_edges(hwnd: isize) -> Edges {
    let (stack, work) = stack_of(hwnd);
    seen_lines(&stack, hwnd, work)
}

/// Whether a line along `from..to` lies within `reach` of `a0..a1`.
fn beside(a0: i32, a1: i32, l: &Line, reach: i32) -> bool {
    a0 < l.to + reach && l.from < a1 + reach
}

/// The nearest of `candidates` within `reach`, or 0.
fn nearest(candidates: impl Iterator<Item = i32>, reach: i32) -> i32 {
    candidates.filter(|d| d.abs() <= reach).min_by_key(|d| d.abs()).unwrap_or(0)
}

/// How far to move `moving` (as you see it) so an edge of it meets the
/// nearest line within `reach` beside it (an upright one for its sides, a
/// level one for its top and bottom), or the free area's edge. Each way is
/// worked out on its own.
pub fn snap_to(moving: Rect, upright: &[Line], level: &[Line], work: Rect, reach: i32) -> (i32, i32) {
    if reach <= 0 {
        return (0, 0);
    }
    let xs = [work.left - moving.left, work.right - moving.right]
        .into_iter()
        .chain(upright.iter().filter(|l| beside(moving.top, moving.bottom, l, reach)).flat_map(|l| [l.at - moving.left, l.at - moving.right]));
    let ys = [work.top - moving.top, work.bottom - moving.bottom]
        .into_iter()
        .chain(level.iter().filter(|l| beside(moving.left, moving.right, l, reach)).flat_map(|l| [l.at - moving.top, l.at - moving.bottom]));
    (nearest(xs, reach), nearest(ys, reach))
}

/// Which sides of a window are being dragged as it's sized.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sides {
    pub left: bool,
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
}

/// The smallest a window is sized to by a snap, pixels.
const NARROWEST: i32 = 64;

/// `sizing` (as you see it) with each side in `sides` on the nearest line
/// within `reach` beside it, or the free area's edge; the other sides stay.
pub fn snap_sides(sizing: Rect, sides: Sides, upright: &[Line], level: &[Line], work: Rect, reach: i32) -> Rect {
    if reach <= 0 {
        return sizing;
    }
    let mut r = sizing;
    let across = |at: i32, edge: i32, lines: &[Line], a0: i32, a1: i32| edge + nearest([at - edge].into_iter().chain(lines.iter().filter(|l| beside(a0, a1, l, reach)).map(|l| l.at - edge)), reach);
    if sides.left {
        r.left = across(work.left, sizing.left, upright, sizing.top, sizing.bottom).min(r.right - NARROWEST);
    }
    if sides.right {
        r.right = across(work.right, sizing.right, upright, sizing.top, sizing.bottom).max(r.left + NARROWEST);
    }
    if sides.top {
        r.top = across(work.top, sizing.top, level, sizing.left, sizing.right).min(r.bottom - NARROWEST);
    }
    if sides.bottom {
        r.bottom = across(work.bottom, sizing.bottom, level, sizing.left, sizing.right).max(r.top + NARROWEST);
    }
    r
}

/// How far to move `moving` (as you see it) so an edge of it meets the
/// nearest edge within `reach` of the windows `others` (all of them seen
/// whole), or the free area's.
pub fn snap(moving: Rect, others: &[Rect], work: Rect, reach: i32) -> (i32, i32) {
    let upright: Vec<Line> = others.iter().flat_map(|o| [Line { at: o.left, from: o.top, to: o.bottom }, Line { at: o.right, from: o.top, to: o.bottom }]).collect();
    let level: Vec<Line> = others.iter().flat_map(|o| [Line { at: o.top, from: o.left, to: o.right }, Line { at: o.bottom, from: o.left, to: o.right }]).collect();
    snap_to(moving, &upright, &level, work, reach)
}

/// Where Windows' own snapping takes a dragged window instead of Project Night Sky:
/// the pointer `at` on an edge of its screen `screen` with no other screen
/// past it (`open`: left, top, right; Windows snaps it to a side, a corner
/// or maximized), or Windows' Snap bar showing.
pub fn windows_snaps_here(at: (i32, i32), screen: Rect, open: [bool; 3], scale: f32, bar: bool) -> bool {
    let edge = (2.0 * scale).round() as i32;
    bar || (open[0] && at.0 <= screen.left + edge) || (open[1] && at.1 <= screen.top + edge) || (open[2] && at.0 >= screen.right - 1 - edge)
}

/// Whether the pointer at `at` is where Windows' own snapping takes over a
/// window dragged on its screen (see [`windows_snaps_here`]).
pub fn windows_snapping(at: (i32, i32)) -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
    let p = POINT { x: at.0, y: at.1 };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: monitor queries with an initialised out struct.
    let monitor = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return false;
    }
    let screen = Rect::from(info.rcMonitor);
    // SAFETY: plain queries.
    let none_past = |x: i32, y: i32| unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) }.is_invalid();
    let open = [none_past(screen.left - 4, at.1), none_past(at.0, screen.top - 4), none_past(screen.right + 4, at.1)];
    let scale = {
        use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
        let (mut x, mut y) = (96u32, 96u32);
        // SAFETY: a plain query into locals.
        let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
        x as f32 / 96.0
    };
    let bar = at.1 < screen.top + screen.height() / 2 && snap_bar_at(screen).is_some_and(|r| (r.left..r.right).contains(&at.0) && (r.top..r.bottom).contains(&at.1));
    windows_snaps_here(at, screen, open, scale, bar)
}

/// Where Windows' Snap bar (the layouts that come down from the top of
/// the screen as a window is dragged up) takes a window let go of on
/// `screen`, if anywhere: Explorer's XAML host across the top of the
/// screen is there through every drag, with a thin hint of the bar at the
/// top middle (it takes what's let go over it), and once the bar has come
/// down Windows has the whole host. Only UI Automation sees which.
fn snap_bar_at(screen: Rect) -> Option<Rect> {
    let hosts = snap_bar_hosts(screen);
    if hosts.is_empty() { None } else { snap_bar_in(hosts) }
}

/// Explorer's Snap bar hosts on `screen` (one from a drag before can be
/// left, empty).
fn snap_bar_hosts(screen: Rect) -> Vec<isize> {
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, IsWindowVisible};
    let mut after = None;
    let mut hosts = Vec::new();
    for _ in 0..64 {
        // SAFETY: walks top-level windows of one class; a plain query.
        let Ok(w) = (unsafe { FindWindowExW(None, after, windows::core::w!("XamlExplorerHostIslandWindow"), None) }) else { break };
        // Explorer keeps the bar's window when it's put away, cloaked.
        let mut cloaked = 0u32;
        // SAFETY: plain queries into a local of the size told.
        if unsafe { IsWindowVisible(w) }.as_bool()
            && unsafe { DwmGetWindowAttribute(w, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4) }.is_ok()
            && cloaked == 0
            && let Some(r) = outer(w.0 as isize)
            && snap_bar_shape(r, screen)
            && explorers(w.0 as isize)
        {
            hosts.push(w.0 as isize);
        }
        after = Some(w);
    }
    hosts
}

/// Where the Snap bar hosts take a window let go of (the bar's hint and a
/// little around it, or all of a host the bar has come down in), as last
/// heard: UI Automation is asked on a thread of its own
/// (never one with windows, whose calls back could wait on it), at most
/// every 40 ms, and the answer is the last one it gave.
fn snap_bar_in(hosts: Vec<isize>) -> Option<Rect> {
    /// The bar's hint is thinner than this (at 100%); the bar, taller.
    const BAR_HINT: f32 = 20.0;
    /// How far around the hint Windows takes a window let go of, at 100%.
    const BAR_MARGIN: f32 = 12.0;
    use std::sync::atomic::AtomicU64;
    use std::sync::{Mutex, OnceLock, mpsc};
    type Hosts = Vec<isize>;
    static ASKS: OnceLock<Mutex<mpsc::Sender<Hosts>>> = OnceLock::new();
    static SHOWS: Mutex<Option<(Hosts, Rect)>> = Mutex::new(None);
    static ASKED: AtomicU64 = AtomicU64::new(0);
    static ZERO: OnceLock<std::time::Instant> = OnceLock::new();
    let now = ZERO.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1;
    let asks = ASKS.get_or_init(|| {
        let (asks, inbox) = mpsc::channel::<Hosts>();
        let _ = std::thread::Builder::new().name("nightsky-snap-bar".into()).spawn(move || {
            use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
            use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, TreeScope_Descendants};
            // SAFETY: COM for this thread, which keeps its object until it
            // ends; screen pixels for it, as the bar's places are wanted in.
            unsafe {
                let _ = windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let Ok(uia) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else { return };
                let Ok(any) = uia.CreateTrueCondition() else { return };
                while let Ok(mut hosts) = inbox.recv() {
                    hosts = inbox.try_iter().last().unwrap_or(hosts);
                    let mut shows: Option<Rect> = None;
                    for &host in &hosts {
                        let Ok(all) = uia.ElementFromHandle(HWND(host as *mut _)).and_then(|e| e.FindAll(TreeScope_Descendants, &any)) else { continue };
                        let mut here: Option<Rect> = None;
                        for i in 0..all.Length().unwrap_or(0) {
                            let Ok(e) = all.GetElement(i) else { continue };
                            // The input site is a window over the whole host, not what it shows.
                            if e.CurrentClassName().is_ok_and(|c| c.to_string().starts_with("Windows.UI.Input.InputSite")) || e.CurrentIsOffscreen().is_ok_and(|o| o.as_bool()) {
                                continue;
                            }
                            let r = Rect::from(e.CurrentBoundingRectangle().unwrap_or_default());
                            if r.is_empty() {
                                continue;
                            }
                            here = Some(here.map_or(r, |s| Rect::new(s.left.min(r.left), s.top.min(r.top), s.right.max(r.right), s.bottom.max(r.bottom))));
                        }
                        let Some(here) = here else { continue };
                        let scale = scale_of(host);
                        let takes = if here.height() as f32 > BAR_HINT * scale {
                            outer(host).unwrap_or(here)
                        } else {
                            let m = (BAR_MARGIN * scale) as i32;
                            Rect::new(here.left - m, here.top - m, here.right + m, here.bottom + m)
                        };
                        shows = Some(shows.map_or(takes, |s| Rect::new(s.left.min(takes.left), s.top.min(takes.top), s.right.max(takes.right), s.bottom.max(takes.bottom))));
                    }
                    if let Ok(mut s) = SHOWS.lock() {
                        *s = shows.map(|r| (hosts, r));
                    }
                }
            }
        });
        Mutex::new(asks)
    });
    if now.saturating_sub(ASKED.load(Ordering::Acquire)) >= 40 {
        ASKED.store(now, Ordering::Release);
        if let Ok(asks) = asks.lock() {
            let _ = asks.send(hosts.clone());
        }
    }
    SHOWS.lock().ok().and_then(|s| s.as_ref().filter(|(h, _)| *h == hosts).map(|&(_, r)| r))
}

/// Whether a window at `r` has the Snap bar's shape on `screen`.
fn snap_bar_shape(r: Rect, screen: Rect) -> bool {
    r.left <= screen.left && r.right >= screen.right && r.top == screen.top && r.height() > 0 && r.height() < screen.height() / 2
}

/// Whether `hwnd` is Explorer's (the shell's own windows).
fn explorers(hwnd: isize) -> bool {
    crate::focus::exe_of(process_of(hwnd)).is_some_and(|n| n.eq_ignore_ascii_case("explorer.exe"))
}

/// Whether a window is maximized.
pub fn zoomed(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsZoomed;
    // SAFETY: a plain query.
    unsafe { IsZoomed(HWND(hwnd as *mut _)) }.as_bool()
}

/// Whether a window is minimized.
pub fn iconic(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsIconic;
    // SAFETY: a plain query.
    unsafe { IsIconic(HWND(hwnd as *mut _)) }.as_bool()
}

/// The window in front (0: none).
pub fn foreground() -> isize {
    // SAFETY: no arguments.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as isize
}

/// Whether the main mouse button (the left, or the right when they're
/// swapped) is held now.
pub fn button_held() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
    // SAFETY: plain queries.
    unsafe {
        let key = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        GetAsyncKeyState(key.0 as i32) as u16 & 0x8000 != 0
    }
}

/// Whether a window just shown is one an app opened for you to use: a
/// top-level window with a title bar, not a tool window, not one that never
/// takes the keyboard, and not one of ours. Menus, tooltips, pop-ups and
/// splash screens have no title bar.
pub fn opens(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetWindowLongW};
    let window = HWND(hwnd as *mut _);
    // SAFETY: plain queries.
    let (root, style, ex) = unsafe { (GetAncestor(window, GA_ROOT), GetWindowLongW(window, GWL_STYLE) as u32, GetWindowLongW(window, GWL_EXSTYLE) as u32) };
    root == window && opens_by_style(style, ex) && !ours(hwnd)
}

/// [`opens`] by style alone.
pub fn opens_by_style(style: u32, ex: u32) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{WS_CAPTION, WS_CHILD, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW};
    style & WS_CAPTION.0 == WS_CAPTION.0 && style & WS_CHILD.0 == 0 && ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0
}

/// The full path of a process's program, lower-cased (none: it can't be read).
pub fn program_of(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: a handle closed here, and the name read into a local buffer of the told length.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(process);
        read.then(|| String::from_utf16_lossy(&buf[..len as usize]).to_lowercase())
    }
}

/// How long ago a process started (none: it can't be asked).
pub fn age_of(pid: u32) -> Option<std::time::Duration> {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
    use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let as_u64 = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    // SAFETY: a handle closed here, and times read into locals.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut made, mut a, mut b, mut c) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let read = GetProcessTimes(process, &mut made, &mut a, &mut b, &mut c).is_ok();
        let _ = CloseHandle(process);
        if !read {
            return None;
        }
        let now = as_u64(GetSystemTimeAsFileTime());
        Some(std::time::Duration::from_nanos(now.saturating_sub(as_u64(made)) * 100))
    }
}

/// Whether a window is one you'd see go: shown (minimized or not), on this
/// virtual desktop, not a tool window, and not one of ours.
pub fn seen(hwnd: isize) -> bool {
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongW, IsWindowVisible, WS_EX_TOOLWINDOW};
    let window = HWND(hwnd as *mut _);
    let mut cloaked = 0u32;
    // SAFETY: plain queries; a stale handle reads as not shown.
    unsafe {
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
        IsWindowVisible(window).as_bool() && cloaked == 0 && GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0 && !ours(hwnd) && !crate::focus::posing(window)
    }
}

/// The scale of the screen a window is on (1.0 at 96 DPI).
pub fn scale_of(hwnd: isize) -> f32 {
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    // SAFETY: a plain query; 0 for a stale handle.
    let dpi = unsafe { GetDpiForWindow(HWND(hwnd as *mut _)) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

/// How thick a window's frame is, from its style as Windows draws it: a
/// sizing frame and its padding (0: none). For a window that isn't
/// showing, whose frame can't be asked; a showing one's is measured.
pub fn frame_of(hwnd: isize) -> i32 {
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows::Win32::UI::WindowsAndMessaging::{GWL_STYLE, GetWindowLongPtrW, SM_CXFIXEDFRAME, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, WS_CAPTION, WS_THICKFRAME};
    // SAFETY: plain queries; a stale handle gives 0s.
    unsafe {
        let window = HWND(hwnd as *mut _);
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        let dpi = GetDpiForWindow(window).max(96);
        let frame = if style & WS_THICKFRAME.0 != 0 {
            SM_CXSIZEFRAME
        } else if style & WS_CAPTION.0 == WS_CAPTION.0 {
            SM_CXFIXEDFRAME
        } else {
            return 0;
        };
        GetSystemMetricsForDpi(frame, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

/// The invisible border round a window (left, top, right, bottom): its frame
/// but the pixel of it you see, on the sides and the bottom, none on top.
pub fn border_of(frame: i32) -> (i32, i32, i32, i32) {
    let side = (frame - 1).max(0);
    (side, 0, side, side)
}

/// Where a minimized window was before it went, as you saw it, and that
/// part of its last picture (from the picture's top left). A window that
/// was maximized filled its screen's free area, its border off all four
/// sides.
pub fn minimized_place(hwnd: isize) -> Option<(Rect, RECT)> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED};
    let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: reads into a local struct sized as told.
    unsafe { GetWindowPlacement(HWND(hwnd as *mut _), &mut place) }.ok()?;
    let (_, screen, work) = screen_of(hwnd)?;
    let maximized = place.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0;
    let place = picture_place(on_screen(Rect::from(place.rcNormalPosition), maximized, screen, work), maximized, frame_of(hwnd));
    (!place.0.is_empty()).then_some(place)
}

/// What you see of a window whose whole rectangle is `outer` (or, maximized,
/// which fills `outer`), and where that is in its picture; `frame` is its
/// frame's thickness.
pub fn picture_place(outer: Rect, maximized: bool, frame: i32) -> (Rect, RECT) {
    if maximized {
        // Its whole frame hangs off every side of the free area.
        return (outer, RECT { left: frame, top: frame, right: frame + outer.width(), bottom: frame + outer.height() });
    }
    let (l, t, r, b) = border_of(frame);
    let seen = Rect::new(outer.left + l, outer.top + t, outer.right - r, outer.bottom - b);
    (seen, RECT { left: l, top: t, right: outer.width() - r, bottom: outer.height() - b })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every way a press can mean a close, whoever draws the button: a
    /// window that draws its own X closes with the same effect as the rest.
    #[test]
    fn a_press_on_any_windows_x_may_close_it() {
        use windows::Win32::UI::WindowsAndMessaging::{HTBOTTOM, HTCAPTION, HTCLIENT, HTCLOSE, HTMAXBUTTON, HTMINBUTTON, HTSYSMENU, HTTOPRIGHT};
        let at = |left, right, top| Some(Drawn { left, right, top });
        // Windows that say which part is which.
        assert_eq!(may_lead_to(HTCLOSE as isize, None), (true, None), "the X");
        assert_eq!(may_lead_to(HTSYSMENU as isize, None), (true, None), "the icon: a double-click closes");
        for part in [HTCAPTION, HTMAXBUTTON] {
            assert_eq!(may_lead_to(part as isize, None), (false, Some(part as isize)));
        }
        for part in [HTMINBUTTON, HTBOTTOM, HTTOPRIGHT, HTCLIENT] {
            assert_eq!(may_lead_to(part as isize, None), (false, None), "part {part}");
        }
        // Ones that call it all content. Project Night Sky's own X is 22 in and 24 down.
        let content = HTCLIENT as isize;
        assert_eq!(may_lead_to(content, at(1178.0, 22.0, 24.0)), (true, None), "Project Night Sky's own X");
        assert!(may_lead_to(content, at(1199.0, 1.0, 0.0)).0, "a maximized window's very corner");
        assert!(may_lead_to(content, at(1145.0, 55.0, 30.0)).0, "a wide X, at its left end");
        assert!(may_lead_to(content, at(16.0, 1184.0, 16.0)).0, "an X on the left");
        assert_eq!(may_lead_to(content, at(1130.0, 70.0, 20.0)), (false, Some(HTCAPTION as isize)), "its maximize button, or its bar double-clicked");
        assert_eq!(may_lead_to(content, at(600.0, 600.0, 20.0)), (false, Some(HTCAPTION as isize)));
        assert_eq!(may_lead_to(content, at(1178.0, 22.0, 57.0)), (false, None), "below the bar");
        assert_eq!(may_lead_to(content, at(600.0, 600.0, 400.0)), (false, None), "its content");
    }

    #[test]
    fn a_mod_is_on_when_installed_and_not_switched_off() {
        assert!(mod_on(true, Some(0)));
        assert!(mod_on(true, None), "a mod with no Disabled value is on");
        assert!(!mod_on(true, Some(1)));
        assert!(!mod_on(false, Some(0)), "not installed");
        assert!(!mod_on(false, None));
    }

    /// The fly thread sleeps in a wait that includes the watch's event:
    /// every change must still be seen afterwards, not just the first.
    #[test]
    fn every_change_is_heard_after_an_idle_wait() {
        use windows::Win32::Foundation::WAIT_OBJECT_0;
        use windows::Win32::System::Registry::HKEY_CURRENT_USER;
        use windows::Win32::UI::WindowsAndMessaging::{MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, QS_ALLINPUT};
        let key = format!(r"Software\NightSky-check-watch-{}", std::process::id());
        crate::registry::set(&key, "made", "1").unwrap();
        let watch = WindhawkWatch::on(HKEY_CURRENT_USER, &key).expect("the key is watched");
        // SAFETY: a wait on our own event, as the fly thread's idle wait.
        let idle = |ms| unsafe { MsgWaitForMultipleObjectsEx(Some(&[watch.event()]), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        assert!(!watch.changed(), "nothing changed yet");
        for round in 0..3 {
            crate::registry::set_dword(&key, "Disabled", round).unwrap();
            assert_eq!(idle(1000), WAIT_OBJECT_0, "round {round}: the wait wakes");
            assert!(watch.changed(), "round {round}: the change is still there after the wait");
            assert!(!watch.changed(), "round {round}: and seen once");
        }
        drop(watch);
        crate::registry::delete_key(&key);
    }

    /// A maximized window covers the whole screen when nothing keeps a part
    /// free, and still isn't full screen. Hidden windows of the check's own.
    #[test]
    fn a_maximized_window_is_not_full_screen_even_when_it_covers_the_screen() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, GWL_STYLE, SetWindowLongW, WINDOW_EX_STYLE, WINDOW_STYLE, WS_CAPTION, WS_MAXIMIZE, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_THICKFRAME};
        assert!(framed(WS_OVERLAPPEDWINDOW.0));
        assert!(framed((WS_POPUP | WS_THICKFRAME).0), "a frame an app draws itself, sizable");
        assert!(!framed(WS_POPUP.0));
        assert!(!framed((WS_POPUP | windows::Win32::UI::WindowsAndMessaging::WS_BORDER).0), "a thin line isn't a title bar");
        let screen = Rect::new(0, 0, 2560, 1600);
        let make = |style: WINDOW_STYLE| {
            // SAFETY: a hidden window of the check's own, of a class Windows has.
            unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), None, style, 0, 0, 100, 100, None, None, None, None) }.unwrap()
        };
        let maximized = make(WS_OVERLAPPEDWINDOW | WS_MAXIMIZE);
        let id = maximized.0 as isize;
        assert!(!full_screen(id, screen, screen), "maximized, covering the screen");
        assert!(!full_screen(id, Rect::new(0, 0, 2560, 1552), screen), "maximized under a taskbar");
        // SAFETY: the check's own window.
        unsafe { SetWindowLongW(maximized, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_MAXIMIZE).0 as i32 & !(WS_CAPTION | WS_THICKFRAME).0 as i32) };
        assert!(full_screen(id, screen, screen), "maximized with its frame taken off: full screen");
        let popup = make(WS_POPUP);
        assert!(full_screen(popup.0 as isize, screen, screen), "a game's window over the screen");
        assert!(!full_screen(popup.0 as isize, Rect::new(10, 0, 2560, 1600), screen), "short of the screen");
        // SAFETY: the check's own windows.
        unsafe {
            let _ = DestroyWindow(maximized);
            let _ = DestroyWindow(popup);
        }
    }

    #[test]
    fn a_restored_place_is_read_from_the_free_area() {
        let screen = Rect::new(0, 0, 2560, 1440);
        // A free area that starts below a bar on top.
        let work = Rect::new(0, 48, 2560, 1440);
        assert_eq!(on_screen(Rect::new(100, 100, 600, 400), false, screen, work), Rect::new(100, 148, 600, 448));
        assert_eq!(on_screen(Rect::new(100, 100, 600, 400), true, screen, work), work, "maximized: the free area");
        // A second screen to the left.
        let left = Rect::new(-1920, 0, 0, 1080);
        assert_eq!(on_screen(Rect::new(10, 10, 110, 110), false, left, left), Rect::new(10, 10, 110, 110), "its own coordinates are the screen's");
        let work = Rect::new(-1880, 0, 0, 1080);
        assert_eq!(on_screen(Rect::new(10, 10, 110, 110), false, left, work), Rect::new(50, 10, 150, 110));
    }

    #[test]
    fn what_you_see_of_a_minimized_window_is_cut_from_its_picture() {
        // An 8 px frame: a 7 px border on the sides and the bottom.
        let (seen, part) = picture_place(Rect::new(100, 100, 614, 507), false, 8);
        assert_eq!(seen, Rect::new(107, 100, 607, 500));
        assert_eq!((part.left, part.top, part.right, part.bottom), (7, 0, 507, 400));
        // Maximized: the free area, the border off every side of the picture.
        let (seen, part) = picture_place(Rect::new(0, 0, 2560, 1392), true, 11);
        assert_eq!(seen, Rect::new(0, 0, 2560, 1392));
        assert_eq!((part.left, part.top, part.right, part.bottom), (11, 11, 2571, 1403));
    }

    #[test]
    fn a_window_let_go_near_an_edge_snaps_to_it() {
        let work = Rect::new(0, 0, 2000, 1200);
        let other = Rect::new(1000, 100, 1500, 700);
        // 12 px left of the other's left side, beside it: right edge meets it.
        assert_eq!(snap(Rect::new(488, 200, 988, 600), &[other], work, 25), (12, 0));
        // Tops 10 px apart, 20 px from its side: they line up and meet.
        assert_eq!(snap(Rect::new(480, 110, 980, 500), &[other], work, 25), (20, -10));
        // Near the free area's left edge.
        assert_eq!(snap(Rect::new(20, 300, 400, 600), &[], work, 25), (-20, 0));
        // Too far: nothing.
        assert_eq!(snap(Rect::new(300, 300, 700, 600), &[other], work, 25), (0, 0));
        // Beside a window far below: its side doesn't count.
        assert_eq!(snap(Rect::new(488, 900, 988, 1100), &[other], work, 25), (0, 0));
        // Snap off.
        assert_eq!(snap(Rect::new(20, 300, 400, 600), &[], work, 0), (0, 0));
        // The nearest wins.
        let close = Rect::new(400, 900, 900, 1150);
        assert_eq!(snap(Rect::new(905, 800, 1400, 1150), &[close], work, 25), (-5, 0));
    }

    #[test]
    fn only_edges_you_can_see_count() {
        let work = Rect::new(0, 0, 2000, 1200);
        // Top first: a window over the right half of the one under it, the
        // moving one (left out), a maximized one at the bottom.
        let front = Rect::new(700, 0, 1400, 1200);
        let back = Rect::new(300, 200, 1000, 800);
        let stack = [(1, front), (2, Rect::new(50, 50, 250, 250)), (3, back), (4, Rect::new(0, 0, 2000, 1200))];
        let e = seen_lines(&stack, 2, work);
        let of = |lines: &[(isize, Line)], h: isize| lines.iter().filter(|(w, _)| *w == h).map(|(_, l)| *l).collect::<Vec<_>>();
        // The front window: all of its own sides.
        assert_eq!(of(&e.upright, 1), vec![Line { at: 700, from: 0, to: 1200 }, Line { at: 1400, from: 0, to: 1200 }]);
        // The one behind: its left side whole, its right side (under the
        // front one) gone, its top and bottom only left of the front one.
        assert_eq!(of(&e.upright, 3), vec![Line { at: 300, from: 200, to: 800 }]);
        assert_eq!(of(&e.level, 3), vec![Line { at: 200, from: 300, to: 700 }, Line { at: 800, from: 300, to: 700 }]);
        // The moving one gives none, and hides none; the maximized one gives none.
        assert!(of(&e.upright, 2).is_empty() && of(&e.upright, 4).is_empty() && of(&e.level, 4).is_empty());
        // A sliver left between two windows above isn't an edge.
        let stack = [(1, Rect::new(0, 0, 500, 396)), (2, Rect::new(0, 400, 500, 900)), (3, Rect::new(100, 100, 600, 800))];
        let e = seen_lines(&stack, 0, work);
        assert_eq!(of(&e.upright, 3), vec![Line { at: 600, from: 100, to: 800 }], "only its right side: its left shows 4 px");
    }

    #[test]
    fn a_window_snaps_to_seen_lines_only() {
        let work = Rect::new(0, 0, 2000, 1200);
        let line = [Line { at: 1000, from: 100, to: 400 }];
        // Beside the line: its right side meets it.
        assert_eq!(snap_to(Rect::new(488, 200, 988, 600), &line, &[], work, 25), (12, 0));
        // Level with where the side is hidden (below 400 + reach): not beside it.
        assert_eq!(snap_to(Rect::new(488, 500, 988, 700), &line, &[], work, 25), (0, 0));
        // A level line: its top meets it.
        assert_eq!(snap_to(Rect::new(300, 410, 700, 700), &[], &[Line { at: 400, from: 200, to: 900 }], work, 25), (0, -10));
    }

    #[test]
    fn a_side_dragged_near_an_edge_meets_it_and_the_rest_stay() {
        let work = Rect::new(0, 0, 2000, 1200);
        let upright = [Line { at: 1000, from: 0, to: 1200 }];
        let level = [Line { at: 600, from: 0, to: 2000 }];
        let r = Rect::new(400, 300, 985, 590);
        // The right side and the bottom being dragged: each meets its line.
        let right_bottom = Sides { right: true, bottom: true, ..Sides::default() };
        assert_eq!(snap_sides(r, right_bottom, &upright, &level, work, 25), Rect::new(400, 300, 1000, 600));
        // The left side near the free area's edge.
        let left = Sides { left: true, ..Sides::default() };
        assert_eq!(snap_sides(Rect::new(18, 300, 985, 590), left, &upright, &level, work, 25), Rect::new(0, 300, 985, 590), "only the left side moves");
        // Too far, or no reach: it stays.
        assert_eq!(snap_sides(Rect::new(400, 300, 950, 560), right_bottom, &upright, &level, work, 25), Rect::new(400, 300, 950, 560));
        assert_eq!(snap_sides(r, right_bottom, &upright, &level, work, 0), r);
        // Never sized under 64 px by a snap.
        assert_eq!(snap_sides(Rect::new(990, 300, 1020, 590), left, &upright, &level, work, 25).width(), 64);
    }

    #[test]
    fn windows_own_snapping_wins_at_its_edges_and_with_its_snap_bar() {
        assert!(snap_bar_shape(Rect::new(0, 0, 2560, 450), Rect::new(0, 0, 2560, 1600)), "the bar as seen on this PC");
        assert!(!snap_bar_shape(Rect::new(0, 0, 2560, 1600), Rect::new(0, 0, 2560, 1600)), "a host over the whole screen (Task View) isn't it");
        assert!(!snap_bar_shape(Rect::new(800, 0, 1700, 300), Rect::new(0, 0, 2560, 1600)), "a flyout isn't it");
        let screen = Rect::new(0, 0, 2560, 1600);
        let open = [true, true, true];
        assert!(windows_snaps_here((0, 800), screen, open, 1.0, false), "the left edge");
        assert!(windows_snaps_here((2559, 800), screen, open, 1.0, false), "the right edge");
        assert!(windows_snaps_here((1280, 0), screen, open, 1.0, false), "the top: maximize");
        assert!(!windows_snaps_here((1280, 1599), screen, open, 1.0, false), "the bottom isn't Windows'");
        assert!(!windows_snaps_here((1280, 800), screen, open, 1.0, false), "the middle");
        assert!(windows_snaps_here((1280, 800), screen, open, 1.0, true), "its Snap bar showing");
        assert!(!windows_snaps_here((2559, 800), screen, [true, true, false], 1.0, false), "another screen past the right edge");
        assert!(windows_snaps_here((4, 800), screen, open, 2.0, false), "4 px is the edge at 200%");
    }
}
