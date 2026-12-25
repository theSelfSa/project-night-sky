//! Small things done to any app's window from outside: keeping it on top,
//! making it see-through, and ending the program behind one that hangs.
//!
//! What was changed is written on the window itself (window properties), so
//! [`restore_all`] puts everything back when Project Night Sky leaves, and puts back what
//! a Project Night Sky that died left behind when the next one starts.

use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DwmSetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetLayeredWindowAttributes, GetPropW, GetWindowLongPtrW, HWND_NOTOPMOST, HWND_TOPMOST, IsWindow, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, LWA_COLORKEY,
    RemovePropW, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SetLayeredWindowAttributes, SetPropW, SetWindowLongPtrW, SetWindowPos, WS_EX_LAYERED, WS_EX_TOPMOST,
};
use windows::core::{BOOL, PCWSTR, w};

/// On a window kept on top by Project Night Sky.
const TOP: PCWSTR = w!("NightSky-kept-on-top");
/// On a window made see-through by Project Night Sky: how it was before.
const CLEAR: PCWSTR = w!("NightSky-see-through");
/// The least a window can show: any less and it can't be found again.
pub const LEAST: u8 = 20;

/// Why a window can't be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    /// It's gone, or not a window to change.
    Gone,
    /// Windows refused: it runs as administrator.
    Admin,
    /// It draws its own transparency.
    Own,
}

impl No {
    pub fn words(self) -> &'static str {
        match self {
            No::Gone => "There's no window in front",
            No::Admin => "It runs as administrator",
            No::Own => "It sets its own transparency",
        }
    }
}

fn win(hwnd: isize) -> HWND {
    HWND(hwnd as *mut _)
}

fn ex_style(hwnd: isize) -> isize {
    // SAFETY: a plain query.
    unsafe { GetWindowLongPtrW(win(hwnd), GWL_EXSTYLE) }
}

fn marked(hwnd: isize, what: PCWSTR) -> Option<usize> {
    // SAFETY: a plain query.
    let v = unsafe { GetPropW(win(hwnd), what) };
    (!v.is_invalid()).then_some(v.0 as usize)
}

fn mark(hwnd: isize, what: PCWSTR, value: usize) -> Result<(), No> {
    // SAFETY: a number kept on a window, never used as a handle.
    unsafe { SetPropW(win(hwnd), what, Some(HANDLE(value as *mut _))) }.map_err(refused)
}

fn unmark(hwnd: isize, what: PCWSTR) {
    // SAFETY: takes back a number of our own.
    let _ = unsafe { RemovePropW(win(hwnd), what) };
}

fn refused(e: windows::core::Error) -> No {
    if e.code() == windows::Win32::Foundation::ERROR_ACCESS_DENIED.to_hresult() { No::Admin } else { No::Gone }
}

/// Whether a window is above all the others, by Project Night Sky or by itself.
pub fn on_top(hwnd: isize) -> bool {
    ex_style(hwnd) as u32 & WS_EX_TOPMOST.0 != 0
}

/// Keeps a window above the others, its edge lit in `edge` (0xRRGGBB), or
/// lets it go. Never waits for the window's app.
pub fn keep_on_top(hwnd: isize, on: bool, edge: u32) -> Result<(), No> {
    // SAFETY: a plain query.
    if !unsafe { IsWindow(Some(win(hwnd))) }.as_bool() {
        return Err(No::Gone);
    }
    if on {
        mark(hwnd, TOP, 1)?;
    }
    let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
    // SAFETY: an order change asked of a live window; nothing moves.
    let done = unsafe { SetWindowPos(win(hwnd), Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS) };
    if let Err(e) = done {
        if on {
            unmark(hwnd, TOP);
        }
        return Err(refused(e));
    }
    if on {
        light_edge(hwnd, Some(edge));
    } else if marked(hwnd, TOP).is_some() {
        light_edge(hwnd, None);
        unmark(hwnd, TOP);
    }
    Ok(())
}

/// The window's own thin edge, drawn by Windows: a colour, or its usual one.
fn light_edge(hwnd: isize, rgb: Option<u32>) {
    const USUAL: u32 = 0xFFFF_FFFF;
    let colour = COLORREF(rgb.map_or(USUAL, bgr));
    // SAFETY: reads a local of the size given.
    let _ = unsafe { DwmSetWindowAttribute(win(hwnd), DWMWA_BORDER_COLOR, (&raw const colour).cast(), size_of::<COLORREF>() as u32) };
}

fn bgr(rgb: u32) -> u32 {
    (rgb & 0xFF) << 16 | rgb & 0xFF00 | (rgb >> 16) & 0xFF
}

/// How a window was before it was made see-through, in one number: never 0,
/// which would read as no mark at all.
fn pack(layered: bool, alpha: u8) -> usize {
    1 | usize::from(layered) << 1 | usize::from(alpha) << 8
}

fn unpack(v: usize) -> (bool, u8) {
    (v & 2 != 0, (v >> 8) as u8)
}

fn alpha_of(percent: u8) -> u8 {
    ((u32::from(percent.min(100)) * 255 + 50) / 100) as u8
}

fn percent_of(alpha: u8) -> u8 {
    ((u32::from(alpha) * 100 + 127) / 255) as u8
}

/// A layered window's own alpha (255 when it uses none). Err when it draws its
/// own transparency, which can't be changed from outside.
fn layered_alpha(hwnd: isize) -> Result<u8, No> {
    let (mut alpha, mut flags) = (255u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
    // SAFETY: fills locals.
    unsafe { GetLayeredWindowAttributes(win(hwnd), None, Some(&mut alpha), Some(&mut flags)) }.map_err(|_| No::Own)?;
    if flags.contains(LWA_COLORKEY) {
        return Err(No::Own);
    }
    Ok(if flags.contains(LWA_ALPHA) { alpha } else { 255 })
}

/// How much of a window shows now, in percent.
pub fn opacity(hwnd: isize) -> u8 {
    if ex_style(hwnd) as u32 & WS_EX_LAYERED.0 == 0 { 100 } else { layered_alpha(hwnd).map_or(100, percent_of) }
}

/// Shows a window at `percent` (20 at least); 100 puts it back as it was.
/// The first change waits for the window's app, so never on a thread that
/// hears input.
pub fn set_opacity(hwnd: isize, percent: u8) -> Result<u8, No> {
    // SAFETY: a plain query.
    if !unsafe { IsWindow(Some(win(hwnd))) }.as_bool() {
        return Err(No::Gone);
    }
    let percent = percent.clamp(LEAST, 100);
    if percent == 100 {
        if let Some(before) = marked(hwnd, CLEAR) {
            solid_again(hwnd, unpack(before));
        }
        return Ok(100);
    }
    if marked(hwnd, CLEAR).is_none() {
        // A window that hangs would hold this thread for good.
        if crate::window::hung(win(hwnd)) {
            return Err(No::Gone);
        }
        let was = ex_style(hwnd) as u32 & WS_EX_LAYERED.0 != 0;
        let alpha = if was { layered_alpha(hwnd)? } else { 255 };
        mark(hwnd, CLEAR, pack(was, alpha))?;
        if !was {
            // SAFETY: a style added to a live window, taken off again after.
            unsafe { SetWindowLongPtrW(win(hwnd), GWL_EXSTYLE, ex_style(hwnd) | WS_EX_LAYERED.0 as isize) };
        }
    }
    // SAFETY: sets a layered window's alpha.
    if let Err(e) = unsafe { SetLayeredWindowAttributes(win(hwnd), COLORREF(0), alpha_of(percent), LWA_ALPHA) } {
        if let Some(before) = marked(hwnd, CLEAR) {
            solid_again(hwnd, unpack(before));
        }
        return Err(refused(e));
    }
    Ok(percent)
}

fn solid_again(hwnd: isize, (layered, alpha): (bool, u8)) {
    // SAFETY: the window's own alpha and style put back.
    unsafe {
        let _ = SetLayeredWindowAttributes(win(hwnd), COLORREF(0), alpha, LWA_ALPHA);
        if !layered {
            SetWindowLongPtrW(win(hwnd), GWL_EXSTYLE, ex_style(hwnd) & !(WS_EX_LAYERED.0 as isize));
        }
    }
    unmark(hwnd, CLEAR);
}

/// Puts back every window Project Night Sky kept on top or made see-through, whichever
/// Project Night Sky did it. How many there were.
pub fn restore_all() -> usize {
    unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
        // SAFETY: the Vec below, for the length of the walk.
        unsafe { (*(out.0 as *mut Vec<isize>)).push(hwnd.0 as isize) };
        true.into()
    }
    let mut all: Vec<isize> = Vec::new();
    // SAFETY: fills the Vec while it lives.
    let _ = unsafe { EnumWindows(Some(each), LPARAM((&raw mut all) as isize)) };
    let mut back = 0;
    for h in all {
        let (top, clear) = (marked(h, TOP).is_some(), marked(h, CLEAR));
        back += usize::from(top || clear.is_some());
        if top {
            let _ = keep_on_top(h, false, 0);
        }
        // A window that hangs keeps its look: waiting for it would hold
        // Project Night Sky's own end.
        if let Some(before) = clear.filter(|_| !crate::window::hung(win(h))) {
            solid_again(h, unpack(before));
        }
    }
    back
}

/// The window behind the faded copy Windows shows for one that hangs, or the
/// window itself.
pub fn behind_ghost(hwnd: isize) -> isize {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    if crate::focus::class(hwnd) != "Ghost" {
        return hwnd;
    }
    type Behind = unsafe extern "system" fn(HWND) -> HWND;
    // SAFETY: user32 is in every process with a window; the export has taken
    // and given one window handle since Windows Vista.
    unsafe {
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else { return hwnd };
        let Some(f) = GetProcAddress(user32, windows::core::s!("HungWindowFromGhostWindow")) else { return hwnd };
        let behind = std::mem::transmute::<unsafe extern "system" fn() -> isize, Behind>(f)(win(hwnd));
        if behind.is_invalid() { hwnd } else { behind.0 as isize }
    }
}

/// Programs Windows can't go on without, or that others live in.
const NEVER: &[&str] = &[
    "applicationframehost.exe", "audiodg.exe", "csrss.exe", "ctfmon.exe", "dwm.exe", "explorer.exe", "fontdrvhost.exe", "lockapp.exe", "logonui.exe", "lsaiso.exe", "lsass.exe", "registry", "searchhost.exe",
    "services.exe", "shellexperiencehost.exe", "shellhost.exe", "sihost.exe", "smss.exe", "startmenuexperiencehost.exe", "svchost.exe", "system", "taskhostw.exe", "textinputhost.exe", "wininit.exe", "winlogon.exe",
];

/// Whether a program of this name may be ended.
pub fn may_end(pid: u32, exe: &str) -> Result<(), &'static str> {
    let exe = exe.to_ascii_lowercase();
    if pid <= 4 || exe.is_empty() {
        return Err("That's part of Windows");
    }
    if exe == "applicationframehost.exe" {
        return Err("A Store app is ended from Task Manager");
    }
    if exe.starts_with("nightsky") || pid == std::process::id() {
        return Err("That's part of Project Night Sky");
    }
    if NEVER.contains(&exe.as_str()) {
        return Err("That's part of Windows");
    }
    Ok(())
}

/// Whether Windows stops with a blue screen when this process ends.
pub fn critical(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{IsProcessCritical, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: limited access is enough; the handle is closed here.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut yes = BOOL(0);
        let asked = IsProcessCritical(process, &mut yes);
        let _ = CloseHandle(process);
        asked.is_ok() && yes.as_bool()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_a_window_was_fits_in_its_mark_and_is_never_nothing() {
        for layered in [false, true] {
            for alpha in [0, 1, 128, 255] {
                let v = pack(layered, alpha);
                assert_ne!(v, 0);
                assert_eq!(unpack(v), (layered, alpha));
            }
        }
    }

    #[test]
    fn percent_goes_to_alpha_and_back() {
        for p in 0..=100 {
            assert_eq!(percent_of(alpha_of(p)), p);
        }
        assert_eq!((alpha_of(100), alpha_of(0)), (255, 0));
        assert_eq!(bgr(0x0011_2233), 0x0033_2211);
    }

    #[test]
    fn windows_and_nightsky_are_never_ended() {
        for exe in NEVER {
            assert!(may_end(900, exe).is_err(), "{exe}");
        }
        assert!(may_end(900, "DWM.exe").is_err() && may_end(900, "NightSkyd.exe").is_err());
        assert!(may_end(4, "notepad.exe").is_err() && may_end(900, "").is_err() && may_end(std::process::id(), "a.exe").is_err());
        assert_eq!(may_end(900, "notepad.exe"), Ok(()));
    }

    /// A window of this test's own, never shown: everything comes back.
    #[test]
    fn a_window_comes_back_as_it_was() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW};
        for (ex, alpha) in [(WINDOW_EX_STYLE(0), None), (WS_EX_LAYERED, Some(200u8))] {
            // SAFETY: a hidden window of this thread's, destroyed below.
            let h = unsafe { CreateWindowExW(ex, w!("STATIC"), w!("Project Night Sky window tools test"), WS_OVERLAPPEDWINDOW, 0, 0, 200, 100, None, None, None, None) }.unwrap();
            let id = h.0 as isize;
            if let Some(a) = alpha {
                // SAFETY: our own layered window.
                unsafe { SetLayeredWindowAttributes(h, COLORREF(0), a, LWA_ALPHA) }.unwrap();
            }
            let (style, shows) = (ex_style(id), opacity(id));
            keep_on_top(id, true, 0x33_66FF).unwrap();
            assert!(on_top(id) && marked(id, TOP).is_some());
            assert_eq!(set_opacity(id, 60), Ok(60));
            assert_eq!(set_opacity(id, 5), Ok(LEAST), "never out of sight");
            assert_eq!(opacity(id), LEAST);
            assert_eq!(set_opacity(id, 100), Ok(100));
            keep_on_top(id, false, 0).unwrap();
            assert_eq!((ex_style(id), opacity(id)), (style, shows));
            assert!(marked(id, TOP).is_none() && marked(id, CLEAR).is_none());
            // SAFETY: our own window.
            unsafe { DestroyWindow(h) }.unwrap();
            assert_eq!(keep_on_top(id, true, 0), Err(No::Gone));
            assert_eq!(set_opacity(id, 50), Err(No::Gone));
        }
    }

    /// Windows that draw their own transparency are left alone.
    #[test]
    fn a_window_with_its_own_transparency_is_left_alone() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
        // SAFETY: a hidden layered window of this thread's with nothing set on it.
        let h = unsafe { CreateWindowExW(WS_EX_LAYERED, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 50, 50, None, None, None, None) }.unwrap();
        let id = h.0 as isize;
        let style = ex_style(id);
        assert_eq!(set_opacity(id, 50), Err(No::Own));
        assert_eq!(ex_style(id), style);
        assert!(marked(id, CLEAR).is_none());
        // SAFETY: our own window.
        unsafe { DestroyWindow(h) }.unwrap();
    }
}
