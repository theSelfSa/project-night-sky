//! Alt+Tab over administrator windows. While one is in front Windows gives a
//! program with ordinary rights no keys at all: its hook hears nothing and it
//! reads Alt as up. This runs as administrator to fill that gap, passing on
//! Alt+Tab, when Alt comes up, the volume keys, Win+A, and the Win key pressed alone
//! when that opens Project Night Sky's Start. Win+Tab and Ctrl+Alt+Tab too, when the app
//! has them, with Win coming up, and a switcher's keys while it stays open. The background app still does
//! the work. It takes these keys over every window, not just administrator ones:
//! the front window reads as nothing for a moment during a change, and a press in
//! that moment would reach neither of them. Other keys go straight through.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LMENU, VK_MENU, VK_RMENU};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CallNextHookEx, DispatchMessageW, FindWindowW, GetMessageW, GetPropW, GetWindowThreadProcessId, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, MSG, PostMessageW,
    PostThreadMessageW, SetWindowsHookExW, TranslateMessage, WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use windows::core::{PCWSTR, w};

use crate::alt_tab::{
    FROM_HELPER, OPEN_ONLY, PUMPING, REFUSED, RELEASED, SEARCH, STICKY_NEXT, STICKY_PREVIOUS, STICKY_UP, SWITCH_MESSAGE, SwitchState, TAKING, TAKING_QUICK, TAKING_SAME, TAKING_STICKY, TAKING_VOLUME, TAKING_WALL, TAKING_WIN, TAKING_WIN_TAB, A_KEY, QuickKey, WallKey, WIN_NEXT, WIN_PREVIOUS, WinAlone, WinHeard, around, injected,
    lost_to_windows, mods_of, win_alone_at, is_win, mask_after, mask_win, now_ms, quick_around, repeated, same_press, shift_held, tab_up, spoil_mask, stale, switch_key, tell_quick, tell_start, tell_wall, volume_press, wall_around, win_does, windows_start_in_front, windows_switcher_in_front,
};

/// Sent to itself: the keyboard's own path is no place to press keys.
const HELD: u32 = WM_APP + 1;
const LET_GO: u32 = WM_APP + 2;

/// The key that keeps Alt from waking the menu of the app in front.
const QUIET: u16 = 0xE8;

/// Alt (or Win) is still down from a press passed on.
static OPEN: AtomicBool = AtomicBool::new(false);
/// That press was Win+Tab: Win coming up is the one that picks.
static ON_WIN: AtomicBool = AtomicBool::new(false);
/// When the Tab of a Win+Tab last went down (0: it came up).
static TAB_DOWN: AtomicU64 = AtomicU64::new(0);
/// What the Win key has done so far.
static WIN_ALONE: Mutex<WinAlone> = Mutex::new(WinAlone::new());
/// What Win+A's A has done so far.
static QUICK_KEY: Mutex<QuickKey> = Mutex::new(QuickKey::new(A_KEY));
/// The same for Win+W, held.
static WALL_KEY: Mutex<WallKey> = Mutex::new(WallKey::new());

fn app() -> Option<HWND> {
    // SAFETY: looks for a window; a missing one only fails.
    unsafe { FindWindowW(w!("Project Night Sky"), w!("Project Night Sky")) }.ok()
}

fn to_self(message: u32) {
    // SAFETY: a message to this thread, picked up by `run`.
    let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), message, WPARAM(0), LPARAM(0)) };
}

unsafe extern "system" fn watch(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, `lparam` points at the key's details.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let vk = key.vkCode as u16;
        // As the app's own hook does, where it can't hear: the Win key goes
        // on as it came. Heard always; whether it's the app's is asked only
        // when Win goes down or up. Where both hooks hear a press, both tell
        // the app, with the same time, and it opens Start once.
        let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        // Windows' own Start in front as a press begins: Windows closes it.
        let windows_start = down && is_win(vk) && !injected(key) && windows_start_in_front();
        // SAFETY: no arguments.
        let entered = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
        let lost = down && is_win(vk) && !injected(key) && lost_to_windows(key, entered);
        if let Some(heard) = win_alone_at(&WIN_ALONE, true, key, wparam, windows_start, lost, around(key, !down)) {
            if let Some(app) = app().filter(|app| wanted(*app, TAKING_WIN)) {
                let does = win_does(heard);
                if does.take {
                    // Win+S's S: Windows never has it, so its search stays shut.
                    if does.spoil {
                        spoil_mask();
                    }
                    if does.search {
                        allow_front(app);
                        tell_start(app, FROM_HELPER | SEARCH | OPEN_ONLY, key.time);
                    }
                    return LRESULT(1);
                }
                if does.mask_after {
                    mask_after(vk, matches!(heard, WinHeard::Again { .. }));
                }
                if does.mask_now {
                    mask_win();
                }
                if does.open {
                    // The mask was this program's input: it may hand the
                    // front on, for Start to take the keyboard.
                    allow_front(app);
                    tell_start(app, FROM_HELPER | if does.only_open { OPEN_ONLY } else { 0 }, key.time);
                }
            }
        }
        // Win+A, while it's the app's: over an administrator window the
        // app's own hook hears nothing, and ShellHost would have the A.
        if let Some(app) = (vk == A_KEY).then(app).flatten().filter(|app| wanted(*app, TAKING_QUICK)) {
            let up = matches!(wparam.0 as u32, WM_KEYUP | WM_SYSKEYUP);
            let does = QUICK_KEY.lock().unwrap_or_else(|p| p.into_inner()).hear(vk, up, quick_around);
            if does.tell {
                mask_win();
                allow_front(app);
                tell_quick(app, key.time);
            }
            if does.take {
                return LRESULT(1);
            }
        }
        // Win+W and Win+Shift+W, the same way.
        let minds = WALL_KEY.lock().unwrap_or_else(|p| p.into_inner()).minds(vk);
        if let Some(app) = minds.then(app).flatten().filter(|app| wanted(*app, TAKING_WALL)) {
            let up = matches!(wparam.0 as u32, WM_KEYUP | WM_SYSKEYUP);
            let does = WALL_KEY.lock().unwrap_or_else(|p| p.into_inner()).hear(vk, up, wall_around, shift_held);
            if does.mask {
                mask_win();
            }
            if let Some(what) = does.tell {
                tell_wall(app, what, key.time);
            }
            if does.take {
                return LRESULT(1);
            }
        }
        if let Some(what) = volume_press(vk) {
            if let Some(app) = app().filter(|app| wanted(*app, TAKING_VOLUME)) {
                // The key coming up is taken too, so Windows never sees half of it.
                if matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
                    tell(app, what);
                }
                return LRESULT(1);
            }
        }
        if !down {
            tab_up(&TAB_DOWN, key);
        }
        match wparam.0 as u32 {
            WM_KEYUP | WM_SYSKEYUP if [VK_MENU.0, VK_LMENU.0, VK_RMENU.0].contains(&vk) && !ON_WIN.load(Ordering::Relaxed) => {
                if OPEN.swap(false, Ordering::Relaxed) {
                    to_self(LET_GO);
                }
            }
            WM_KEYUP | WM_SYSKEYUP if is_win(vk) && ON_WIN.load(Ordering::Relaxed) => {
                ON_WIN.store(false, Ordering::Relaxed);
                if OPEN.swap(false, Ordering::Relaxed) {
                    to_self(LET_GO);
                }
            }
            // The front app's own windows, by where the key is on the keyboard.
            WM_KEYDOWN | WM_SYSKEYDOWN if same_press_here(key).is_some_and(|what| hand_over(what, true)) => return LRESULT(1),
            WM_KEYDOWN | WM_SYSKEYDOWN if SWITCH_KEYS.contains(&vk) => {
                if let Some((what, holds)) = switch_press(key, vk) {
                    let again = if matches!(what, WIN_NEXT | WIN_PREVIOUS) { repeated(&TAB_DOWN, now_ms()) } else { 0 };
                    if hand_over(what | again, holds) {
                        if matches!(what, WIN_NEXT | WIN_PREVIOUS) {
                            // Win going up after this would open Start.
                            mask_win();
                        }
                        return LRESULT(1);
                    }
                }
            }
            _ => {}
        }
    }
    // SAFETY: passes the key on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// The keys the switcher can have: Tab, Esc, the arrows, Enter and Space.
const SWITCH_KEYS: [u16; 8] = [0x09, 0x1B, 0x25, 0x26, 0x27, 0x28, 0x0D, 0x20];

/// What a switcher key means, as the app's own hook reads it, with what's the
/// app's (Win+Tab, Ctrl+Alt+Tab, a switcher up that stays open) read off its
/// window; and whether Alt or Win is held for it (not while one that stays
/// open is up).
fn switch_press(key: &KBDLLHOOKSTRUCT, vk: u16) -> Option<(usize, bool)> {
    let app = app()?;
    let state = SwitchState {
        open: OPEN.load(Ordering::Relaxed),
        sticky_open: wanted(app, STICKY_UP),
        leave: false,
        win_tab: wanted(app, TAKING_WIN_TAB),
        sticky: wanted(app, TAKING_STICKY),
    };
    let what = switch_key(vk, mods_of(key, vk, &state), state, shift_held, || false)?;
    // Held on Win: Win coming up is what picks, not Alt.
    if matches!(what, WIN_NEXT | WIN_PREVIOUS) {
        ON_WIN.store(true, Ordering::Relaxed);
    } else if matches!(what, STICKY_NEXT | STICKY_PREVIOUS) {
        ON_WIN.store(false, Ordering::Relaxed);
    }
    Some((what, !state.sticky_open))
}

/// What a key means to the front app's own windows, when the app has such a
/// key now: which one it is is read off its window, and only with Alt down.
fn same_press_here(key: &KBDLLHOOKSTRUCT) -> Option<usize> {
    if key.flags.0 & LLKHF_ALTDOWN.0 == 0 || SWITCH_KEYS.contains(&(key.vkCode as u16)) {
        return None;
    }
    let app = app().filter(|app| wanted(*app, TAKING_SAME))?;
    // SAFETY: reads a value on a window that may close, which only fails.
    let scan = unsafe { GetPropW(app, TAKING_SAME) }.0 as usize as u32;
    let state = SwitchState { open: OPEN.load(Ordering::Relaxed), sticky_open: wanted(app, STICKY_UP), ..SwitchState::default() };
    same_press(key, scan, &state)
}

/// Whether these keys are the background app's right now, and it's there to
/// answer them: a stuck app would swallow them.
fn wanted(app: HWND, what: PCWSTR) -> bool {
    // SAFETY: reads a value on a window that may close, which only fails.
    let (taking, beat) = unsafe { (GetPropW(app, what), GetPropW(app, PUMPING)) };
    !taking.is_invalid() && !beat.is_invalid() && !stale(beat.0 as u64, now_ms())
}

fn tell(app: HWND, what: usize) -> bool {
    // SAFETY: posts to a window that may close, which only fails.
    unsafe { PostMessageW(Some(app), SWITCH_MESSAGE, WPARAM(what | FROM_HELPER), LPARAM(0)) }.is_ok()
}

/// Gives the press to the background app, if Alt+Tab is its own right now.
/// `holds`: Alt or Win is held for it, and its coming up is to be told.
fn hand_over(what: usize, holds: bool) -> bool {
    let Some(app) = app() else { return false };
    let open = OPEN.load(Ordering::Relaxed);
    if !wanted(app, TAKING) || (!open && holds && windows_switcher_in_front()) || !tell(app, what) {
        return false;
    }
    if holds && !OPEN.swap(true, Ordering::Relaxed) && !ON_WIN.load(Ordering::Relaxed) {
        to_self(HELD);
    }
    true
}

/// Alt came up. Only the program that last pressed a key may change the front
/// window, and the background app's keys don't count over an administrator
/// window: this presses one and hands the right on before saying so.
fn let_go() {
    let _ = crate::input::combo(&[QUIET]);
    let Some(app) = app() else { return };
    tell(app, if allow_front(app) { RELEASED } else { REFUSED });
}

/// Lets the app change the window in front, if this program may.
fn allow_front(app: HWND) -> bool {
    let mut pid = 0;
    // SAFETY: plain window query, then a grant to that process.
    unsafe { GetWindowThreadProcessId(app, Some(&mut pid)) != 0 && AllowSetForegroundWindow(pid).is_ok() }
}

/// Whether it's running. Its mutex is out of reach to a normal program, but
/// saying so still shows it's there.
pub fn running() -> bool {
    // SAFETY: opens a named mutex and closes it.
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("NightSky-keys")) } {
        Ok(mutex) => {
            let _ = unsafe { CloseHandle(mutex) };
            true
        }
        Err(e) => e.code() == ERROR_ACCESS_DENIED.to_hresult(),
    }
}

/// Runs until the session ends. Only one at a time.
pub fn run() {
    // SAFETY: a named mutex held for the life of the process; the hook lives on
    // this thread, whose message loop runs it.
    unsafe {
        let Ok(_only) = CreateMutexW(None, false, w!("NightSky-keys")) else { return };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let module = GetModuleHandleW(None).ok();
        let Ok(_hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(watch), module.map(Into::into), 0) else { return };
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            match msg.message {
                HELD => {
                    let _ = crate::input::combo(&[QUIET]);
                }
                LET_GO => let_go(),
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}
