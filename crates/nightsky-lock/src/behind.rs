//! Whether the desktop, seen without any app's window, is the wallpaper and
//! nothing else. Only then may it be shown, still moving, behind the lock
//! screen: files, widgets and notes on it are nobody's business there.
//!
//! What stands on it is asked anew each time, and one window that isn't known
//! is enough to say no.

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetClassNameW, GetShellWindow, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible};
use windows::core::{BOOL, PWSTR};

/// The list of the desktop's icons. It's hidden when they are.
const ICONS: &str = "SysListView32";
/// Explorer's own, which show nothing themselves: what holds the icons, and
/// what holds the wallpaper.
const EXPLORERS: [&str; 2] = ["SHELLDLL_DefView", "WorkerW"];
/// Project Night Sky's live wallpapers, and the picture it keeps over them in a change.
const LIVE: &str = "NightSkyDesk.nightsky-live";
const PAPER: &str = "NightSkyDesk.wall";

/// A window on the desktop that can be seen.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Child {
    class: String,
    /// The program's name, in small letters.
    program: String,
    at: (i32, i32, i32, i32),
}

fn engines(program: &str) -> bool {
    matches!(program, "wallpaper32.exe" | "wallpaper64.exe" | "webwallpaper32.exe" | "webwallpaper64.exe")
}

fn known(c: &Child) -> bool {
    match c.class.as_str() {
        ICONS => false,
        class if EXPLORERS.contains(&class) => c.program == "explorer.exe",
        LIVE => c.program == "nightsky-live.exe",
        PAPER => c.program == "nightskyd.exe",
        _ => engines(&c.program),
    }
}

fn plays(c: &Child, (x, y): (i32, i32)) -> bool {
    let (l, t, r, b) = c.at;
    (c.class == LIVE || engines(&c.program)) && (l..r).contains(&x) && (t..b).contains(&y)
}

fn program(hwnd: HWND) -> Option<String> {
    let mut id = 0;
    let mut name = [0u16; 1024];
    let mut len = name.len() as u32;
    // SAFETY: plain queries; the handle is closed here, the buffer's size is given.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut id));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let got = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        got.ok()?;
    }
    let path = String::from_utf16_lossy(&name[..len as usize]);
    Some(path.rsplit('\\').next()?.to_ascii_lowercase())
}

/// Every window that can be seen on the desktop. A program that won't say its
/// name has none, and so isn't known.
fn children() -> Option<Vec<Child>> {
    unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the list below, alive for the whole call; the rest
        // are lookups.
        unsafe {
            if IsWindowVisible(hwnd).as_bool() {
                let (mut class, mut r) = ([0u16; 64], RECT::default());
                let n = GetClassNameW(hwnd, &mut class).max(0) as usize;
                let _ = GetWindowRect(hwnd, &mut r);
                (*(out.0 as *mut Vec<Child>)).push(Child { class: String::from_utf16_lossy(&class[..n]), program: program(hwnd).unwrap_or_default(), at: (r.left, r.top, r.right, r.bottom) });
            }
        }
        true.into()
    }
    let mut out: Vec<Child> = Vec::new();
    // SAFETY: a lookup, and a list that outlives the call.
    unsafe {
        let desktop = GetShellWindow();
        if desktop.is_invalid() || !IsWindowVisible(desktop).as_bool() {
            return None;
        }
        let _ = EnumChildWindows(Some(desktop), Some(each), LPARAM(&raw mut out as isize));
    }
    (!out.is_empty()).then_some(out)
}

/// All that decides whether the wallpaper may be shown moving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Say {
    /// The design is up: not the PIN page.
    pub up: bool,
    pub dark: bool,
    pub saver: bool,
    /// The background app has just seen it move, with the widgets away.
    pub told: bool,
    /// Nothing but the wallpaper is on the desktop.
    pub alone: bool,
}

/// Whether it may, or why its still is shown.
pub fn may(s: Say) -> Result<(), &'static str> {
    match s {
        Say { up: false, .. } => Err("the PIN page is there"),
        Say { dark: true, .. } => Err("the display is off"),
        Say { saver: true, .. } => Err("Windows saves the battery"),
        Say { told: false, .. } => Err("Project Night Sky hasn't said that it moves"),
        Say { alone: false, .. } => Err("something else is on the desktop"),
        _ => Ok(()),
    }
}

/// Explorer's desktop window, if it has the wallpaper on it and nothing else.
pub fn only_wallpaper() -> Option<HWND> {
    children()?.iter().all(known).then(|| {
        // SAFETY: a lookup.
        unsafe { GetShellWindow() }
    })
}

/// Whether a wallpaper that moves is at this point of the desktop.
pub fn moves_at(p: (i32, i32)) -> bool {
    children().is_some_and(|c| c.iter().any(|c| plays(c, p)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(class: &str, program: &str) -> Child {
        Child { class: class.into(), program: program.into(), at: (0, 0, 100, 50) }
    }

    /// As they are on a real desktop with Wallpaper Engine and icons hidden.
    #[test]
    fn a_wallpaper_and_nothing_else() {
        for c in [
            child("SHELLDLL_DefView", "explorer.exe"),
            child("WorkerW", "explorer.exe"),
            child("WPEDesktopDX11Window", "wallpaper64.exe"),
            child("WPEVideoWallpaper", "wallpaper32.exe"),
            child("Intermediate D3D Window", "webwallpaper32.exe"),
            child("NightSkyDesk.nightsky-live", "nightsky-live.exe"),
            child("NightSkyDesk.wall", "nightskyd.exe"),
        ] {
            assert!(known(&c), "{c:?}");
        }
    }

    #[test]
    fn anything_else_on_the_desktop_is_not_to_be_shown() {
        for c in [
            child("SysListView32", "explorer.exe"),
            child("NightSkyDesk.desk", "nightskyd.exe"),
            child("Notes", "notes.exe"),
            child("WorkerW", "notes.exe"),
            child("WPEDesktopDX11Window", ""),
            child("NightSkyDesk.wall", "other.exe"),
            child("", ""),
        ] {
            assert!(!known(&c), "{c:?}");
        }
    }

    /// Of all thirty-two cases one shows it moving.
    #[test]
    fn any_doubt_is_the_still() {
        for n in 0..32u8 {
            let bit = |i: u8| n >> i & 1 == 1;
            let s = Say { up: bit(0), dark: bit(1), saver: bit(2), told: bit(3), alone: bit(4) };
            let only = Say { up: true, dark: false, saver: false, told: true, alone: true };
            assert_eq!(may(s).is_ok(), s == only, "{s:?}");
        }
    }

    #[test]
    fn a_wallpaper_moves_where_its_window_is() {
        let c = child("WPEDesktopDX11Window", "wallpaper64.exe");
        assert!(plays(&c, (50, 25)) && !plays(&c, (150, 25)));
        assert!(!plays(&child("NightSkyDesk.wall", "nightskyd.exe"), (50, 25)), "a picture");
    }
}
