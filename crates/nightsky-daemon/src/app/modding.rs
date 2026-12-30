//! Mods' side of the app: what their functions read, what they ask the UI
//! thread to do (`mod_window`), and the event sources that run
//! only while a mod listens (`mods_listen`): window moves and the network.

use std::sync::{Arc, Mutex};

use serde_json::Value;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_LOCATIONCHANGE, GA_ROOT, GetAncestor, HWND_NOTOPMOST, HWND_TOPMOST, IsWindowVisible, PostMessageW, SC_RESTORE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_SYSCOMMAND,
};

use super::App;
use crate::log;
use crate::mods::{self, Check, Event, FocusEvent, Kind, MediaNow, Outlets, Reads, WindowInfo};

#[derive(Default)]
pub(super) struct ModSide {
    /// Every top-level window's moves, only while a mod listens for `window_moved`.
    moves: Option<HWINEVENTHOOK>,
    network: Option<nightsky_win::network::Watch>,
}

/// The desktops' ids in order, kept by `on_desktops` for `nightsky.windows.list()`.
pub(super) static DESKS: Mutex<Vec<windows::core::GUID>> = Mutex::new(Vec::new());

/// One of Project Night Sky's own windows.
fn ours(hwnd: isize) -> bool {
    nightsky_win::window::process_id(hwnd) == std::process::id()
}

/// A window as mods see it, or None for one that's gone, hidden or not top-level.
fn describe(hwnd: isize) -> Option<WindowInfo> {
    let h = HWND(hwnd as *mut _);
    // SAFETY: plain window queries; a stale handle answers no.
    let shown = unsafe { IsWindowVisible(h).as_bool() && GetAncestor(h, GA_ROOT) == h };
    if !nightsky_win::window::exists(hwnd) || !shown || ours(hwnd) {
        return None;
    }
    let exe = nightsky_win::focus::exe_of_window(hwnd);
    let program = nightsky_win::focus::path_of_window(hwnd).and_then(|p| nightsky_win::focus::description(&p)).unwrap_or_else(|| exe.clone());
    let state = if nightsky_win::window::minimized(hwnd) {
        "minimized"
    } else if nightsky_win::window::maximized(hwnd) {
        "maximized"
    } else {
        "normal"
    };
    let monitor = nightsky_win::window::monitor_of(hwnd);
    let monitor = nightsky_win::window::screens().iter().position(|m| *m == monitor).map_or(1, |i| i as u32 + 1);
    let (l, t, r, b) = nightsky_win::window::frame(hwnd);
    let desktop = nightsky_win::desktops::desktop_of(hwnd).and_then(|id| DESKS.lock().unwrap_or_else(|p| p.into_inner()).iter().position(|d| *d == id)).map_or(0, |i| i as u32 + 1);
    Some(WindowInfo { id: hwnd, exe, program, title: nightsky_win::focus::title(hwnd), class: nightsky_win::focus::class(hwnd), at: (l, t, r - l, b - t), state, monitor, desktop })
}

/// What mods read and where what they do goes, in the daemon.
pub(super) fn outlets(media: Arc<Mutex<Option<MediaNow>>>) -> Outlets {
    let reads = Reads {
        focus: Box::new(|| mods::FRONT.lock().unwrap_or_else(|p| p.into_inner()).clone().unwrap_or_default()),
        windows: Box::new(|| nightsky_win::focus::switchable_everywhere().into_iter().filter_map(|w| describe(w.hwnd)).collect()),
        media: Box::new(move || media.lock().unwrap_or_else(|p| p.into_inner()).clone()),
        check: Box::new(|hwnd| {
            if !nightsky_win::window::exists(hwnd) {
                Check::Gone
            } else if ours(hwnd) {
                Check::Ours
            } else if nightsky_win::window::above_us(hwnd) {
                Check::Admin
            } else {
                Check::Fine
            }
        }),
        frame: Box::new(|hwnd| {
            nightsky_win::window::exists(hwnd).then(|| {
                let (l, t, r, b) = nightsky_win::window::frame(hwnd);
                (l, t, r - l, b - t)
            })
        }),
        describe: Box::new(describe),
    };
    Outlets {
        post: Box::new(|id, message| super::channel::enqueue(0, &format!("mod:{id}"), message)),
        draw: Box::new(crate::mod_overlays::order),
        reads,
        store_root: crate::paths::local_dir().join("mods"),
    }
}

unsafe extern "system" fn on_move(_hook: HWINEVENTHOOK, _event: u32, hwnd: HWND, object: i32, child: i32, _thread: u32, _time: u32) {
    // The window itself (OBJID_WINDOW, CHILDID_SELF), not its caret or a part.
    if object != 0 || child != 0 || hwnd.is_invalid() {
        return;
    }
    // SAFETY: a plain query.
    if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
        return;
    }
    // Only its id: the mods' thread reads the rest, after the gate.
    mods::tell(Event::WindowMoved(WindowInfo { id: hwnd.0 as isize, ..Default::default() }));
}

impl App {
    /// The window in front changed: kept for `nightsky.focus()`, and told.
    pub(super) fn mods_focus(&mut self, f: FocusEvent) {
        *mods::FRONT.lock().unwrap_or_else(|p| p.into_inner()) = Some(f.clone());
        self.mods.send(Event::Focus(f));
    }

    /// What `mods_listen` says mods listen for now: sources that cost
    /// something run only while one does.
    pub(super) fn mods_listen(&mut self, bits: u32) {
        let moves = bits & Kind::WindowMoved.bit() != 0;
        match (moves, self.modding.moves) {
            (true, None) => {
                // SAFETY: an out-of-context hook, called back on this thread; our own windows skipped.
                let hook = unsafe { SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(on_move), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
                self.modding.moves = (!hook.is_invalid()).then_some(hook);
            }
            (false, Some(hook)) => {
                // SAFETY: a hook of ours.
                let _ = unsafe { UnhookWinEvent(hook) };
                self.modding.moves = None;
            }
            _ => {}
        }
        let network = bits & Kind::Network.bit() != 0;
        if network && self.modding.network.is_none() {
            self.modding.network = nightsky_win::network::watch(|now| mods::tell(Event::Network { connected: now.connected, kind: now.kind }));
            if self.modding.network.is_none() {
                log::warn("mods: network news unavailable");
            }
        } else if !network {
            self.modding.network = None;
        }
    }

    /// A mod's `nightsky.windows.*`, checked again here: the window may have
    /// changed hands since the mod asked.
    pub(super) fn mod_window(&mut self, kind: &str, message: &Value) {
        let Some(id) = message.get("id").and_then(Value::as_i64).map(|i| i as isize) else { return };
        let what = message.get("do").and_then(Value::as_str).unwrap_or_default();
        if !nightsky_win::window::exists(id) || ours(id) || (nightsky_win::window::above_us(id) && !matches!(what, "activate" | "close")) {
            return;
        }
        let number = |key: &str| message.get(key).and_then(Value::as_i64).unwrap_or(0) as i32;
        let h = HWND(id as *mut _);
        match what {
            "minimize" => {
                nightsky_win::window::minimize(id);
            }
            "restore" => {
                // SAFETY: asks the window to restore itself, as its own button does.
                let _ = unsafe { PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_RESTORE as usize), LPARAM(0)) };
            }
            "maximize" => {
                if !nightsky_win::window::maximized(id) {
                    nightsky_win::window::toggle_maximize(id);
                }
            }
            "close" => {
                nightsky_win::window::close(id);
            }
            "activate" => {
                nightsky_win::focus::switch_to(id);
            }
            "move" => {
                // SAFETY: moves another program's window, as dragging it would.
                let _ = unsafe { SetWindowPos(h, None, number("x"), number("y"), number("w"), number("h"), SWP_NOZORDER | SWP_NOACTIVATE) };
            }
            "topmost" => {
                let on = message.get("on").and_then(Value::as_bool).unwrap_or(false);
                // SAFETY: as above.
                let _ = unsafe { SetWindowPos(h, Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
            }
            "to_desktop" => {
                use nightsky_win::desktops::{Ask, Which};
                let index = number("index").max(1) as usize - 1;
                self.ask_desktops(Ask::MoveWindow { hwnd: id, to: Which::At(index), follow: false });
            }
            _ => return,
        }
        log::info(format!("{kind}: window {what}"));
    }
}
