//! Notification-area icon, its tooltip, balloons and right-click menu.

use std::cell::Cell;
use std::mem::size_of;

use windows::Win32::Foundation::{HWND, POINT, WPARAM, LPARAM};
use windows::Win32::UI::Shell::{
    NIF_GUID, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, GetSystemMetrics, HICON,
    IDI_APPLICATION, LR_DEFAULTCOLOR, LoadIconW, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, PostMessageW, SM_CXSMICON,
    SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_NULL,
};
use windows::core::{GUID, HSTRING, PCWSTR};

use crate::app::WM_APP_TRAY;
use crate::island::menu::{Line, Mark};

/// Project Night Sky's icon, whatever window owns it. Keyed by window, a killed Project Night Sky's
/// icon stays as a ghost beside the new one; keyed by this, the new one can
/// remove it.
const ICON_ID: GUID = GUID::from_u128(0x7d3b_6e42_9c1f_4a58_b6e0_2f4c_8a91_d5e3);

fn copy_into(dst: &mut [u16], text: &str) {
    let units: Vec<u16> = text.encode_utf16().take(dst.len() - 1).collect();
    dst[..units.len()].copy_from_slice(&units);
    dst[units.len()] = 0;
}

static ICON: &[u8] = include_bytes!("../../../assets/icon/nightsky.ico");

/// The Project Night Sky icon at the size the tray uses on this screen: the entry of the
/// embedded .ico that matches (or the next larger), scaled by Windows.
fn icon() -> Option<HICON> {
    let word = |at: usize| u16::from_le_bytes([ICON[at], ICON[at + 1]]) as usize;
    let dword = |at: usize| u32::from_le_bytes([ICON[at], ICON[at + 1], ICON[at + 2], ICON[at + 3]]) as usize;
    // SAFETY: reads a system metric.
    let want = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as usize;
    let entries = (0..word(4)).map(|i| {
        let at = 6 + i * 16;
        let size = if ICON[at] == 0 { 256 } else { ICON[at] as usize };
        (size, dword(at + 12), dword(at + 8))
    });
    let (_, offset, len) = entries.filter(|(size, ..)| *size >= want).min_by_key(|(size, ..)| *size)?;
    let image = ICON.get(offset..offset + len)?;
    // SAFETY: `image` is one complete icon image (BMP or PNG) from the file.
    unsafe { CreateIconFromResourceEx(image, true, 0x0003_0000, want as i32, want as i32, LR_DEFAULTCOLOR).ok() }
}

pub struct Tray {
    hwnd: HWND,
    icon: Option<HICON>,
    /// Windows took the fixed GUID. It ties one to the first program path that
    /// used it, so another copy of Project Night Sky has to do without.
    keyed: Cell<bool>,
}

impl Tray {
    pub fn new(hwnd: HWND) -> Self {
        Self { hwnd, icon: icon(), keyed: Cell::new(true) }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.hwnd, uID: 1, ..Default::default() };
        if self.keyed.get() {
            nid.uFlags = NIF_GUID;
            nid.guidItem = ICON_ID;
        }
        nid
    }

    fn shell_add(&self, tip: &str) -> bool {
        let mut nid = self.data();
        nid.uFlags |= NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        // SAFETY: our icon or a stock one; the struct is fully initialised.
        unsafe {
            nid.hIcon = self.icon.unwrap_or_else(|| LoadIconW(None, IDI_APPLICATION).unwrap_or_default());
            copy_into(&mut nid.szTip, tip);
            Shell_NotifyIconW(NIM_ADD, &nid).as_bool()
        }
    }

    /// Adds the icon, in place of one a killed Project Night Sky left.
    pub fn add(&self, tip: &str) {
        // SAFETY: removes our own icon, if there is one.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data()) };
        if !self.shell_add(tip) && self.keyed.replace(false) {
            self.shell_add(tip);
        }
    }

    /// The taskbar came back. Explorer restarted and lost the icon, or this is
    /// Project Night Sky's own broadcast (see `nightsky_win::tray`) and it's still there.
    pub fn add_again(&self, tip: &str) {
        if !self.update_tip(tip) {
            self.add(tip);
        }
    }

    fn update_tip(&self, tip: &str) -> bool {
        let mut nid = self.data();
        nid.uFlags |= NIF_TIP;
        copy_into(&mut nid.szTip, tip);
        // SAFETY: modifies our own icon.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) }.as_bool()
    }

    pub fn set_tip(&self, tip: &str) {
        self.update_tip(tip);
    }

    /// A short Windows notification from the icon.
    pub fn notify(&self, title: &str, text: &str, warning: bool) {
        let mut nid = self.data();
        nid.uFlags |= NIF_INFO;
        nid.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
        copy_into(&mut nid.szInfoTitle, title);
        copy_into(&mut nid.szInfo, text);
        // SAFETY: modifies our own icon.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn remove(&self) {
        let nid = self.data();
        // SAFETY: removes our own icon, then frees the icon image.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            if let Some(icon) = self.icon {
                let _ = DestroyIcon(icon);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    PauseResume = 10,
    EditProfiles,
    OpenFolder,
    Reload,
    Autostart,
    Quit,
    Settings,
}

impl Command {
    /// The command a line of the menu stands for.
    pub fn of(line: u32) -> Option<Self> {
        [Command::PauseResume, Command::EditProfiles, Command::OpenFolder, Command::Reload, Command::Autostart, Command::Quit, Command::Settings].into_iter().find(|c| *c as u32 == line)
    }
}

pub struct MenuState {
    pub status: String,
    pub paused: bool,
    pub autostart: bool,
    pub dial: bool,
}

/// The menu's lines, whichever menu shows them.
pub fn lines(state: &MenuState) -> Vec<Line> {
    let item = |command: Command, text: &str, icon: &'static str| Line::new(command as u32, text).icon(icon);
    let pause = match (state.paused, state.dial) {
        (true, _) => "Resume Project Night Sky",
        (false, true) => "Pause Project Night Sky (dial uses its own shortcuts)",
        (false, false) => "Pause Project Night Sky",
    };
    vec![
        // The status is said as it is: an `&` in it is one.
        Line { id: 1, label: state.status.clone(), off: true, ..Line::default() },
        Line::separator(),
        item(Command::Settings, "Open Project Night Sky settings", "settings"),
        item(Command::PauseResume, pause, if state.paused { "play" } else { "pause" }),
        item(Command::EditProfiles, "Edit settings file", "edit"),
        item(Command::OpenFolder, "Open settings folder", "folder"),
        item(Command::Reload, "Reload settings", "refresh"),
        Line::new(Command::Autostart as u32, "Start with Windows").tick(state.autostart),
        Line::separator(),
        item(Command::Quit, "Close Project Night Sky", "power"),
    ]
}

/// Shows Windows' own menu at the cursor and returns the chosen command: what
/// there is when Project Night Sky's own can't be shown.
pub fn show_menu(hwnd: HWND, state: &MenuState) -> Option<Command> {
    // SAFETY: the menu is created, shown modally and destroyed here.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for line in lines(state) {
            let mut flags = if line.is_separator() { MF_SEPARATOR } else { MF_STRING };
            if line.off {
                flags |= MF_GRAYED;
            }
            if line.mark != Mark::None {
                flags |= MF_CHECKED;
            }
            let text = HSTRING::from(line.label.replace('&', "&&"));
            let _ = AppendMenuW(menu, flags, line.id as usize, PCWSTR(text.as_ptr()));
        }
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Required so the menu closes when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        Command::of(chosen.0 as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(state: &MenuState) -> Vec<String> {
        lines(state).into_iter().map(|l| l.label).collect()
    }

    #[test]
    fn the_menu_keeps_its_lines_and_every_one_does_something() {
        let state = MenuState { status: "Dial R&D".into(), paused: false, autostart: true, dial: true };
        assert_eq!(
            said(&state),
            ["Dial R&D", "", "Open Project Night Sky settings", "Pause Project Night Sky (dial uses its own shortcuts)", "Edit settings file", "Open settings folder", "Reload settings", "Start with Windows", "", "Close Project Night Sky"]
        );
        let all = lines(&state);
        assert!(all[0].off && all[7].mark == Mark::Tick);
        for line in all.iter().skip(1).filter(|l| !l.is_separator()) {
            assert!(Command::of(line.id).is_some() && !line.off, "{line:?}");
        }
        assert_eq!(Command::of(all[9].id), Some(Command::Quit));
        assert_eq!(Command::of(0), None);
        let paused = MenuState { paused: true, dial: false, autostart: false, ..state };
        assert_eq!(said(&paused)[3], "Resume Project Night Sky");
        assert_eq!(lines(&paused)[7].mark, Mark::None);
    }
}
