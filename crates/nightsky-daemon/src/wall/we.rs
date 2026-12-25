//! The wall thread's Wallpaper Engine helper, so a change never waits on a
//! disk, the process list or a call (the wallpaper sources' thread may be
//! busy downloading):
//!
//! - **facts**: what each screen shows now, read fresh from `config.json`;
//! - **calls**: `openWallpaper` / `closeWallpaper -location MonitorN`, only
//!   while Wallpaper Engine runs (a call while it doesn't *becomes* Wallpaper
//!   Engine and never returns), never waited on;
//! - **watch**: `config.json`'s write time every 16 ms while a change waits,
//!   saying what it names on each `MonitorN`.
//!
//! And on the wall thread itself, while a change waits: window events for
//! Wallpaper Engine's web and video windows showing.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;

use crate::wallpaper::engine::{self, Control, Install};

/// What the helper is asked.
pub enum Want {
    /// What each screen shows, and `target`'s details (for change `id`).
    Facts { id: u64, target: Option<String> },
    /// Calls for change `id`, made in order; then `config.json` is watched.
    Call { id: u64, calls: Vec<Control> },
    /// Stop watching.
    Rest,
}

/// What the helper says.
pub enum Said {
    Facts { id: u64, facts: Value },
    /// The calls went out, or why not.
    Called { id: u64, refused: Option<String> },
    /// `config.json` now names these (`MonitorN` → file).
    Config(BTreeMap<String, String>),
}

/// How often `config.json`'s write time is looked at while a change waits.
const WATCH_EVERY: Duration = Duration::from_millis(16);
/// Watching stops by itself after this long.
const WATCH_FOR: Duration = Duration::from_secs(4);

pub fn helper(wake: super::work::Wake) -> (Sender<Want>, Receiver<Said>) {
    let (tx, rx) = channel::<Want>();
    let (back, said) = channel();
    let _ = std::thread::Builder::new().name("nightsky-wall-we".into()).spawn(move || {
        // SAFETY: COM for the shell's wallpaper object (the monitor list).
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let mut install: Option<Install> = None;
        let mut looked_for: Option<Instant> = None;
        let mut watch: Option<(PathBuf, Option<SystemTime>, Instant)> = None;
        let user = nightsky_win::process::user().map(|u| u.rsplit('\\').next().unwrap_or_default().to_string());
        let send = |s: Said| {
            let ok = back.send(s).is_ok();
            wake();
            ok
        };
        loop {
            let got = if watch.is_some() { rx.recv_timeout(WATCH_EVERY) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
            match got {
                Ok(Want::Facts { id, target }) => {
                    if install.is_none() && looked_for.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
                        install = Install::find();
                        looked_for = Some(Instant::now());
                    }
                    let mut facts = engine::facts(install.as_ref(), target.as_deref());
                    with_stills(&mut facts);
                    if !send(Said::Facts { id, facts }) {
                        break;
                    }
                }
                Ok(Want::Call { id, calls }) => {
                    let refused = match &install {
                        None => Some("Wallpaper Engine isn't installed".to_string()),
                        Some(i) => calls.iter().find_map(|c| engine::send(i, c).err().map(|e| format!("{e:?}"))),
                    };
                    if refused.is_none()
                        && let Some(i) = &install
                    {
                        let config = i.config();
                        let first = std::fs::metadata(&config).and_then(|m| m.modified()).ok();
                        watch = Some((config, first, Instant::now()));
                    }
                    if !send(Said::Called { id, refused }) {
                        break;
                    }
                }
                Ok(Want::Rest) => watch = None,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if let Some((config, seen, since)) = watch.as_mut() {
                let now = std::fs::metadata(&*config).and_then(|m| m.modified()).ok();
                if now != *seen {
                    *seen = now;
                    let state = std::fs::read_to_string(&*config).ok().and_then(|t| engine::parse_config(&t, user.as_deref()));
                    if let Some(st) = state
                        && !send(Said::Config(st.selected))
                    {
                        break;
                    }
                }
                if since.elapsed() > WATCH_FOR {
                    watch = None;
                }
            }
        }
    });
    (tx, said)
}

/// Names the still of the target and of every item shown (`still`), so the
/// wall never looks at a disk for it.
fn with_stills(facts: &mut Value) {
    use crate::wallpaper::engine_still::{Source, path};
    let still = |v: &Value| Source::from_json(v).and_then(|s| path(&s)).map(|p| p.display().to_string());
    if let Some(s) = still(&facts["target"]) {
        facts["target"]["still"] = Value::String(s);
    }
    if let Some(list) = facts["screens"].as_array_mut() {
        for screen in list {
            if let Some(s) = still(screen) {
                screen["still"] = Value::String(s);
            }
        }
    }
}

// ------------------------------------------------------------- the windows

/// A Wallpaper Engine window shown, as the hook saw it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub class: String,
    /// Its centre, in screen pixels.
    pub centre: (i32, i32),
    pub at: Instant,
}

thread_local! {
    static SEEN: RefCell<Vec<Shown>> = const { RefCell::new(Vec::new()) };
}

/// Whether a process name is Wallpaper Engine's (or its web helper's).
pub fn engine_process(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("wallpaper") || n.contains("webwallpaper") || n.contains("edgewallpaper")
}

/// Whether a window of Wallpaper Engine's is on the desktop at `p`: it plays,
/// or holds its frame. It takes them away while it's told to stop.
pub fn plays_at(p: (i32, i32)) -> bool {
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetShellWindow, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible};
    use windows::core::BOOL;
    struct Look {
        p: (i32, i32),
        found: bool,
    }
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: lp is the Look below, alive for the whole enumeration; the rest are lookups.
        unsafe {
            let look = &mut *(lp.0 as *mut Look);
            let (mut r, mut pid) = (RECT::default(), 0u32);
            if IsWindowVisible(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok() && (r.left..r.right).contains(&look.p.0) && (r.top..r.bottom).contains(&look.p.1) {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                look.found = nightsky_win::process::start_name(pid).is_some_and(|n| engine_process(&n));
            }
            (!look.found).into()
        }
    }
    let mut look = Look { p, found: false };
    // SAFETY: the callback only runs inside this call.
    unsafe {
        let _ = EnumChildWindows(Some(GetShellWindow()), Some(each), LPARAM(&raw mut look as isize));
    }
    look.found
}

unsafe extern "system" fn shown(_hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK, _event: u32, hwnd: windows::Win32::Foundation::HWND, object: i32, _child: i32, _thread: u32, _time: u32) {
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetWindowRect, GetWindowThreadProcessId, OBJID_WINDOW};
    if object != OBJID_WINDOW.0 || hwnd.0.is_null() {
        return;
    }
    let mut buf = [0u16; 64];
    // SAFETY: reads the class name into a local buffer.
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    if class != super::live::WEB_WINDOW && class != super::live::VIDEO_WINDOW {
        return;
    }
    // Browsers make windows of the same class: only Wallpaper Engine's count.
    let mut pid = 0u32;
    // SAFETY: a lookup on the window.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if !nightsky_win::process::start_name(pid).is_some_and(|n| engine_process(&n)) {
        return;
    }
    let mut r = windows::Win32::Foundation::RECT::default();
    // SAFETY: fills a local.
    if unsafe { GetWindowRect(hwnd, &mut r) }.is_err() {
        return;
    }
    let seen = Shown { class, centre: ((r.left + r.right) / 2, (r.top + r.bottom) / 2), at: Instant::now() };
    SEEN.with(|s| s.borrow_mut().push(seen));
}

/// Window events for Wallpaper Engine's windows showing, on this thread
/// (which pumps messages), while a change waits.
pub struct Hooks(windows::Win32::UI::Accessibility::HWINEVENTHOOK);

impl Hooks {
    pub fn start() -> Option<Self> {
        use windows::Win32::UI::Accessibility::SetWinEventHook;
        use windows::Win32::UI::WindowsAndMessaging::{EVENT_OBJECT_SHOW, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS};
        SEEN.with(|s| s.borrow_mut().clear());
        // SAFETY: an out-of-context hook; the callback runs on this thread's message loop.
        let h = unsafe { SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(shown), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
        (!h.0.is_null()).then_some(Self(h))
    }

    /// What showed since the last look.
    pub fn take(&self) -> Vec<Shown> {
        SEEN.with(|s| std::mem::take(&mut *s.borrow_mut()))
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        // SAFETY: our own hook, taken off once.
        unsafe {
            let _ = windows::Win32::UI::Accessibility::UnhookWinEvent(self.0);
        }
    }
}

/// A screen's id and its rectangle (x y w h).
pub type ScreenRect = (String, (f64, f64, f64, f64));

/// Which screen a point is on.
pub fn screen_at(screens: &[ScreenRect], p: (i32, i32)) -> Option<String> {
    let (x, y) = (f64::from(p.0), f64::from(p.1));
    screens.iter().find(|(_, r)| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3).map(|(m, _)| m.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_wallpaper_engines_processes_count() {
        for n in ["wallpaper64.exe", "Wallpaper32.exe", "webwallpaper32.exe", "edgewallpaper.exe"] {
            assert!(engine_process(n), "{n}");
        }
        for n in ["chrome.exe", "msedge.exe", "zen.exe", "explorer.exe"] {
            assert!(!engine_process(n), "{n}");
        }
    }

    #[test]
    fn a_window_belongs_to_the_screen_its_centre_is_on() {
        let screens = vec![("A".to_string(), (0.0, 0.0, 2560.0, 1600.0)), ("B".to_string(), (-1920.0, 200.0, 1920.0, 1080.0))];
        assert_eq!(screen_at(&screens, (1280, 800)), Some("A".into()));
        assert_eq!(screen_at(&screens, (-960, 700)), Some("B".into()));
        assert_eq!(screen_at(&screens, (-960, 100)), None);
    }
}
