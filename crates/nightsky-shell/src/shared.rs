//! What the daemon and `nightsky-shell.dll` in explorer share: one named
//! mapping per daemon, its layout, and the hotkeys the DLL takes from
//! explorer. Read by both sides: `nightsky-win` includes this file as it is.
#![allow(dead_code)]

use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64};

/// The mapping and the wake event, named after the daemon's process id, so
/// a second Project Night Sky (a test build) never reads the first one's.
pub fn mapping_name(pid: u32) -> String {
    format!("Local\\nightsky-shell-{pid}")
}
pub fn wake_name(pid: u32) -> String {
    format!("Local\\nightsky-shell-{pid}-wake")
}
/// Held by the DLL in explorer while it's attached: only one Project Night Sky at a
/// time takes Start there.
pub const OWNER_MUTEX: &str = "Local\\nightsky-shell-owner";
/// Posted to explorer's taskbar thread once the DLL is hooked in: `wParam`
/// is the daemon's process id, `lParam` [`MAGIC`].
pub const ATTACH_MESSAGE: &str = "NightSky-shell-attach";
/// Runs a job on one of explorer's threads, through a one-off hook.
pub const RUN_MESSAGE: &str = "NightSky-shell-run";
/// What the daemon's window takes as the hook's [`START_MESSAGE`] is
/// `WM_APP + 29`; kept here so the DLL needs nothing else.
pub const START_MESSAGE: u32 = 0x8000 + 29;
/// Added to [`START_MESSAGE`]'s `wParam`: the press came through explorer.
pub const FROM_SHELL: usize = 0x1000;
/// The property on the daemon's window with the tick its message loop last
/// ran at (`alt_tab::PUMPING`).
pub const PUMPING: &str = "NightSky-pump";
/// Older than this, the daemon's message loop is stuck, and Start is
/// Windows' again (ms).
pub const STALE_MS: u64 = 2500;

pub const MAGIC: u32 = 0x4B53_4843;
/// Changed whenever [`Shared`]'s layout changes: a DLL and a daemon of
/// different layouts never talk.
pub const LAYOUT: u32 = 2;

/// What the daemon asks for ([`Shared::want`]).
pub const WANT_START: u32 = 1;
pub const WANT_SEARCH: u32 = 2;
pub const WANT_NUMBERS: u32 = 4;
/// Win+N, the notification centre's.
pub const WANT_NOTIFY: u32 = 8;
/// Let go of everything and unload.
pub const WANT_DETACH: u32 = 0x8000_0000;
pub const GROUPS: u32 = WANT_START | WANT_SEARCH | WANT_NUMBERS | WANT_NOTIFY;

/// [`Shared::mode`]: Start is Project Night Sky's, or Windows' (a game is busy, or
/// Project Night Sky is paused). Passing, only Win alone and Ctrl+Esc stay taken from
/// explorer, and their `SC_TASKLIST` goes on to Windows' Start.
pub const MODE_TAKE: u32 = 1;
pub const MODE_PASS: u32 = 2;

/// [`Shared::state`].
pub const ST_NONE: u32 = 0;
pub const ST_ATTACHING: u32 = 1;
pub const ST_ATTACHED: u32 = 2;
pub const ST_DETACHING: u32 = 3;
pub const ST_DETACHED: u32 = 4;
/// Detached, but the DLL stays loaded: something might still call into it.
pub const ST_LEAKED: u32 = 5;
pub const ST_FAILED: u32 = 6;

/// [`Shared::error`]: why it failed or fell back.
pub const ERR_NONE: u32 = 0;
pub const ERR_NOT_EXPLORER: u32 = 1;
pub const ERR_NO_2671: u32 = 2;
pub const ERR_NO_IMPORT: u32 = 3;
pub const ERR_PATCH: u32 = 4;
pub const ERR_THREAD: u32 = 5;
pub const ERR_BUSY: u32 = 6;
pub const ERR_LAYOUT: u32 = 7;
pub const ERR_DAEMON: u32 = 8;
pub const ERR_PANIC: u32 = 9;

pub fn error_name(e: u32) -> &'static str {
    match e {
        ERR_NONE => "",
        ERR_NOT_EXPLORER => "not the shell's explorer",
        ERR_NO_2671 => "user32 has no ShellRegisterHotKey (#2671)",
        ERR_NO_IMPORT => "twinui doesn't import ShellRegisterHotKey",
        ERR_PATCH => "an import couldn't be patched",
        ERR_THREAD => "no watchdog thread",
        ERR_BUSY => "another Project Night Sky holds explorer",
        ERR_LAYOUT => "the DLL and Project Night Sky don't match",
        ERR_DAEMON => "Project Night Sky can't be watched",
        ERR_PANIC => "the DLL hit an error",
        _ => "unknown",
    }
}

pub fn state_name(s: u32) -> &'static str {
    match s {
        ST_NONE => "none",
        ST_ATTACHING => "attaching",
        ST_ATTACHED => "attached",
        ST_DETACHING => "detaching",
        ST_DETACHED => "detached",
        ST_LEAKED => "detached, still loaded",
        ST_FAILED => "failed",
        _ => "unknown",
    }
}

/// Who registers a hotkey in explorer.
/// twinui, with `ShellRegisterHotKey` (hWnd 0) on the thread that owns
/// `ApplicationManager_ImmersiveShellWindow`.
pub const BY_SHELL: u32 = 1;
/// explorer.exe, with `RegisterHotKey` on its own `Shell_TrayWnd`.
pub const BY_TRAY: u32 = 2;
/// SystemTray.dll, with `RegisterHotKey` on its XAML window (a
/// [`SYSTRAY_CLASS`] inside the taskbar, on the taskbar's thread), its ids
/// global atoms it names.
pub const BY_SYSTRAY: u32 = 3;
pub const SYSTRAY_CLASS: &str = "Windows.UI.Core.CoreWindow";

/// A hotkey explorer registers and the DLL takes from it, as K0 found them
/// on build 26300. Removing goes by id; refusing by the combination, so a
/// build that moves an id is noticed in [`Shared::notes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Known {
    pub by: u32,
    pub group: u32,
    /// Fixed, or 0 with `atom` set: the id is that global atom's, looked up
    /// when it's needed ([`id_of`]).
    pub id: i32,
    pub mods: u32,
    pub vk: u32,
    pub atom: &'static str,
}

const fn tray(group: u32, id: i32, mods: u32, vk: u32) -> Known {
    Known { by: BY_TRAY, group, id, mods, vk, atom: "" }
}

const MOD_CONTROL: u32 = 2;
const MOD_SHIFT: u32 = 4;
const MOD_WIN: u32 = 8;
pub const MOD_NOREPEAT: u32 = 0x4000;
const NUMBER_KEYS: [u32; 10] = [0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x30];

pub const KNOWN_N: usize = 24;
pub const KNOWN: [Known; KNOWN_N] = {
    let mut k = [Known { by: BY_SHELL, group: WANT_START, id: 1, mods: MOD_WIN, vk: 0, atom: "" }; KNOWN_N];
    k[1] = Known { by: BY_SHELL, group: WANT_START, id: 2, mods: MOD_CONTROL, vk: 0x1B, atom: "" };
    k[2] = tray(WANT_SEARCH, 507, MOD_WIN | MOD_NOREPEAT, 0x53);
    let mut i = 0;
    while i < 10 {
        k[3 + i] = tray(WANT_NUMBERS, 517 + i as i32, MOD_WIN | MOD_NOREPEAT, NUMBER_KEYS[i]);
        k[13 + i] = tray(WANT_NUMBERS, 537 + i as i32, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, NUMBER_KEYS[i]);
        i += 1;
    }
    // Without MOD_NOREPEAT, as SystemTray registers it.
    k[23] = Known { by: BY_SYSTRAY, group: WANT_NOTIFY, id: 0, mods: MOD_WIN, vk: 0x4E, atom: "NotificationCenterHotkey" };
    k
};

/// The id `k` is registered with: its own, or its atom's as `find_atom`
/// gives it. An atom is 0xC000 to 0xFFFF; anything else (0: not there) is
/// none, and the hotkey is taken as missing.
pub fn id_of(k: &Known, find_atom: impl Fn(&str) -> u16) -> Option<i32> {
    if k.atom.is_empty() {
        return Some(k.id);
    }
    let atom = find_atom(k.atom);
    (atom >= 0xC000).then_some(i32::from(atom))
}

/// The known hotkey a registration is for: same caller kind and the same
/// keys (`MOD_NOREPEAT` aside).
pub fn known_for(by: u32, mods: u32, vk: u32) -> Option<usize> {
    KNOWN.iter().position(|k| k.by == by && k.vk == vk && k.mods & !MOD_NOREPEAT == mods & !MOD_NOREPEAT)
}

/// A known hotkey as keys: `Win`, `Ctrl+Esc`, `Win+Shift+1`.
pub fn combo(known: usize) -> String {
    KNOWN.get(known).map_or_else(String::new, |k| {
        let mut s = String::new();
        for (bit, name) in [(MOD_WIN, "Win+"), (MOD_CONTROL, "Ctrl+"), (MOD_SHIFT, "Shift+"), (1, "Alt+")] {
            if k.mods & bit != 0 {
                s.push_str(name);
            }
        }
        match k.vk {
            0 => s.truncate(s.len().saturating_sub(1)),
            0x1B => s.push_str("Esc"),
            vk => s.push(char::from_u32(vk).unwrap_or('?')),
        }
        s
    })
}

/// [`Note::flags`]: what happened to a known hotkey.
pub const NOTE_REMOVED: u32 = 1;
pub const NOTE_REFUSED: u32 = 2;
/// Removing found nothing with its id.
pub const NOTE_MISSING: u32 = 4;
pub const NOTE_RESTORED: u32 = 8;
pub const NOTE_RESTORE_FAILED: u32 = 16;
/// Not there, with its keys free: explorer had lost it in a restart's race
/// with Project Night Sky's own, so the DLL made it for explorer, then removed it.
pub const NOTE_REMADE: u32 = 32;

#[repr(C)]
pub struct Note {
    pub flags: AtomicU32,
    /// The id explorer used, as seen.
    pub id: AtomicI32,
}

#[repr(C)]
pub struct Shared {
    // These six stay first in every layout: a DLL of another layout can
    // still say why it won't attach.
    pub magic: u32,
    pub layout: u32,
    pub daemon_pid: u32,
    pub state: AtomicU32,
    pub error: AtomicU32,
    /// The Windows error code with it, if any.
    pub error_code: AtomicU32,
    /// The daemon's window, which `SC_TASKLIST` is told to.
    pub target: u64,
    /// Where the DLL writes its few lines (UTF-16, 0-ended; empty: nowhere).
    pub log_path: [u16; 260],
    /// What the daemon asks for, and Start's mode; it bumps `generation`
    /// after changing either, and sets the wake event.
    pub want: AtomicU32,
    pub mode: AtomicU32,
    pub generation: AtomicU32,
    /// The generation the DLL last put in place.
    pub done: AtomicU32,
    /// The groups the DLL has taken now.
    pub applied: AtomicU32,
    /// Import slots patched, and of them twinui's `ShellRegisterHotKey`.
    pub slots: AtomicU32,
    pub shell_slots: AtomicU32,
    pub tasklist_seen: AtomicU32,
    pub tasklist_taken: AtomicU32,
    /// `SC_TASKLIST` let through with Project Night Sky's window gone or stuck.
    pub tasklist_stale: AtomicU32,
    /// `GetTickCount64` at the last `SC_TASKLIST` (0: none yet).
    pub last_tasklist: AtomicU64,
    /// Threads the `SC_TASKLIST` watch is on.
    pub watched: AtomicU32,
    pub explorer_pid: AtomicU32,
    pub notes: [Note; KNOWN_N],
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_known_hotkeys_are_as_k0_found_them() {
        assert_eq!(KNOWN[0], Known { by: BY_SHELL, group: WANT_START, id: 1, mods: 8, vk: 0, atom: "" });
        assert_eq!(KNOWN[1], Known { by: BY_SHELL, group: WANT_START, id: 2, mods: 2, vk: 0x1B, atom: "" });
        assert_eq!(KNOWN[2], Known { by: BY_TRAY, group: WANT_SEARCH, id: 507, mods: 0x4008, vk: 0x53, atom: "" });
        assert_eq!((KNOWN[3].id, KNOWN[3].vk), (517, 0x31));
        assert_eq!((KNOWN[12].id, KNOWN[12].vk), (526, 0x30));
        assert_eq!((KNOWN[13].id, KNOWN[13].mods, KNOWN[13].vk), (537, 0x400C, 0x31));
        assert_eq!((KNOWN[22].id, KNOWN[22].vk), (546, 0x30));
        // SystemTray's Win+N, mods 0x8, under the atom
        // NotificationCenterHotkey (49270 on the boot it was read on).
        assert_eq!(KNOWN[23], Known { by: BY_SYSTRAY, group: WANT_NOTIFY, id: 0, mods: 8, vk: 0x4E, atom: "NotificationCenterHotkey" });
        assert!(KNOWN.iter().all(|k| k.group & GROUPS != 0));
    }

    #[test]
    fn an_atom_id_is_looked_up_and_must_be_an_atom() {
        let none = |_: &str| -> u16 { panic!("fixed ids aren't looked up") };
        assert_eq!(id_of(&KNOWN[2], none), Some(507));
        assert_eq!(id_of(&KNOWN[23], |name| if name == "NotificationCenterHotkey" { 49270 } else { 0 }), Some(49270));
        assert_eq!(id_of(&KNOWN[23], |_| 0), None, "not there");
        assert_eq!(id_of(&KNOWN[23], |_| 0x1234), None, "not an atom");
        assert_eq!(id_of(&KNOWN[23], |_| 0xFFFF), Some(0xFFFF));
    }

    #[test]
    fn combos_read_as_keys() {
        assert_eq!(combo(0), "Win");
        assert_eq!(combo(1), "Ctrl+Esc");
        assert_eq!(combo(2), "Win+S");
        assert_eq!(combo(12), "Win+0");
        assert_eq!(combo(13), "Win+Shift+1");
        assert_eq!(combo(23), "Win+N");
    }

    #[test]
    fn a_registration_is_matched_by_its_keys_not_its_id() {
        assert_eq!(known_for(BY_SHELL, 8, 0), Some(0));
        assert_eq!(known_for(BY_SHELL, 2, 0x1B), Some(1));
        // Win+C goes through the same call, and is left alone.
        assert_eq!(known_for(BY_SHELL, 0x4008, 0x43), None);
        assert_eq!(known_for(BY_TRAY, 0x4008, 0x53), Some(2));
        assert_eq!(known_for(BY_TRAY, 0x0008, 0x53), Some(2), "with or without MOD_NOREPEAT");
        // Win+Ctrl+1 and Win+Alt+1 stay Windows'.
        assert_eq!(known_for(BY_TRAY, 0x400A, 0x31), None);
        assert_eq!(known_for(BY_TRAY, 0x4009, 0x31), None);
        // Win alone through RegisterHotKey isn't twinui's.
        assert_eq!(known_for(BY_TRAY, 8, 0), None);
        // SystemTray's Win+N, not the taskbar's; its Win+B, Win+Alt+K and
        // Win+Alt+Shift+F21 stay Windows'.
        assert_eq!(known_for(BY_SYSTRAY, 8, 0x4E), Some(23));
        assert_eq!(known_for(BY_SYSTRAY, 0x4008, 0x4E), Some(23), "with or without MOD_NOREPEAT");
        assert_eq!(known_for(BY_TRAY, 8, 0x4E), None);
        assert_eq!(known_for(BY_SYSTRAY, 8, 0x42), None);
        assert_eq!(known_for(BY_SYSTRAY, 0x4009, 0x4B), None);
        assert_eq!(known_for(BY_SYSTRAY, 0xD, 0x84), None);
    }
}
