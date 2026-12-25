//! Night Sky Files (`nightsky-files.exe`): how the background app asks for a
//! folder, passes the dial on while one of its windows is in front, and tells
//! it the theme. The names both sides go by are here.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_APP, WM_COPYDATA};
use windows::core::{HSTRING, PCWSTR};

pub const EXE: &str = "nightsky-files.exe";
/// Its windows' class.
pub const CLASS: &str = "NightSky-files";
/// Its unseen window, which hears the rest.
pub const HOST: &str = "NightSky-files-host";
/// What `WM_COPYDATA` to that one holds: a folder to show, or a file to show
/// in its folder.
pub const OPEN: usize = 0x4348_4601;
pub const SELECT: usize = 0x4348_4602;
/// To the host: the theme's file has changed.
pub const WM_LOOK: u32 = WM_APP + 40;
/// To a window: the dial, a [`Dial`] as its number.
pub const WM_DIAL: u32 = WM_APP + 41;

/// What the dial does in a window of files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dial {
    Left,
    Right,
    /// Opens what's selected.
    Press,
    /// The folder this one is in.
    Up,
    Smaller,
    Larger,
}

impl Dial {
    const ALL: [Dial; 6] = [Dial::Left, Dial::Right, Dial::Press, Dial::Up, Dial::Smaller, Dial::Larger];
    pub fn read(n: usize) -> Option<Dial> {
        Dial::ALL.get(n).copied()
    }
}

/// `%LOCALAPPDATA%\Project Night Sky\files-window`: the theme, and how the window was left.
pub fn folder() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Project Night Sky").join("files-window")
}

/// The theme's file in it, as Quick Look is told it.
pub const LOOK_FILE: &str = "look.json";

fn host(class: &str) -> Option<HWND> {
    // SAFETY: a plain query.
    unsafe { FindWindowExW(Some(HWND_MESSAGE), None, &HSTRING::from(class), PCWSTR::null()) }.ok()
}

/// Asks the one that runs, if one does, to show `path`: in its folder with
/// `select`. `class` is [`HOST`], but for tests.
pub fn ask(class: &str, path: &Path, select: bool) -> bool {
    use std::os::windows::ffi::OsStrExt;
    let Some(window) = host(class) else { return false };
    let text: Vec<u16> = path.as_os_str().encode_wide().collect();
    let data = COPYDATASTRUCT { dwData: if select { SELECT } else { OPEN }, cbData: (text.len() * 2) as u32, lpData: text.as_ptr() as *mut _ };
    let mut answer = 0;
    // SAFETY: the text outlives the call, which Windows copies over; one that
    // hangs is given up on.
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        let _ = AllowSetForegroundWindow(process);
        SendMessageTimeoutW(window, WM_COPYDATA, WPARAM(0), LPARAM(&raw const data as isize), SMTO_ABORTIFHUNG, 2000, Some(&mut answer));
    }
    answer == 1
}

/// Tells the one that runs that the theme's file has changed.
pub fn look_changed() {
    if let Some(window) = host(HOST) {
        // SAFETY: a message with no pointers in it.
        let _ = unsafe { PostMessageW(Some(window), WM_LOOK, WPARAM(0), LPARAM(0)) };
    }
}

/// Passes the dial on to that window.
pub fn dial(window: isize, what: Dial) {
    // SAFETY: as above.
    let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_DIAL, WPARAM(what as usize), LPARAM(0)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dial_is_read_as_it_was_sent() {
        for d in Dial::ALL {
            assert_eq!(Dial::read(d as usize), Some(d));
        }
        assert_eq!(Dial::read(9), None);
    }

    #[test]
    fn with_none_running_nobody_answers() {
        assert!(!ask("NightSky-files-host-made-up", Path::new("C:\\"), false));
    }
}
