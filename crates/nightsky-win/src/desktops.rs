//! Windows' virtual desktops: the list, which one you're on, and what's open
//! on each, kept up to date, and the things Task View can do with them.
//!
//! Windows' public interface only says which desktop a window is on. Making,
//! closing, renaming, reordering and moving windows between desktops live in
//! the shell's own interface, which the Settings app and Task View use. Its
//! identifiers have changed between Windows versions before, so it's asked for
//! when the service starts (and again after Explorer restarts), and when it
//! doesn't answer the service falls back on Windows' keyboard shortcuts and
//! the registry, and says so in `full`.
//!
//! All of it runs on a thread of its own: these are calls into Explorer, and a
//! busy Explorer must never hold up the dial.

// The shell's interfaces keep Windows' own names, and list every slot whether
// it's called or not, so each call lands where Windows has it.
#![allow(non_snake_case, dead_code)]

use std::ffi::c_void;
use std::sync::{Arc, Mutex, mpsc};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CLSCTX_ALL, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IServiceProvider};
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, KillTimer, MSG, PM_NOREMOVE, PM_REMOVE, PeekMessageW, PostMessageW, PostThreadMessageW, SetTimer, TranslateMessage, WM_TIMER, WM_USER};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, implement};

/// One desktop: its id, its name (empty: Windows calls it "Desktop N"), the
/// apps open on it (by what their icons are found by), and how many windows.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Desktop {
    pub id: GUID,
    pub name: String,
    pub apps: Vec<String>,
    pub windows: usize,
}

impl Desktop {
    /// Its name as Windows shows it.
    pub fn title(&self, index: usize) -> String {
        if self.name.trim().is_empty() { format!("Desktop {}", index + 1) } else { self.name.clone() }
    }
}

/// All the desktops, in order, and the one in front.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Desktops {
    pub list: Vec<Desktop>,
    pub current: usize,
    /// The shell's own interface answers: everything can be done. Without it
    /// only new, close the current one, and switching work.
    pub full: bool,
}

/// Which desktop: by its place (0-based, in Task View's order), as the dial's
/// "go to 3" means it; by its id, as anything that showed you a list means it,
/// so a desktop added or closed meanwhile can't turn it into another one; or
/// the last, where a new one goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    At(usize),
    Id(GUID),
    /// The one [`Ask::New`] made last; none when Windows didn't make it.
    Made,
}

impl Which {
    /// Its place among `ids`, if it's still there.
    pub fn place(self, ids: &[GUID]) -> Option<usize> {
        match self {
            Which::At(i) => (i < ids.len()).then_some(i),
            Which::Id(id) => ids.iter().position(|x| *x == id),
            // Only the shell knows it, by its id: see `Which::known`.
            Which::Made => None,
        }
    }

    /// The same, by its id when it's the one just `made`.
    fn known(self, made: Option<GUID>) -> Self {
        match (self, made) {
            (Which::Made, Some(id)) => Which::Id(id),
            _ => self,
        }
    }
}

/// Where a closed desktop's windows go: the one before it, or after it for the first.
pub fn heir(place: usize) -> usize {
    if place == 0 { 1 } else { place - 1 }
}

/// What can be asked of the desktops.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// A new desktop at the end, named or not; `go` switches to it.
    New { name: Option<String>, go: bool },
    /// Closes one; its windows go to its `heir`.
    Close(Which),
    Rename(Which, String),
    /// Moves a desktop to another place.
    Reorder(Which, usize),
    Go(Which),
    /// Next (1) or previous (-1), not past either end.
    Step(i32),
    /// A window to a desktop; `follow` goes with it.
    MoveWindow { hwnd: isize, to: Which, follow: bool },
    /// A window on every desktop, or back to just one.
    Pin { hwnd: isize, on: bool },
    /// A window on every desktop if it isn't, else back to just this one.
    TogglePin(isize),
    /// Goes to the desktop a window is on, and brings it to the front.
    ShowWindow(isize),
    Wallpaper(Which, String),
    /// Read everything again (windows opened or closed, Explorer restarted).
    Refresh,
}

/// The desktops' own thread, and what it last read.
pub struct Service {
    tx: mpsc::Sender<Ask>,
    thread: u32,
    state: Arc<Mutex<Desktops>>,
    moves: Moves,
}

/// Windows asked to go to another desktop, and whether they went.
type Moves = Arc<Mutex<Vec<(isize, bool)>>>;

impl Service {
    /// Starts the thread. `message` is posted to `hwnd` whenever the desktops change.
    pub fn start(hwnd: isize, message: u32) -> Option<Service> {
        let (tx, rx) = mpsc::channel();
        let (id_tx, id_rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(Desktops::default()));
        let shared = state.clone();
        let moves = Moves::default();
        let said = moves.clone();
        std::thread::Builder::new()
            .name("nightsky-desktops".into())
            .spawn(move || {
                // The thread's message queue first, so a wake-up posted the
                // moment it's known isn't lost.
                let mut msg = MSG::default();
                // SAFETY: a peek on this thread's own (new) queue; this thread's own id.
                let id = unsafe {
                    let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
                    windows::Win32::System::Threading::GetCurrentThreadId()
                };
                let _ = id_tx.send(id);
                run(rx, shared, said, hwnd, message);
            })
            .ok()?;
        let thread = id_rx.recv().ok()?;
        Some(Service { tx, thread, state, moves })
    }

    /// What came of the windows asked to move ([`Ask::MoveWindow`]) since
    /// this was last asked: each, and whether it went.
    pub fn moves(&self) -> Vec<(isize, bool)> {
        std::mem::take(&mut *self.moves.lock().unwrap_or_else(|p| p.into_inner()))
    }

    pub fn ask(&self, ask: Ask) {
        if self.tx.send(ask).is_ok() {
            // SAFETY: wakes our own thread's message loop.
            let _ = unsafe { PostThreadMessageW(self.thread, WM_USER, WPARAM(0), LPARAM(0)) };
        }
    }

    /// Windows opened or closed: what's open on each desktop is read again
    /// once they've settled.
    pub fn stirred(&self) {
        // SAFETY: wakes our own thread's message loop.
        let _ = unsafe { PostThreadMessageW(self.thread, STIRRED, WPARAM(0), LPARAM(0)) };
    }

    /// The desktops as last read.
    pub fn state(&self) -> Desktops {
        self.state.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// How often the thread looks while something's going on: windows opening and
/// closing (one can get its title, or its app, well after it shows), Explorer
/// not answering yet, or its notifications not to be had.
const LOOK_MS: u32 = 2000;
/// How often it looks otherwise, in case something was never heard.
const REST_MS: u32 = 30_000;
/// How long windows get to settle once they've stirred.
const SETTLE_MS: u32 = 300;
/// Looks at the quicker pace after windows stirred.
const AFTER_STIR: u32 = 3;

/// When to look next with nothing telling it to.
#[derive(Debug, Default)]
struct Pace {
    /// Looks left at the quicker pace.
    quick: u32,
}

impl Pace {
    /// Windows stirred, with the next look `left` ms away: how soon to look
    /// instead. One already due sooner stays, so a burst can't put it off.
    fn stirred(&mut self, left: u32) -> u32 {
        self.quick = AFTER_STIR;
        left.min(SETTLE_MS)
    }

    /// A look was taken on time, Explorer saying itself what changes or not
    /// (`told`): how long until the next.
    fn looked(&mut self, told: bool) -> u32 {
        self.quick = self.quick.saturating_sub(1);
        if self.quick > 0 || !told { LOOK_MS } else { REST_MS }
    }
}

/// This thread's one timer, and when it's due.
struct Alarm {
    timer: usize,
    due: std::time::Instant,
}

impl Alarm {
    fn set(ms: u32) -> Self {
        // SAFETY: a timer on this thread, with no window.
        let timer = unsafe { SetTimer(None, 0, ms, None) };
        Self { timer, due: std::time::Instant::now() + std::time::Duration::from_millis(ms.into()) }
    }

    fn left(&self) -> u32 {
        self.due.saturating_duration_since(std::time::Instant::now()).as_millis() as u32
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        // SAFETY: the timer made in `set`.
        let _ = unsafe { KillTimer(None, self.timer) };
    }
}

fn run(rx: mpsc::Receiver<Ask>, state: Arc<Mutex<Desktops>>, moves: Moves, hwnd: isize, message: u32) {
    // SAFETY: COM for this thread, which runs its own message loop below.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let mut shell = Shell::new();
    let tell = move || {
        // SAFETY: posts to the app's window.
        let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), message, WPARAM(0), LPARAM(0)) };
    };
    let publish = |shell: &mut Option<Shell>| {
        let last = state.lock().unwrap_or_else(|p| p.into_inner()).current;
        let read = read(shell, last);
        let mut kept = state.lock().unwrap_or_else(|p| p.into_inner());
        if *kept != read {
            *kept = read;
            drop(kept);
            tell();
        }
    };
    publish(&mut shell);
    let mut pace = Pace { quick: AFTER_STIR };
    let mut alarm = Alarm::set(LOOK_MS);
    // Looks since the shell last failed to answer: it's asked again every look
    // at first (Explorer starting after Project Night Sky at sign-in, or restarting), then
    // less often.
    let mut missing = 0u32;
    let mut msg = MSG::default();
    // SAFETY: the thread's own message loop.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        // The thread's own messages have no window; COM's go to its own window.
        let own = msg.hwnd.is_invalid();
        match msg.message {
            STIRRED if own => alarm = Alarm::set(pace.stirred(alarm.left())),
            // One set before the timer was moved is no look of its own.
            WM_TIMER if own && msg.wParam.0 != alarm.timer => {}
            // Asked something, Windows said something changed (its notifications
            // post CHANGED), or time for a look.
            m if own && (m == WM_USER || m == CHANGED || m == WM_TIMER) => {
                if m == CHANGED {
                    // One switch sends several: let the rest arrive, and take them as one.
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    let mut more = MSG::default();
                    // SAFETY: removes this thread's own queued messages of one kind.
                    while unsafe { PeekMessageW(&mut more, None, CHANGED, CHANGED, PM_REMOVE) }.as_bool() {}
                }
                if m == WM_TIMER && shell.is_none() {
                    missing += 1;
                    if missing < 30 || missing.is_multiple_of(5) {
                        shell = Shell::new();
                    }
                }
                if shell.is_some() {
                    missing = 0;
                }
                // Asks, whatever woke it: one sent before its wake-up is never left waiting.
                let mut current = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
                // Where quick turns have got to, before Windows has said.
                let mut aim: Option<usize> = None;
                let mut went: Vec<(isize, bool)> = Vec::new();
                for ask in rx.try_iter() {
                    if shell.is_none() {
                        shell = Shell::new();
                    }
                    let done = match shell.as_ref() {
                        Some(s) => s.ask(&ask, &mut aim),
                        None => {
                            if let Some(at) = aim {
                                current.current = at;
                            }
                            fallback(&ask, &current, &mut aim)
                        }
                    };
                    // Only a shell that's gone (Explorer restarted) is made afresh;
                    // one that only said no stays.
                    if !done && shell.as_ref().is_some_and(|s| s.read().is_none()) {
                        shell = Shell::new();
                        if let Some(s) = shell.as_ref() {
                            s.ask(&ask, &mut aim);
                        }
                    }
                    if let Ask::MoveWindow { hwnd, .. } = ask {
                        went.push((hwnd, shell.as_ref().is_some_and(|s| s.moved.take())));
                    }
                }
                publish(&mut shell);
                if !went.is_empty() {
                    // Said after what the desktops are now, so both are known at once.
                    moves.lock().unwrap_or_else(|p| p.into_inner()).append(&mut went);
                    tell();
                }
                // Without the shell to say what changes, it's looked for.
                let told = shell.as_ref().is_some_and(|s| s.notify.is_some());
                if m == WM_TIMER || (!told && alarm.left() > LOOK_MS) {
                    alarm = Alarm::set(pace.looked(told));
                }
            }
            _ => {
                // SAFETY: standard dispatch, for COM's own messages.
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

/// Posted to the desktops' thread by Windows' notifications.
const CHANGED: u32 = WM_USER + 1;
/// Posted to it by [`Service::stirred`].
const STIRRED: u32 = WM_USER + 2;

/// Everything, from the shell when it answers, else from the registry
/// (`last`: the one in front as last read, kept when Windows doesn't say).
fn read(shell: &mut Option<Shell>, last: usize) -> Desktops {
    if let Some(s) = shell.as_ref() {
        match s.read() {
            Some(mut d) => {
                s.place_apps(&mut d);
                return d;
            }
            // It went away (Explorer restarted): try once more from scratch.
            None => *shell = Shell::new(),
        }
    }
    if let Some(s) = shell.as_ref() {
        if let Some(mut d) = s.read() {
            s.place_apps(&mut d);
            return d;
        }
    }
    let mut d = from_registry(last);
    place_apps_public(&mut d);
    d
}

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";

fn guid_of(b: &[u8]) -> GUID {
    GUID {
        data1: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        data2: u16::from_le_bytes([b[4], b[5]]),
        data3: u16::from_le_bytes([b[6], b[7]]),
        data4: [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]],
    }
}

/// The desktop list as Windows keeps it, for when the shell doesn't answer.
pub fn from_registry(last: usize) -> Desktops {
    let ids: Vec<GUID> = crate::registry::binary(KEY, "VirtualDesktopIDs").map(|b| b.chunks_exact(16).map(guid_of).collect()).unwrap_or_default();
    let list: Vec<Desktop> = if ids.is_empty() {
        vec![Desktop::default()]
    } else {
        ids.iter().map(|id| Desktop { id: *id, name: crate::registry::text(&format!(r"{KEY}\Desktops\{{{id:?}}}"), "Name").unwrap_or_default(), ..Desktop::default() }).collect()
    };
    // Which one's in front: as this sign-in's Explorer notes it, else the one
    // the window in front is on, else as last read. (With the taskbar, the
    // desktop or a window on every desktop in front, that window says nothing.)
    let current = session_desktop()
        .or_else(front_desktop)
        .and_then(|id| list.iter().position(|d| d.id == id))
        .unwrap_or(last.min(list.len().saturating_sub(1)));
    Desktops { list, current, full: false }
}

/// The desktop in front, as Explorer notes it: for this sign-in on older
/// Windows, beside the list itself on newer (build 26300 keeps it there).
fn session_desktop() -> Option<GUID> {
    let mut session = 0u32;
    // SAFETY: our own process's session, into a local.
    unsafe { windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(std::process::id(), &mut session).ok()? };
    let per_session = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\SessionInfo\{session}\VirtualDesktops");
    [per_session.as_str(), KEY].into_iter().find_map(|key| crate::registry::binary(key, "CurrentVirtualDesktop").filter(|b| b.len() == 16).map(|b| guid_of(&b)))
}

/// What a window's app is known by on a desktop, and its icon found by: a
/// packaged app by its app id, anything else by its program.
pub fn icon_key(hwnd: isize) -> String {
    match crate::focus::app_id_of_window(hwnd).filter(|id| id.contains('!')) {
        Some(id) => format!(r"shell:AppsFolder\{id}"),
        None => crate::focus::path_of_window(hwnd).unwrap_or_default(),
    }
}

/// The desktop a window is on, by Windows' public interface (none for one on
/// every desktop, or one that belongs to none).
pub fn desktop_of(hwnd: isize) -> Option<GUID> {
    // SAFETY: a plain query of a window.
    let id = unsafe { public()?.GetWindowDesktopId(HWND(hwnd as *mut _)).ok()? };
    (id != GUID::zeroed()).then_some(id)
}

/// Whether a window is on the desktop in front (or on every desktop). When
/// Windows can't say, it counts as here.
pub fn on_this_desktop(hwnd: isize) -> bool {
    // SAFETY: a plain query of a window.
    public().and_then(|m| unsafe { m.IsWindowOnCurrentVirtualDesktop(HWND(hwnd as *mut _)).ok() }).is_none_or(|b| b.as_bool())
}

/// The taskbar shows every desktop's windows, as Windows' own setting has it
/// (Settings > System > Multitasking > Desktops). Unset is this desktop only.
pub fn taskbar_shows_all() -> bool {
    crate::registry::dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "VirtualDesktopTaskbarFilter") == Some(0)
}

/// Alt+Tab shows every desktop's windows, as Windows' own setting has it
/// (Settings > System > Multitasking > Desktops). Unset is this desktop only.
pub fn alt_tab_shows_all() -> bool {
    crate::registry::dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "VirtualDesktopAltTabFilter") == Some(0)
}

fn public() -> Option<IVirtualDesktopManager> {
    // SAFETY: Windows' documented desktop manager, on this COM thread.
    unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL).ok() }
}

fn front_desktop() -> Option<GUID> {
    let (hwnd, ..) = crate::focus::foreground()?;
    // SAFETY: a plain query of a window.
    unsafe { public()?.GetWindowDesktopId(HWND(hwnd as *mut _)).ok() }
}

/// The windows that can be on a desktop, as the taskbar lists them, including
/// those hidden because they're on another desktop.
fn desktop_windows() -> Vec<(isize, String)> {
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongW, GetWindowTextLengthW, IsWindowVisible, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW};
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> windows::core::BOOL {
        // SAFETY: `param` points at the list below for the whole enumeration; plain window queries.
        unsafe {
            let list = &mut *(param.0 as *mut Vec<isize>);
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            let listed = ex & WS_EX_APPWINDOW.0 != 0 || (!owned && ex & WS_EX_TOOLWINDOW.0 == 0);
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
            // Cloaked by the shell (2) is on another desktop; anything else cloaked isn't a window you'd see.
            if IsWindowVisible(hwnd).as_bool() && listed && (cloaked == 0 || cloaked == 2) && GetWindowTextLengthW(hwnd) > 0 && !crate::focus::posing(hwnd) {
                list.push(hwnd.0 as isize);
            }
            windows::core::BOOL(1)
        }
    }
    let mut list: Vec<isize> = Vec::new();
    // SAFETY: the callback only touches `list`, which outlives the call.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut list as *mut Vec<isize> as isize));
    }
    list.into_iter()
        // The desktop and the taskbars are the shell's, not windows on a desktop;
        // File Explorer's folders are, though they share its process.
        .filter(|h| !matches!(crate::focus::class(*h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"))
        .map(|h| (h, icon_key(h)))
        .collect()
}

/// Puts each open app on the desktop its windows are on.
fn place_with(d: &mut Desktops, desktop_of: impl Fn(isize) -> Option<GUID>) {
    for (hwnd, icon) in desktop_windows() {
        let Some(id) = desktop_of(hwnd) else { continue };
        let Some(desk) = d.list.iter_mut().find(|x| x.id == id) else { continue };
        desk.windows += 1;
        if !icon.is_empty() && !desk.apps.contains(&icon) {
            desk.apps.push(icon);
        }
    }
}

fn place_apps_public(d: &mut Desktops) {
    let Some(m) = public() else { return };
    // SAFETY: plain queries of windows.
    place_with(d, |h| unsafe { m.GetWindowDesktopId(HWND(h as *mut _)).ok() });
}

/// Without the shell's interface: Windows' own shortcuts, for what they can do
/// (`aim`: where switches have got to, for quick turns).
fn fallback(ask: &Ask, d: &Desktops, aim: &mut Option<usize>) -> bool {
    use crate::input::combo;
    const WIN: u16 = 0x5B;
    const CTRL: u16 = 0x11;
    let ids: Vec<GUID> = d.list.iter().map(|x| x.id).collect();
    let go = |to: usize, aim: &mut Option<usize>| {
        let steps = to as i32 - d.current as i32;
        *aim = Some(to);
        (0..steps.abs()).all(|_| combo(&[WIN, CTRL, if steps > 0 { 0x27 } else { 0x25 }]))
    };
    match *ask {
        Ask::New { .. } => {
            *aim = Some(d.list.len());
            combo(&[WIN, CTRL, 0x44])
        }
        Ask::Close(which) if which.place(&ids) == Some(d.current) => combo(&[WIN, CTRL, 0x73]),
        Ask::Go(which) => which.place(&ids).is_some_and(|to| go(to, aim)),
        Ask::Step(by) => {
            let to = d.current as i32 + by;
            (0..d.list.len() as i32).contains(&to) && go(to as usize, aim)
        }
        Ask::Refresh => true,
        _ => false,
    }
}

// The shell's interfaces, as Windows 11 24H2 and later have them. Every slot is
// listed so each call lands where Windows has it.
#[windows::core::interface("3F07F4BE-B107-441A-AF0F-39D82529072C")]
unsafe trait IVirtualDesktop: windows::core::IUnknown {
        fn IsViewVisible(&self, view: *mut c_void, visible: *mut i32) -> HRESULT;
        fn GetId(&self, id: *mut GUID) -> HRESULT;
        fn GetName(&self, name: *mut HSTRING) -> HRESULT;
        fn GetWallpaper(&self, path: *mut HSTRING) -> HRESULT;
        fn IsRemote(&self, remote: *mut i32) -> HRESULT;
    }

#[windows::core::interface("53F5CA0B-158F-4124-900C-057158060B27")]
unsafe trait IVirtualDesktopManagerInternal: windows::core::IUnknown {
        fn GetCount(&self, count: *mut i32) -> HRESULT;
        fn MoveViewToDesktop(&self, view: *mut c_void, desktop: *mut c_void) -> HRESULT;
        fn CanViewMoveDesktops(&self, view: *mut c_void, can: *mut i32) -> HRESULT;
        fn GetCurrentDesktop(&self, desktop: *mut Option<IVirtualDesktop>) -> HRESULT;
        fn GetDesktops(&self, desktops: *mut Option<IObjectArray>) -> HRESULT;
        fn GetAdjacentDesktop(&self, from: *mut c_void, direction: i32, desktop: *mut Option<IVirtualDesktop>) -> HRESULT;
        fn SwitchDesktop(&self, desktop: *mut c_void) -> HRESULT;
        fn SwitchDesktopAndMoveForegroundView(&self, desktop: *mut c_void) -> HRESULT;
        fn CreateDesktop(&self, desktop: *mut Option<IVirtualDesktop>) -> HRESULT;
        fn MoveDesktop(&self, desktop: *mut c_void, index: i32) -> HRESULT;
        fn RemoveDesktop(&self, desktop: *mut c_void, fallback: *mut c_void) -> HRESULT;
        fn FindDesktop(&self, id: *const GUID, desktop: *mut Option<IVirtualDesktop>) -> HRESULT;
        fn GetDesktopSwitchIncludeExcludeViews(&self, desktop: *mut c_void, include: *mut *mut c_void, exclude: *mut *mut c_void) -> HRESULT;
        fn SetDesktopName(&self, desktop: *mut c_void, name: *mut c_void) -> HRESULT;
        fn SetDesktopWallpaper(&self, desktop: *mut c_void, path: *mut c_void) -> HRESULT;
        fn UpdateWallpaperPathForAllDesktops(&self, path: *mut c_void) -> HRESULT;
        fn CopyDesktopState(&self, from: *mut c_void, to: *mut c_void) -> HRESULT;
        fn CreateRemoteDesktop(&self, path: *mut c_void, desktop: *mut Option<IVirtualDesktop>) -> HRESULT;
        fn SwitchRemoteDesktop(&self, desktop: *mut c_void, kind: isize) -> HRESULT;
        fn SwitchDesktopWithAnimation(&self, desktop: *mut c_void) -> HRESULT;
        fn GetLastActiveDesktop(&self, desktop: *mut Option<IVirtualDesktop>) -> HRESULT;
        fn WaitForAnimationToComplete(&self) -> HRESULT;
    }

#[windows::core::interface("1841C6D7-4F9D-42C0-AF41-8747538F10E5")]
unsafe trait IApplicationViewCollection: windows::core::IUnknown {
        fn GetViews(&self, views: *mut *mut c_void) -> HRESULT;
        fn GetViewsByZOrder(&self, views: *mut *mut c_void) -> HRESULT;
        fn GetViewsByAppUserModelId(&self, id: PCWSTR, views: *mut *mut c_void) -> HRESULT;
        fn GetViewForHwnd(&self, hwnd: HWND, view: *mut *mut c_void) -> HRESULT;
    }

#[windows::core::interface("4CE81583-1E4C-4632-A621-07A53543148F")]
unsafe trait IVirtualDesktopPinnedApps: windows::core::IUnknown {
        fn IsAppIdPinned(&self, id: PCWSTR, pinned: *mut i32) -> HRESULT;
        fn PinAppID(&self, id: PCWSTR) -> HRESULT;
        fn UnpinAppID(&self, id: PCWSTR) -> HRESULT;
        fn IsViewPinned(&self, view: *mut c_void, pinned: *mut i32) -> HRESULT;
        fn PinView(&self, view: *mut c_void) -> HRESULT;
        fn UnpinView(&self, view: *mut c_void) -> HRESULT;
    }

#[windows::core::interface("B9E5E94D-233E-49AB-AF5C-2B4541C3AADE")]
unsafe trait IVirtualDesktopNotification: windows::core::IUnknown {
        fn VirtualDesktopCreated(&self, desktop: *mut c_void) -> HRESULT;
        fn VirtualDesktopDestroyBegin(&self, desktop: *mut c_void, fallback: *mut c_void) -> HRESULT;
        fn VirtualDesktopDestroyFailed(&self, desktop: *mut c_void, fallback: *mut c_void) -> HRESULT;
        fn VirtualDesktopDestroyed(&self, desktop: *mut c_void, fallback: *mut c_void) -> HRESULT;
        fn VirtualDesktopMoved(&self, desktop: *mut c_void, from: i64, to: i64) -> HRESULT;
        fn VirtualDesktopNameChanged(&self, desktop: *mut c_void, name: *mut c_void) -> HRESULT;
        fn ViewVirtualDesktopChanged(&self, view: *mut c_void) -> HRESULT;
        fn CurrentVirtualDesktopChanged(&self, old: *mut c_void, new: *mut c_void) -> HRESULT;
        fn VirtualDesktopWallpaperChanged(&self, desktop: *mut c_void, path: *mut c_void) -> HRESULT;
        fn VirtualDesktopSwitched(&self, desktop: *mut c_void) -> HRESULT;
        fn RemoteVirtualDesktopConnected(&self, desktop: *mut c_void) -> HRESULT;
    }

#[windows::core::interface("0CD45E71-D927-4F15-8B0A-8FEF525337BF")]
unsafe trait IVirtualDesktopNotificationService: windows::core::IUnknown {
        fn Register(&self, notification: *mut c_void, cookie: *mut u32) -> HRESULT;
        fn Unregister(&self, cookie: u32) -> HRESULT;
    }

const IMMERSIVE_SHELL: GUID = GUID::from_u128(0xC2F03A33_21F5_47FA_B4BB_156362A2F239);
const MANAGER_SERVICE: GUID = GUID::from_u128(0xC5E0CDCA_7B6E_41B2_9FC4_D93975CC467B);
const PINNED_SERVICE: GUID = GUID::from_u128(0xB5A399E7_1C87_46B8_88E9_FC5747B171BD);
const NOTIFICATION_SERVICE: GUID = GUID::from_u128(0xA501FDEC_4A09_464C_AE4E_1B9C21B84918);

/// Windows' notifications, which only say that something changed; the thread
/// reads it all again.
#[implement(IVirtualDesktopNotification)]
struct Notify {
    thread: u32,
}

impl Notify {
    fn changed(&self) -> HRESULT {
        // SAFETY: wakes the desktops' thread.
        let _ = unsafe { PostThreadMessageW(self.thread, CHANGED, WPARAM(0), LPARAM(0)) };
        HRESULT(0)
    }
}

impl IVirtualDesktopNotification_Impl for Notify_Impl {
    unsafe fn VirtualDesktopCreated(&self, _: *mut c_void) -> HRESULT {
        self.changed()
    }
    unsafe fn VirtualDesktopDestroyBegin(&self, _: *mut c_void, _: *mut c_void) -> HRESULT {
        HRESULT(0)
    }
    unsafe fn VirtualDesktopDestroyFailed(&self, _: *mut c_void, _: *mut c_void) -> HRESULT {
        self.changed()
    }
    unsafe fn VirtualDesktopDestroyed(&self, _: *mut c_void, _: *mut c_void) -> HRESULT {
        self.changed()
    }
    unsafe fn VirtualDesktopMoved(&self, _: *mut c_void, _: i64, _: i64) -> HRESULT {
        self.changed()
    }
    unsafe fn VirtualDesktopNameChanged(&self, _: *mut c_void, _: *mut c_void) -> HRESULT {
        self.changed()
    }
    unsafe fn ViewVirtualDesktopChanged(&self, _: *mut c_void) -> HRESULT {
        self.changed()
    }
    unsafe fn CurrentVirtualDesktopChanged(&self, _: *mut c_void, _: *mut c_void) -> HRESULT {
        self.changed()
    }
    unsafe fn VirtualDesktopWallpaperChanged(&self, _: *mut c_void, _: *mut c_void) -> HRESULT {
        HRESULT(0)
    }
    unsafe fn VirtualDesktopSwitched(&self, _: *mut c_void) -> HRESULT {
        self.changed()
    }
    unsafe fn RemoteVirtualDesktopConnected(&self, _: *mut c_void) -> HRESULT {
        HRESULT(0)
    }
}

/// An HSTRING as the raw handle these interfaces take, borrowed.
fn raw(text: &HSTRING) -> *mut c_void {
    // SAFETY: an HSTRING is one handle; this copies it without taking it.
    unsafe { std::mem::transmute_copy::<HSTRING, *mut c_void>(text) }
}

/// The shell's interfaces, while Explorer is up.
struct Shell {
    manager: IVirtualDesktopManagerInternal,
    views: IApplicationViewCollection,
    pinned: Option<IVirtualDesktopPinnedApps>,
    public: Option<IVirtualDesktopManager>,
    /// Kept alive while registered, and the registration.
    notify: Option<(IVirtualDesktopNotificationService, IVirtualDesktopNotification, u32)>,
    /// The last window asked to move went.
    moved: std::cell::Cell<bool>,
    /// The desktop made last.
    made: std::cell::Cell<Option<GUID>>,
}

impl Drop for Shell {
    /// Stops Windows calling a listener this no longer needs (one made afresh
    /// has its own), so changes aren't heard twice.
    fn drop(&mut self) {
        if let Some((service, _, cookie)) = self.notify.take() {
            // SAFETY: the registration made in Shell::new, on this apartment.
            let _ = unsafe { service.Unregister(cookie) };
        }
    }
}

impl Shell {
    fn new() -> Option<Shell> {
        // SAFETY: COM calls on this thread's apartment.
        unsafe {
            let provider: IServiceProvider = CoCreateInstance(&IMMERSIVE_SHELL, None, CLSCTX_LOCAL_SERVER).ok()?;
            let manager: IVirtualDesktopManagerInternal = provider.QueryService(&MANAGER_SERVICE).ok()?;
            // Make sure it is the interface it says: one call it must answer.
            let mut count = 0;
            manager.GetCount(&mut count).ok().ok()?;
            let views: IApplicationViewCollection = provider.QueryService(&IApplicationViewCollection::IID).ok()?;
            let pinned = provider.QueryService(&PINNED_SERVICE).ok();
            let thread = windows::Win32::System::Threading::GetCurrentThreadId();
            let notify = provider.QueryService::<IVirtualDesktopNotificationService>(&NOTIFICATION_SERVICE).ok().and_then(|service| {
                let listener: IVirtualDesktopNotification = Notify { thread }.into();
                let mut cookie = 0;
                service.Register(listener.as_raw(), &mut cookie).ok().ok()?;
                Some((service, listener, cookie))
            });
            Some(Shell { manager, views, pinned, public: public(), notify, moved: std::cell::Cell::new(false), made: std::cell::Cell::new(None) })
        }
    }

    fn desktops(&self) -> Option<Vec<IVirtualDesktop>> {
        // SAFETY: calls on live interfaces of this apartment.
        unsafe {
            let mut array = None;
            self.manager.GetDesktops(&mut array).ok().ok()?;
            let array = array?;
            let n = array.GetCount().ok()?;
            (0..n).map(|i| array.GetAt::<IVirtualDesktop>(i).ok()).collect()
        }
    }

    fn read(&self) -> Option<Desktops> {
        let desks = self.desktops()?;
        // SAFETY: calls on live interfaces of this apartment.
        unsafe {
            let mut current = None;
            self.manager.GetCurrentDesktop(&mut current).ok().ok()?;
            let mut current_id = GUID::zeroed();
            current?.GetId(&mut current_id).ok().ok()?;
            let mut list = Vec::with_capacity(desks.len());
            for d in &desks {
                let mut id = GUID::zeroed();
                d.GetId(&mut id).ok().ok()?;
                let mut name = HSTRING::new();
                let _ = d.GetName(&mut name);
                list.push(Desktop { id, name: name.to_string(), ..Desktop::default() });
            }
            let current = list.iter().position(|d| d.id == current_id).unwrap_or(0);
            Some(Desktops { list, current, full: true })
        }
    }

    fn place_apps(&self, d: &mut Desktops) {
        let Some(m) = self.public.as_ref() else { return };
        // SAFETY: plain queries of windows.
        place_with(d, |h| unsafe { m.GetWindowDesktopId(HWND(h as *mut _)).ok() });
    }

    /// A window's view, as the shell keeps it.
    fn view(&self, hwnd: isize) -> Option<IUnknown> {
        let mut view = std::ptr::null_mut();
        // SAFETY: a query; the view comes back with a reference we own.
        unsafe {
            self.views.GetViewForHwnd(HWND(hwnd as *mut _), &mut view).ok().ok()?;
            (!view.is_null()).then(|| IUnknown::from_raw(view))
        }
    }

    /// The one in front, as the shell has it now.
    fn current(&self, ids: &[GUID]) -> Option<usize> {
        let mut current = None;
        let mut id = GUID::zeroed();
        // SAFETY: calls on live interfaces of this apartment.
        unsafe {
            self.manager.GetCurrentDesktop(&mut current).ok().ok()?;
            current?.GetId(&mut id).ok().ok()?;
        }
        ids.iter().position(|x| *x == id)
    }

    /// Does what's asked; false if the shell didn't answer. `aim` is where
    /// switches in this batch have got to, so quick turns each count.
    fn ask(&self, ask: &Ask, aim: &mut Option<usize>) -> bool {
        let Some(desks) = self.desktops() else { return false };
        let ids: Vec<GUID> = desks
            .iter()
            .map(|d| {
                let mut id = GUID::zeroed();
                // SAFETY: a call on a live interface of this apartment.
                let _ = unsafe { d.GetId(&mut id) };
                id
            })
            .collect();
        let at = |w: Which| w.place(&ids).and_then(|i| desks.get(i));
        // SAFETY: calls on live interfaces of this apartment.
        unsafe {
            match ask {
                Ask::New { name, go } => {
                    let mut made = None;
                    self.made.set(None);
                    if self.manager.CreateDesktop(&mut made).is_err() {
                        return false;
                    }
                    let Some(made) = made else { return false };
                    let mut id = GUID::zeroed();
                    self.made.set(made.GetId(&mut id).is_ok().then_some(id));
                    if let Some(name) = name.as_ref().filter(|n| !n.trim().is_empty()) {
                        let _ = self.manager.SetDesktopName(made.as_raw(), raw(&HSTRING::from(name.trim())));
                    }
                    if *go {
                        self.switch(&made);
                        *aim = Some(desks.len());
                    }
                    true
                }
                Ask::Close(which) => {
                    if desks.len() < 2 {
                        return true;
                    }
                    let Some(place) = which.place(&ids) else { return true };
                    let (Some(gone), Some(to)) = (desks.get(place), desks.get(heir(place))) else { return true };
                    if *aim == Some(place) {
                        *aim = None;
                    }
                    self.manager.RemoveDesktop(gone.as_raw(), to.as_raw()).is_ok()
                }
                Ask::Rename(which, name) => at(*which).is_none_or(|desk| self.manager.SetDesktopName(desk.as_raw(), raw(&HSTRING::from(name.trim()))).is_ok()),
                Ask::Reorder(which, to) => at(*which).is_none_or(|desk| self.manager.MoveDesktop(desk.as_raw(), (*to).min(desks.len() - 1) as i32).is_ok()),
                Ask::Go(which) => {
                    if let Some(place) = which.place(&ids) {
                        self.switch(&desks[place]);
                        *aim = Some(place);
                    }
                    true
                }
                Ask::Step(by) => {
                    let Some(from) = aim.or_else(|| self.current(&ids)) else { return false };
                    let to = from as i32 + by;
                    if let Some(place) = usize::try_from(to).ok().filter(|t| *t < desks.len()) {
                        self.switch(&desks[place]);
                        *aim = Some(place);
                    }
                    true
                }
                Ask::MoveWindow { hwnd, to, follow } => {
                    self.moved.set(false);
                    let (Some(view), Some(place)) = (self.view(*hwnd), to.known(self.made.get()).place(&ids)) else { return true };
                    let desk = &desks[place];
                    // Some windows never leave their desktop: Windows says so first.
                    let mut can = 1;
                    let stays = self.manager.CanViewMoveDesktops(view.as_raw(), &mut can).is_ok() && can == 0;
                    let moved = !stays && self.manager.MoveViewToDesktop(view.as_raw(), desk.as_raw()).is_ok();
                    self.moved.set(moved);
                    if moved && *follow {
                        self.switch(desk);
                        *aim = Some(place);
                        crate::focus::bring_forward(*hwnd);
                    }
                    true
                }
                Ask::Pin { hwnd, on } => {
                    let (Some(view), Some(pinned)) = (self.view(*hwnd), self.pinned.as_ref()) else { return true };
                    let _ = if *on { pinned.PinView(view.as_raw()) } else { pinned.UnpinView(view.as_raw()) };
                    true
                }
                Ask::TogglePin(hwnd) => {
                    let (Some(view), Some(pinned)) = (self.view(*hwnd), self.pinned.as_ref()) else { return true };
                    let mut on = 0;
                    let _ = pinned.IsViewPinned(view.as_raw(), &mut on);
                    let _ = if on != 0 { pinned.UnpinView(view.as_raw()) } else { pinned.PinView(view.as_raw()) };
                    true
                }
                Ask::ShowWindow(hwnd) => {
                    if let Some(place) = desktop_of(*hwnd).and_then(|id| ids.iter().position(|x| *x == id)) {
                        self.switch(&desks[place]);
                        *aim = Some(place);
                    }
                    crate::focus::bring_forward(*hwnd);
                    true
                }
                Ask::Wallpaper(which, path) => at(*which).is_none_or(|desk| self.manager.SetDesktopWallpaper(desk.as_raw(), raw(&HSTRING::from(path.as_str()))).is_ok()),
                Ask::Refresh => true,
            }
        }
    }

    /// Switches with Windows' own slide, or straight there if it won't.
    fn switch(&self, desk: &IVirtualDesktop) {
        // SAFETY: calls on live interfaces of this apartment.
        unsafe {
            if self.manager.SwitchDesktopWithAnimation(desk.as_raw()).is_err() {
                let _ = self.manager.SwitchDesktop(desk.as_raw());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the dock would see now (run by hand: cargo test -p nightsky-win
    /// windows_everywhere_now -- --ignored --nocapture). Reads only.
    #[test]
    #[ignore]
    fn windows_everywhere_now() {
        // SAFETY: COM for this test thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let all = crate::focus::taskbar_windows_everywhere();
        let away: Vec<_> = all.iter().filter(|(_, here)| !here).map(|(w, _)| (w.path.clone().unwrap_or_default().rsplit(['\\', '/']).next().unwrap_or_default().to_string(), desktop_of(w.hwnd).is_some(), on_this_desktop(w.hwnd))).collect();
        println!("here {} away {} {:?} taskbar shows all: {}", all.len() - away.len(), away.len(), away, taskbar_shows_all());
        println!("plain taskbar list: {}", crate::focus::taskbar_windows().len());
        let mut on: Vec<GUID> = desktop_windows().iter().filter_map(|(h, _)| desktop_of(*h)).collect();
        on.dedup();
        println!("desktops with windows: {} of {}", on.len(), from_registry(0).list.len());
        let service = Service::start(0, 0).expect("service");
        std::thread::sleep(std::time::Duration::from_millis(800));
        let s = service.state();
        println!("the desktop in front, from the registry: {:?}; from the shell: {:?}", session_desktop(), s.list.get(s.current).map(|d| d.id));    }

    #[test]
    fn it_looks_soon_after_windows_stir_and_seldom_at_rest() {
        let mut pace = Pace::default();
        assert_eq!(pace.looked(true), REST_MS);
        // Windows stirred: once they've settled, and a few more times.
        assert_eq!(pace.stirred(REST_MS), SETTLE_MS);
        assert_eq!(pace.stirred(120), 120, "a burst doesn't put the look off");
        let after: Vec<u32> = (0..4).map(|_| pace.looked(true)).collect();
        assert_eq!(after, [LOOK_MS, LOOK_MS, REST_MS, REST_MS]);
        // Explorer not answering, or its notifications not to be had.
        assert_eq!(pace.looked(false), LOOK_MS);
    }

    #[test]
    fn a_desktop_with_no_name_is_called_what_windows_calls_it() {
        assert_eq!(Desktop::default().title(1), "Desktop 2");
        assert_eq!(Desktop { name: "  Work ".into(), ..Desktop::default() }.title(0), "  Work ");
    }

    #[test]
    fn a_desktop_is_found_by_its_id_wherever_it_has_moved() {
        let ids = [GUID::from_u128(1), GUID::from_u128(2), GUID::from_u128(3)];
        assert_eq!(Which::Id(GUID::from_u128(3)).place(&ids), Some(2));
        assert_eq!(Which::Id(GUID::from_u128(9)).place(&ids), None, "closed meanwhile: nothing");
        assert_eq!(Which::At(1).place(&ids), Some(1));
        assert_eq!(Which::At(3).place(&ids), None);
        assert_eq!(Which::Made.known(Some(GUID::from_u128(2))).place(&ids), Some(1));
        assert_eq!(Which::Made.known(None).place(&ids), None, "Windows made none: nowhere, not the last one there was");
        assert_eq!(Which::At(0).known(Some(GUID::from_u128(2))).place(&ids), Some(0));
        assert_eq!((heir(0), heir(2)), (1, 1), "the first's windows go right, the rest left");
    }

    #[test]
    fn ids_in_the_registry_read_as_windows_writes_them() {
        let id = GUID::from_u128(0xDBA83527_D790_4821_9A8A_7926B3A54F0E);
        let mut bytes = Vec::new();
        bytes.extend(id.data1.to_le_bytes());
        bytes.extend(id.data2.to_le_bytes());
        bytes.extend(id.data3.to_le_bytes());
        bytes.extend(id.data4);
        assert_eq!(guid_of(&bytes), id);
    }

    /// Reads the desktops through the shell, and makes, names and closes one of
    /// its own (never switching to it, never touching yours).
    #[test]
    #[ignore = "makes a desktop, renames it and closes it again (doesn't switch)"]
    fn the_shell_reads_makes_names_and_closes_a_desktop() {
        // SAFETY: COM for this test thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let shell = Shell::new().expect("the shell's desktop interface on this build");
        let before = shell.read().unwrap();
        println!("{} desktops, on {}", before.list.len(), before.current + 1);
        let mut aim = None;
        assert!(shell.ask(&Ask::New { name: Some("Project Night Sky test".into()), go: false }, &mut aim));
        let made = shell.read().unwrap();
        assert_eq!(made.list.len(), before.list.len() + 1);
        assert_eq!(made.current, before.current, "it didn't switch");
        let last = made.list.len() - 1;
        assert_eq!(made.list[last].name, "Project Night Sky test");
        let made_id = made.list[last].id;
        assert!(shell.ask(&Ask::Rename(Which::Id(made_id), "Project Night Sky test 2".into()), &mut aim));
        assert_eq!(shell.read().unwrap().list[last].name, "Project Night Sky test 2");
        assert!(shell.ask(&Ask::Close(Which::Id(made_id)), &mut aim));
        let after = shell.read().unwrap();
        assert_eq!(after.list.iter().map(|d| d.id).collect::<Vec<_>>(), before.list.iter().map(|d| d.id).collect::<Vec<_>>());
        let mut with_apps = after.clone();
        shell.place_apps(&mut with_apps);
        println!("apps per desktop: {:?}", with_apps.list.iter().map(|d| (d.windows, d.apps.len())).collect::<Vec<_>>());
    }
}

