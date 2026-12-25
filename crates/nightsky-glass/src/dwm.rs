//! DWM's window attributes, read and set from Project Night Sky's own process: the outside
//! layer. Proven from outside on build 26300 (measured): the backdrop, dark
//! title and corners hold, and read back; the border and title colours hold but
//! can't be read; extending the frame holds.
//!
//! Never used: the accent-policy blur (from outside it blanks the window),
//! and the backdrop "none" unless a rule asks for it (it takes an app's own
//! away).

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWINDOWATTRIBUTE, DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DwmSetWindowAttribute};
use windows::Win32::UI::Controls::MARGINS;

use crate::keep::{Change, Readable};

fn get(hwnd: isize, attr: DWMWINDOWATTRIBUTE) -> Option<u32> {
    let mut v = 0u32;
    // SAFETY: a 4-byte attribute into a local.
    unsafe { DwmGetWindowAttribute(HWND(hwnd as *mut _), attr, &mut v as *mut u32 as *mut _, 4) }.ok().map(|_| v)
}

fn set(hwnd: isize, attr: DWMWINDOWATTRIBUTE, v: u32) -> windows::core::Result<()> {
    // SAFETY: a 4-byte attribute from a local.
    unsafe { DwmSetWindowAttribute(HWND(hwnd as *mut _), attr, &v as *const u32 as *const _, 4) }
}

/// What DWM reads back of a window now.
pub fn read(hwnd: isize) -> Readable {
    Readable {
        backdrop: get(hwnd, DWMWA_SYSTEMBACKDROP_TYPE),
        dark: get(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE).map(|v| v != 0),
        corners: get(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE),
    }
}

/// Sets each change; the ones that failed, with why.
pub fn apply(hwnd: isize, changes: &[Change]) -> Vec<(Change, String)> {
    let mut failed = Vec::new();
    for &c in changes {
        let r = match c {
            Change::Backdrop(v) => set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, v),
            Change::Dark(on) => set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(on)),
            Change::Corners(v) => set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, v),
            Change::Border(v) => set(hwnd, DWMWA_BORDER_COLOR, v),
            Change::Title(v) => set(hwnd, DWMWA_CAPTION_COLOR, v),
            Change::Extend(on) => {
                let m = if on { -1 } else { 0 };
                let margins = MARGINS { cxLeftWidth: m, cxRightWidth: m, cyTopHeight: m, cyBottomHeight: m };
                // SAFETY: margins from a local.
                unsafe { DwmExtendFrameIntoClientArea(HWND(hwnd as *mut _), &margins) }
            }
        };
        if let Err(e) = r {
            failed.push((c, format!("{:#010x}", e.code().0)));
        }
    }
    failed
}

/// Whether Windows' apps are dark (`AppsUseLightTheme` is 0).
pub fn apps_dark() -> bool {
    nightsky_win::registry::dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0)
}

/// A window's frame on screen, for checks.
pub fn frame(hwnd: isize) -> Option<RECT> {
    use windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS;
    let mut r = RECT::default();
    // SAFETY: a RECT into a local.
    unsafe { DwmGetWindowAttribute(HWND(hwnd as *mut _), DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut _, size_of::<RECT>() as u32) }.ok().map(|_| r)
}
