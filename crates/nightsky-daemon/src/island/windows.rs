//! The overlay's windows, and what their procedures note down for the island
//! loop to pick up on its next turn.

use std::mem::size_of;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, LWA_ALPHA, RegisterClassW, SetLayeredWindowAttributes, WM_APP, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use super::dock;

/// Wakes the island's thread when something new is on its way.
pub(super) const WM_WAKE: u32 = WM_APP + 1;

thread_local! {
    /// The pointer over the dock, in its window's pixels.
    pub(super) static DOCK_POINTER: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) };
    /// A click on the dock: where, and with which button.
    pub(super) static DOCK_CLICK: std::cell::Cell<Option<(i32, i32, dock::Button, dock::Mods)>> = const { std::cell::Cell::new(None) };
    /// A wheel turn over the dock.
    pub(super) static DOCK_WHEEL: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// The left button went down on the dock, here.
    pub(super) static DOCK_DOWN: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) };
    /// What happened on another screen's dock, by its window.
    pub(super) static OTHER_INPUT: std::cell::RefCell<Vec<(isize, OtherInput)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Files dragged over the island's hover strip, to be held on its shelf.
    pub(super) static ISLAND_DRAGS: std::cell::RefCell<Vec<nightsky_win::drop::Dragging>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The left button went down on the island's cover (not the thin line), here on screen.
    pub(super) static STRIP_DOWN: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) };
    /// Files dragged over the dock, as Windows told it.
    pub(super) static DRAGS: std::cell::RefCell<Vec<nightsky_win::drop::Dragging>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Something was dragged along the dock: from, to.
    pub(super) static DOCK_DROP: std::cell::Cell<Option<(Point, Point)>> = const { std::cell::Cell::new(None) };
    /// The same for the open panel, and the left button going down in it.
    pub(super) static PANEL_POINTER: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) };
    pub(super) static PANEL_CLICK: std::cell::Cell<Option<(i32, i32, dock::Button)>> = const { std::cell::Cell::new(None) };
    pub(super) static PANEL_DOWN: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) };
    /// Wheel turns over the open panel (120 a notch, up positive).
    pub(super) static PANEL_WHEEL: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// What's typed into the panel: only ever a Wi-Fi password.
    pub(super) static PANEL_KEYS: std::cell::RefCell<Vec<char>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The pointer touched the hover strip (set by its window procedure).
    pub(super) static HOVERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Wheel turns over the open dashboard (120 a notch; down and right positive).
    pub(super) static WHEEL: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// A click on the open dashboard, in screen pixels.
    pub(super) static CLICK: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) };
    /// The hover strip passed a click through to the window under it, then.
    pub(super) static PASSED: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    /// The first half of a character typed as a pair (outside the basic plane).
    static HIGH: std::cell::Cell<Option<u16>> = const { std::cell::Cell::new(None) };
    /// What's typed into Start, from the moment it has the keyboard: kept until
    /// the sheet's next turn, so nothing typed while it rises is lost.
    pub(super) static START_KEYS: std::cell::RefCell<Vec<StartKey>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Start's window lost the keyboard to another window, or its screen's
    /// scale changed: either way it closes on the next turn.
    pub(super) static START_GONE: std::cell::Cell<Option<StartGone>> = const { std::cell::Cell::new(None) };
    /// The first half of a character typed into Start as a pair.
    static START_HIGH: std::cell::Cell<Option<u16>> = const { std::cell::Cell::new(None) };
    /// The pointer over the window switcher, in its window's pixels.
    pub(super) static SWITCH_POINTER: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) };
    /// A press on the switcher: where, and whether it was the middle button.
    pub(super) static SWITCH_PRESS: std::cell::Cell<Option<(i32, i32, bool)>> = const { std::cell::Cell::new(None) };
    /// Wheel turns over the switcher (120 a notch, up positive).
    pub(super) static SWITCH_WHEEL: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// All windows at once is up: the pointer on the switcher's window is
    /// its, and what it did and typed since its last turn.
    pub(super) static OVER_UP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static OVER_POINTER: std::cell::RefCell<Vec<super::overview::Pointer>> = const { std::cell::RefCell::new(Vec::new()) };
    pub(super) static OVER_KEYS: std::cell::RefCell<Vec<super::overview::OverSaid>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The left button is down on it.
    static OVER_DOWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static OVER_HIGH: std::cell::Cell<Option<u16>> = const { std::cell::Cell::new(None) };
    /// What reached the wallpaper picker's window, kept until its next turn.
    pub(super) static WALL_KEYS: std::cell::RefCell<Vec<WallKey>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The picker's window lost the keyboard, or was asked to close.
    pub(super) static WALL_GONE: std::cell::Cell<Option<StartGone>> = const { std::cell::Cell::new(None) };
    static WALL_HIGH: std::cell::Cell<Option<u16>> = const { std::cell::Cell::new(None) };
}

/// A key, or the pointer, as it reached the wallpaper picker (its window's pixels).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WallKey {
    Char(char),
    Down { vk: u16, ctrl: bool, shift: bool },
    /// A key let go (Space ends a preview).
    Up(u16),
    Pointer { x: i32, y: i32 },
    /// The left button went down here (a drag may start).
    LeftDown { x: i32, y: i32 },
    /// A left press let go here, and whether it came soon after the last
    /// on the same spot (Windows' double-click time and size).
    Press { x: i32, y: i32, double: bool },
    /// A right click let go here.
    Right { x: i32, y: i32 },
    Wheel { delta: i16 },
}

/// A key, or the pointer, as it reached Start. Points are in the window's pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartKey {
    /// A character, as Windows composed it (IME text arrives this way too).
    Char(char),
    /// A key pressed, by its virtual-key code, with Ctrl and Shift as they were.
    Down { vk: u16, ctrl: bool, shift: bool },
    /// A key pressed with Alt held, by its virtual-key code (Alt+1 to 8: the pins).
    Alt(u16),
    /// The pointer moved here.
    Pointer { x: i32, y: i32 },
    /// A click let go here, with the right button or not.
    Press { x: i32, y: i32, right: bool },
    /// The wheel turned here, 120 a notch, away from you above 0.
    Wheel { x: i32, y: i32, delta: i16 },
}

/// Why Start's window wants to close by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartGone {
    /// Another window took the keyboard (the one named, if Windows said): a
    /// click outside, Alt+Tab, an app coming up.
    Inactive(isize),
    /// The screen's scale changed under it.
    Dpi,
    /// Windows asked it to close (Alt+F4): it closes as Esc would, and the
    /// window stays to be used again.
    Asked,
}

/// The hotkey a panel holds while it's open: Escape puts it away.
pub(super) const ESCAPE_HOTKEY: i32 = 0xC5C;

/// The thin hover strip at the top edge isn't for clicks: one that lands on it
/// goes to the window under it, a browser's tabs or a maximized title bar. The
/// strip steps aside and the press goes again; its release follows by itself.
fn pass_through(hwnd: HWND, right: bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_RIGHTDOWN, MOUSEINPUT, SendInput};
    use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
    // SAFETY: our own window; one input of our own making.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
        let press = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: if right != nightsky_win::input::swapped() { MOUSEEVENTF_RIGHTDOWN } else { MOUSEEVENTF_LEFTDOWN }, ..Default::default() } } };
        SendInput(&[press], size_of::<INPUT>() as i32);
    }
    PASSED.with(|p| p.set(Some(std::time::Instant::now())));
}

/// Whether the strip is the thin line, not the cover over an open dashboard.
fn thin(hwnd: HWND) -> bool {
    let mut r = windows::Win32::Foundation::RECT::default();
    // SAFETY: our own window.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut r) }.is_ok() && r.bottom - r.top <= 4
}

pub(super) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Where the wheel's window sends the pointer's clicks and scrolling: the app's
/// window, as [`WM_WHEEL_POINTER`].
pub(super) static WHEEL_POINTER_TO: AtomicIsize = AtomicIsize::new(0);
/// The window that has the keyboard while all windows at once is up.
pub(super) static OVER_KEY_WINDOW: AtomicIsize = AtomicIsize::new(0);
/// To the app's window from the wheel's: `wparam` says what, `lparam` how far.
pub const WM_WHEEL_POINTER: u32 = WM_APP + 21;

/// What the pointer did on an open wheel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelPointer {
    Left,
    Right,
    Middle,
    /// Turned the mouse wheel, 120 a notch, up positive.
    Scroll(i32),
}

impl WheelPointer {
    pub fn read(wparam: usize, lparam: isize) -> Option<Self> {
        match wparam {
            0 => Some(Self::Left),
            1 => Some(Self::Right),
            2 => Some(Self::Middle),
            3 => Some(Self::Scroll(lparam as i32)),
            _ => None,
        }
    }
}

/// The wheel's window. Click-through unless a hand with a pointer has a wheel up;
/// then everything the pointer does there is for the wheel, and the app in front
/// keeps the focus.
pub(super) unsafe extern "system" fn stage_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, PostMessageW, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEWHEEL, WM_RBUTTONDOWN};
    let send = |what: usize, how_far: isize| {
        let to = WHEEL_POINTER_TO.load(Ordering::Acquire);
        // SAFETY: posts to the app's own window, if it has said which that is.
        let _ = unsafe { PostMessageW(Some(HWND(to as *mut _)), WM_WHEEL_POINTER, WPARAM(what), LPARAM(how_far)) };
    };
    match msg {
        WM_LBUTTONDOWN => send(0, 0),
        WM_RBUTTONDOWN => send(1, 0),
        WM_MBUTTONDOWN => send(2, 0),
        WM_MOUSEWHEEL => send(3, ((wparam.0 >> 16) as u16 as i16) as isize),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => {}
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// The window under the switcher's (the live pictures' clear window, and the
/// stack's own): click-through unless the switcher is up and takes the
/// pointer; then what it does there is noted for the island's next turn,
/// and the app in front keeps the focus.
pub(super) unsafe extern "system" fn switch_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL};
    let at = || ((lparam.0 & 0xFFFF) as u16 as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32);
    if OVER_UP.with(|u| u.get()) && msg != WM_MOUSEACTIVATE && over_pointer(hwnd, msg, wparam, at()) {
        return LRESULT(0);
    }
    match msg {
        WM_MOUSEMOVE => SWITCH_POINTER.with(|p| p.set(Some(at()))),
        WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
            let (x, y) = at();
            SWITCH_POINTER.with(|p| p.set(Some((x, y))));
            SWITCH_PRESS.with(|p| p.set(Some((x, y, msg == WM_MBUTTONDOWN))));
        }
        WM_MOUSEWHEEL => SWITCH_WHEEL.with(|w| w.set(w.get() + ((wparam.0 >> 16) as u16 as i16) as i32)),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => {}
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// The pointer on all windows at once: every press, move and release, held
/// on to while the button is down so that a window can be dragged off the
/// screen. True for a message that was its.
fn over_pointer(hwnd: HWND, msg: u32, wparam: WPARAM, (x, y): (i32, i32)) -> bool {
    use super::overview::Pointer;
    use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
    use windows::Win32::UI::WindowsAndMessaging::{WM_CAPTURECHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL};
    let push = |p: Pointer| {
        OVER_POINTER.with(|q| {
            let mut q = q.borrow_mut();
            // Only where it is now matters: a run of moves is one.
            if matches!((q.last(), &p), (Some(Pointer::Move(..)), Pointer::Move(..))) {
                q.pop();
            }
            q.push(p);
        })
    };
    match msg {
        WM_MOUSEMOVE => push(Pointer::Move(x, y)),
        WM_LBUTTONDOWN => {
            OVER_DOWN.with(|d| d.set(true));
            // SAFETY: the pointer stays ours while the button is down.
            unsafe { SetCapture(hwnd) };
            push(Pointer::Down { x, y, middle: false });
        }
        WM_LBUTTONUP => {
            // Let go here, so losing the capture below is no surprise.
            if OVER_DOWN.with(|d| d.replace(false)) {
                push(Pointer::Up { x, y, middle: false });
                // SAFETY: lets go of what the press took.
                let _ = unsafe { ReleaseCapture() };
            }
        }
        WM_MBUTTONDOWN => push(Pointer::Down { x, y, middle: true }),
        WM_MBUTTONUP => push(Pointer::Up { x, y, middle: true }),
        WM_CAPTURECHANGED => {
            if OVER_DOWN.with(|d| d.replace(false)) {
                push(Pointer::Lost);
            }
        }
        WM_MOUSEWHEEL => {
            let turned = SWITCH_WHEEL.with(|w| w.get()) + ((wparam.0 >> 16) as u16 as i16) as i32;
            SWITCH_WHEEL.with(|w| w.set(turned % 120));
            push(Pointer::Wheel(turned / 120));
        }
        _ => return false,
    }
    true
}

/// All windows at once is going: the pointer isn't its any more, and one it
/// still held (a window was being dragged) is let go.
pub(super) fn over_lets_go() {
    use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    OVER_UP.with(|u| u.set(false));
    if OVER_DOWN.with(|d| d.replace(false)) {
        // SAFETY: lets go of what a press took, on the thread that took it.
        let _ = unsafe { ReleaseCapture() };
    }
}

/// The window that has the keyboard while all windows at once is up, so
/// that what's typed comes as your layout types it.
pub(super) unsafe extern "system" fn over_key_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use super::overview::OverSaid;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
    use windows::Win32::UI::WindowsAndMessaging::{WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_CLOSE, WM_KEYDOWN, WM_SYSCHAR};
    let push = |k: OverSaid| OVER_KEYS.with(|q| q.borrow_mut().push(k));
    // SAFETY: plain key state reads, on the thread the key came to.
    let held = |vk: u16| unsafe { GetKeyState(vk as i32) } < 0;
    match msg {
        WM_ACTIVATE => push(OverSaid::Focus((wparam.0 & 0xFFFF) as u32 != WA_INACTIVE)),
        // Alt+F4 on it puts it away.
        WM_CLOSE => {
            push(OverSaid::Missed);
            return LRESULT(0);
        }
        WM_CHAR => {
            if let Some(c) = decode(wparam.0 as u16, &OVER_HIGH).filter(|c| !c.is_control()) {
                push(OverSaid::Typed(c));
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let (ctrl, shift) = (held(VK_CONTROL.0) && !held(VK_MENU.0), held(VK_SHIFT.0));
            let again = (lparam.0 >> 30) & 1 != 0;
            // The keys that do something, as a held key only once.
            let once = matches!(vk, 0x0D | 0x1B | 0x20 | 0x2E) || (ctrl && matches!(vk, 0x25 | 0x27 | 0x31..=0x39));
            let along = matches!(vk, 0x08 | 0x09 | 0x23..=0x28);
            if (once && !again) || (along && !once) {
                push(OverSaid::Key { vk, ctrl, shift });
            }
        }
        WM_SYSCHAR => return LRESULT(0),
        _ => {}
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// The hover strip: a thin line at the top edge that notices the pointer,
/// and while the dashboard is open, a cover over it that takes the wheel and
/// clicks (the island itself stays click-through).
pub(super) unsafe extern "system" fn strip_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL};
    let notches = (wparam.0 >> 16) as u16 as i16 as i32;
    match msg {
        WM_MOUSEMOVE => HOVERED.with(|h| h.set(true)),
        windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDOWN if thin(hwnd) => {
            pass_through(hwnd, false);
            return LRESULT(0);
        }
        windows::Win32::UI::WindowsAndMessaging::WM_RBUTTONDOWN if thin(hwnd) => {
            pass_through(hwnd, true);
            return LRESULT(0);
        }
        // Pressed on the open island: it may be a file dragged off the shelf.
        windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDOWN => {
            let mut p = windows::Win32::Foundation::POINT { x: (lparam.0 & 0xFFFF) as u16 as i16 as i32, y: ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32 };
            // SAFETY: converts a local point for our own window.
            let _ = unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p) };
            STRIP_DOWN.with(|d| d.set(Some((p.x, p.y))));
        }
        WM_MOUSEWHEEL => WHEEL.with(|w| w.set(w.get() - notches)),
        WM_MOUSEHWHEEL => WHEEL.with(|w| w.set(w.get() + notches)),
        WM_LBUTTONUP => {
            let mut p = windows::Win32::Foundation::POINT { x: (lparam.0 & 0xFFFF) as u16 as i16 as i32, y: ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32 };
            // SAFETY: converts a local point for our own window.
            let _ = unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p) };
            CLICK.with(|c| c.set(Some((p.x, p.y))));
        }
        // Clicking never takes the focus from the app you work in.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => {}
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Something done on another screen's dock.
#[derive(Clone, Copy, Debug)]
pub(super) enum OtherInput {
    Pointer(Option<(i32, i32)>),
    Click(i32, i32, dock::Button, dock::Mods),
    /// The wheel turned over it: 120 a notch, up positive.
    Wheel(i32),
}

/// Another screen's dock takes clicks too; it tells its window apart.
pub(super) unsafe extern "system" fn other_dock_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
    use windows::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP};
    const WM_MOUSELEAVE: u32 = 0x02A3;
    const MK_SHIFT: usize = 0x0004;
    const MK_CONTROL: usize = 0x0008;
    let at = ((lparam.0 & 0xFFFF) as u16 as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32);
    let tell = |input| OTHER_INPUT.with(|q| q.borrow_mut().push((hwnd.0 as isize, input)));
    match msg {
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            // SAFETY: the struct is initialised and sized.
            let _ = unsafe { TrackMouseEvent(&mut track) };
            tell(OtherInput::Pointer(Some(at)));
        }
        WM_MOUSELEAVE => tell(OtherInput::Pointer(None)),
        WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
            let mods = dock::Mods { shift: wparam.0 & MK_SHIFT != 0, ctrl: wparam.0 & MK_CONTROL != 0 };
            let button = match msg {
                WM_LBUTTONUP => dock::Button::Left,
                WM_MBUTTONUP => dock::Button::Middle,
                _ => dock::Button::Right,
            };
            tell(OtherInput::Click(at.0, at.1, button, mods));
        }
        WM_MOUSEWHEEL => tell(OtherInput::Wheel(i32::from((wparam.0 >> 16) as u16 as i16))),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => {}
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// A point in a window, in pixels.
pub(super) type Point = (i32, i32);

/// How far the pointer moves with the button down before a click is a drag, in pixels.
const DRAG_PX: i32 = 12;

/// The dock's window takes clicks, so it has a procedure of its own.
pub(super) unsafe extern "system" fn dock_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
    use windows::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP};
    const WM_MOUSELEAVE: u32 = 0x02A3;
    let at = ((lparam.0 & 0xFFFF) as u16 as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32);
    match msg {
        WM_MOUSEMOVE => {
            DOCK_POINTER.with(|p| p.set(Some(at)));
            // Asked again on every move, not only on the first: a click's
            // capture can end the tracking, and the leave would never come.
            let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            // SAFETY: the struct is initialised and sized.
            let _ = unsafe { TrackMouseEvent(&mut track) };
        }
        WM_MOUSELEAVE => DOCK_POINTER.with(|p| p.set(None)),
        windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDOWN => {
            DOCK_DOWN.with(|d| d.set(Some(at)));
            // A drag carries on past the bar's edge.
            // SAFETY: our own window.
            unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd) };
        }
        WM_LBUTTONUP if DOCK_DOWN.with(|d| d.get()).is_some_and(|d| (d.0 - at.0).abs() > DRAG_PX) => {
            // SAFETY: lets go of what WM_LBUTTONDOWN took.
            let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture() };
            let from = DOCK_DOWN.with(|d| d.take()).unwrap_or(at);
            DOCK_DROP.with(|d| d.set(Some((from, at))));
        }
        WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
            if msg == WM_LBUTTONUP {
                DOCK_DOWN.with(|d| d.set(None));
                // SAFETY: lets go of what WM_LBUTTONDOWN took.
                let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture() };
            }
            // The keys held come with the click.
            const MK_SHIFT: usize = 0x0004;
            const MK_CONTROL: usize = 0x0008;
            let mods = dock::Mods { shift: wparam.0 & MK_SHIFT != 0, ctrl: wparam.0 & MK_CONTROL != 0 };
            let button = match msg {
                WM_LBUTTONUP => dock::Button::Left,
                WM_MBUTTONUP => dock::Button::Middle,
                _ => dock::Button::Right,
            };
            DOCK_CLICK.with(|c| c.set(Some((at.0, at.1, button, mods))));
        }
        WM_MOUSEWHEEL => DOCK_WHEEL.with(|w| w.set(w.get() + ((wparam.0 >> 16) as u16 as i16) as i32)),
        // Clicking never takes the focus from the app you work in.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => {}
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// The open panel's window takes the pointer the same way.
pub(super) unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
    use windows::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_RBUTTONUP};
    const WM_MOUSELEAVE: u32 = 0x02A3;
    let at = ((lparam.0 & 0xFFFF) as u16 as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32);
    match msg {
        WM_MBUTTONUP => PANEL_CLICK.with(|c| c.set(Some((at.0, at.1, dock::Button::Middle)))),
        WM_MOUSEMOVE => {
            if PANEL_POINTER.with(|p| p.replace(Some(at))).is_none() {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                // SAFETY: the struct is initialised and sized.
                let _ = unsafe { TrackMouseEvent(&mut track) };
            }
        }
        WM_MOUSELEAVE => PANEL_POINTER.with(|p| p.set(None)),
        WM_LBUTTONDOWN => {
            PANEL_DOWN.with(|d| d.set(Some(at)));
            // A slider keeps following outside the panel.
            // SAFETY: our own window.
            unsafe { SetCapture(hwnd) };
        }
        WM_LBUTTONUP => {
            // SAFETY: lets go of what WM_LBUTTONDOWN took.
            let _ = unsafe { ReleaseCapture() };
            PANEL_CLICK.with(|c| c.set(Some((at.0, at.1, dock::Button::Left))));
        }
        WM_RBUTTONUP => PANEL_CLICK.with(|c| c.set(Some((at.0, at.1, dock::Button::Right)))),
        windows::Win32::UI::WindowsAndMessaging::WM_MOUSEWHEEL => PANEL_WHEEL.with(|v| v.set(v.get() + ((wparam.0 >> 16) as u16 as i16) as i32)),
        windows::Win32::UI::WindowsAndMessaging::WM_CHAR => {
            // A character outside the basic plane comes in two halves.
            let unit = wparam.0 as u16;
            let c = match (unit, HIGH.with(|h| h.take())) {
                (0xD800..=0xDBFF, _) => {
                    HIGH.with(|h| h.set(Some(unit)));
                    None
                }
                (0xDC00..=0xDFFF, Some(high)) => char::decode_utf16([high, unit]).next().and_then(Result::ok),
                _ => char::from_u32(unit as u32),
            };
            if let Some(c) = c {
                PANEL_KEYS.with(|k| k.borrow_mut().push(c));
            }
        }
        windows::Win32::UI::WindowsAndMessaging::WM_HOTKEY if wparam.0 as i32 == ESCAPE_HOTKEY => {
            PANEL_KEYS.with(|k| k.borrow_mut().push('\u{1b}'));
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => {}
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// A character outside the basic plane comes in two halves.
pub(super) fn decode(unit: u16, high: &'static std::thread::LocalKey<std::cell::Cell<Option<u16>>>) -> Option<char> {
    match (unit, high.with(|h| h.take())) {
        (0xD800..=0xDBFF, _) => {
            high.with(|h| h.set(Some(unit)));
            None
        }
        (0xDC00..=0xDFFF, Some(first)) => char::decode_utf16([first, unit]).next().and_then(Result::ok),
        _ => char::from_u32(unit as u32),
    }
}

/// Start's window: the one Project Night Sky window that takes the keyboard. Clicking it
/// activates it; losing the activation closes it, as a menu closes.
pub(super) unsafe extern "system" fn start_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT};
    use windows::Win32::UI::WindowsAndMessaging::{MA_ACTIVATE, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_DPICHANGED, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WM_SYSKEYDOWN};
    let at = ((lparam.0 & 0xFFFF) as u16 as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32);
    match msg {
        WM_MOUSEMOVE => START_KEYS.with(|k| {
            let mut k = k.borrow_mut();
            // Only where it is now matters: a run of moves is one.
            if let Some(StartKey::Pointer { .. }) = k.last() {
                k.pop();
            }
            k.push(StartKey::Pointer { x: at.0, y: at.1 });
        }),
        WM_LBUTTONUP | WM_RBUTTONUP => START_KEYS.with(|k| k.borrow_mut().push(StartKey::Press { x: at.0, y: at.1, right: msg == WM_RBUTTONUP })),
        WM_MOUSEWHEEL => {
            // The wheel says where on the screen; the rest are in the window.
            let mut p = windows::Win32::Foundation::POINT { x: at.0, y: at.1 };
            // SAFETY: our own window and a local point.
            let _ = unsafe { windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut p) };
            START_KEYS.with(|k| k.borrow_mut().push(StartKey::Wheel { x: p.x, y: p.y, delta: (wparam.0 >> 16) as u16 as i16 }));
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_ACTIVATE as isize),
        WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            START_GONE.with(|g| g.set(Some(StartGone::Inactive(lparam.0))));
        }
        windows::Win32::UI::WindowsAndMessaging::WM_CLOSE => {
            START_GONE.with(|g| g.set(Some(StartGone::Asked)));
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            START_GONE.with(|g| g.set(Some(StartGone::Dpi)));
            // Left where it is: it closes before it would be drawn at the new scale.
            return LRESULT(0);
        }
        WM_CHAR => {
            if let Some(c) = decode(wparam.0 as u16, &START_HIGH) {
                START_KEYS.with(|k| k.borrow_mut().push(StartKey::Char(c)));
            }
            return LRESULT(0);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            // SAFETY: plain key state reads, on the thread the key came to.
            let (ctrl, shift) = unsafe { (GetKeyState(VK_CONTROL.0 as i32) < 0, GetKeyState(VK_SHIFT.0 as i32) < 0) };
            // Windows marks a key pressed with Alt held (bit 29): Alt+1 to 8 runs a pin.
            let alt = msg == WM_SYSKEYDOWN && (lparam.0 >> 29) & 1 == 1;
            START_KEYS.with(|k| k.borrow_mut().push(if alt { StartKey::Alt(wparam.0 as u16) } else { StartKey::Down { vk: wparam.0 as u16, ctrl, shift } }));
        }
        // What Alt and a key make, which no menu here answers: no beep.
        windows::Win32::UI::WindowsAndMessaging::WM_SYSCHAR => return LRESULT(0),
        _ => {}
    }
    // SAFETY: default handling for our own window; translated presses come back as characters.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// The styles Start's window is made with: composed, over everything, kept out
/// of the taskbar and Alt+Tab, and, unlike every other Project Night Sky window, able to
/// take the keyboard (no `WS_EX_NOACTIVATE`).
pub(super) fn start_styles() -> (windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE, windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE) {
    (WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST, WS_POPUP)
}

/// Start's window, of class `class`.
pub(super) fn start_window(class: windows::core::PCWSTR) -> windows::core::Result<HWND> {
    let (ex, style) = start_styles();
    // SAFETY: window creation on this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let cursor = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(None, windows::Win32::UI::WindowsAndMessaging::IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: Some(start_proc), hInstance: instance.into(), lpszClassName: class, hCursor: cursor, ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(ex, class, w!("Night Sky Start"), style, 0, 0, 1, 1, None, None, Some(instance.into()), None)
    }
}

/// The wallpaper picker's windows: the cards window takes the pointer and never
/// the keyboard; the small key window takes the keyboard, and losing it closes
/// the picker. A full-screen window in front makes Wallpaper Engine unload its
/// wallpaper (measured: within 0.9 s), so the one in front is never full
/// screen.
pub(super) unsafe extern "system" fn wall_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT};
    use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
    use windows::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_CLOSE, WM_DPICHANGED, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WM_SYSCHAR, WM_SYSKEYDOWN};
    let at = ((lparam.0 & 0xFFFF) as u16 as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32);
    let push = |k: WallKey| WALL_KEYS.with(|q| q.borrow_mut().push(k));
    let gone = |g: StartGone| WALL_GONE.with(|c| c.set(Some(g)));
    match msg {
        WM_MOUSEMOVE => WALL_KEYS.with(|q| {
            let mut q = q.borrow_mut();
            if let Some(WallKey::Pointer { .. }) = q.last() {
                q.pop();
            }
            q.push(WallKey::Pointer { x: at.0, y: at.1 });
        }),
        WM_LBUTTONDOWN => {
            // SAFETY: the pointer stays ours while the button is down, for a drag.
            unsafe { SetCapture(hwnd) };
            push(WallKey::LeftDown { x: at.0, y: at.1 });
        }
        WM_LBUTTONUP => {
            // SAFETY: lets go of what WM_LBUTTONDOWN took.
            let _ = unsafe { ReleaseCapture() };
            push(WallKey::Press { x: at.0, y: at.1, double: false });
        }
        WM_LBUTTONDBLCLK => push(WallKey::Press { x: at.0, y: at.1, double: true }),
        WM_RBUTTONUP => push(WallKey::Right { x: at.0, y: at.1 }),
        WM_MOUSEWHEEL => {
            push(WallKey::Wheel { delta: (wparam.0 >> 16) as u16 as i16 });
            return LRESULT(0);
        }
        // A click on the cards leaves the keyboard with the key window.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => gone(StartGone::Inactive(lparam.0)),
        // Given the keyboard while closed: it passes it on.
        WM_ACTIVATE => super::wallpick::view::closed_but_in_front(),
        WM_CLOSE => {
            gone(StartGone::Asked);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            gone(StartGone::Dpi);
            return LRESULT(0);
        }
        WM_CHAR => {
            if let Some(c) = decode(wparam.0 as u16, &WALL_HIGH) {
                push(WallKey::Char(c));
            }
            return LRESULT(0);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            // SAFETY: plain key state reads, on the thread the key came to.
            let (ctrl, shift) = unsafe { (GetKeyState(VK_CONTROL.0 as i32) < 0, GetKeyState(VK_SHIFT.0 as i32) < 0) };
            // A held key repeats: only its first press counts (bit 30 is "was down").
            if (lparam.0 >> 30) & 1 == 0 || wparam.0 as u16 != 0x20 {
                push(WallKey::Down { vk: wparam.0 as u16, ctrl, shift });
            }
        }
        WM_KEYUP => push(WallKey::Up(wparam.0 as u16)),
        WM_SYSCHAR => return LRESULT(0),
        _ => {}
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// The wallpaper picker's cards window: composed, over the apps, with
/// double clicks, never taking the keyboard.
pub(super) fn wall_window(class: windows::core::PCWSTR) -> windows::core::Result<HWND> {
    let (ex, style) = start_styles();
    // SAFETY: window creation on this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let cursor = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(None, windows::Win32::UI::WindowsAndMessaging::IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSW { style: windows::Win32::UI::WindowsAndMessaging::CS_DBLCLKS, lpfnWndProc: Some(wall_proc), hInstance: instance.into(), lpszClassName: class, hCursor: cursor, ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(ex | WS_EX_NOACTIVATE, class, w!("Project Night Sky wallpapers"), style, 0, 0, 1, 1, None, None, Some(instance.into()), None)
    }
}

/// The picker's key window: 1×1, owned by nobody (Wallpaper Engine looks
/// at the root owner of the window in front), over everything and fully
/// see-through, clicks going through it. It takes the keyboard, names the picture for Narrator, and
/// owns U's Open dialog, which so stays over the picker.
pub(super) fn wall_key_window(class: windows::core::PCWSTR) -> windows::core::Result<HWND> {
    key_window(class, Some(wall_proc), w!("Wallpaper picker"))
}

/// The same for all windows at once.
pub(super) fn over_key_window() -> windows::core::Result<HWND> {
    let hwnd = key_window(w!("NightSky-overview-keys"), Some(over_key_proc), w!("All windows"))?;
    OVER_KEY_WINDOW.store(hwnd.0 as isize, std::sync::atomic::Ordering::Release);
    Ok(hwnd)
}

fn key_window(class: windows::core::PCWSTR, wndproc: windows::Win32::UI::WindowsAndMessaging::WNDPROC, title: windows::core::PCWSTR) -> windows::core::Result<HWND> {
    // SAFETY: window creation on this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let wc = WNDCLASSW { lpfnWndProc: wndproc, hInstance: instance.into(), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT, class, title, WS_POPUP, 0, 0, 1, 1, None, None, Some(instance.into()), None)?;
        let _ = SetLayeredWindowAttributes(hwnd, windows::Win32::Foundation::COLORREF(0), 0, LWA_ALPHA);
        Ok(hwnd)
    }
}

/// The picker's backdrop: never takes the keyboard. The cards window over it
/// has the clicks; with no cards up (a quick tap of Win+W), one ends the
/// change's turn over your windows.
pub(super) unsafe extern "system" fn wall_back_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, WM_LBUTTONDOWN, WM_MOUSEACTIVATE};
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_LBUTTONDOWN {
        WALL_KEYS.with(|k| k.borrow_mut().push(WallKey::LeftDown { x: 0, y: 0 }));
        return LRESULT(0);
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// The picker's backdrop window, which shows the desktop's own wallpaper
/// layer live (a DWM thumbnail of Progman) under the cards: no surface of
/// its own, so only the thumbnail is drawn, at its opacity.
pub(super) fn wall_back_window(class: windows::core::PCWSTR) -> windows::core::Result<HWND> {
    // SAFETY: window creation on this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let wc = WNDCLASSW { lpfnWndProc: Some(wall_back_proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, class, w!("Project Night Sky wallpapers backdrop"), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance.into()), None)
    }
}

/// Start's stage: it never takes the keyboard, and a press on it puts Start
/// away, as Esc does (the window you were in gets the keyboard back).
pub(super) unsafe extern "system" fn backdrop_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_RBUTTONDOWN};
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            START_GONE.with(|g| g.set(Some(StartGone::Asked)));
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Start's stage, of class `class`: composed, over the apps, out of the
/// taskbar and Alt+Tab, never taking the keyboard.
pub(super) fn backdrop_window(class: windows::core::PCWSTR) -> windows::core::Result<HWND> {
    // SAFETY: window creation on this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let cursor = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(None, windows::Win32::UI::WindowsAndMessaging::IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: Some(backdrop_proc), hInstance: instance.into(), lpszClassName: class, hCursor: cursor, ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, class, w!("Night Sky Start stage"), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance.into()), None)
    }
}

/// A window for the dock or a panel: composed like the others, but it takes the pointer.
pub(super) fn input_window(class: windows::core::PCWSTR, wndproc: windows::Win32::UI::WindowsAndMessaging::WNDPROC) -> windows::core::Result<HWND> {
    // SAFETY: window creation on this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let cursor = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(None, windows::Win32::UI::WindowsAndMessaging::IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: wndproc, hInstance: instance.into(), lpszClassName: class, hCursor: cursor, ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, w!("Project Night Sky"), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance.into()), None)
    }
}

pub(super) fn window(class: windows::core::PCWSTR, wndproc: windows::Win32::UI::WindowsAndMessaging::WNDPROC, click_through: bool) -> windows::core::Result<HWND> {
    // SAFETY: window creation on this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        // The normal arrow: with no cursor of its own, a window keeps whatever
        // shape the pointer had (often the busy one from an app starting).
        let cursor = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(None, windows::Win32::UI::WindowsAndMessaging::IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: wndproc, hInstance: instance.into(), lpszClassName: class, hCursor: cursor, ..Default::default() };
        RegisterClassW(&wc);
        let mut style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if click_through {
            style |= WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT;
        }
        let hwnd = CreateWindowExW(style, class, w!("Project Night Sky"), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance.into()), None)?;
        // Click-through needs a layered window; the swapchain does the alpha.
        // The hover strip is nearly invisible but still takes the pointer.
        SetLayeredWindowAttributes(hwnd, windows::Win32::Foundation::COLORREF(0), if click_through { 255 } else { 1 }, LWA_ALPHA)?;
        Ok(hwnd)
    }
}
