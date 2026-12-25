//! Windows moved and sized from anywhere on them, with Win held: the left
//! button moves, the right one sizes from the side or corner nearest to the
//! pointer. A plain click with Win still reaches the app.
//!
//! The mouse is listened to only while Win is down (the keyboard hook says
//! when, see [`key`]), so it costs nothing the rest of the time. The hook only
//! reads and passes on: the window is moved from a thread of the drag's own,
//! once a screen refresh, and never faster than its app keeps up with.
//!
//! The app hears of a drag's start and end, and window motion snaps, throws
//! and outlines it as it does any other drag.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GA_ROOT, GWL_STYLE, GetAncestor, GetMessageW, GetWindowLongW, GetWindowPlacement, HC_ACTION, MINMAXINFO, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT, SW_MAXIMIZE, SW_SHOWNORMAL, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SendMessageTimeoutW, SetWindowPlacement, SetWindowPos,
    SetWindowsHookExW, ShowWindow, UnhookWindowsHookEx, WH_MOUSE_LL, WINDOWPLACEMENT, WM_APP, WM_GETMINMAXINFO, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NULL, WM_RBUTTONDOWN, WM_RBUTTONUP, WS_THICKFRAME,
    WindowFromPoint,
};

use crate::window_motion::{self as wm, Rect, Sides};

/// What the app hears of a drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    Began(isize),
    /// Let go of; `false`: put back with Esc.
    Ended(isize, bool),
}

type Sink = Arc<dyn Fn(Told) + Send + Sync>;
static SINK: RwLock<Option<Sink>> = RwLock::new(None);
static THREAD: AtomicU32 = AtomicU32::new(0);
/// Win is down, as the keyboard hook last heard.
static WIN: AtomicBool = AtomicBool::new(false);
static ASIDE: AtomicBool = AtomicBool::new(false);
/// The window being dragged (0: none).
static DRAGGED: AtomicIsize = AtomicIsize::new(0);
static AT: (AtomicI32, AtomicI32) = (AtomicI32::new(0), AtomicI32::new(0));
/// How the drag under way goes on: [`GOING`], [`DROPPED`] or [`CANCELLED`].
static STATE: AtomicU32 = AtomicU32::new(GOING);
const GOING: u32 = 0;
const DROPPED: u32 = 1;
const CANCELLED: u32 = 2;

const ARM: u32 = WM_APP + 1;
const DISARM: u32 = WM_APP + 2;
const QUIT: u32 = WM_APP + 3;
const FORGET: u32 = WM_APP + 4;

/// How far a press may go and still be a click, in pixels at 100%.
const CLICK: f32 = 4.0;
/// The least a window is sized to, whatever its app says.
const LEAST: (i32, i32) = (160, 90);

/// Starts or stops it, telling `sink` of every drag.
pub fn set(sink: Option<Sink>) {
    let on = sink.is_some();
    *SINK.write().unwrap_or_else(|p| p.into_inner()) = sink;
    let running = THREAD.load(Ordering::Acquire);
    if !on {
        if running != 0 {
            THREAD.store(0, Ordering::Release);
            post(running, QUIT);
        }
    } else if running == 0 {
        let (ready, started) = std::sync::mpsc::channel();
        let made = std::thread::Builder::new().name("nightsky-win-drag".into()).spawn(move || listen(&ready));
        if made.is_ok() {
            let _ = started.recv_timeout(Duration::from_secs(1));
        }
    }
}

/// Whether it's on.
pub fn on() -> bool {
    THREAD.load(Ordering::Relaxed) != 0
}

/// A game is in front, or Project Night Sky is paused: the mouse is left alone.
pub fn stand_aside(aside: bool) {
    ASIDE.store(aside, Ordering::Relaxed);
}

/// The screen was locked: whatever was held is let go, its way up heard or not.
pub fn forget() {
    let thread = THREAD.load(Ordering::Relaxed);
    if thread != 0 {
        post(thread, FORGET);
    }
}

/// The window being dragged, if one is.
pub fn dragging() -> Option<isize> {
    Some(DRAGGED.load(Ordering::Acquire)).filter(|h| *h != 0)
}

/// A key the keyboard hook heard. True takes it: Esc during a drag, which
/// puts the window back.
pub(crate) fn key(vk: u16, down: bool) -> bool {
    let thread = THREAD.load(Ordering::Relaxed);
    if thread == 0 {
        return false;
    }
    if vk == VK_LWIN.0 || vk == VK_RWIN.0 {
        if WIN.swap(down, Ordering::Relaxed) != down {
            post(thread, if down { ARM } else { DISARM });
        }
    } else if vk == VK_ESCAPE.0 && down && dragging().is_some() {
        let _ = STATE.compare_exchange(GOING, CANCELLED, Ordering::AcqRel, Ordering::Relaxed);
        return true;
    }
    false
}

fn post(thread: u32, message: u32) {
    // SAFETY: a message to our own thread; one that ended only fails.
    let _ = unsafe { PostThreadMessageW(thread, message, WPARAM(0), LPARAM(0)) };
}

fn tell(what: Told) {
    let sink = SINK.read().unwrap_or_else(|p| p.into_inner()).clone();
    if let Some(sink) = sink {
        sink(what);
    }
}

fn held(vk: u16) -> bool {
    #[cfg(test)]
    if vk == VK_LWIN.0 && tests::WIN_HELD.load(Ordering::Relaxed) {
        return true;
    }
    // SAFETY: a plain query.
    unsafe { GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000 != 0 }
}

/// A press the hook holds back until it's known for a click or a drag.
#[derive(Clone, Copy)]
struct Press {
    hwnd: isize,
    right: bool,
    from: (i32, i32),
    far: f32,
    dragging: bool,
    /// The other button was pressed meanwhile, and that was taken.
    other: bool,
}

thread_local! {
    static PRESS: std::cell::Cell<Option<Press>> = const { std::cell::Cell::new(None) };
}

fn listen(ready: &std::sync::mpsc::Sender<()>) {
    crate::window::real_pixels();
    // SAFETY: the hook is set and taken off on this thread, whose loop runs it.
    unsafe {
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), Ordering::Release);
        let _ = ready.send(());
        let mut hook = None;
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            match msg.message {
                ARM if hook.is_none() && !ASIDE.load(Ordering::Relaxed) => {
                    hook = SetWindowsHookExW(WH_MOUSE_LL, Some(watch), GetModuleHandleW(None).ok().map(Into::into), 0).ok();
                }
                // A press under way is seen to its end, Win let go or not.
                DISARM if PRESS.get().is_none() && !WIN.load(Ordering::Relaxed) => {
                    if let Some(h) = hook.take() {
                        let _ = UnhookWindowsHookEx(h);
                    }
                }
                FORGET => {
                    if PRESS.take().is_some() {
                        let _ = STATE.compare_exchange(GOING, DROPPED, Ordering::AcqRel, Ordering::Relaxed);
                    }
                }
                QUIT => break,
                _ => {
                    DispatchMessageW(&msg);
                }
            }
        }
        if let Some(h) = hook {
            let _ = UnhookWindowsHookEx(h);
        }
        let _ = STATE.compare_exchange(GOING, DROPPED, Ordering::AcqRel, Ordering::Relaxed);
    }
}

unsafe extern "system" fn watch(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, `lparam` points at the event's details.
        let m = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if m.dwExtraInfo != crate::mouse::OURS && event(wparam.0 as u32, (m.pt.x, m.pt.y)) {
            return LRESULT(1);
        }
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// One mouse event; true takes it from Windows.
fn event(what: u32, at: (i32, i32)) -> bool {
    let press = PRESS.get();
    match what {
        WM_MOUSEMOVE => {
            if let Some(mut p) = press {
                AT.0.store(at.0, Ordering::Relaxed);
                AT.1.store(at.1, Ordering::Release);
                if !p.dragging && ((at.0 - p.from.0) as f32).hypot((at.1 - p.from.1) as f32) >= p.far {
                    p.dragging = true;
                    PRESS.set(Some(p));
                    DRAGGED.store(p.hwnd, Ordering::Release);
                    STATE.store(GOING, Ordering::Release);
                    // Win going up after this is a shortcut's, not Start's.
                    crate::alt_tab::spoil_mask();
                    let begun = std::thread::Builder::new().name("nightsky-win-drag-move".into()).spawn(move || carry(p));
                    if begun.is_err() {
                        DRAGGED.store(0, Ordering::Release);
                    }
                }
            }
            false
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let right = what == WM_RBUTTONDOWN;
            match press {
                // The other button during a press does nothing.
                Some(p) if p.right != right => {
                    PRESS.set(Some(Press { other: true, ..p }));
                    return true;
                }
                // The same one again: its way up was never heard.
                Some(_) => {
                    PRESS.set(None);
                    let _ = STATE.compare_exchange(GOING, DROPPED, Ordering::AcqRel, Ordering::Relaxed);
                }
                None => {}
            }
            let win = held(VK_LWIN.0) || held(VK_RWIN.0);
            if !win {
                // Its going up was missed.
                WIN.store(false, Ordering::Relaxed);
                post(THREAD.load(Ordering::Relaxed), DISARM);
                return false;
            }
            if held(VK_CONTROL.0) || held(VK_SHIFT.0) || held(VK_MENU.0) || DRAGGED.load(Ordering::Acquire) != 0 {
                return false;
            }
            let Some(hwnd) = window_at(at, right) else { return false };
            PRESS.set(Some(Press { hwnd, right, from: at, far: CLICK * wm::scale_of(hwnd), dragging: false, other: false }));
            true
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let Some(p) = press else { return false };
            if (what == WM_RBUTTONUP) != p.right {
                // Only where its press was taken too.
                PRESS.set(Some(Press { other: false, ..p }));
                return p.other;
            }
            PRESS.set(None);
            if p.dragging {
                let _ = STATE.compare_exchange(GOING, DROPPED, Ordering::AcqRel, Ordering::Relaxed);
            } else {
                #[cfg(test)]
                tests::CLICKS.fetch_add(1, Ordering::Relaxed);
                #[cfg(not(test))]
                {
                    // From a thread of its own: sent from the hook's, it
                    // would wait for the hook, which is this.
                    let _ = std::thread::Builder::new().name("nightsky-win-click".into()).spawn(move || crate::mouse::click(p.right));
                }
            }
            if !WIN.load(Ordering::Relaxed) {
                post(THREAD.load(Ordering::Relaxed), DISARM);
            }
            true
        }
        _ => false,
    }
}

/// Windows' own parts that aren't windows to move.
const LEFT_ALONE: [&str; 9] =
    ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Windows.UI.Core.CoreWindow", "XamlExplorerHostIslandWindow", "#32768", "TopLevelWindowForOverflowXamlIsland", "MultitaskingViewFrame"];

/// The window at this point, if it's one to move (or, `sizing`, to size).
fn window_at(at: (i32, i32), sizing: bool) -> Option<isize> {
    // SAFETY: plain queries, and a change of nothing asked of the window:
    // refused for an administrator's, which is left alone.
    unsafe {
        let root = GetAncestor(WindowFromPoint(POINT { x: at.0, y: at.1 }), GA_ROOT);
        let hwnd = root.0 as isize;
        if hwnd == 0 || wm::process_of(hwnd) == std::process::id() && !cfg!(test) || LEFT_ALONE.contains(&crate::focus::class(hwnd).as_str()) || crate::window::hung(root) {
            return None;
        }
        if sizing && (GetWindowLongW(root, GWL_STYLE) as u32 & WS_THICKFRAME.0 == 0 || wm::zoomed(hwnd)) {
            return None;
        }
        let (_, screen, _) = wm::screen_of(hwnd)?;
        if wm::full_screen(hwnd, wm::visible(hwnd)?, screen) {
            return None;
        }
        SetWindowPos(root, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS).ok()?;
        Some(hwnd)
    }
}

/// Which sides a press at `at` sizes: those of the third it's in, and in the
/// very middle the nearest corner's.
pub fn sides_at(r: Rect, at: (i32, i32)) -> Sides {
    let third = |from: i32, size: i32, v: i32| ((v - from) * 3 / size.max(1)).clamp(0, 2);
    let (mut x, mut y) = (third(r.left, r.width(), at.0), third(r.top, r.height(), at.1));
    if (x, y) == (1, 1) {
        x = if at.0 < r.left + r.width() / 2 { 0 } else { 2 };
        y = if at.1 < r.top + r.height() / 2 { 0 } else { 2 };
    }
    Sides { left: x == 0, right: x == 2, top: y == 0, bottom: y == 2 }
}

/// `start` with those sides moved by `(dx, dy)`, never under `least`: the
/// other side stays where it is.
pub fn resized(start: Rect, sides: Sides, (dx, dy): (i32, i32), least: (i32, i32)) -> Rect {
    let mut r = start;
    if sides.left {
        r.left = (r.left + dx).min(r.right - least.0);
    } else if sides.right {
        r.right = (r.right + dx).max(r.left + least.0);
    }
    if sides.top {
        r.top = (r.top + dy).min(r.bottom - least.1);
    } else if sides.bottom {
        r.bottom = (r.bottom + dy).max(r.top + least.1);
    }
    r
}

/// Where the top left goes for the pointer to keep the same part of the
/// window, whatever size it has become (restored, or on another screen).
pub fn kept_under(at: (i32, i32), part: (f32, f32), size: (i32, i32)) -> (i32, i32) {
    (at.0 - (part.0 * size.0 as f32).round() as i32, at.1 - (part.1 * size.1 as f32).round() as i32)
}

/// Waits for the window's app to have done what was asked of it, a moment
/// at most. False: it's stuck or gone.
fn caught_up(hwnd: isize) -> bool {
    // SAFETY: an empty, time-limited message.
    unsafe { SendMessageTimeoutW(HWND(hwnd as *mut _), WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT, 250, None).0 != 0 }
}

/// The least the window's app lets it be.
fn least_of(hwnd: isize) -> (i32, i32) {
    let mut info = MINMAXINFO::default();
    // SAFETY: Windows carries this struct to and from the window's process;
    // time-limited.
    unsafe { SendMessageTimeoutW(HWND(hwnd as *mut _), WM_GETMINMAXINFO, WPARAM(0), LPARAM(&raw mut info as isize), SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT, 100, None) };
    (info.ptMinTrackSize.x.max(LEAST.0), info.ptMinTrackSize.y.max(LEAST.1))
}

/// Carries the window from its press to its end, on a thread of its own.
fn carry(p: Press) {
    crate::window::real_pixels();
    let hwnd = p.hwnd;
    let Some(start) = wm::outer(hwnd) else {
        DRAGGED.store(0, Ordering::Release);
        return;
    };
    let was_zoomed = wm::zoomed(hwnd);
    let mut before = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: fills a local of the size told.
    let _ = unsafe { GetWindowPlacement(HWND(hwnd as *mut _), &mut before) };
    let part = ((p.from.0 - start.left) as f32 / start.width().max(1) as f32, (p.from.1 - start.top) as f32 / start.height().max(1) as f32);
    crate::focus::bring_forward_now(hwnd);
    tell(Told::Began(hwnd));
    if was_zoomed {
        unzoom(hwnd, &before, part);
        // From here it's an ordinary drag, from where it came back to.
        tell(Told::Began(hwnd));
    }
    let sides = sides_at(start, p.from);
    let least = if p.right { least_of(hwnd) } else { LEAST };
    let mut last = None;
    // Where it was last told to be: its own thread does that in its time.
    let mut going = None;
    loop {
        let state = STATE.load(Ordering::Acquire);
        if state == CANCELLED {
            break;
        }
        let at = (AT.0.load(Ordering::Acquire), AT.1.load(Ordering::Acquire));
        // Let go of, it goes where it was let go, even if it's still behind.
        if last != Some(at) && (caught_up(hwnd) || state == DROPPED) {
            let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
            let window = HWND(hwnd as *mut _);
            // SAFETY: a move asked of a live window; a stale one only fails.
            let done = unsafe {
                if p.right {
                    let r = resized(start, sides, (at.0 - p.from.0, at.1 - p.from.1), least);
                    going = Some(r);
                    SetWindowPos(window, None, r.left, r.top, r.width(), r.height(), flags)
                } else {
                    let size = wm::outer(hwnd).map_or((start.width(), start.height()), |r| (r.width(), r.height()));
                    let to = kept_under(at, part, size);
                    going = Some(Rect::new(to.0, to.1, to.0 + size.0, to.1 + size.1));
                    SetWindowPos(window, None, to.0, to.1, 0, 0, flags | SWP_NOSIZE)
                }
            };
            if done.is_err() {
                // It closed under the pointer.
                break;
            }
            last = Some(at);
        } else if state == DROPPED {
            break;
        }
        if state == GOING {
            let began = Instant::now();
            // SAFETY: waits for the next refresh.
            let _ = unsafe { DwmFlush() };
            // With no refresh to wait for (the screen off), never in a spin.
            if began.elapsed() < Duration::from_millis(1) {
                std::thread::sleep(Duration::from_millis(4));
            }
        }
    }
    caught_up(hwnd);
    // Whoever hears of the end looks where it is: so it has to be there. One
    // that sizes itself its own way never is, and isn't waited for long.
    let began = Instant::now();
    while going.is_some() && wm::outer(hwnd) != going && began.elapsed() < Duration::from_millis(60) {
        std::thread::sleep(Duration::from_millis(1));
    }
    let kept = STATE.load(Ordering::Acquire) != CANCELLED;
    if !kept {
        // SAFETY: as it was at the start; a stale window only fails.
        unsafe {
            if was_zoomed {
                let _ = SetWindowPlacement(HWND(hwnd as *mut _), &before);
                let _ = ShowWindow(HWND(hwnd as *mut _), SW_MAXIMIZE);
            } else {
                let _ = SetWindowPos(HWND(hwnd as *mut _), None, start.left, start.top, start.width(), start.height(), SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS);
            }
        }
    }
    tell(Told::Ended(hwnd, kept));
    DRAGGED.store(0, Ordering::Release);
}

/// A maximized window back at its own size, under the pointer, in one go.
fn unzoom(hwnd: isize, before: &WINDOWPLACEMENT, part: (f32, f32)) {
    let Some((_, screen, work)) = wm::screen_of(hwnd) else { return };
    let n = before.rcNormalPosition;
    let size = (n.right - n.left, n.bottom - n.top);
    let at = (AT.0.load(Ordering::Acquire), AT.1.load(Ordering::Acquire));
    let to = kept_under(at, part, size);
    // A placement counts from the free area's corner, not the screen's.
    let (x, y) = (to.0 - (work.left - screen.left), to.1 - (work.top - screen.top));
    let place = WINDOWPLACEMENT { showCmd: SW_SHOWNORMAL.0 as u32, rcNormalPosition: RECT { left: x, top: y, right: x + size.0, bottom: y + size.1 }, ..*before };
    // SAFETY: a placement of the size told; a stale window only fails.
    let _ = unsafe { SetWindowPlacement(HWND(hwnd as *mut _), &place) };
    caught_up(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In the live test, Win is held and a click is only counted: nothing is
    /// ever pressed on the user's own machine.
    pub(super) static WIN_HELD: AtomicBool = AtomicBool::new(false);
    pub(super) static CLICKS: AtomicU32 = AtomicU32::new(0);

    const R: Rect = Rect { left: 100, top: 100, right: 700, bottom: 400 };

    /// The other button's way up is taken only with its press.
    #[test]
    fn the_other_buttons_way_up_goes_with_its_press() {
        PRESS.set(Some(Press { hwnd: 1, right: false, from: (0, 0), far: 4.0, dragging: false, other: false }));
        assert!(!event(WM_RBUTTONUP, (0, 0)), "pressed before: Windows has its press");
        assert!(event(WM_RBUTTONDOWN, (0, 0)));
        assert!(event(WM_RBUTTONUP, (0, 0)));
        assert!(!event(WM_RBUTTONUP, (0, 0)));
        assert!(PRESS.take().is_some(), "the press itself goes on");
    }

    #[test]
    fn the_nearest_sides_are_the_ones_sized() {
        let s = |x, y| {
            let s = sides_at(R, (x, y));
            (s.left, s.top, s.right, s.bottom)
        };
        assert_eq!(s(110, 110), (true, true, false, false));
        assert_eq!(s(690, 390), (false, false, true, true));
        assert_eq!(s(400, 110), (false, true, false, false), "the top alone");
        assert_eq!(s(690, 250), (false, false, true, false), "the right alone");
        assert_eq!(s(390, 240), (true, true, false, false), "the middle: its nearest corner");
        assert_eq!(s(410, 260), (false, false, true, true));
        assert_eq!(s(700, 400), (false, false, true, true), "the very edge");
    }

    #[test]
    fn a_window_at_its_least_stops_and_its_other_side_stays() {
        let left = Sides { left: true, top: true, ..Sides::default() };
        assert_eq!(resized(R, left, (50, -20), (200, 150)), Rect::new(150, 80, 700, 400));
        assert_eq!(resized(R, left, (900, 900), (200, 150)), Rect::new(500, 250, 700, 400));
        let right = Sides { right: true, ..Sides::default() };
        assert_eq!(resized(R, right, (-900, 70), (200, 150)), Rect::new(100, 100, 300, 400));
    }

    #[test]
    fn the_pointer_keeps_its_part_of_the_window_as_it_changes_size() {
        // Maximized, held at three quarters across; back at 800 wide.
        assert_eq!(kept_under((1920, 12), (0.75, 0.01), (800, 600)), (1320, 6));
        assert_eq!(kept_under((300, 200), (0.5, 0.5), (400, 200)), (100, 100));
    }

    /// The whole drag on a window of its own, told its mouse events directly:
    /// no key or button is pressed, and the pointer stays where it is.
    #[test]
    #[ignore = "shows a window of its own on the screen"]
    fn a_window_is_moved_sized_let_go_and_put_back() {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, HWND_TOPMOST, PM_REMOVE, RegisterClassW, SW_SHOWNOACTIVATE, WNDCLASSW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW};
        use windows::core::w;
        unsafe extern "system" fn plain(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
            // SAFETY: the default for a window of this test's.
            unsafe { DefWindowProcW(h, m, wp, lp) }
        }
        let (made, made_at) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let class = WNDCLASSW { lpfnWndProc: Some(plain), lpszClassName: w!("NightSky-drag-live"), ..Default::default() };
            RegisterClassW(&class);
            let h = CreateWindowExW(WS_EX_TOPMOST, w!("NightSky-drag-live"), w!("Drag test"), WS_OVERLAPPEDWINDOW, 300, 200, 800, 500, None, None, None, None).unwrap();
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            made.send(h.0 as isize).unwrap();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
            }
            let _ = PM_REMOVE;
        });
        // SAFETY: this test's own thread.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let h = made_at.recv().unwrap();
        std::thread::sleep(Duration::from_millis(400));
        WIN_HELD.store(true, Ordering::Relaxed);
        let told = Arc::new(std::sync::Mutex::new(Vec::new()));
        let into = told.clone();
        *SINK.write().unwrap() = Some(Arc::new(move |t| into.lock().unwrap().push(t)));
        let at = |x: i32, y: i32| (x, y);
        let settle = || {
            let began = Instant::now();
            while dragging().is_some() && began.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let go = |right: bool, from: (i32, i32), to: (i32, i32), end: bool| {
            let (down, up) = if right { (WM_RBUTTONDOWN, WM_RBUTTONUP) } else { (WM_LBUTTONDOWN, WM_LBUTTONUP) };
            assert!(event(down, from), "the press is held back");
            for i in 1..=40 {
                assert!(!event(WM_MOUSEMOVE, (from.0 + (to.0 - from.0) * i / 40, from.1 + (to.1 - from.1) * i / 40)), "the pointer itself always moves");
                std::thread::sleep(Duration::from_millis(5));
            }
            if end {
                assert!(event(up, to));
            } else {
                assert!(key(VK_ESCAPE.0, true) || THREAD.load(Ordering::Relaxed) == 0);
                STATE.store(CANCELLED, Ordering::Release);
                assert!(event(up, to));
            }
            settle();
        };
        // Moved.
        go(false, at(700, 450), at(820, 530), true);
        assert_eq!(wm::outer(h).unwrap(), Rect::new(420, 280, 1220, 780));
        assert_eq!(*told.lock().unwrap(), [Told::Began(h), Told::Ended(h, true)]);
        // Sized from the bottom right corner.
        go(true, at(1210, 770), at(1310, 830), true);
        assert_eq!(wm::outer(h).unwrap(), Rect::new(420, 280, 1320, 840));
        // Let go of with Esc: back where it was.
        go(false, at(700, 450), at(900, 600), false);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(wm::outer(h).unwrap(), Rect::new(420, 280, 1320, 840));
        // A click only: the app's own.
        assert!(event(WM_LBUTTONDOWN, at(700, 450)) && !event(WM_MOUSEMOVE, at(701, 451)) && event(WM_LBUTTONUP, at(701, 451)));
        assert_eq!(CLICKS.load(Ordering::Relaxed), 1);
        assert_eq!(wm::outer(h).unwrap(), Rect::new(420, 280, 1320, 840));
        // Maximized: back at its own size, the pointer on the same part.
        // SAFETY: this test's own window.
        unsafe {
            let _ = ShowWindow(HWND(h as *mut _), SW_MAXIMIZE);
        }
        std::thread::sleep(Duration::from_millis(400));
        let big = wm::outer(h).unwrap();
        let from = (big.left + big.width() / 4, big.top + big.height() / 2);
        go(false, from, (from.0 + 100, from.1 + 60), true);
        let r = wm::outer(h).unwrap();
        assert!(!wm::zoomed(h) && (r.width(), r.height()) == (900, 560), "{r:?}");
        let (px, py) = (from.0 + 100, from.1 + 60);
        assert!((px - r.left - 225).abs() <= 1 && (py - r.top - 280).abs() <= 1, "{r:?} under {px},{py}");
        // Win not held: nothing is touched.
        WIN_HELD.store(false, Ordering::Relaxed);
        assert!(!event(WM_LBUTTONDOWN, (px, py)));
        // SAFETY: asks this test's window to close.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(h as *mut _)), windows::Win32::UI::WindowsAndMessaging::WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
