//! Start taken from Windows at the shell: the daemon's side of
//! `nightsky-shell.dll` (`crates/nightsky-shell`), which it loads into
//! explorer.
//!
//! Windows opens its Start on a hotkey twinui registers in explorer, not on
//! the key itself. With the DLL attached, that hotkey and Ctrl+Esc's are
//! gone from explorer, and the press arrives in the shell as `SC_TASKLIST`,
//! which the DLL tells Project Night Sky's window as [`crate::alt_tab::START_MESSAGE`]
//! with [`FROM_SHELL`]. Nothing depends on the window in front, an
//! administrator's included, or on a keyboard hook being in time.
//!
//! Win+S and Win+number work the same way: explorer's own hotkeys for them
//! are taken from it, and this thread registers them for Project Night Sky instead.
//! So does Win+N, SystemTray's in explorer, which opens Project Night Sky's clock
//! panel ([`PANEL_MESSAGE`]) in place of Windows' notification centre.
//!
//! All of it runs on a thread of its own, which attaches when asked, keeps
//! the DLL's mode in step (passing to Windows while a game is busy, Project Night Sky
//! is paused or its message loop is stuck), notices explorer going, and
//! lets go of everything when asked, or when Project Night Sky quits. If Project Night Sky ends
//! any other way, the DLL lets go by itself. Any failure leaves the
//! keyboard hook to do what it did before: [`live`] says which is in use.

#[path = "../../nightsky-shell/src/shared.rs"]
mod shared;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use shared::*;
use windows::Win32::Foundation::{CloseHandle, FreeLibrary, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcessId, INFINITE, GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, SetEvent, WaitForSingleObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetMessageTime, GetWindowThreadProcessId, HHOOK, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW, PostThreadMessageW, QS_ALLINPUT, RegisterWindowMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_GETMESSAGE, WM_APP, WM_HOTKEY, WM_QUIT,
};
use windows::core::{HSTRING, PCSTR, PCWSTR, w};

pub use shared::FROM_SHELL;
pub use shared::{WANT_NOTIFY, WANT_NUMBERS, WANT_SEARCH};

/// Win+N, taken from explorer, or Win+A, told to the app's window: `wParam` is
/// [`PANEL_CLOCK`] or [`PANEL_QUICK`], `lParam` the press's time.
pub const PANEL_MESSAGE: u32 = WM_APP + 32;
/// The clock's panel: calendar and notifications.
pub const PANEL_CLOCK: usize = 1;
/// Win+A, taken by the keyboard hooks ([`crate::alt_tab::set_quick`]), not
/// here: Project Night Sky's Quick Settings. `lParam` is the key's time.
pub const PANEL_QUICK: usize = 2;
/// Win+W and Win+Shift+W, taken by the same hooks
/// ([`crate::alt_tab::set_wall`]): the switcher, held on Win as Alt+Tab is
/// on Alt, on the next wallpaper and the one before; then Win coming up,
/// which chooses, and Esc, which doesn't. `lParam` is the key's time.
pub const WALL_NEXT: usize = 3;
pub const WALL_PREVIOUS: usize = 4;
pub const WALL_LET_GO: usize = 5;
pub const WALL_CANCEL: usize = 6;
/// Win+V, taken by the hook ([`crate::alt_tab::set_clips`]) when asked to:
/// Project Night Sky's clipboard panel. `lParam` is the key's time.
pub const PANEL_CLIPS: usize = 7;

/// The DLL's file next to the daemon.
pub const DLL_NAME: &str = "nightsky-shell.dll";
/// Wakes the thread to look again.
const WAKE: u32 = WM_APP + 1;
/// How often it looks while something is on its way: explorer starting, a
/// change it hasn't taken yet, the app stuck (ms). At rest it's woken by what
/// it waits for: a change asked for, explorer ending, the app going quiet.
const LOOK_MS: u32 = 250;
/// How often it looks for a new explorer after one that couldn't be attached
/// to, should its taskbar's coming never be heard (ms).
const REST_MS: u32 = 5000;
/// How long the DLL gets to attach, to put a change in place, and to let go.
const ATTACH_WAIT: Duration = Duration::from_secs(3);
const CHANGE_WAIT: Duration = Duration::from_millis(2500);
/// The ids Project Night Sky's own hotkeys take: this plus the known one's place.
const OWN_ID: i32 = 0xC500;

/// What the app asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Wanted {
    on: bool,
    target: isize,
    dll: PathBuf,
    log: PathBuf,
    /// A game is busy, or Project Night Sky is paused: Windows' Start.
    pass: bool,
    /// [`WANT_SEARCH`], [`WANT_NUMBERS`] and [`WANT_NOTIFY`], as well as Start.
    groups: u32,
    /// Bumped by [`taskbar_created`]: a new explorer is worth a new try.
    tries: u32,
}

static WANTED: std::sync::LazyLock<Mutex<Wanted>> = std::sync::LazyLock::new(|| Mutex::new(Wanted::default()));
static THREAD: Mutex<Option<(u32, std::thread::JoinHandle<()>)>> = Mutex::new(None);
static LIVE: AtomicBool = AtomicBool::new(false);
/// The groups Project Night Sky's own hotkeys are registered for now.
static OWN: AtomicU32 = AtomicU32::new(0);
static STATUS: Mutex<Status> = Mutex::new(Status::new());
/// When explorer last sent `SC_TASKLIST` (Windows' ticks; 0: not seen).
static LAST_TASKLIST: AtomicU64 = AtomicU64::new(0);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The shell path is live: Start (and the groups in [`own`]) come through
/// explorer, and the keyboard hook needn't do them.
pub fn live() -> bool {
    LIVE.load(Ordering::Acquire)
}

/// The path changed: the keyboard hook reads it on each key, `nightsky-keys`
/// from the app window's properties, put right here.
fn set_live(live: bool) {
    if LIVE.swap(live, Ordering::AcqRel) != live {
        crate::alt_tab::publish();
    }
}

/// The groups ([`WANT_SEARCH`], [`WANT_NUMBERS`], [`WANT_NOTIFY`]) whose
/// hotkeys Project Night Sky holds now, explorer's taken from it.
pub fn own() -> u32 {
    OWN.load(Ordering::Acquire)
}

/// Takes Start at the shell (`on`), telling `target` with `START_MESSAGE`,
/// or lets go. `dll` is `nightsky-shell.dll`; the DLL writes its lines to `log`.
pub fn set(on: bool, target: isize, dll: &Path, log: &Path) {
    change(|w| {
        w.on = on;
        w.target = target;
        w.dll = dll.to_path_buf();
        w.log = log.to_path_buf();
    });
}

/// Start goes to Windows for now (a game is busy, Project Night Sky is paused), or
/// back to Project Night Sky.
pub fn set_pass(pass: bool) {
    change(|w| w.pass = pass);
}

/// Whether Win+S, Win+number and Win+N are taken too, as well as Start.
pub fn set_groups(groups: u32) {
    change(|w| w.groups = groups & (WANT_SEARCH | WANT_NUMBERS | WANT_NOTIFY));
}

/// Explorer made a new taskbar: attach to it, after a failure too.
pub fn taskbar_created() {
    change(|w| w.tries = w.tries.wrapping_add(1));
}

fn change(f: impl FnOnce(&mut Wanted)) {
    let start = {
        let mut wanted = lock(&WANTED);
        let was = wanted.clone();
        f(&mut wanted);
        if *wanted == was {
            return;
        }
        wanted.on
    };
    let mut thread = lock(&THREAD);
    match thread.as_ref() {
        Some((tid, _)) => {
            // SAFETY: a message to our own thread.
            let _ = unsafe { PostThreadMessageW(*tid, WAKE, WPARAM(0), LPARAM(0)) };
        }
        None if start => {
            let (ready, started) = std::sync::mpsc::channel();
            if let Ok(handle) = std::thread::Builder::new().name("nightsky-shell".into()).spawn(move || run(&ready)) {
                if let Ok(tid) = started.recv_timeout(Duration::from_secs(2)) {
                    *thread = Some((tid, handle));
                }
            }
        }
        None => {}
    }
}

/// Lets go of explorer and ends the thread; back within a few seconds at
/// most. For Project Night Sky quitting.
pub fn stop() {
    change(|w| w.on = false);
    let Some((tid, handle)) = lock(&THREAD).take() else { return };
    // SAFETY: a message to our own thread, which lets go before it ends.
    let _ = unsafe { PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)) };
    let _ = handle.join();
}

/// What the shell path is doing, for `nightsky status`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub attached: bool,
    /// The DLL's own state.
    pub state: &'static str,
    pub mode: &'static str,
    pub explorer_pid: u32,
    /// When explorer last sent `SC_TASKLIST`, ms ago; and how many were
    /// seen, told to Project Night Sky, and let through to Windows (Project Night Sky stuck).
    pub last_tasklist_ms: Option<u64>,
    pub tasklist: (u32, u32, u32),
    pub removed: Vec<String>,
    pub refused: Vec<String>,
    /// Looked for and not registered in explorer: a build that moved them.
    pub missing: Vec<String>,
    /// Not registered in explorer, with their keys free: a new explorer lost
    /// them in a race with Project Night Sky's own, so they were made for it (and
    /// taken, so they go back to it on detach).
    pub remade: Vec<String>,
    pub restore_failed: Vec<String>,
    /// Project Night Sky's own hotkeys in their place.
    pub own: Vec<String>,
    pub own_failed: Vec<String>,
    /// Why it isn't attached, or what went wrong last.
    pub error: Option<String>,
}

impl Status {
    const fn new() -> Self {
        Self {
            attached: false,
            state: "off",
            mode: "",
            explorer_pid: 0,
            last_tasklist_ms: None,
            tasklist: (0, 0, 0),
            removed: Vec::new(),
            refused: Vec::new(),
            missing: Vec::new(),
            remade: Vec::new(),
            restore_failed: Vec::new(),
            own: Vec::new(),
            own_failed: Vec::new(),
            error: None,
        }
    }
}

/// The counts are as of the thread's last look, at most a few seconds ago.
pub fn status() -> Status {
    let mut status = lock(&STATUS).clone();
    let last = LAST_TASKLIST.load(Ordering::Acquire);
    // SAFETY: no arguments.
    status.last_tasklist_ms = (last != 0).then(|| unsafe { GetTickCount64() }.saturating_sub(last));
    status
}

/// One attach: the shared view, its handles, explorer's process, and the
/// DLL as the daemon loaded it.
struct Attached {
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    mapping: HANDLE,
    wake: HANDLE,
    explorer: HANDLE,
    explorer_pid: u32,
    module: windows::Win32::Foundation::HMODULE,
    /// What the DLL was last asked for.
    want: u32,
    mode: u32,
    /// Groups whose hotkeys Project Night Sky couldn't register: left to explorer.
    blocked: u32,
}

impl Attached {
    fn shared(&self) -> &Shared {
        // SAFETY: mapped until `close`, which consumes this.
        unsafe { &*(self.view.Value as *const Shared) }
    }

    fn explorer_gone(&self) -> bool {
        // SAFETY: a handle this owns.
        unsafe { WaitForSingleObject(self.explorer, 0) == WAIT_OBJECT_0 }
    }

    /// Asks for `want` in `mode`, and waits until the DLL has it in place.
    fn ask(&mut self, want: u32, mode: u32) -> bool {
        self.want = want;
        self.mode = mode;
        let s = self.shared();
        s.want.store(want, Ordering::SeqCst);
        s.mode.store(mode, Ordering::SeqCst);
        let generation = s.generation.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        // SAFETY: our own event.
        let _ = unsafe { SetEvent(self.wake) };
        wait_for(CHANGE_WAIT, || s.done.load(Ordering::SeqCst) == generation || s.state.load(Ordering::SeqCst) != ST_ATTACHED)
    }

    fn close(self) {
        // SAFETY: handles and the view this owns; the DLL has its own.
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            for h in [self.mapping, self.wake, self.explorer] {
                let _ = CloseHandle(h);
            }
            let _ = FreeLibrary(self.module);
        }
    }
}

fn wait_for(limit: Duration, done: impl Fn() -> bool) -> bool {
    let since = Instant::now();
    while !done() {
        if since.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

/// How long the thread can wait before it looks, unless something wakes it:
/// `None` for as long as it takes. `settled`: what's wanted is in place.
/// `quiet_in`: how long until the app counts as stuck, unless its message
/// loop runs again before that (0: it's stuck).
fn wait_ms(on: bool, attached: bool, gave_up: bool, settled: bool, quiet_in: u32) -> Option<u32> {
    match (on, attached) {
        (false, _) => None,
        (true, false) => Some(if gave_up { REST_MS } else { LOOK_MS }),
        (true, true) if !settled || quiet_in == 0 => Some(LOOK_MS),
        (true, true) => Some(quiet_in),
    }
}

/// The thread: looks again whenever woken, when explorer ends, and as
/// [`wait_ms`] says.
fn run(ready: &std::sync::mpsc::Sender<u32>) {
    // SAFETY: no arguments.
    let _ = ready.send(unsafe { GetCurrentThreadId() });
    let mut now: Option<Attached> = None;
    // Explorer's pid a try failed for, and the try it was: not tried again
    // until a new taskbar.
    let mut failed: Option<(u32, u32)> = None;
    let mut error: Option<String> = None;
    let mut msg = MSG::default();
    'on: loop {
        let on = lock(&WANTED).on;
        let wait = wait_ms(on, now.is_some(), failed.is_some(), now.as_ref().is_none_or(settled), crate::alt_tab::app_quiet_in());
        let explorer = now.as_ref().map(|a| a.explorer);
        // SAFETY: explorer's handle is `now`'s, which nothing closes here.
        unsafe { MsgWaitForMultipleObjectsEx(explorer.as_ref().map(std::slice::from_ref), wait.unwrap_or(INFINITE), QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        // SAFETY: this thread's own queue; thread messages and hotkeys only.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            match msg.message {
                WM_QUIT => break 'on,
                WM_HOTKEY => hotkey(msg.wParam.0 as i32),
                _ => {}
            }
        }
        step(&mut now, &mut failed, &mut error);
    }
    if let Some(attached) = now.take() {
        let _ = let_go(attached, &mut error);
    }
    publish(None, error);
}

/// What's wanted now is in place: nothing for the next look to finish.
fn settled(attached: &Attached) -> bool {
    let s = attached.shared();
    let (want, mode, own_wanted) = aims(attached, &lock(&WANTED));
    (want, mode) == (attached.want, attached.mode) && own() == own_wanted && s.done.load(Ordering::SeqCst) == s.generation.load(Ordering::SeqCst)
}

/// Puts in place what's wanted now.
fn step(now: &mut Option<Attached>, failed: &mut Option<(u32, u32)>, error: &mut Option<String>) {
    let wanted = lock(&WANTED).clone();
    // Explorer went (it's restarting, or crashed): the DLL went with it.
    if let Some(attached) = now.take_if(|a| a.explorer_gone() || a.shared().state.load(Ordering::SeqCst) != ST_ATTACHED) {
        let state = attached.shared().state.load(Ordering::SeqCst);
        *error = Some(if attached.explorer_gone() { "explorer ended".to_string() } else { format!("the DLL left ({})", state_name(state)) });
        unregister_own();
        attached.close();
        set_live(false);
    }
    if !wanted.on {
        if let Some(attached) = now.take() {
            let _ = let_go(attached, error);
        }
        *failed = None;
    } else if now.is_none() {
        let explorer = explorer_tray();
        let retry = match (explorer, *failed) {
            (Some((_, _, pid)), Some((was, tries))) => pid != was || tries != wanted.tries,
            (Some(_), None) => true,
            (None, _) => false,
        };
        if let (Some((_, tid, pid)), true) = (explorer, retry) {
            match attach(&wanted, tid, pid) {
                Ok(attached) => {
                    *now = Some(attached);
                    *failed = None;
                    *error = None;
                    set_live(true);
                }
                Err(e) => {
                    *failed = Some((pid, wanted.tries));
                    *error = Some(e);
                }
            }
        } else if explorer.is_none() {
            *error = Some("explorer isn't running".into());
        }
    }
    if let Some(attached) = now.as_mut() {
        keep_in_step(attached, &wanted, error);
    }
    publish(now.as_ref(), error.clone());
}

/// What the DLL should be asked for, in which mode, and the groups whose
/// hotkeys should be Project Night Sky's own.
fn aims(attached: &Attached, wanted: &Wanted) -> (u32, u32, u32) {
    let take = !wanted.pass && !crate::alt_tab::app_stalled();
    let groups = wanted.groups & !attached.blocked;
    (WANT_START | groups, if take { MODE_TAKE } else { MODE_PASS }, if take { groups } else { 0 })
}

/// The DLL's mode and groups, and Project Night Sky's own hotkeys, as wanted: own
/// hotkeys go before explorer gets its back, and come after it lost them.
fn keep_in_step(attached: &mut Attached, wanted: &Wanted, error: &mut Option<String>) {
    let (want, mode, own_wanted) = aims(attached, wanted);
    if (want, mode) != (attached.want, attached.mode) {
        unregister_own();
        if !attached.ask(want, mode) {
            *error = Some("explorer didn't answer a change in time".into());
        }
    }
    if own() != own_wanted && attached.shared().done.load(Ordering::SeqCst) == attached.shared().generation.load(Ordering::SeqCst) {
        unregister_own();
        register_own(own_wanted);
        let missing = own_wanted & !own();
        if missing != 0 {
            // Something else holds one of them: the whole group goes back to
            // explorer at the next look, and the rest are registered after.
            attached.blocked |= missing;
            unregister_own();
            *error = Some(format!("Project Night Sky's own hotkeys couldn't all be registered ({}): left to explorer", lock(&STATUS).own_failed.join(", ")));
        }
    }
}

/// Asks the DLL to let go, and waits for it.
fn let_go(attached: Attached, error: &mut Option<String>) -> bool {
    unregister_own();
    set_live(false);
    let s = attached.shared();
    s.want.fetch_or(WANT_DETACH, Ordering::SeqCst);
    s.generation.fetch_add(1, Ordering::SeqCst);
    // SAFETY: our own event.
    let _ = unsafe { SetEvent(attached.wake) };
    let gone = wait_for(ATTACH_WAIT, || matches!(s.state.load(Ordering::SeqCst), ST_DETACHED | ST_LEAKED | ST_FAILED)) || attached.explorer_gone();
    if !gone {
        *error = Some("explorer didn't let go in time".into());
    }
    attached.close();
    gone
}

/// Loads the DLL into explorer through its taskbar thread `tid`, and waits
/// for it to attach.
fn attach(wanted: &Wanted, tid: u32, pid: u32) -> Result<Attached, String> {
    let copy = versioned_copy(&wanted.dll)?;
    // The DLL only ever adds a few lines an attach: started afresh past this.
    if std::fs::metadata(&wanted.log).is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = std::fs::remove_file(&wanted.log);
    }
    // SAFETY: plain kernel and window calls; each result is checked, and
    // what's opened is closed on every way out.
    unsafe {
        let me = GetCurrentProcessId();
        let explorer = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(|e| format!("explorer can't be watched: {e}"))?;
        let close = |handles: &[HANDLE]| {
            for h in handles {
                let _ = CloseHandle(*h);
            }
        };
        let mapping = match CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, size_of::<Shared>() as u32, &HSTRING::from(mapping_name(me))) {
            Ok(m) if GetLastError().0 == 183 => {
                // The last attach's DLL is still letting go.
                close(&[m, explorer]);
                return Err("the last attach is still letting go".into());
            }
            Ok(m) => m,
            Err(e) => {
                close(&[explorer]);
                return Err(format!("no shared memory: {e}"));
            }
        };
        let view = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, size_of::<Shared>());
        if view.Value.is_null() {
            close(&[mapping, explorer]);
            return Err("no shared memory view".into());
        }
        let wake = match CreateEventW(None, false, false, &HSTRING::from(wake_name(me))) {
            Ok(e) => e,
            Err(e) => {
                let _ = UnmapViewOfFile(view);
                close(&[mapping, explorer]);
                return Err(format!("no wake event: {e}"));
            }
        };
        // A new mapping is all zeros: only what's set here needs setting.
        let raw = view.Value as *mut Shared;
        (*raw).magic = MAGIC;
        (*raw).layout = LAYOUT;
        (*raw).daemon_pid = me;
        (*raw).target = wanted.target as u64;
        let log: Vec<u16> = wanted.log.as_os_str().encode_wide_lossy();
        for (i, c) in log.iter().take(259).enumerate() {
            (*raw).log_path[i] = *c;
        }
        let module = match LoadLibraryW(&HSTRING::from(copy.as_os_str())) {
            Ok(m) => m,
            Err(e) => {
                let _ = UnmapViewOfFile(view);
                close(&[mapping, wake, explorer]);
                return Err(format!("{} won't load: {e}", copy.display()));
            }
        };
        let mut attached = Attached { view, mapping, wake, explorer, explorer_pid: pid, module, want: 0, mode: 0, blocked: 0 };
        let s = attached.shared();
        s.want.store(WANT_START, Ordering::SeqCst);
        s.mode.store(MODE_PASS, Ordering::SeqCst);
        s.generation.store(1, Ordering::SeqCst);
        attached.want = WANT_START;
        attached.mode = MODE_PASS;
        let Some(proc) = GetProcAddress(module, PCSTR(c"nightsky_shell_hook".as_ptr().cast())) else {
            attached.close();
            return Err("the DLL has no hook".into());
        };
        let proc = std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(i32, WPARAM, LPARAM) -> windows::Win32::Foundation::LRESULT>(proc);
        let hook: HHOOK = match SetWindowsHookExW(WH_GETMESSAGE, Some(proc), Some(module.into()), tid) {
            Ok(h) => h,
            Err(e) => {
                attached.close();
                return Err(format!("explorer can't be hooked: {e}"));
            }
        };
        let message = RegisterWindowMessageW(&HSTRING::from(ATTACH_MESSAGE));
        let _ = PostThreadMessageW(tid, message, WPARAM(me as usize), LPARAM(MAGIC as isize));
        let s = attached.shared();
        wait_for(ATTACH_WAIT, || !matches!(s.state.load(Ordering::SeqCst), ST_NONE | ST_ATTACHING));
        // Pinned in explorer by now, or never coming: either way the hook goes.
        let _ = UnhookWindowsHookEx(hook);
        let state = s.state.load(Ordering::SeqCst);
        if state == ST_ATTACHED {
            return Ok(attached);
        }
        let why = match state {
            ST_NONE | ST_ATTACHING => "explorer didn't load it in time".to_string(),
            _ => format!("{} ({})", error_name(s.error.load(Ordering::SeqCst)), s.error_code.load(Ordering::SeqCst)),
        };
        // Should it come late, it lets go at once.
        s.want.fetch_or(WANT_DETACH, Ordering::SeqCst);
        let _ = SetEvent(attached.wake);
        attached.close();
        Err(why)
    }
}

trait EncodeWide {
    fn encode_wide_lossy(&self) -> Vec<u16>;
}
impl EncodeWide for std::ffi::OsStr {
    fn encode_wide_lossy(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().collect()
    }
}

/// Explorer's own taskbar (Project Night Sky has a `Shell_TrayWnd` too): its window,
/// thread and process.
pub fn explorer_tray() -> Option<(isize, u32, u32)> {
    let mut after: Option<HWND> = None;
    loop {
        // SAFETY: plain window queries.
        let hwnd = unsafe { FindWindowExW(None, after, w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()?;
        let mut pid = 0;
        // SAFETY: as above.
        let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if exe_of(pid).is_some_and(|exe| exe.eq_ignore_ascii_case("explorer.exe")) {
            return Some((hwnd.0 as isize, tid, pid));
        }
        after = Some(hwnd);
    }
}

fn exe_of(pid: u32) -> Option<String> {
    // SAFETY: opens the process for its name and closes it.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = [0u16; 512];
        let mut len = path.len() as u32;
        let named = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR(path.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        named.ok()?;
        let path = String::from_utf16_lossy(&path[..len as usize]);
        path.rsplit('\\').next().map(str::to_string)
    }
}

/// The DLL explorer loads is a copy named for its contents, in `shell`
/// beside it: explorer keeps it open, and an update replaces the original
/// freely. Copies no longer loaded anywhere are deleted.
fn versioned_copy(dll: &Path) -> Result<PathBuf, String> {
    let bytes = std::fs::read(dll).map_err(|e| format!("{} can't be read: {e}", dll.display()))?;
    let dir = dll.parent().unwrap_or(Path::new(".")).join("shell");
    let copy = dir.join(copy_name(&bytes));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{} can't be made: {e}", dir.display()))?;
    let same = std::fs::read(&copy).is_ok_and(|was| was == bytes);
    if !same {
        std::fs::write(&copy, &bytes).map_err(|e| format!("{} can't be written: {e}", copy.display()))?;
    }
    clean_copies(&dir, &copy);
    Ok(copy)
}

/// `nightsky-shell-<FNV-1a of the bytes>.dll`.
fn copy_name(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3));
    format!("nightsky-shell-{hash:016x}.dll")
}

/// Deletes the copies in `dir` other than `keep`: one still loaded in
/// explorer can't be, and stays until a later look.
pub fn clean_copies(dir: &Path, keep: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p != keep && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("nightsky-shell-") && n.ends_with(".dll")))
        .filter(|p| std::fs::remove_file(p).is_ok())
        .count()
}

// ---------------------------------------------------------------- Project Night Sky's own hotkeys

/// The known hotkeys in `groups`, as this thread registers them for Project Night Sky:
/// all but twinui's, which come to the shell as `SC_TASKLIST` instead.
fn own_list(groups: u32) -> impl Iterator<Item = (usize, Known)> {
    KNOWN.iter().copied().enumerate().filter(move |(_, k)| k.by != BY_SHELL && k.group & groups != 0)
}

fn register_own(groups: u32) {
    let mut held = 0;
    let mut failed = Vec::new();
    for (i, k) in own_list(groups) {
        // SAFETY: a thread hotkey of this thread.
        match unsafe { RegisterHotKey(None, OWN_ID + i as i32, HOT_KEY_MODIFIERS(k.mods | MOD_NOREPEAT), k.vk) } {
            Ok(()) => held |= k.group,
            Err(_) => failed.push(combo(i)),
        }
    }
    OWN.store(if failed.is_empty() { held } else { held & !failed_groups(&failed) }, Ordering::Release);
    lock(&STATUS).own_failed = failed;
}

fn failed_groups(failed: &[String]) -> u32 {
    KNOWN.iter().enumerate().filter(|(i, _)| failed.contains(&combo(*i))).fold(0, |g, (_, k)| g | k.group)
}

fn unregister_own() {
    for (i, _) in own_list(GROUPS) {
        // SAFETY: a thread hotkey of this thread; one not registered only fails.
        let _ = unsafe { UnregisterHotKey(None, OWN_ID + i as i32) };
    }
    OWN.store(0, Ordering::Release);
}

/// One of Project Night Sky's own hotkeys was pressed: told to the app's window as
/// the keyboard hook would.
fn hotkey(id: i32) {
    let Some(k) = usize::try_from(id - OWN_ID).ok().and_then(|i| KNOWN.get(i)) else { return };
    let target = HWND(lock(&WANTED).target as *mut _);
    // SAFETY: no arguments.
    let time = unsafe { GetMessageTime() } as u32;
    let (message, what) = told(k);
    // SAFETY: posts to the app's window; a gone one only fails.
    let _ = unsafe { PostMessageW(Some(target), message, WPARAM(what), LPARAM(time as isize)) };
}

/// What the app's window is told for a press of `k`: the message, and its
/// `wParam`.
fn told(k: &Known) -> (u32, usize) {
    match k.group {
        WANT_SEARCH => (crate::alt_tab::START_MESSAGE, crate::alt_tab::SEARCH | crate::alt_tab::OPEN_ONLY | FROM_SHELL),
        WANT_NOTIFY => (PANEL_MESSAGE, PANEL_CLOCK),
        _ => {
            let place = if k.vk == 0x30 { 10 } else { (k.vk - 0x30) as usize };
            (crate::alt_tab::SWITCH_MESSAGE, crate::alt_tab::DOCK_NUMBER | place | if k.mods & 4 != 0 { crate::alt_tab::DOCK_NEW } else { 0 })
        }
    }
}

// ---------------------------------------------------------------- status

fn publish(now: Option<&Attached>, error: Option<String>) {
    let mut guard = lock(&STATUS);
    let status = &mut *guard;
    let own_failed = std::mem::take(&mut status.own_failed);
    *status = Status { error, own_failed, ..Status::new() };
    status.own = own_list(own()).map(|(i, _)| combo(i)).collect();
    LAST_TASKLIST.store(0, Ordering::Release);
    let Some(a) = now else { return };
    let s = a.shared();
    status.attached = s.state.load(Ordering::SeqCst) == ST_ATTACHED;
    status.state = state_name(s.state.load(Ordering::SeqCst));
    status.mode = if s.mode.load(Ordering::SeqCst) == MODE_TAKE { "take" } else { "pass" };
    status.explorer_pid = a.explorer_pid;
    LAST_TASKLIST.store(s.last_tasklist.load(Ordering::SeqCst), Ordering::Release);
    status.tasklist = (s.tasklist_seen.load(Ordering::SeqCst), s.tasklist_taken.load(Ordering::SeqCst), s.tasklist_stale.load(Ordering::SeqCst));
    for (i, note) in s.notes.iter().enumerate() {
        let flags = note.flags.load(Ordering::SeqCst);
        let named = || format!("{} ({})", combo(i), note.id.load(Ordering::SeqCst));
        for (flag, list) in [(NOTE_REMOVED, &mut status.removed), (NOTE_REFUSED, &mut status.refused), (NOTE_MISSING, &mut status.missing), (NOTE_REMADE, &mut status.remade), (NOTE_RESTORE_FAILED, &mut status.restore_failed)] {
            if flags & flag != 0 {
                list.push(named());
            }
        }
    }
}

#[cfg(test)]
#[path = "shell_start_live.rs"]
mod live;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_tells_start_as_the_hook_does_with_a_flag_of_its_own() {
        use crate::alt_tab::*;
        assert_eq!(shared::START_MESSAGE, START_MESSAGE);
        for flag in [FROM_HELPER, DOCK_NUMBER, DOCK_NEW, OPEN_ONLY, SEARCH] {
            assert_eq!(FROM_SHELL & flag, 0);
        }
        assert_eq!(shared::PUMPING, "NightSky-pump");
    }

    #[test]
    fn it_waits_for_what_it_needs_and_looks_often_only_while_something_is_on_its_way() {
        // Off: nothing to look for.
        assert_eq!(wait_ms(false, false, false, true, 1500), None);
        // Explorer is starting; one that couldn't be attached to isn't hurried.
        assert_eq!(wait_ms(true, false, false, true, 1500), Some(LOOK_MS));
        assert_eq!(wait_ms(true, false, true, true, 1500), Some(REST_MS));
        // In place: it sleeps until the app would count as stuck.
        assert_eq!(wait_ms(true, true, false, true, 1501), Some(1501));
        // The app is stuck (its keys are Windows' until it's back), or a
        // change isn't in place yet.
        assert_eq!(wait_ms(true, true, false, true, 0), Some(LOOK_MS));
        assert_eq!(wait_ms(true, true, false, false, 1501), Some(LOOK_MS));
    }

    #[test]
    fn a_copy_is_named_for_its_contents() {
        assert_eq!(copy_name(b"one"), copy_name(b"one"));
        assert_ne!(copy_name(b"one"), copy_name(b"two"));
        assert!(copy_name(b"").starts_with("nightsky-shell-") && copy_name(b"").ends_with(".dll"));
    }

    #[test]
    fn an_update_replaces_the_dll_and_old_copies_go() {
        let dir = std::env::temp_dir().join(format!("nightsky-shell-copies-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dll = dir.join(DLL_NAME);
        std::fs::write(&dll, b"first").unwrap();
        let first = versioned_copy(&dll).unwrap();
        assert_eq!(versioned_copy(&dll).unwrap(), first, "the same DLL, the same copy");
        // The installer writes a new DLL over the original, which nothing holds.
        std::fs::write(&dll, b"second").unwrap();
        let second = versioned_copy(&dll).unwrap();
        assert_ne!(second, first);
        assert_eq!(clean_copies(&dir.join("shell"), &second), 0, "the first went as the second was copied");
        assert!(!first.exists() && second.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn own_hotkeys_are_explorers_win_s_numbers_and_win_n() {
        let search: Vec<String> = own_list(WANT_SEARCH).map(|(i, _)| combo(i)).collect();
        assert_eq!(search, ["Win+S"]);
        assert_eq!(own_list(WANT_NUMBERS).count(), 20);
        let notify: Vec<String> = own_list(WANT_NOTIFY).map(|(i, _)| combo(i)).collect();
        assert_eq!(notify, ["Win+N"]);
        assert_eq!(own_list(WANT_START).count(), 0, "Start is never a hotkey of Project Night Sky's");
        assert_eq!(own_list(GROUPS).count(), 22);
    }

    #[test]
    fn each_own_hotkey_tells_the_app_what_it_is() {
        use crate::alt_tab::*;
        assert_eq!(told(&KNOWN[2]), (START_MESSAGE, SEARCH | OPEN_ONLY | FROM_SHELL));
        assert_eq!(told(&KNOWN[3]), (SWITCH_MESSAGE, DOCK_NUMBER | 1));
        assert_eq!(told(&KNOWN[12]), (SWITCH_MESSAGE, DOCK_NUMBER | 10));
        assert_eq!(told(&KNOWN[13]), (SWITCH_MESSAGE, DOCK_NUMBER | 1 | DOCK_NEW));
        assert_eq!(told(&KNOWN[23]), (PANEL_MESSAGE, PANEL_CLOCK));
        // Its own message on the app's window, apart from the hook's.
        assert!(![START_MESSAGE, LATE_MESSAGE, SWITCH_MESSAGE].contains(&PANEL_MESSAGE));
    }

    #[test]
    fn groups_asked_for_are_only_the_ones_with_own_hotkeys() {
        set_groups(WANT_START | WANT_SEARCH | WANT_NUMBERS | WANT_NOTIFY | WANT_DETACH);
        assert_eq!(lock(&WANTED).groups, WANT_SEARCH | WANT_NUMBERS | WANT_NOTIFY);
        set_groups(0);
        assert_eq!(lock(&WANTED).groups, 0);
    }
}
