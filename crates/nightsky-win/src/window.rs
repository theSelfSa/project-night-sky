//! Arranging the window in front from the dial: its shape and its place on
//! the screen are two separate steps, so either can change without the other.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{SC_CLOSE, WM_SYSCOMMAND, 
    GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsHungAppWindow, IsZoomed, PostMessageW, SHOW_WINDOW_CMD, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOZORDER, SetWindowPos, ShowWindowAsync,
};

/// Puts a window of our own at a place (left, top, width, height), above the
/// others, or takes it off the screen. It never takes the keyboard.
pub fn stand(hwnd: isize, (x, y, w, h): (i32, i32, i32, i32), shown: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SW_HIDE, SWP_SHOWWINDOW, ShowWindow};
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: plain window placing; a handle that's gone is refused.
    unsafe {
        if !shown {
            // If it has the keyboard, the next window gets it. Hidden by
            // SetWindowPos it would keep it, and what's typed goes nowhere.
            return ShowWindow(hwnd, SW_HIDE).as_bool();
        }
        SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW).is_ok()
    }
}

/// Shapes, smallest first, as parts of the screen's free area (width, height).
pub const SIZES: [(&str, f32, f32); 8] = [
    ("Small", 0.40, 0.45),
    ("Quarter", 0.50, 0.50),
    ("Third", 1.0 / 3.0, 1.0),
    ("Medium", 0.60, 0.70),
    ("Half", 0.50, 1.0),
    ("Two thirds", 2.0 / 3.0, 1.0),
    ("Large", 0.80, 0.85),
    ("Full screen", 1.0, 1.0),
];

/// Places, from the centre and then clockwise round the screen from the left
/// (as fractions: 0 left / top, 0.5 centre, 1 right / bottom).
pub const PLACES: [(&str, f32, f32); 9] = [
    ("Centre", 0.5, 0.5),
    ("Left", 0.0, 0.5),
    ("Top left", 0.0, 0.0),
    ("Top", 0.5, 0.0),
    ("Top right", 1.0, 0.0),
    ("Right", 1.0, 0.5),
    ("Bottom right", 1.0, 1.0),
    ("Bottom", 0.5, 1.0),
    ("Bottom left", 0.0, 1.0),
];

/// Ready-made arrangements, shape and place together, most used first:
/// (name, left, top, width, height) as parts of the screen's free area.
pub const LAYOUTS: [(&str, f32, f32, f32, f32); 16] = [
    ("Left half", 0.0, 0.0, 0.5, 1.0),
    ("Right half", 0.5, 0.0, 0.5, 1.0),
    ("Maximised", 0.0, 0.0, 1.0, 1.0),
    ("Centre", 0.1, 0.075, 0.8, 0.85),
    ("Left two thirds", 0.0, 0.0, 2.0 / 3.0, 1.0),
    ("Right two thirds", 1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0),
    ("Left third", 0.0, 0.0, 1.0 / 3.0, 1.0),
    ("Middle third", 1.0 / 3.0, 0.0, 1.0 / 3.0, 1.0),
    ("Right third", 2.0 / 3.0, 0.0, 1.0 / 3.0, 1.0),
    ("Top left", 0.0, 0.0, 0.5, 0.5),
    ("Top right", 0.5, 0.0, 0.5, 0.5),
    ("Bottom right", 0.5, 0.5, 0.5, 0.5),
    ("Bottom left", 0.0, 0.5, 0.5, 0.5),
    ("Top half", 0.0, 0.0, 1.0, 0.5),
    ("Bottom half", 0.0, 0.5, 1.0, 0.5),
    ("Small, centred", 0.3, 0.275, 0.4, 0.45),
];

/// Whether a window has stopped answering. What's done to another app's window
/// goes through its message loop, so a call that waits for that would hang too:
/// everything here is queued for it instead, and a hung window is left alone.
pub fn hung(hwnd: HWND) -> bool {
    // SAFETY: a plain query; a stale handle is simply false.
    unsafe { IsHungAppWindow(hwnd) }.as_bool()
}

/// Asks a window to show this way; false if it can't be asked.
fn show(hwnd: HWND, how: SHOW_WINDOW_CMD) -> bool {
    // SAFETY: only queues the request for the window's own thread.
    !hung(hwnd) && unsafe { ShowWindowAsync(hwnd, how) }.as_bool()
}

/// Moves and sizes a window without waiting for it.
fn move_to(hwnd: HWND, x: i32, y: i32, width: i32, height: i32) -> bool {
    // SAFETY: only queues the request for the window's own thread.
    !hung(hwnd) && unsafe { SetWindowPos(hwnd, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) }.is_ok()
}

/// Where a window was before a layout was tried on it (to put it back).
#[derive(Clone, Copy, Debug)]
pub struct Saved {
    pub hwnd: isize,
    rect: RECT,
    maximized: bool,
}

pub fn save(hwnd: isize) -> Saved {
    let h = HWND(hwnd as *mut _);
    let mut rect = RECT::default();
    // SAFETY: plain window queries into a local rect.
    let maximized = unsafe {
        let _ = GetWindowRect(h, &mut rect);
        IsZoomed(h).as_bool()
    };
    Saved { hwnd, rect, maximized }
}

pub fn restore(saved: &Saved) -> bool {
    let h = HWND(saved.hwnd as *mut _);
    if saved.maximized {
        return maximize(h);
    }
    // SAFETY: a plain query.
    let zoomed = unsafe { IsZoomed(h) }.as_bool();
    let r = saved.rect;
    if zoomed && !hung(h) && crate::window_motion::ask(crate::window_motion::Ask::Morph(saved.hwnd, crate::window_motion::Change::Outer(crate::window_motion::Rect::from(r)))) {
        return true;
    }
    if zoomed {
        show(h, SW_RESTORE);
    }
    glide_to(h, zoomed, r.left, r.top, r.right - r.left, r.bottom - r.top)
}

/// Maximizes a window, its picture morphing there when window motion takes it over.
fn maximize(hwnd: HWND) -> bool {
    use crate::window_motion::{Ask, Change, ask};
    if !hung(hwnd) && ask(Ask::Morph(hwnd.0 as isize, Change::Maximize)) {
        return true;
    }
    show(hwnd, SW_MAXIMIZE)
}

/// Moves and sizes a window, gliding there when window motion takes it
/// over; a window just brought back from maximized goes there at once.
fn glide_to(hwnd: HWND, was_zoomed: bool, x: i32, y: i32, width: i32, height: i32) -> bool {
    use crate::window_motion::{Ask, Rect, ask};
    if !was_zoomed && !hung(hwnd) && ask(Ask::Place(hwnd.0 as isize, Rect::new(x, y, x + width, y + height))) {
        return true;
    }
    move_to(hwnd, x, y, width, height)
}

/// Gives the window one of the ready-made [`LAYOUTS`].
pub fn lay_out(hwnd: isize, layout: usize) -> bool {
    let Some(&(_, x, y, w, h)) = LAYOUTS.get(layout) else { return false };
    if w >= 1.0 && h >= 1.0 {
        return maximize(HWND(hwnd as *mut _));
    }
    place_at(HWND(hwnd as *mut _), x, y, w, h)
}

/// Puts what you see of the window at these parts of the screen's free area.
fn place_at(hwnd: HWND, fx: f32, fy: f32, fw: f32, fh: f32) -> bool {
    // SAFETY: window calls on a live handle.
    unsafe {
        let zoomed = IsZoomed(hwnd).as_bool();
        let work = work_area(hwnd);
        let (ww, wh) = ((work.right - work.left) as f32, (work.bottom - work.top) as f32);
        let (x, y) = (work.left + (ww * fx).round() as i32, work.top + (wh * fy).round() as i32);
        let (w, h) = ((ww * fw).round() as i32, (wh * fh).round() as i32);
        // From maximized: back from it and there, its picture morphing.
        if zoomed && !hung(hwnd) && crate::window_motion::ask(crate::window_motion::Ask::Morph(hwnd.0 as isize, crate::window_motion::Change::Seen(crate::window_motion::Rect::new(x, y, x + w, y + h)))) {
            return true;
        }
        if zoomed {
            show(hwnd, SW_RESTORE);
        }
        // The invisible border around the window: place what you see, not it.
        let (mut outer, inner) = (RECT::default(), visible(hwnd));
        let _ = GetWindowRect(hwnd, &mut outer);
        let (l, t, r, b) = (inner.left - outer.left, inner.top - outer.top, outer.right - inner.right, outer.bottom - inner.bottom);
        glide_to(hwnd, zoomed, x - l, y - t, w + l + r, h + t + b)
    }
}

/// The window in front, unless it is the desktop or the taskbar.
pub fn front() -> Option<isize> {
    // SAFETY: plain window queries.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return None;
        }
        (!is_desktop(&crate::focus::class(hwnd.0 as isize))).then_some(hwnd.0 as isize)
    }
}

fn is_desktop(class: &str) -> bool {
    ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&class)
}

/// The desktop, or something of Windows' own that can fill a screen for a
/// moment: Task View, the Alt+Tab it shows, Start and the lock screen.
fn is_shell(class: &str) -> bool {
    is_desktop(class) || ["XamlExplorerHostIslandWindow", "MultitaskingViewFrame", "Windows.UI.Core.CoreWindow", "ForegroundStaging", "LockScreenInputOcclusionFrame"].contains(&class)
}

/// Whether `window` reaches every edge of `screen`.
fn covers(window: RECT, screen: RECT) -> bool {
    window.left <= screen.left && window.top <= screen.top && window.right >= screen.right && window.bottom >= screen.bottom
}

/// The screen a window is mostly on.
fn screen_of(hwnd: HWND) -> Option<MONITORINFO> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: monitor query with an initialised out struct.
    unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool().then_some(info)
}

/// Whether a window has its whole screen to itself: a borderless game, a video
/// or a browser gone full screen, which Windows' own checks don't always count.
/// Not the desktop, or the shell passing through. See [`fills`].
pub fn full_screen(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GWL_STYLE, GetWindowLongW};
    let hwnd = HWND(hwnd as *mut _);
    let mut window = RECT::default();
    // SAFETY: plain window queries into locals.
    let (rect_read, zoomed, style) = unsafe { (GetWindowRect(hwnd, &mut window).is_ok(), IsZoomed(hwnd).as_bool(), GetWindowLongW(hwnd, GWL_STYLE) as u32) };
    rect_read && !is_shell(&crate::focus::class(hwnd.0 as isize)) && screen_of(hwnd).is_some_and(|info| fills(window, info.rcMonitor, zoomed, style))
}

/// Whether a window of this place and style fills its screen: it reaches every
/// edge, and is either not maximised or maximised with no frame at all. Firefox
/// and Zen go full screen (F11, or a video's) keeping the window maximised and
/// dropping its title bar and sizing border. A maximised window keeps its frame,
/// and with the taskbar away it reaches every edge too, so the frame is what
/// tells the two apart.
fn fills(window: RECT, screen: RECT, zoomed: bool, style: u32) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{WS_CAPTION, WS_THICKFRAME};
    let framed = style & (WS_CAPTION.0 | WS_THICKFRAME.0) != 0;
    covers(window, screen) && (!zoomed || !framed)
}

/// Whether a window is on the main screen, where the dock lives.
/// The screen a window is on (the one it's mostly on), by handle.
pub fn monitor_of(hwnd: isize) -> isize {
    // SAFETY: a plain query.
    unsafe { MonitorFromWindow(HWND(hwnd as *mut _), MONITOR_DEFAULTTONEAREST) }.0 as isize
}

/// File Explorer's copy and move windows on screen: (window, its title, which
/// says how far it is, as "45% complete").
pub fn copy_windows() -> Vec<(isize, String)> {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowTextW, IsWindowVisible};
    let mut out = Vec::new();
    let mut after = None;
    // SAFETY: plain window queries, one after another.
    unsafe {
        while let Ok(hwnd) = FindWindowExW(None, after, windows::core::w!("OperationStatusWindow"), None) {
            if hwnd.is_invalid() {
                break;
            }
            after = Some(hwnd);
            if IsWindowVisible(hwnd).as_bool() {
                let mut text = [0u16; 256];
                let len = GetWindowTextW(hwnd, &mut text).max(0) as usize;
                out.push((hwnd.0 as isize, String::from_utf16_lossy(&text[..len])));
            }
        }
    }
    out
}

/// How far a copy window says it is ("45% complete": 0.45), with the sign on
/// either side and in any digits Windows writes ("%45", "٤٥٪").
pub fn copy_share(title: &str) -> Option<f32> {
    let digit = |c: char| match c {
        '0'..='9' => c.to_digit(10),
        '\u{660}'..='\u{669}' => Some(c as u32 - 0x660),
        '\u{6F0}'..='\u{6F9}' => Some(c as u32 - 0x6F0),
        _ => None,
    };
    let sign = |c: &char| matches!(c, '%' | '\u{66A}');
    let shown: Vec<char> = title.chars().filter(|c| !c.is_whitespace() && !matches!(c, '\u{200E}' | '\u{200F}' | '\u{61C}')).collect();
    let from = shown.iter().position(|c| digit(*c).is_some())?;
    let digits: Vec<u32> = shown[from..].iter().map_while(|c| digit(*c)).collect();
    let signed = shown.get(from + digits.len()).is_some_and(sign) || from.checked_sub(1).is_some_and(|i| sign(&shown[i]));
    (signed && digits.len() <= 3).then(|| (digits.iter().fold(0, |n, d| n * 10 + d) as f32 / 100.0).clamp(0.0, 1.0))
}

/// The main screen, by handle.
pub fn main_screen() -> isize {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    // SAFETY: a plain query.
    unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize
}

/// This thread's places are the screens' own pixels, as hooks give them.
pub fn real_pixels() {
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
    // SAFETY: this thread's own setting.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// Where a screen is, in pixels, and its scale.
pub fn screen_at(screen: isize) -> Option<(windows::Win32::Foundation::RECT, f32)> {
    use windows::Win32::Graphics::Gdi::HMONITOR;
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let monitor = HMONITOR(screen as *mut _);
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut x, mut y) = (96u32, 96u32);
    // SAFETY: plain queries into locals of the sizes they're told.
    unsafe {
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        GetMonitorInfoW(monitor, &mut info).as_bool().then_some((info.rcMonitor, x as f32 / 96.0))
    }
}

/// Every screen, by handle.
pub fn screens() -> Vec<isize> {
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    unsafe extern "system" fn each(monitor: HMONITOR, _dc: HDC, _rect: *mut RECT, list: LPARAM) -> windows::core::BOOL {
        // SAFETY: `list` points at the list below for the whole enumeration.
        unsafe { (*(list.0 as *mut Vec<isize>)).push(monitor.0 as isize) };
        windows::core::BOOL(1)
    }
    let mut list: Vec<isize> = Vec::new();
    // SAFETY: the callback only touches `list`, which outlives the call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut list as *mut Vec<isize> as isize));
    }
    list
}

/// The screen's free area (without the taskbar) around a window.
fn work_area(hwnd: HWND) -> RECT {
    // SAFETY: monitor query with an initialised out struct.
    unsafe {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
        info.rcWork
    }
}

/// The window as you see it (without the invisible resize border).
fn visible(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    // SAFETY: reads into a local rect; falls back to the plain window rect.
    unsafe {
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32).is_err() {
            let _ = GetWindowRect(hwnd, &mut r);
        }
    }
    r
}

/// How big Windows' live picture of a window is: as big as the window you
/// see. Without asking for it (most of a millisecond each); none for one it
/// has to be asked about: minimized, or stretched for its screen.
pub fn picture_size(hwnd: isize) -> Option<(i32, i32)> {
    picture_part(hwnd).map(|p| (p.right - p.left, p.bottom - p.top))
}

/// The same, as a part to show of the live picture is given: Windows counts
/// that from the edge of the border you don't see.
pub fn picture_part(hwnd: isize) -> Option<RECT> {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::IsIconic;
    let hwnd = HWND(hwnd as *mut _);
    let (mut r, mut x, mut y) = (RECT::default(), 0, 0);
    // SAFETY: plain queries into locals; one that closed just fails.
    unsafe {
        if IsIconic(hwnd).as_bool() || GetWindowRect(hwnd, &mut r).is_err() || GetDpiForMonitor(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut x, &mut y).is_err() || GetDpiForWindow(hwnd) != x {
            return None;
        }
    }
    let seen = visible(hwnd);
    (seen.right > seen.left && seen.bottom > seen.top).then(|| RECT { left: seen.left - r.left, top: seen.top - r.top, right: seen.right - r.left, bottom: seen.bottom - r.top })
}

/// The window's frame as you see it, in screen pixels: (left, top, right, bottom).
pub fn frame(hwnd: isize) -> (i32, i32, i32, i32) {
    let r = visible(HWND(hwnd as *mut _));
    (r.left, r.top, r.right, r.bottom)
}

/// The id of the process a window belongs to (0 for none).
pub fn process_id(hwnd: isize) -> u32 {
    let mut pid = 0;
    // SAFETY: reads the window's process id into a local.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid)) };
    pid
}

/// Whether a window is minimized.
pub fn minimized(hwnd: isize) -> bool {
    // SAFETY: a plain query; a stale handle is simply false.
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsIconic(HWND(hwnd as *mut _)) }.as_bool()
}

/// Whether a window is snapped to a side or corner of its screen (Windows'
/// own arrangement, not maximized).
pub fn arranged(hwnd: isize) -> bool {
    // SAFETY: a plain query; a stale handle is simply false.
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowArranged(HWND(hwnd as *mut _)) }.as_bool()
}

/// Whether this is Task View (or the Alt+Tab Windows draws with it).
pub fn task_view(hwnd: isize) -> bool {
    ["XamlExplorerHostIslandWindow", "MultitaskingViewFrame"].contains(&crate::focus::class(hwnd).as_str())
}

/// Where a window is now, as the nearest (shape, place) of the lists above.
pub fn current(hwnd: isize) -> (usize, usize) {
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: plain window query.
    if unsafe { IsZoomed(hwnd) }.as_bool() {
        return (SIZES.len() - 1, 0);
    }
    let (work, r) = (work_area(hwnd), visible(hwnd));
    let (ww, wh) = ((work.right - work.left) as f32, (work.bottom - work.top) as f32);
    let (fw, fh) = ((r.right - r.left) as f32 / ww, (r.bottom - r.top) as f32 / wh);
    let size = (0..SIZES.len() - 1)
        .min_by(|&a, &b| {
            let d = |i: usize| (SIZES[i].1 - fw).abs() + (SIZES[i].2 - fh).abs();
            d(a).total_cmp(&d(b))
        })
        .unwrap_or(0);
    // Where its middle sits, compared with each place's middle for this shape.
    let (cx, cy) = (((r.left + r.right) / 2 - work.left) as f32 / ww, ((r.top + r.bottom) / 2 - work.top) as f32 / wh);
    let place = (0..PLACES.len())
        .min_by(|&a, &b| {
            let d = |i: usize| {
                let (px, py) = middle(i, fw, fh);
                (px - cx).powi(2) + (py - cy).powi(2)
            };
            d(a).total_cmp(&d(b))
        })
        .unwrap_or(0);
    (size, place)
}

/// The next place round from `place` (`step` places on) where a window of
/// shape `size` actually goes somewhere else: a full-height window is at the
/// same spot whether "right", "top right" or "bottom right".
pub fn next_place(size: usize, place: usize, step: i32) -> usize {
    let (_, fw, fh) = SIZES[size.min(SIZES.len() - 1)];
    let n = PLACES.len() as i32;
    let here = middle(place % PLACES.len(), fw, fh);
    let mut at = place as i32;
    for _ in 0..n {
        at = (at + step.signum()).rem_euclid(n);
        let there = middle(at as usize, fw, fh);
        if (there.0 - here.0).abs() > 0.01 || (there.1 - here.1).abs() > 0.01 {
            return at as usize;
        }
    }
    place
}

/// The middle of a window of this shape at place `i`, as fractions of the screen.
fn middle(i: usize, fw: f32, fh: f32) -> (f32, f32) {
    let (_, ax, ay) = PLACES[i];
    (ax * (1.0 - fw) + fw / 2.0, ay * (1.0 - fh) + fh / 2.0)
}

/// Gives the window shape `size` at place `place`; full screen maximises it.
pub fn arrange(hwnd: isize, size: usize, place: usize) -> bool {
    let size = size.min(SIZES.len() - 1);
    if size == SIZES.len() - 1 {
        return maximize(HWND(hwnd as *mut _));
    }
    let (_, fw, fh) = SIZES[size];
    let (_, ax, ay) = PLACES[place.min(PLACES.len() - 1)];
    place_at(HWND(hwnd as *mut _), (1.0 - fw) * ax, (1.0 - fh) * ay, fw, fh)
}

/// Maximised, or back from it.
/// Whether a window is maximised.
pub fn maximized(hwnd: isize) -> bool {
    // SAFETY: plain window query.
    unsafe { IsZoomed(HWND(hwnd as *mut _)) }.as_bool()
}

pub fn toggle_maximize(hwnd: isize) -> bool {
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: a plain query.
    if !unsafe { IsZoomed(hwnd) }.as_bool() {
        return maximize(hwnd);
    }
    if !hung(hwnd) && crate::window_motion::ask(crate::window_motion::Ask::Morph(hwnd.0 as isize, crate::window_motion::Change::Restore)) {
        return true;
    }
    show(hwnd, SW_RESTORE)
}

/// Minimizes a window, flying it into the dock when window motion takes it over.
pub fn minimize(hwnd: isize) -> bool {
    use crate::window_motion::{Ask, ask};
    if !hung(HWND(hwnd as *mut _)) && ask(Ask::Minimize(hwnd)) {
        return true;
    }
    minimize_now(hwnd)
}

/// Minimizes a window at once. An administrator's window refuses ShowWindow
/// from a program that isn't one, but takes what its own minimize button sends.
pub fn minimize_now(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::SC_MINIMIZE;
    let window = HWND(hwnd as *mut _);
    // SAFETY: posts to a live window.
    show(window, SW_MINIMIZE) || unsafe { PostMessageW(Some(window), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0)).is_ok() }
}

/// Presses a button a window draws for itself, found by the first of `names`
/// that it has as a UI Automation id (in a Firefox window, the button's HTML
/// id) or class (in a Chromium window, the view's class: its names are in the
/// browser's language). Some(true) when it was pressed, Some(false) when the
/// window has no such button, None when the app didn't answer within `limit`:
/// a busy app can take seconds, and the press may still land. Done on a
/// thread of its own, so a hung app holds only that.
pub fn press_button(hwnd: isize, names: &[&str], limit: Duration) -> Option<bool> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomationInvokePattern, TreeScope_Descendants, UIA_AutomationIdPropertyId, UIA_ClassNamePropertyId, UIA_InvokePatternId};
    let (tell, answer) = std::sync::mpsc::channel();
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    let spawned = std::thread::Builder::new().name("nightsky-press".into()).spawn(move || {
        // SAFETY: COM for this thread only, set up and torn down here; every
        // object is dropped before CoUninitialize.
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let pressed = (|| -> windows::core::Result<bool> {
                let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
                let window = uia.ElementFromHandle(HWND(hwnd as *mut _))?;
                for name in &names {
                    for property in [UIA_AutomationIdPropertyId, UIA_ClassNamePropertyId] {
                        let named = uia.CreatePropertyCondition(property, &VARIANT::from(name.as_str()))?;
                        let Ok(button) = window.FindFirst(TreeScope_Descendants, &named) else { continue };
                        let Ok(invoke) = button.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) else { continue };
                        invoke.Invoke()?;
                        return Ok(true);
                    }
                }
                Ok(false)
            })()
            .unwrap_or(false);
            let _ = tell.send(pressed);
            if com {
                CoUninitialize();
            }
        }
    });
    spawned.ok()?;
    answer.recv_timeout(limit).ok()
}

/// Asks the window to close, as its X button does (it can still ask to save).
pub fn exists(hwnd: isize) -> bool {
    // SAFETY: a plain query; a stale handle is simply false.
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(HWND(hwnd as *mut _))).as_bool() }
}

/// Asks a window to close. False when it can't be asked: a window running as
/// administrator refuses a normal app.
pub fn close(hwnd: isize) -> bool {
    // Its picture first (60 ms at most), for the close effect if it goes.
    if !hung(HWND(hwnd as *mut _)) {
        crate::window_motion::ask(crate::window_motion::Ask::Close(hwnd));
    }
    close_now(hwnd)
}

/// Asks windows to close, as [`close`] does each, and says which couldn't be
/// asked. Only the first waits for its picture and plays its close: 25 ms or more
/// for every one of an app's twenty windows would hold the caller half a
/// second, for effects that would play over each other.
pub fn close_all(windows: &[isize]) -> Vec<isize> {
    let asked = |(i, &hwnd): (usize, &isize)| if i == 0 { close(hwnd) } else { close_now(hwnd) };
    windows.iter().enumerate().filter(|&w| !asked(w)).map(|(_, &hwnd)| hwnd).collect()
}

/// Asks a window to close at once, with no close effect.
fn close_now(hwnd: isize) -> bool {
    // What the window's own X sends, as the taskbar's Close window does. Windows
    // lets it through to an administrator's window, where a plain close is refused.
    // SAFETY: posts to a live window.
    unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)).is_ok() }
}

/// How long a window gets to go after it's asked to close.
pub const CLOSE_LIMIT: Duration = Duration::from_secs(2);

/// Waits for `gone` to come true, for up to `limit`.
fn wait_for(limit: Duration, mut gone: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + limit;
    while !gone() {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// Whether these windows have all gone, within the time a window gets. One still
/// here may be asking to save.
pub fn gone(windows: &[isize]) -> bool {
    wait_for(CLOSE_LIMIT, || !windows.iter().any(|h| exists(*h)))
}

/// Whether a process runs as administrator; `None` if that can't be read.
fn elevated(process: HANDLE) -> Option<bool> {
    let mut token = HANDLE::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = 0;
    // SAFETY: the token is closed here, and the out value is sized as passed.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let read = GetTokenInformation(token, TokenElevation, Some((&raw mut elevation).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut size);
        let _ = CloseHandle(token);
        read.ok()?;
    }
    Some(elevation.TokenIsElevated != 0)
}

/// Whether a window's program runs as administrator and this one doesn't.
/// Windows then drops what the dial sends it, and it won't show its token to find
/// out, which counts as a yes.
pub fn above_us(hwnd: isize) -> bool {
    // SAFETY: the pseudo handle needs no closing.
    if elevated(unsafe { GetCurrentProcess() }) == Some(true) {
        return false;
    }
    let mut pid = 0;
    // SAFETY: writes the window's process id into `pid`; the process is closed here.
    unsafe {
        GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return true };
        let answer = elevated(process);
        let _ = CloseHandle(process);
        answer.unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window of the check's own comes to the front and is hidden: the
    /// keyboard doesn't stay with it.
    #[test]
    #[ignore = "takes the front for a moment"]
    fn a_window_taken_away_gives_up_the_keyboard() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, SWP_HIDEWINDOW, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, WINDOW_EX_STYLE, WS_POPUP};
        use windows::core::w;
        let settle = || {
            let end = Instant::now() + Duration::from_millis(250);
            while Instant::now() < end {
                let mut m = MSG::default();
                while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                    unsafe { DispatchMessageW(&m) };
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let keeps = |hide: &dyn Fn(HWND)| unsafe {
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("Project Night Sky check"), WS_POPUP, 0, 0, 1, 1, None, None, None, None).unwrap();
            assert!(stand(h.0 as isize, (300, 300, 200, 80), true));
            let _ = SetForegroundWindow(h);
            settle();
            assert!(GetForegroundWindow() == h, "the check couldn't take the front");
            hide(h);
            settle();
            let kept = GetForegroundWindow() == h;
            let _ = DestroyWindow(h);
            kept
        };
        let before = keeps(&|h| unsafe {
            let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        });
        println!("hidden by SetWindowPos it keeps the keyboard: {before}");
        assert!(!keeps(&|h| {
            stand(h.0 as isize, (0, 0, 0, 0), false);
        }));
    }

    /// Task Manager runs as administrator by itself: what the dock does to its
    /// window has to work from a program that isn't.
    #[test]
    #[ignore = "opens, minimizes and closes Task Manager"]
    fn an_administrators_window_minimizes_from_the_dock() {
        let _ = std::process::Command::new("cmd").args(["/c", "start", "", "taskmgr.exe"]).status();
        let found = (0..50).find_map(|_| {
            std::thread::sleep(Duration::from_millis(100));
            crate::focus::taskbar_windows().into_iter().find(|w| w.path.as_deref().is_some_and(|p| p.to_lowercase().ends_with("taskmgr.exe")))
        });
        let window = found.expect("Task Manager's window");
        std::thread::sleep(Duration::from_millis(500));
        let asked = minimize(window.hwnd);
        let done = wait_for(Duration::from_secs(2), || unsafe { windows::Win32::UI::WindowsAndMessaging::IsIconic(HWND(window.hwnd as *mut _)) }.as_bool());
        close(window.hwnd);
        println!("minimize asked {asked}, minimized {done}");
        assert!(done);
    }

    #[test]
    fn waiting_stops_when_it_is_done_or_the_time_is_up() {
        let started = Instant::now();
        assert!(wait_for(Duration::from_secs(5), || true));
        assert!(started.elapsed() < Duration::from_secs(1));
        let mut asked = 0;
        assert!(!wait_for(Duration::from_millis(60), || {
            asked += 1;
            false
        }));
        assert!(asked >= 2);
        let mut left = 2;
        assert!(wait_for(Duration::from_secs(5), || {
            left -= 1;
            left == 0
        }));
    }

    #[test]
    fn a_process_can_read_its_own_token() {
        // SAFETY: the pseudo handle needs no closing.
        assert!(elevated(unsafe { GetCurrentProcess() }).is_some());
    }

    #[test]
    fn a_window_covers_a_screen_only_if_it_reaches_every_edge() {
        let screen = RECT { left: -1920, top: 0, right: 0, bottom: 1080 };
        assert!(covers(screen, screen));
        assert!(covers(RECT { left: -1928, top: -8, right: 8, bottom: 1088 }, screen));
        assert!(!covers(RECT { bottom: 1040, ..screen }, screen));
        assert!(!covers(RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, screen));
    }

    #[test]
    fn a_browser_full_screen_from_maximised_is_full_screen_and_maximised_is_not() {
        // Measured on Zen with the dock on (the taskbar away) on a 2560 x 1600 screen.
        let screen = RECT { left: 0, top: 0, right: 2560, bottom: 1600 };
        let f11 = RECT { left: 0, top: 0, right: 2560, bottom: 1600 };
        let maximised = RECT { left: -9, top: -9, right: 2569, bottom: 1609 };
        assert!(fills(f11, screen, true, 0x170B_0000), "F11 keeps WS_MAXIMIZE and drops the frame");
        assert!(!fills(maximised, screen, true, 0x17CF_0000), "maximised keeps its title bar and sizing border");
        // Chrome restores the window before it goes full screen; a borderless game isn't maximised.
        assert!(fills(f11, screen, false, 0x1600_0000));
        assert!(fills(f11, screen, false, 0x16CF_0000), "framed but not maximised and over every edge");
        // A frameless window that doesn't reach every edge is just a window.
        assert!(!fills(RECT { bottom: 1500, ..f11 }, screen, true, 0x170B_0000));
        assert!(!fills(RECT { bottom: 1500, ..f11 }, screen, false, 0x1600_0000));
    }

    #[test]
    fn the_shell_passing_through_is_not_full_screen() {
        for class in ["Progman", "WorkerW", "Shell_TrayWnd", "XamlExplorerHostIslandWindow", "Windows.UI.Core.CoreWindow"] {
            assert!(is_shell(class), "{class}");
        }
        for class in ["Chrome_WidgetWin_1", "UnityWndClass", "ApplicationFrameWindow"] {
            assert!(!is_shell(class), "{class}");
        }
        // What the window arranging leaves alone is narrower.
        assert!(!is_desktop("XamlExplorerHostIslandWindow"));
    }

    #[test]
    fn shapes_grow_and_places_go_round() {
        let areas: Vec<f32> = SIZES.iter().map(|(_, w, h)| w * h).collect();
        assert!(areas.windows(2).all(|p| p[0] <= p[1] + 0.02), "{areas:?}");
        // Half width at the left sits in the left half; at the right, the right half.
        assert_eq!(middle(1, 0.5, 1.0), (0.25, 0.5));
        assert_eq!(middle(5, 0.5, 1.0), (0.75, 0.5));
        assert_eq!(middle(0, 0.4, 0.45), (0.5, 0.5));
    }

    #[test]
    fn full_height_shapes_skip_places_that_look_the_same() {
        let half = 4;
        // Right (5) → bottom right and top right are the same spot: on to Bottom (7).
        assert_eq!(next_place(half, 5, 1), 7);
        // A small window does stop at bottom right.
        assert_eq!(next_place(0, 5, 1), 6);
        assert_eq!(next_place(0, 0, -1), 8);
    }
}

/// One line of a window's menu, as read from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuLine {
    /// None: a separator.
    pub id: Option<u32>,
    pub text: String,
    pub grayed: bool,
}

/// The lines of a window's own menu, the one its title bar opens, without
/// changing it. None when Windows won't give it (an administrator's window).
fn menu_lines(hwnd: isize) -> Option<Vec<MenuLine>> {
    use windows::Win32::UI::WindowsAndMessaging::{GetMenuItemCount, GetMenuItemInfoW, GetSystemMenu, MENUITEMINFOW, MFS_DISABLED, MFT_SEPARATOR, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING, MIIM_SUBMENU};
    // SAFETY: reads another window's menu; each string buffer is sized by the first ask.
    unsafe {
        let menu = GetSystemMenu(HWND(hwnd as *mut _), false);
        if menu.is_invalid() {
            return None;
        }
        let mut lines = Vec::new();
        for i in 0..GetMenuItemCount(Some(menu)).max(0) as u32 {
            let mut info = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_STRING | MIIM_SUBMENU, ..Default::default() };
            if GetMenuItemInfoW(menu, i, true, &mut info).is_err() {
                continue;
            }
            if info.fType.0 & MFT_SEPARATOR.0 != 0 {
                lines.push(MenuLine { id: None, text: String::new(), grayed: false });
                continue;
            }
            // Submenus are an app's own extras, which only it can fill in.
            if !info.hSubMenu.is_invalid() {
                continue;
            }
            let mut text = vec![0u16; info.cch as usize + 1];
            info.dwTypeData = windows::core::PWSTR(text.as_mut_ptr());
            info.cch += 1;
            info.fMask = MIIM_STRING;
            if GetMenuItemInfoW(menu, i, true, &mut info).is_err() {
                continue;
            }
            let len = text.iter().position(|c| *c == 0).unwrap_or(text.len());
            lines.push(MenuLine { id: Some(info.wID), text: String::from_utf16_lossy(&text[..len]), grayed: info.fState.0 & MFS_DISABLED.0 != 0 });
        }
        // A separator left at either end, from a submenu passed over.
        while lines.first().is_some_and(|l| l.id.is_none()) {
            lines.remove(0);
        }
        while lines.last().is_some_and(|l| l.id.is_none()) {
            lines.pop();
        }
        (!lines.is_empty()).then_some(lines)
    }
}

/// The window menu's standard lines, for a window that won't give its own.
fn standard_lines() -> Vec<MenuLine> {
    use windows::Win32::UI::WindowsAndMessaging::{SC_MAXIMIZE, SC_MINIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE};
    let line = |id: u32, text: &str| MenuLine { id: Some(id), text: text.into(), grayed: false };
    vec![
        line(SC_RESTORE, "&Restore"),
        line(SC_MOVE, "&Move"),
        line(SC_SIZE, "&Size"),
        line(SC_MINIMIZE, "Mi&nimize"),
        line(SC_MAXIMIZE, "Ma&ximize"),
        MenuLine { id: None, text: String::new(), grayed: false },
        line(SC_CLOSE, "&Close\tAlt+F4"),
    ]
}

/// Which of the standard lines a window can take now, as Windows decides it
/// when the window opens the menu itself: by whether it is minimized or
/// maximized and which buttons and border it has. Others keep what the app set.
fn usable(lines: &mut [MenuLine], minimized: bool, maximized: bool, style: u32) {
    use windows::Win32::UI::WindowsAndMessaging::{SC_MAXIMIZE, SC_MINIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_THICKFRAME};
    for line in lines.iter_mut() {
        let Some(id) = line.id else { continue };
        line.grayed = match id {
            SC_RESTORE => !(minimized || maximized),
            SC_MOVE => maximized,
            SC_SIZE => minimized || maximized || style & WS_THICKFRAME.0 == 0,
            SC_MINIMIZE => minimized || style & WS_MINIMIZEBOX.0 == 0,
            SC_MAXIMIZE => maximized || style & WS_MAXIMIZEBOX.0 == 0,
            _ => line.grayed,
        };
    }
}

/// The lines of a window's own menu as they stand now, what it can't take
/// greyed. [`window_menu_choose`] does what's chosen of them.
pub fn window_menu_lines(hwnd: isize) -> Vec<MenuLine> {
    use windows::Win32::UI::WindowsAndMessaging::{GWL_STYLE, GetWindowLongW, IsIconic};
    let window = HWND(hwnd as *mut _);
    // SAFETY: plain window queries.
    let (minimized, maximized, style) = unsafe { (IsIconic(window).as_bool(), IsZoomed(window).as_bool(), GetWindowLongW(window, GWL_STYLE) as u32) };
    let mut lines = menu_lines(hwnd).unwrap_or_else(standard_lines);
    usable(&mut lines, minimized, maximized, style);
    lines
}

/// Opens a window's own menu at `at` (on screen) as Windows draws it, and does
/// what's chosen. `owner` is a window of the calling thread, which the menu
/// needs. Waits while the menu is open.
pub fn window_menu(hwnd: isize, at: (i32, i32), owner: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, MF_GRAYED, MF_SEPARATOR, MF_STRING, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_NULL,
    };
    let lines = window_menu_lines(hwnd);
    let owner = HWND(owner as *mut _);
    // SAFETY: a menu of our own, shown from and destroyed on this thread.
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return false };
        for line in &lines {
            match line.id {
                None => {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
                }
                Some(id) => {
                    let text = windows::core::HSTRING::from(line.text.as_str());
                    let _ = AppendMenuW(menu, if line.grayed { MF_STRING | MF_GRAYED } else { MF_STRING }, id as usize, &text);
                }
            }
        }
        // The menu closes on a click elsewhere only if its owner is in front.
        let _ = SetForegroundWindow(owner);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.0, at.1, None, owner, None);
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        chosen.0 as u32
    };
    chosen != 0 && window_menu_choose(hwnd, chosen)
}

/// Sends what was chosen of a window's own menu to the window, as its title
/// bar would.
pub fn window_menu_choose(hwnd: isize, chosen: u32) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsIconic;
    let window = HWND(hwnd as *mut _);
    // SAFETY: a plain window query.
    let minimized = unsafe { IsIconic(window) }.as_bool();
    // Minimize and Close go as Project Night Sky's own do, with their effects; a
    // minimized window coming back flies out of the dock.
    use windows::Win32::UI::WindowsAndMessaging::{SC_MINIMIZE, SC_RESTORE};
    match chosen {
        SC_MINIMIZE => return minimize(hwnd),
        SC_CLOSE => {
            // In front, so a "Save?" it asks comes up where it's seen.
            if !minimized {
                crate::focus::bring_forward(hwnd);
            }
            return close(hwnd);
        }
        SC_RESTORE if minimized => return crate::focus::bring_forward(hwnd),
        _ => {}
    }
    // Moving and sizing go by the keyboard, so the window comes to the front
    // first: at once, as what was chosen goes to it straight after.
    crate::focus::bring_forward_now(hwnd);
    // SAFETY: posts to a live window; an administrator's takes WM_SYSCOMMAND too.
    unsafe { PostMessageW(Some(window), WM_SYSCOMMAND, WPARAM(chosen as usize), LPARAM(0)).is_ok() }
}

#[cfg(test)]
mod menu_tests {
    use super::{MenuLine, standard_lines, usable};
    use windows::Win32::UI::WindowsAndMessaging::{SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_THICKFRAME};

    fn grayed(lines: &[MenuLine], id: u32) -> bool {
        lines.iter().find(|l| l.id == Some(id)).unwrap().grayed
    }

    #[test]
    fn a_windows_menu_offers_what_it_can_do_now() {
        let all = WS_THICKFRAME.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0;
        let mut normal = standard_lines();
        usable(&mut normal, false, false, all);
        assert!(grayed(&normal, SC_RESTORE) && !grayed(&normal, SC_MOVE) && !grayed(&normal, SC_SIZE) && !grayed(&normal, SC_MAXIMIZE));
        let mut big = standard_lines();
        usable(&mut big, false, true, all);
        assert!(!grayed(&big, SC_RESTORE) && grayed(&big, SC_MOVE) && grayed(&big, SC_SIZE) && grayed(&big, SC_MAXIMIZE) && !grayed(&big, SC_MINIMIZE));
        let mut down = standard_lines();
        usable(&mut down, true, false, all);
        assert!(!grayed(&down, SC_RESTORE) && grayed(&down, SC_MINIMIZE) && !grayed(&down, SC_MOVE));
        // A dialog with no buttons or border to size.
        let mut dialog = standard_lines();
        usable(&mut dialog, false, false, 0);
        assert!(grayed(&dialog, SC_SIZE) && grayed(&dialog, SC_MINIMIZE) && grayed(&dialog, SC_MAXIMIZE) && !grayed(&dialog, SC_CLOSE));
    }

    #[test]
    #[ignore = "reads open windows' menus (prints only their command ids)"]
    fn open_windows_give_their_menus() {
        for w in crate::focus::taskbar_windows() {
            let lines = super::menu_lines(w.hwnd);
            let exe = w.path.as_deref().and_then(|p| p.rsplit(std::path::MAIN_SEPARATOR).next()).unwrap_or("").to_string();
            println!("{exe}: {:?}", lines.map(|l| l.iter().map(|l| l.id.map_or("-".to_string(), |i| format!("{i:#x}"))).collect::<Vec<_>>()));
        }
    }
}

#[cfg(test)]
mod copy_tests {
    #[test]
    fn a_copy_window_says_how_far_it_is() {
        assert_eq!(super::copy_share("45% complete"), Some(0.45));
        assert_eq!(super::copy_share("100% complete"), Some(1.0));
        assert_eq!(super::copy_share("45 % abgeschlossen"), Some(0.45));
        assert_eq!(super::copy_share("%45 tamamlandı"), Some(0.45));
        assert_eq!(super::copy_share("اكتمل ٤٥٪"), Some(0.45));
        assert_eq!(super::copy_share("2 operations running"), None);
        assert_eq!(super::copy_share("Copying 3 items"), None);
    }
}

#[cfg(test)]
mod copy_live {
    /// Copies a big test file with File Explorer's own copy, in a folder of its
    /// own, and reads the copy window's title as it goes.
    #[test]
    #[ignore = "shows File Explorer's copy window for a few seconds (copies a test file of its own)"]
    fn the_copy_window_says_how_far_it_is_in_its_title() {
        let Ok(dir) = std::env::var("NIGHTSKY_COPY_TEST") else { return };
        let script = format!(r"$s = New-Object -ComObject Shell.Application; $s.NameSpace('{dir}\to').CopyHere('{dir}\big.bin', 16); Start-Sleep 1");
        let mut child = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).spawn().unwrap();
        let mut seen = Vec::new();
        let before = all_windows();
        for _ in 0..80 {
            for (class, title) in all_windows() {
                if !before.iter().any(|(c, t)| *c == class && *t == title) && !seen.contains(&format!("{class}|{title}")) {
                    println!("new window: {class:?} {title:?}");
                    seen.push(format!("{class}|{title}"));
                }
            }
            for (_, title) in super::copy_windows() {
                if !seen.contains(&title) {
                    println!("title: {title:?} -> {:?}", super::copy_share(&title));
                    seen.push(title);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let _ = child.wait();
    }

    fn all_windows() -> Vec<(String, String)> {
        use windows::Win32::Foundation::{HWND, LPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowTextW, IsWindowVisible};
        unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> windows::core::BOOL {
            unsafe {
                let list = &mut *(param.0 as *mut Vec<(String, String)>);
                if IsWindowVisible(hwnd).as_bool() {
                    let (mut c, mut t) = ([0u16; 128], [0u16; 128]);
                    let (cl, tl) = (GetClassNameW(hwnd, &mut c).max(0) as usize, GetWindowTextW(hwnd, &mut t).max(0) as usize);
                    list.push((String::from_utf16_lossy(&c[..cl]), String::from_utf16_lossy(&t[..tl])));
                }
                windows::core::BOOL(1)
            }
        }
        let mut list = Vec::new();
        unsafe {
            let _ = EnumWindows(Some(visit), LPARAM(&mut list as *mut _ as isize));
        }
        list
    }
}

/// How long a caret blink takes, ms. A window asking for you flashes at this
/// pace too (530 unless changed; also when blinking is turned off).
pub fn blink_ms() -> u32 {
    // SAFETY: reads a system setting.
    let ms = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCaretBlinkTime() };
    if ms == 0 || ms == u32::MAX { 530 } else { ms }
}
