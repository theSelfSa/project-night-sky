//! Which windows Glass may touch: an app's own top-level windows with a
//! title bar, as they show. Never menus, tooltips, tool windows, the
//! shell's own surfaces, windows hidden on another desktop, or a window
//! that has its whole screen to itself.

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOT, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW, GetWindowLongW, GetWindowThreadProcessId, IsWindow, IsWindowVisible, WS_CAPTION, WS_CHILD, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

/// The shell's own windows and other surfaces that are never glassed.
pub const NEVER_CLASSES: &[&str] = &[
    "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Progman", "WorkerW", "#32768", "tooltips_class32", "Windows.UI.Core.CoreWindow", "XamlExplorerHostIslandWindow",
    "TopLevelWindowForOverflowXamlIsland", "ForegroundStaging", "MultitaskingViewFrame", "TaskListThumbnailWnd", "Shell_InputSwitchTopLevelWindow", "NotifyIconOverflowWindow",
    "Xaml_WindowedPopupClass", "ConsoleWindowClass", "PseudoConsoleWindow",
];

/// The process a window belongs to.
pub fn pid_of(hwnd: isize) -> u32 {
    let mut pid = 0;
    // SAFETY: a plain window query into a local.
    unsafe { GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid)) };
    pid
}

/// The thread a window belongs to.
pub fn tid_of(hwnd: isize) -> u32 {
    // SAFETY: a plain window query.
    unsafe { GetWindowThreadProcessId(HWND(hwnd as *mut _), None) }
}

pub fn class_of(hwnd: isize) -> String {
    let mut b = [0u16; 128];
    // SAFETY: into a local buffer.
    let n = unsafe { GetClassNameW(HWND(hwnd as *mut _), &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

/// Whether a window still exists.
pub fn exists(hwnd: isize) -> bool {
    // SAFETY: a plain query.
    unsafe { IsWindow(Some(HWND(hwnd as *mut _))) }.as_bool()
}

/// Hidden by Windows on another desktop, or as a suspended app.
pub fn cloaked(hwnd: isize) -> bool {
    let mut v = 0u32;
    // SAFETY: a 4-byte attribute into a local.
    unsafe { DwmGetWindowAttribute(HWND(hwnd as *mut _), DWMWA_CLOAKED, &mut v as *mut u32 as *mut _, 4) }.is_ok() && v != 0
}

/// Whether Glass may touch this window, from its own look; or why not.
/// The app it belongs to is a separate question ([`crate::rule`]).
pub fn eligible(hwnd: isize) -> Result<(), &'static str> {
    let h = HWND(hwnd as *mut _);
    // SAFETY: plain window queries.
    let (alive, visible, root, style, ex) = unsafe {
        (IsWindow(Some(h)).as_bool(), IsWindowVisible(h).as_bool(), GetAncestor(h, GA_ROOT), GetWindowLongW(h, GWL_STYLE) as u32, GetWindowLongW(h, GWL_EXSTYLE) as u32)
    };
    if !alive {
        return Err("gone");
    }
    if !visible {
        return Err("hidden");
    }
    if root != h || style & WS_CHILD.0 != 0 {
        return Err("not a top-level window");
    }
    if style & WS_CAPTION.0 != WS_CAPTION.0 {
        return Err("no title bar");
    }
    if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
        return Err("a tool window");
    }
    if NEVER_CLASSES.iter().any(|c| *c == class_of(hwnd)) {
        return Err("one of the shell's own");
    }
    if cloaked(hwnd) {
        return Err("hidden by Windows");
    }
    if nightsky_win::window::full_screen(hwnd) {
        return Err("full screen");
    }
    Ok(())
}

/// Every top-level window, front to back.
pub fn top_level() -> Vec<isize> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        // SAFETY: `l` is the Vec handed in below, alive for the whole enumeration.
        unsafe { (*(l.0 as *mut Vec<isize>)).push(h.0 as isize) };
        BOOL(1)
    }
    let mut out: Vec<isize> = Vec::new();
    // SAFETY: the callback only pushes into `out`.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut out as *mut Vec<isize> as isize)) };
    out
}
