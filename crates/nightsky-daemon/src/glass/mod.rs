//! Glass, the daemon's side: `[glass]` put on other apps' windows.
//!
//! It runs on a thread of its own, `nightsky-glass`, which sleeps at rest:
//! with Glass on, three WinEvent hooks wake it when a window shows, comes
//! into front or goes, and a hidden window of its own hears the theme
//! change. No timers but a one-shot after a theme change.
//!
//! **Outside:** as a window shows it gets its rule's backdrop, dark title,
//! corners, colours and frame ([`nightsky_glass::rule`], set through DWM).
//! They're set again when it comes into front (Windows Terminal resets its
//! own then) and once the theme has changed (File Explorer resets its dark
//! title then, and no window event says so). Never on full-screen windows,
//! games, the skip list (Windows Terminal unless taken off it) or Project Night Sky's
//! own windows. Turning Glass off, or a rule, gives every window its own
//! values back exactly where DWM reads them back, and the app's defaults
//! where it doesn't ([`nightsky_glass::keep`]).
//!
//! **Inside**, for apps whose rule asks: Project Night Sky's DLL, after the hard rules
//! said yes ([`nightsky_glass::deny`]). It leaves on the kill switch (Settings,
//! its keys, pause and quit), and an app that crashes twice within 30 s of
//! being glassed is turned off and you're told on the island.
//!
//! While Windhawk's translucent-windows is on, Glass does nothing at all.

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightsky_engine::GlassSettings;
use nightsky_glass::deny::{self, Exit, Ledger};
use nightsky_glass::inject::{self, Inside, KillSwitch};
use nightsky_glass::keep::{Kept, Target};
use nightsky_glass::rule::{self, AppOf, Decision};
use nightsky_glass::shared::{LEFT_ANTI_CHEAT, R_ALL, ST_STAYED, WANT_UNLOAD};
use nightsky_glass::{dwm, facts, window};
use nightsky_win::hotkeys::{self, Hotkey};
use nightsky_win::window_motion::WindhawkWatch;
use serde_json::{Value, json};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, RegisterWaitForSingleObject, UnregisterWait, WT_EXECUTEONLYONCE,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, KillTimer, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage,
    QS_ALLINPUT, RegisterClassW, SetTimer, TranslateMessage, WINDOW_EX_STYLE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP, WM_DWMCOLORIZATIONCOLORCHANGED, WM_HOTKEY, WM_SETTINGCHANGE,
    WM_THEMECHANGED, WM_TIMER, WNDCLASSW, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::log;

/// Something was sent to the thread.
const WM_ORDER: u32 = WM_APP + 1;
/// A glassed app's process ended: `wParam` is its pid.
const WM_EXITED: u32 = WM_APP + 2;
const TIMER_THEME: usize = 1;
/// How long after the theme changes the windows are looked at again: apps
/// reset their own first.
const THEME_SETTLE_MS: u32 = 400;
const KILL_KEY_ID: i32 = 0xC6A0;
/// How long a DLL gets to leave before its windows lose the inside layer's frame.
const LEAVE_WAIT: Duration = Duration::from_millis(400);

const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const EVENT_OBJECT_DESTROY: u32 = 0x8001;
const EVENT_OBJECT_SHOW: u32 = 0x8002;
const EVENT_OBJECT_UNCLOAKED: u32 = 0x8018;

/// Tells you something on the island: its icon, title and text.
pub type Tell = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;

enum Order {
    Settings(GlassSettings),
    /// Project Night Sky paused (the inside layer leaves) or resumed.
    Pause(bool),
    /// The kill switch, from Settings.
    Kill,
    /// The inside layer back on after the kill switch.
    Revive,
    /// An app the crash watch turned off, allowed back.
    Allow(String),
    Stop,
}

/// A handle to the Glass thread.
#[derive(Clone)]
pub struct Glass {
    orders: Sender<Order>,
    window: Arc<AtomicIsize>,
    status: Arc<Mutex<Value>>,
    thread: Arc<Mutex<Option<std::thread::JoinHandle<()>>>>,
}

impl Glass {
    pub fn start(settings: GlassSettings, tell: Tell) -> Self {
        let (orders, heard) = channel();
        let window = Arc::new(AtomicIsize::new(0));
        let status = Arc::new(Mutex::new(json!({ "on": settings.on })));
        let (w2, s2) = (window.clone(), status.clone());
        let thread = std::thread::Builder::new()
            .name("nightsky-glass".into())
            .spawn(move || run(settings, tell, heard, w2, s2))
            .map_err(|e| log::warn(format!("Glass didn't start: {e}")))
            .ok();
        Self { orders, window, status, thread: Arc::new(Mutex::new(thread)) }
    }

    fn send(&self, order: Order) {
        let _ = self.orders.send(order);
        let hwnd = self.window.load(Ordering::Acquire);
        if hwnd != 0 {
            // SAFETY: our own thread's window; a post only.
            let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_ORDER, WPARAM(0), LPARAM(0)) };
        }
    }

    pub fn update(&self, settings: GlassSettings) {
        self.send(Order::Settings(settings));
    }

    pub fn pause(&self, paused: bool) {
        self.send(Order::Pause(paused));
    }

    pub fn kill(&self) {
        self.send(Order::Kill);
    }

    pub fn revive(&self) {
        self.send(Order::Revive);
    }

    pub fn allow(&self, exe: String) {
        self.send(Order::Allow(exe));
    }

    /// Every window gets its own values back and every DLL leaves; waits
    /// for that, a little.
    pub fn stop(&self) {
        self.send(Order::Stop);
        let thread = self.thread.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(t) = thread {
            let t0 = Instant::now();
            while !t.is_finished() && t0.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(10));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }

    /// What `nightsky status` says of it.
    pub fn status_json(&self) -> Value {
        self.status.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// For checks: only these processes are glassed (empty: any).
#[cfg(test)]
pub(crate) static ONLY: Mutex<Vec<u32>> = Mutex::new(Vec::new());
/// For checks: the DLL to bring in, instead of the one beside the daemon.
#[cfg(test)]
pub(crate) static DLL_FOR_CHECKS: Mutex<Option<PathBuf>> = Mutex::new(None);
/// For checks: Windhawk is as if it weren't there.
#[cfg(test)]
pub(crate) static WINDHAWK_UNSEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn may_glass(pid: u32) -> bool {
    #[cfg(test)]
    {
        let only = ONLY.lock().unwrap_or_else(|p| p.into_inner());
        if !only.is_empty() && !only.contains(&pid) {
            return false;
        }
    }
    pid != 0 && pid != std::process::id()
}

fn windhawk_now() -> bool {
    #[cfg(test)]
    if WINDHAWK_UNSEEN.load(Ordering::Acquire) {
        return false;
    }
    nightsky_glass::windhawk_on()
}

/// The DLL beside the daemon: `nightsky-glass.dll` as installed, or a
/// development build's.
fn dll_path() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(p) = DLL_FOR_CHECKS.lock().unwrap_or_else(|p| p.into_inner()).clone() {
        return Some(p);
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [dir.join("nightsky-glass.dll"), dir.join("..").join("shell").join("nightsky_glass_hook.dll"), dir.join("nightsky_glass_hook.dll")].into_iter().find(|p| p.exists())
}

/// Where the apps the crash watch turned off are kept, one program per line.
fn turned_off_file() -> PathBuf {
    #[cfg(test)]
    return std::env::temp_dir().join("nightsky-glass-checks-off.txt");
    #[cfg(not(test))]
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Project Night Sky").join("glass-off.txt")
}

/// One window Project Night Sky holds values on.
struct Win {
    pid: u32,
    kept: Kept,
    /// The rule's key, or None for the default rule.
    rule: Option<String>,
    inside: bool,
}

/// What's known of one app's process.
struct Proc {
    exe: String,
    app_id: Option<String>,
    /// Never touched: Project Night Sky's own, or unreadable.
    never: Option<&'static str>,
    /// A game (read the first time a rule wants it), and why.
    game: Option<Option<String>>,
    inside: Option<Inside>,
    /// Why the inside layer was refused, if it was.
    refused: Option<String>,
    /// When it was first glassed from inside: the crash watch's clock.
    glassed_at: Option<Instant>,
    /// Its process handle and the wait for it to end.
    exit: Option<(HANDLE, HANDLE)>,
}

struct State {
    settings: GlassSettings,
    hwnd: isize,
    windhawk: bool,
    watch: Option<WindhawkWatch>,
    paused: bool,
    killed: bool,
    apps_dark: bool,
    hooks: Vec<HWINEVENTHOOK>,
    windows: HashMap<isize, Win>,
    procs: HashMap<u32, Proc>,
    ledger: Ledger,
    turned_off: BTreeSet<String>,
    /// Programs an anti-cheat came into after the DLL did: not this session.
    late: BTreeSet<String>,
    dll: Option<Result<PathBuf, String>>,
    kill: Option<KillSwitch>,
    /// The kill switch was fired (Glass or a rule off, pause, quit) and
    /// isn't armed again yet.
    fired: bool,
    kill_key: Option<Result<String, String>>,
    mine: u32,
    tell: Tell,
    errors: VecDeque<String>,
    status: Arc<Mutex<Value>>,
    applied: u64,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Runs `f` on the thread's state, unless it's busy (a re-entry).
fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with(|cell| cell.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

static GLASS_HWND: AtomicIsize = AtomicIsize::new(0);

fn run(settings: GlassSettings, tell: Tell, heard: Receiver<Order>, window: Arc<AtomicIsize>, status: Arc<Mutex<Value>>) {
    // SAFETY: our own class and hidden window, on this thread.
    let hwnd = unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = w!("NightSky.Glass");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
        // A hidden top-level window: broadcasts (the theme changing) reach it.
        CreateWindowExW(WINDOW_EX_STYLE(0), class, PCWSTR::null(), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance.into()), None)
    };
    let Ok(hwnd) = hwnd else {
        log::warn("Glass has no window, so it's off");
        return;
    };
    let me = hwnd.0 as isize;
    GLASS_HWND.store(me, Ordering::Release);
    let turned_off = std::fs::read_to_string(turned_off_file()).map(|t| t.lines().map(|l| l.trim().to_ascii_lowercase()).filter(|l| !l.is_empty()).collect()).unwrap_or_default();
    let state = State {
        windhawk: windhawk_now(),
        watch: WindhawkWatch::new(),
        settings,
        hwnd: me,
        paused: false,
        killed: false,
        apps_dark: dwm::apps_dark(),
        hooks: Vec::new(),
        windows: HashMap::new(),
        procs: HashMap::new(),
        ledger: Ledger::default(),
        turned_off,
        late: BTreeSet::new(),
        dll: None,
        kill: KillSwitch::new().map_err(|e| log::warn(&e)).ok(),
        fired: false,
        kill_key: None,
        mine: facts::my_integrity(),
        tell,
        errors: VecDeque::new(),
        status,
        applied: 0,
    };
    if let Some(k) = &state.kill {
        // A DLL from a Project Night Sky that ended badly left before it, on its process going.
        k.reset();
    }
    STATE.with(|cell| *cell.borrow_mut() = Some(state));
    window.store(me, Ordering::Release);
    with_state(|s| {
        s.drain(&heard);
        s.sync();
    });
    'outer: loop {
        let watch = with_state(|s| s.watch.as_ref().map(WindhawkWatch::event)).flatten();
        let handles: Vec<HANDLE> = watch.into_iter().collect();
        // SAFETY: waits on our own handles and this thread's messages.
        let r = unsafe { MsgWaitForMultipleObjectsEx(if handles.is_empty() { None } else { Some(&handles) }, INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if r.0 == WAIT_OBJECT_0.0 && !handles.is_empty() {
            with_state(|s| s.windhawk_changed());
        }
        let mut msg = MSG::default();
        // SAFETY: this thread's own message queue.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                break 'outer;
            }
            if msg.message == WM_ORDER && msg.hwnd == hwnd {
                let Some(stop) = with_state(|s| s.drain(&heard)) else {
                    // Busy: looked at again in a moment, nothing lost.
                    // SAFETY: a post to our own window.
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_ORDER, WPARAM(0), LPARAM(0)) };
                    continue;
                };
                if stop {
                    with_state(State::stop);
                    // SAFETY: our own window.
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                        PostQuitMessage(0);
                    }
                }
                continue;
            }
            // SAFETY: plain dispatch.
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    GLASS_HWND.store(0, Ordering::Release);
    STATE.with(|cell| cell.borrow_mut().take());
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_EXITED => {
            with_state(|s| s.exited(w.0 as u32));
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED => {
            // Light and dark come as the colour set changing.
            // SAFETY: lParam of WM_SETTINGCHANGE is a 0-ended string or null.
            let colours = msg != WM_SETTINGCHANGE || (l.0 != 0 && unsafe { PCWSTR(l.0 as *const u16).to_string() }.is_ok_and(|s| s == "ImmersiveColorSet"));
            if colours {
                // SAFETY: a one-shot timer on our own window.
                unsafe { SetTimer(Some(hwnd), TIMER_THEME, THEME_SETTLE_MS, None) };
            }
            // SAFETY: passes it on.
            unsafe { DefWindowProcW(hwnd, msg, w, l) }
        }
        WM_TIMER if w.0 == TIMER_THEME => {
            // SAFETY: our own timer.
            let _ = unsafe { KillTimer(Some(hwnd), TIMER_THEME) };
            with_state(State::theme_changed);
            LRESULT(0)
        }
        WM_HOTKEY if w.0 as i32 == KILL_KEY_ID => {
            with_state(|s| s.kill_switch(true));
            LRESULT(0)
        }
        // SAFETY: passes it on.
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != 0 || child != 0 || hwnd.0.is_null() {
        return;
    }
    let h = hwnd.0 as isize;
    with_state(|s| match event {
        EVENT_OBJECT_DESTROY => s.forget(h),
        _ => {
            s.consider(h);
            s.publish();
        }
    });
}

unsafe extern "system" fn on_exit(context: *mut std::ffi::c_void, _: bool) {
    let hwnd = GLASS_HWND.load(Ordering::Acquire);
    if hwnd != 0 {
        // SAFETY: a post to our own thread's window.
        let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_EXITED, WPARAM(context as usize), LPARAM(0)) };
    }
}

impl State {
    /// Whether Glass puts anything on windows now.
    fn active(&self) -> bool {
        self.settings.on && !self.windhawk
    }

    /// Whether any app's rule asks for the inside layer.
    fn inside_wanted(&self) -> bool {
        self.active() && self.settings.apps.values().any(|r| r.inside == Some(true) && r.on != Some(false))
    }

    /// Why the inside layer can't come in now, if it can't.
    fn inside_held(&self) -> Option<&'static str> {
        if self.killed {
            Some("the kill switch")
        } else if self.paused {
            Some("Project Night Sky is paused")
        } else if self.kill.is_none() {
            Some("no kill switch")
        } else {
            None
        }
    }

    /// Reads what was sent; true when asked to stop.
    fn drain(&mut self, heard: &Receiver<Order>) -> bool {
        let mut changed = false;
        while let Ok(order) = heard.try_recv() {
            match order {
                Order::Settings(s) => {
                    if s != self.settings {
                        self.settings = s;
                        changed = true;
                    }
                }
                Order::Pause(p) => {
                    if p != self.paused {
                        self.paused = p;
                        if p {
                            self.all_leave();
                        } else if !self.killed {
                            self.arm();
                        }
                        changed = true;
                    }
                }
                Order::Kill => self.kill_switch(false),
                Order::Revive => {
                    if self.killed {
                        self.killed = false;
                        log::info("Glass: the inside layer is back on");
                        if !self.paused {
                            self.arm();
                        }
                        changed = true;
                    }
                }
                Order::Allow(exe) => {
                    let exe = exe.to_ascii_lowercase();
                    self.ledger.forget(&exe);
                    self.late.remove(&exe);
                    if self.turned_off.remove(&exe) {
                        self.save_turned_off();
                    }
                    for p in self.procs.values_mut().filter(|p| p.exe.eq_ignore_ascii_case(&exe)) {
                        p.refused = None;
                    }
                    changed = true;
                }
                Order::Stop => return true,
            }
        }
        if changed {
            self.sync();
        }
        false
    }

    /// Hooks, keys and every window, as the settings now say.
    fn sync(&mut self) {
        let active = self.active();
        if active && self.hooks.is_empty() {
            self.hook();
        } else if !active && !self.hooks.is_empty() {
            self.unhook();
        }
        self.sync_kill_key();
        if active {
            self.sweep();
        } else {
            self.all_leave();
            self.restore_all();
        }
        self.publish();
    }

    fn hook(&mut self) {
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        // SAFETY: out-of-context hooks, delivered on this thread's message loop.
        unsafe {
            for (lo, hi) in [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_OBJECT_DESTROY, EVENT_OBJECT_SHOW), (EVENT_OBJECT_UNCLOAKED, EVENT_OBJECT_UNCLOAKED)] {
                let h = SetWinEventHook(lo, hi, None, Some(on_event), 0, 0, flags);
                if !h.is_invalid() {
                    self.hooks.push(h);
                }
            }
        }
        log::info(format!("Glass on: {} rule(s), the default rule {}", self.settings.apps.len(), if self.settings.default.on == Some(true) { "on" } else { "off" }));
    }

    fn unhook(&mut self) {
        for h in self.hooks.drain(..) {
            // SAFETY: our own hooks.
            let _ = unsafe { UnhookWinEvent(h) };
        }
        log::info("Glass off: every window has its own look back");
    }

    /// The kill switch's keys, taken while an app's rule asks for the inside layer.
    fn sync_kill_key(&mut self) {
        let want = self.inside_wanted().then(|| self.settings.kill_key.trim().to_ascii_lowercase()).filter(|k| !k.is_empty());
        let now = self.kill_key.as_ref().and_then(|k| k.as_ref().ok()).cloned();
        if want == now && (want.is_some() || self.kill_key.is_none()) {
            return;
        }
        if now.is_some() {
            hotkeys::unregister(self.hwnd, KILL_KEY_ID);
        }
        self.kill_key = want.map(|keys| match Hotkey::parse(&keys) {
            Some(k) if k.register(self.hwnd, KILL_KEY_ID, false) => Ok(keys),
            Some(_) => Err(format!("{keys} is taken by something else")),
            None => Err(format!("{keys} isn't a key")),
        });
    }

    /// Every top-level window, looked at.
    fn sweep(&mut self) {
        for h in window::top_level() {
            self.consider(h);
        }
        // Held windows that aren't top-level now are put back.
        let gone: Vec<isize> = self.windows.keys().copied().filter(|h| !window::exists(*h)).collect();
        for h in gone {
            self.forget(h);
        }
    }

    fn note(&mut self, error: String) {
        log::warn(format!("Glass: {error}"));
        self.errors.push_back(error);
        while self.errors.len() > 8 {
            self.errors.pop_front();
        }
    }

    /// Looks at a window: glass it as its rule says, keep it glassed, or
    /// give it its own look back.
    fn consider(&mut self, hwnd: isize) {
        if !self.active() {
            return;
        }
        if let Err(why) = window::eligible(hwnd) {
            // Gone full screen (or hidden): its own look back while it is.
            if self.windows.contains_key(&hwnd) && why != "gone" {
                self.restore(hwnd);
            }
            return;
        }
        let pid = window::pid_of(hwnd);
        if !may_glass(pid) {
            return;
        }
        let proc_ = self.procs.entry(pid).or_insert_with(|| {
            let exe = facts::exe_of(pid).unwrap_or_default();
            let name = exe.rsplit('\\').next().unwrap_or("").to_ascii_lowercase();
            let never = if exe.is_empty() {
                Some("its program can't be read")
            } else if deny::NIGHTSKY_NAMES.contains(&name.as_str()) {
                Some("Project Night Sky's own")
            } else {
                None
            };
            Proc { exe, app_id: nightsky_win::focus::app_id_of_window(hwnd), never, game: None, inside: None, refused: None, glassed_at: None, exit: None }
        });
        if proc_.never.is_some() {
            return;
        }
        let decision = rule::decide(&self.settings, &AppOf { path: &proc_.exe, app_id: proc_.app_id.as_deref() });
        let Decision::Glass(wanted) = decision else {
            if self.windows.contains_key(&hwnd) {
                self.restore(hwnd);
            }
            return;
        };
        if proc_.game.is_none() {
            proc_.game = Some(deny::game(&facts::facts(pid)));
        }
        if proc_.game.as_ref().is_some_and(Option::is_some) {
            if self.windows.contains_key(&hwnd) {
                self.restore(hwnd);
            }
            return;
        }
        for u in &wanted.unknown {
            let text = format!("not a value Glass knows, left as the app has it: {u}");
            if !self.errors.contains(&text) {
                self.note(text);
            }
        }
        let held = self.inside_held();
        let inside = wanted.inside && held.is_none() && self.dll_ready() && self.bring_inside(pid, hwnd);
        if !wanted.inside || held.is_some() {
            self.let_inside_go(pid, hwnd);
        }
        let look = wanted.look;
        let target = Target {
            backdrop: look.backdrop.dwm(),
            dark: look.dark.wanted(self.apps_dark),
            corners: look.corners.dwm(),
            border: look.border,
            title: look.title,
            // The inside layer's clear backgrounds show glass only with the frame in the whole window.
            extend: look.extend || inside,
        };
        let win = self.windows.entry(hwnd).or_insert_with(|| Win { pid, kept: Kept::default(), rule: None, inside: false });
        win.rule = wanted.rule.clone();
        win.inside = inside;
        let changes = win.kept.step(dwm::read(hwnd), target);
        if !changes.is_empty() {
            self.applied += 1;
        }
        for (c, e) in dwm::apply(hwnd, &changes) {
            self.note(format!("{c:?} on {hwnd:#x} failed: {e}"));
        }
    }

    /// One window's own look back.
    fn restore(&mut self, hwnd: isize) {
        if let Some(mut w) = self.windows.remove(&hwnd) {
            let changes = w.kept.restore(dwm::read(hwnd));
            let _ = dwm::apply(hwnd, &changes);
            self.update_roots(w.pid);
        }
    }

    fn restore_all(&mut self) {
        let all: Vec<isize> = self.windows.keys().copied().collect();
        for h in all {
            self.restore(h);
        }
    }

    /// A window went.
    fn forget(&mut self, hwnd: isize) {
        if let Some(w) = self.windows.remove(&hwnd) {
            self.update_roots(w.pid);
            if !self.windows.values().any(|x| x.pid == w.pid) {
                // Kept while its DLL or the crash watch still needs it.
                if self.procs.get(&w.pid).is_some_and(|p| p.inside.is_none() && p.exit.is_none()) {
                    self.procs.remove(&w.pid);
                }
            }
            self.publish();
        }
    }

    /// The theme changed: dark follows Windows, and apps that reset their
    /// own values then get them again.
    fn theme_changed(&mut self) {
        self.apps_dark = dwm::apps_dark();
        if self.active() {
            let held: Vec<isize> = self.windows.keys().copied().collect();
            for h in held {
                self.consider(h);
            }
        }
        self.publish();
    }

    fn windhawk_changed(&mut self) {
        let Some(watch) = &self.watch else { return };
        if !watch.changed() {
            return;
        }
        let now = windhawk_now();
        if now != self.windhawk {
            self.windhawk = now;
            log::info(format!("Glass: Windhawk's {} is {}", nightsky_glass::WINDHAWK_MOD, if now { "on, so Glass stands back" } else { "off" }));
            self.sync();
        }
    }

    // ---- The inside layer ------------------------------------------------

    fn dll_ready(&mut self) -> bool {
        if self.dll.is_none() {
            self.dll = Some(match dll_path() {
                Some(p) => inject::prepare(&p, inject::PINNED),
                None => Err("nightsky-glass.dll isn't beside Project Night Sky".into()),
            });
            if let Some(Err(e)) = &self.dll {
                let e = e.clone();
                self.note(e);
            }
        }
        matches!(self.dll, Some(Ok(_)))
    }

    /// The DLL in this window's app, with this window among its glassed
    /// ones. True when its hooks are in.
    fn bring_inside(&mut self, pid: u32, hwnd: isize) -> bool {
        // Fired when Glass or a rule last went off: armed again, or the DLL
        // would leave as it came. (Called only while nothing holds it.)
        if self.fired && self.inside_held().is_none() {
            if let Some(k) = &self.kill {
                k.reset();
            }
            self.fired = false;
        }
        let mut roots: Vec<isize> = self.windows.iter().filter(|(_, w)| w.pid == pid && w.inside).map(|(h, _)| *h).collect();
        if !roots.contains(&hwnd) {
            roots.push(hwnd);
        }
        roots.truncate(nightsky_glass::shared::ROOTS);
        let Some(p) = self.procs.get_mut(&pid) else { return false };
        if let Some(inside) = &p.inside {
            if !inside.gone() {
                inside.set_roots(&roots);
                return inside.hooked();
            }
            // It left: by an anti-cheat, never again this session; stayed
            // loaded, never again in this process.
            let late = inside.s().left.load(Ordering::SeqCst) == LEFT_ANTI_CHEAT;
            let stayed = inside.state() == ST_STAYED;
            let module = inside.s().late_module();
            p.inside = None;
            if late {
                let exe = p.exe.to_ascii_lowercase();
                self.late.insert(exe);
                p.refused = Some(format!("an anti-cheat ({module}) loaded after Project Night Sky's DLL, so it left"));
                let text = p.refused.clone().unwrap_or_default();
                self.note(text);
                return false;
            }
            if stayed {
                p.refused = Some("Project Night Sky's DLL couldn't leave cleanly and stays with its hooks out".into());
                return false;
            }
        }
        if p.refused.is_some() {
            return false;
        }
        let exe_low = p.exe.to_ascii_lowercase();
        let verdict = deny::inside_verdict(&facts::facts(pid), self.mine, self.turned_off.contains(&exe_low) || self.late.contains(&exe_low));
        if let Err(why) = verdict {
            log::info(format!("Glass: not inside {}: {why}", p.exe));
            p.refused = Some(why);
            return false;
        }
        let Some(Ok(dll)) = &self.dll else { return false };
        match inject::attach(hwnd, dll, R_ALL, &roots) {
            Ok(inside) => {
                log::info(format!("Glass: inside {} in {:.0} ms", p.exe, inside.attach_ms));
                p.glassed_at.get_or_insert_with(Instant::now);
                if p.exit.is_none() {
                    p.exit = watch_exit(pid);
                }
                p.inside = Some(inside);
                true
            }
            Err(e) => {
                let text = format!("not inside {}: {e}", p.exe);
                p.refused = Some(e);
                self.note(text);
                false
            }
        }
    }

    /// This window no longer wants the inside layer; with none left in its
    /// app, the DLL leaves.
    fn let_inside_go(&mut self, pid: u32, hwnd: isize) {
        if let Some(w) = self.windows.get_mut(&hwnd) {
            w.inside = false;
        }
        self.update_roots(pid);
    }

    /// The DLL's glassed windows, as held now; none, and it leaves.
    fn update_roots(&mut self, pid: u32) {
        let roots: Vec<isize> = self.windows.iter().filter(|(_, w)| w.pid == pid && w.inside).map(|(h, _)| *h).collect();
        let Some(p) = self.procs.get_mut(&pid) else { return };
        let Some(inside) = &p.inside else { return };
        if roots.is_empty() {
            inside.want(WANT_UNLOAD);
            inside.wait(LEAVE_WAIT, |s| s != nightsky_glass::shared::ST_HOOKED && s != nightsky_glass::shared::ST_OFF);
            p.inside = None;
        } else {
            inside.set_roots(&roots);
        }
    }

    /// Every DLL leaves, and their windows lose the inside layer's frame.
    fn all_leave(&mut self) {
        if let Some(k) = &self.kill {
            k.fire();
            self.fired = true;
        }
        let t0 = Instant::now();
        while t0.elapsed() < LEAVE_WAIT && self.procs.values().any(|p| p.inside.as_ref().is_some_and(|i| !i.gone())) {
            std::thread::sleep(Duration::from_millis(5));
        }
        for p in self.procs.values_mut() {
            p.inside = None;
        }
        for w in self.windows.values_mut() {
            w.inside = false;
        }
        if self.active() {
            let held: Vec<isize> = self.windows.keys().copied().collect();
            for h in held {
                self.consider(h);
            }
        }
    }

    /// The kill switch armed again, before a DLL comes back in.
    fn arm(&mut self) {
        if let Some(k) = &self.kill {
            k.reset();
        }
        self.fired = false;
        for p in self.procs.values_mut() {
            if p.refused.as_deref().is_some_and(|r| r.starts_with("no attach")) {
                p.refused = None;
            }
        }
    }

    /// The kill switch: every DLL leaves, and stays out until you turn the
    /// inside layer back on.
    fn kill_switch(&mut self, from_keys: bool) {
        let had = self.procs.values().filter(|p| p.inside.is_some()).count();
        self.killed = true;
        self.all_leave();
        log::info(format!("Glass: the kill switch{} took the DLL out of {had} app(s)", if from_keys { " (its keys)" } else { "" }));
        if from_keys {
            (self.tell)("window", "Glass: inside layer off", "Project Night Sky's DLL left every app · turn it back on in Settings › Windows › Glass");
        }
        self.publish();
    }

    /// A glassed app's process ended: the crash watch.
    fn exited(&mut self, pid: u32) {
        let Some(mut p) = self.procs.remove(&pid) else { return };
        let mut code = 0u32;
        if let Some((process, wait)) = p.exit.take() {
            // SAFETY: our own wait and handle; the wait already fired once.
            unsafe {
                let _ = UnregisterWait(wait);
                let _ = GetExitCodeProcess(process, &mut code);
                let _ = CloseHandle(process);
            }
        }
        p.inside = None;
        self.windows.retain(|_, w| w.pid != pid);
        let Some(at) = p.glassed_at else { return };
        match self.ledger.note_exit(&p.exe, code, at, Instant::now()) {
            Exit::Fine => {}
            Exit::Counted => self.note(format!("{} crashed ({code:#010x}) soon after being glassed from inside", p.exe)),
            Exit::TurnedOff => {
                let exe = p.exe.to_ascii_lowercase();
                self.note(format!("{} crashed twice soon after being glassed from inside: its inside layer is off", p.exe));
                self.turned_off.insert(exe);
                self.save_turned_off();
                let name = p.exe.rsplit('\\').next().unwrap_or(&p.exe).to_string();
                (self.tell)("warning", &format!("Glass turned off inside {name}"), "It crashed twice soon after being glassed · its outside glass stays");
            }
        }
        self.publish();
    }

    fn save_turned_off(&self) {
        let file = turned_off_file();
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text: String = self.turned_off.iter().map(|e| format!("{e}\n")).collect();
        if let Err(e) = std::fs::write(&file, text) {
            log::warn(format!("Glass: {} can't be written: {e}", file.display()));
        }
    }

    /// Project Night Sky quits: every DLL leaves and every window gets its own look back.
    fn stop(&mut self) {
        if let Some(k) = &self.kill {
            k.fire();
        }
        self.restore_all();
        self.unhook();
        if matches!(self.kill_key, Some(Ok(_))) {
            hotkeys::unregister(self.hwnd, KILL_KEY_ID);
        }
        for p in self.procs.values_mut() {
            if let Some((process, wait)) = p.exit.take() {
                // SAFETY: our own wait and handle.
                unsafe {
                    let _ = UnregisterWait(wait);
                    let _ = CloseHandle(process);
                }
            }
            p.inside = None;
        }
    }

    fn publish(&self) {
        let mut apps: Vec<Value> = Vec::new();
        let mut by_pid: HashMap<u32, Vec<&Win>> = HashMap::new();
        for w in self.windows.values() {
            by_pid.entry(w.pid).or_default().push(w);
        }
        for (pid, wins) in &by_pid {
            let p = self.procs.get(pid);
            let name = p.map(|p| p.exe.rsplit('\\').next().unwrap_or("").to_string()).unwrap_or_default();
            let inside = p.and_then(|p| {
                p.inside.as_ref().map(|i| json!({ "state": inject::state_name(i.state()), "attach_ms": (i.attach_ms * 10.0).round() / 10.0, "recipes": {
                    "text": i.s().recipe_text.load(Ordering::Relaxed), "theme": i.s().recipe_theme.load(Ordering::Relaxed), "fill": i.s().recipe_fill.load(Ordering::Relaxed),
                    "dark": i.s().recipe_dark.load(Ordering::Relaxed), "keep": i.s().recipe_keep.load(Ordering::Relaxed) }, "panics": i.s().panics.load(Ordering::Relaxed) }))
                    .or_else(|| p.refused.as_ref().map(|r| json!({ "state": "refused", "why": r })))
            });
            let mut guessed: Vec<&str> = wins.iter().flat_map(|w| w.kept.guessed()).collect();
            guessed.sort_unstable();
            guessed.dedup();
            apps.push(json!({
                "app": name,
                "pid": pid,
                "rule": wins[0].rule.clone().unwrap_or_else(|| "default".into()),
                "windows": wins.len(),
                "inside": inside,
                // Given back as the app's default when Glass goes, not read back.
                "restored_as_default": guessed,
            }));
        }
        apps.sort_by(|a, b| a["app"].as_str().cmp(&b["app"].as_str()));
        let held_by: Vec<String> = if self.windhawk { vec![format!("Windhawk {}", nightsky_glass::WINDHAWK_MOD)] } else { Vec::new() };
        let dll = match &self.dll {
            None => Value::Null,
            Some(Ok(p)) => json!({ "loaded_from": p.display().to_string(), "pinned": inject::PINNED.is_some() }),
            Some(Err(e)) => json!({ "error": e }),
        };
        let v = json!({
            "on": self.settings.on,
            "active": self.active(),
            "held_by": held_by,
            "windows": self.windows.len(),
            "applied": self.applied,
            "apps": apps,
            "inside": {
                "wanted": self.inside_wanted(),
                "held": self.inside_held(),
                "dll": dll,
                "kill_key": match &self.kill_key { Some(Ok(k)) => json!({ "keys": k }), Some(Err(e)) => json!({ "error": e }), None => Value::Null },
                "turned_off": self.turned_off.iter().collect::<Vec<_>>(),
            },
            "errors": self.errors.iter().collect::<Vec<_>>(),
        });
        *self.status.lock().unwrap_or_else(|p| p.into_inner()) = v;
    }
}

/// Waits for a process to end, then tells the Glass thread.
fn watch_exit(pid: u32) -> Option<(HANDLE, HANDLE)> {
    // SAFETY: a synchronize-and-query handle, waited on by the thread pool once.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut wait = HANDLE::default();
        if RegisterWaitForSingleObject(&mut wait, process, Some(on_exit), Some(pid as usize as *const _), INFINITE, WT_EXECUTEONLYONCE).is_err() {
            let _ = CloseHandle(process);
            return None;
        }
        Some((process, wait))
    }
}
