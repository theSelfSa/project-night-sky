//! A hot corner: resting the pointer in one corner of a screen, with nothing
//! pressed, says so to the app. Each screen has a window two pixels square in
//! that corner which Windows tells of the pointer, so nothing runs until it's
//! there. A press on it goes to what's under it, as if it weren't.

use std::cell::RefCell;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, SendInput, TME_LEAVE,
    TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetSystemMetrics, GetWindowRect, HWND_TOPMOST, IDC_ARROW, IsWindowVisible, KillTimer, LWA_ALPHA, LoadCursorW, MA_NOACTIVATE, PostMessageW, RegisterClassW, SM_SWAPBUTTON, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetTimer,
    SetWindowPos, ShowWindow, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_TIMER, WM_XBUTTONDOWN, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

/// `WM_MOUSELEAVE`, which the crate files with the controls.
const WM_MOUSELEAVE: u32 = 0x02A3;
const SIZE: i32 = 2;
const DWELL: usize = 1;
/// How long it steps aside for after a press went through it.
const BACK: usize = 2;
const BACK_MS: u32 = 700;
/// Something came up over it with the pointer still in the corner: Windows
/// won't say when the pointer goes, so it's looked for, only until it has.
const COVERED: usize = 3;
const COVERED_MS: u32 = 300;

/// The pointer in the corner, one visit at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Visit {
    #[default]
    Away,
    /// It came with nothing pressed: the wait is running.
    Waiting,
    /// It said so, or came with a button down: nothing more until it leaves.
    Done,
}

impl Visit {
    /// The pointer moved in the corner; true to start the wait.
    fn moved(&mut self, pressed: bool) -> bool {
        match (*self, pressed) {
            (Visit::Away, false) => {
                *self = Visit::Waiting;
                true
            }
            // Something is being dragged there: not this time.
            (Visit::Away | Visit::Waiting, true) => {
                *self = Visit::Done;
                false
            }
            _ => false,
        }
    }

    /// The wait is over; true to say so.
    fn waited(&mut self, there: bool, pressed: bool) -> bool {
        let rested = *self == Visit::Waiting && there && !pressed;
        self.stays(there);
        rested
    }

    /// Where the pointer is after something else happened to the window (it
    /// was hidden, shown again, or covered): one still in the corner has had
    /// its visit, and only one that has really left starts another.
    fn stays(&mut self, there: bool) {
        *self = if there { Visit::Done } else { Visit::Away };
    }
}

/// What to send for a press or a turn of the wheel that landed on the corner,
/// so that it reaches what's under it. The message says which button by its
/// use, and Windows wants the one on the mouse, the other way round with the
/// two `swapped`. `down` is whether that button (by its key code) still is: a
/// press already let go is sent whole, or it would stay down for good.
fn again(msg: u32, wparam: usize, swapped: bool, down: impl Fn(i32) -> bool) -> Vec<(MOUSE_EVENT_FLAGS, u32)> {
    let high = (wparam >> 16) as u16;
    let (press, release, data, key) = match (msg, swapped) {
        (WM_LBUTTONDOWN, false) | (WM_RBUTTONDOWN, true) => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0, 1),
        (WM_RBUTTONDOWN, false) | (WM_LBUTTONDOWN, true) => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0, 2),
        (WM_MBUTTONDOWN, _) => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0, 4),
        (WM_XBUTTONDOWN, _) => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, high.into(), if high == 2 { 6 } else { 5 }),
        (WM_MOUSEWHEEL, _) => return vec![(MOUSEEVENTF_WHEEL, high as i16 as i32 as u32)],
        (WM_MOUSEHWHEEL, _) => return vec![(MOUSEEVENTF_HWHEEL, high as i16 as i32 as u32)],
        _ => return Vec::new(),
    };
    let mut send = vec![(press, data)];
    if !down(key) {
        send.push((release, data));
    }
    send
}

#[derive(Default)]
struct Corners {
    windows: Vec<(isize, Visit)>,
    tell: (isize, u32),
    wait_ms: u32,
    hidden: bool,
    /// What it was last set to.
    set: Option<Set>,
}

/// At the right, at the bottom, and the screens.
type Set = (bool, bool, Vec<(i32, i32, i32, i32)>);

thread_local! {
    static CORNERS: RefCell<Corners> = RefCell::new(Corners::default());
}

fn down(vk: i32) -> bool {
    // SAFETY: a plain key state query.
    unsafe { GetAsyncKeyState(vk) as u16 & 0x8000 != 0 }
}

/// The left, right, middle or a side button is down.
fn pressed() -> bool {
    [1, 2, 4, 5, 6].into_iter().any(down)
}

/// The pointer is in the corner, whatever is over it.
fn pointer_on(hwnd: HWND) -> bool {
    let (mut p, mut r) = (POINT::default(), RECT::default());
    // SAFETY: plain queries into locals.
    unsafe { GetCursorPos(&mut p).is_ok() && GetWindowRect(hwnd, &mut r).is_ok() && p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom }
}

/// The corner's square on a screen.
fn square(screen: RECT, right: bool, bottom: bool) -> (i32, i32) {
    (if right { screen.right - SIZE } else { screen.left }, if bottom { screen.bottom - SIZE } else { screen.top })
}

/// Watches `corner` (at the right, at the bottom) of every screen, or none.
/// `message` is posted to `hwnd` each time the pointer has rested there for
/// `wait_ms`. For one thread, which runs a message loop; again when the
/// screens change.
pub fn set(corner: Option<(bool, bool)>, wait_ms: u32, hwnd: isize, message: u32) {
    let screens: Vec<RECT> = corner.map(|_| crate::window::screens().into_iter().filter_map(crate::window::screen_at).map(|s| s.0).collect()).unwrap_or_default();
    let want = corner.map(|(right, bottom)| (right, bottom, screens.iter().map(|r| (r.left, r.top, r.right, r.bottom)).collect::<Vec<_>>()));
    let old = CORNERS.with(|c| {
        let mut c = c.borrow_mut();
        c.tell = (hwnd, message);
        c.wait_ms = wait_ms;
        if c.set == want {
            return None;
        }
        c.set = want;
        Some(std::mem::take(&mut c.windows))
    });
    let Some(old) = old else { return };
    for (window, _) in old {
        // SAFETY: a window of ours, made on this thread.
        let _ = unsafe { DestroyWindow(HWND(window as *mut _)) };
    }
    let Some((right, bottom)) = corner else { return };
    let made: Vec<(isize, Visit)> = screens.iter().filter_map(|s| window(square(*s, right, bottom))).map(|w| (w, Visit::Away)).collect();
    let hidden = CORNERS.with(|c| {
        let mut c = c.borrow_mut();
        c.windows = made;
        c.hidden
    });
    if !hidden {
        show(true);
    }
}

/// Out of the way while something has the screen to itself, or an
/// administrator's window is in front (a press can't be sent on to one).
pub fn hide(on: bool) {
    if CORNERS.with(|c| std::mem::replace(&mut c.borrow_mut().hidden, on)) != on {
        show(!on);
    }
}

fn show(on: bool) {
    let windows: Vec<isize> = CORNERS.with(|c| c.borrow().windows.iter().map(|w| w.0).collect());
    for w in windows {
        // SAFETY: our own window.
        unsafe {
            if on {
                visit(HWND(w as *mut _), |v| v.stays(pointer_on(HWND(w as *mut _))));
                let _ = SetWindowPos(HWND(w as *mut _), Some(HWND_TOPMOST), 0, 0, 0, 0, windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            } else {
                let _ = ShowWindow(HWND(w as *mut _), SW_HIDE);
            }
        }
    }
}

fn window((x, y): (i32, i32)) -> Option<isize> {
    // SAFETY: window creation on this thread.
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let class = w!("NightSky-corner");
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: class, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, w!("Project Night Sky"), WS_POPUP, x, y, SIZE, SIZE, None, None, Some(instance.into()), None).ok()?;
        // As good as unseen, and still there for the pointer.
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA);
        Some(hwnd.0 as isize)
    }
}

fn visit<T>(hwnd: HWND, with: impl FnOnce(&mut Visit) -> T) -> Option<T> {
    CORNERS.with(|c| c.borrow_mut().windows.iter_mut().find(|w| w.0 == hwnd.0 as isize).map(|w| with(&mut w.1)))
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: timers, tracking and queries on our own window.
    unsafe {
        match msg {
            WM_MOUSEMOVE => {
                let _ = KillTimer(Some(hwnd), COVERED);
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut track);
                if visit(hwnd, |v| v.moved(pressed())) == Some(true) {
                    SetTimer(Some(hwnd), DWELL, CORNERS.with(|c| c.borrow().wait_ms), None);
                }
            }
            WM_MOUSELEAVE => {
                let _ = KillTimer(Some(hwnd), DWELL);
                // It also says so when something comes up over the corner.
                let there = pointer_on(hwnd);
                visit(hwnd, |v| v.stays(there));
                if there && IsWindowVisible(hwnd).as_bool() {
                    SetTimer(Some(hwnd), COVERED, COVERED_MS, None);
                }
            }
            WM_TIMER if wparam.0 == COVERED => {
                if !pointer_on(hwnd) || !IsWindowVisible(hwnd).as_bool() {
                    let _ = KillTimer(Some(hwnd), COVERED);
                    visit(hwnd, |v| v.stays(pointer_on(hwnd)));
                }
            }
            WM_TIMER if wparam.0 == DWELL => {
                let _ = KillTimer(Some(hwnd), DWELL);
                if visit(hwnd, |v| v.waited(pointer_on(hwnd), pressed())) == Some(true) {
                    let (to, message) = CORNERS.with(|c| c.borrow().tell);
                    let _ = PostMessageW(Some(HWND(to as *mut _)), message, WPARAM(0), LPARAM(0));
                }
            }
            WM_TIMER if wparam.0 == BACK => {
                let _ = KillTimer(Some(hwnd), BACK);
                if !CORNERS.with(|c| c.borrow().hidden) {
                    visit(hwnd, |v| v.stays(pointer_on(hwnd)));
                    let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE);
                }
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                // It steps aside and the press goes again; its release, if
                // still to come, follows by itself.
                let _ = KillTimer(Some(hwnd), DWELL);
                visit(hwnd, |v| *v = Visit::Done);
                let _ = ShowWindow(hwnd, SW_HIDE);
                let send: Vec<INPUT> = again(msg, wparam.0, GetSystemMetrics(SM_SWAPBUTTON) != 0, down)
                    .into_iter()
                    .map(|(flags, data)| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, mouseData: data, ..Default::default() } } })
                    .collect();
                SendInput(&send, size_of::<INPUT>() as i32);
                SetTimer(Some(hwnd), BACK, BACK_MS, None);
                // Windows wants to hear that a side button's press was used.
                return LRESULT((msg == WM_XBUTTONDOWN).into());
            }
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_so_once_a_visit_and_never_with_a_button_down() {
        let mut v = Visit::Away;
        assert!(v.moved(false), "the wait starts");
        assert!(!v.moved(false), "once");
        assert!(v.waited(true, false));
        assert!(!v.moved(false) && !v.waited(true, false), "nothing more until it has left");
        // Dragged there, or pressed while it waited.
        let mut v = Visit::Away;
        assert!(!v.moved(true));
        assert!(!v.moved(false) && !v.waited(true, false), "let go there doesn't count either");
        let mut v = Visit::Away;
        assert!(v.moved(false) && !v.moved(true) && !v.waited(true, false));
        let mut v = Visit::Away;
        assert!(v.moved(false) && !v.waited(true, true));
        // Only passing through.
        let mut v = Visit::Away;
        assert!(v.moved(false) && !v.waited(false, false));
        assert_eq!(v, Visit::Away, "ready for the next time");
    }

    #[test]
    fn a_pointer_that_never_left_doesnt_open_it_again() {
        // All windows came up over the corner and closed, or a click went
        // through it: Windows says the pointer moved, though it hasn't.
        for before in [Visit::Done, Visit::Waiting] {
            let mut v = before;
            v.stays(true);
            assert!(!v.moved(false) && !v.waited(true, false));
            v.stays(false);
            assert!(v.moved(false), "once it has really been away");
        }
    }

    #[test]
    fn a_press_goes_on_as_the_button_it_was_and_never_stays_down() {
        let held = |_| true;
        let up = |_| false;
        assert_eq!(again(WM_LBUTTONDOWN, 1, false, held), [(MOUSEEVENTF_LEFTDOWN, 0)]);
        assert_eq!(again(WM_LBUTTONDOWN, 1, false, up), [(MOUSEEVENTF_LEFTDOWN, 0), (MOUSEEVENTF_LEFTUP, 0)], "let go already");
        // Swapped, the main button is the right one on the mouse.
        assert_eq!(again(WM_LBUTTONDOWN, 1, true, |vk| vk == 2), [(MOUSEEVENTF_RIGHTDOWN, 0)]);
        assert_eq!(again(WM_RBUTTONDOWN, 2, true, |vk| vk == 1), [(MOUSEEVENTF_LEFTDOWN, 0)]);
        assert_eq!(again(WM_XBUTTONDOWN, 2 << 16, false, |vk| vk == 5), [(MOUSEEVENTF_XDOWN, 2), (MOUSEEVENTF_XUP, 2)]);
        assert_eq!(again(WM_MOUSEWHEEL, (-120i16 as u16 as usize) << 16, false, up), [(MOUSEEVENTF_WHEEL, -120i32 as u32)]);
    }

    #[test]
    fn it_sits_right_in_the_corner() {
        let r = RECT { left: -1920, top: 0, right: 0, bottom: 1080 };
        assert_eq!(square(r, false, false), (-1920, 0));
        assert_eq!(square(r, true, true), (-2, 1078));
    }
}
