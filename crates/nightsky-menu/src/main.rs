//! Project Night Sky's menu helper. It reads what's selected in Explorer or on the
//! desktop and Windows' own menu for it, hands that to Project Night Sky as data, and
//! runs the line that's chosen.
//!
//! Building that menu runs whatever apps have put into it, and some of them
//! hang or crash. That happens here, in a program of its own: Project Night Sky waits a
//! moment at most, and starts another. What's said goes over this program's
//! own standard input and output, which no other program can reach, and none
//! of it is ever written down.

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod look;
mod recycle;
mod shell_menu;
mod verbs;

use std::fs::File;
use std::io::{BufReader, Write};
use std::os::windows::io::FromRawHandle;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use nightsky_ipc::menu::{Ask, Out, Say};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use look::Found;
use shell_menu::ShellMenu;

/// Wakes the main thread for an ask.
const WM_ASK: u32 = WM_APP + 1;
/// Project Night Sky is gone, and something here never ended: it's ended after this.
const STUCK: Duration = Duration::from_secs(60);

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static LEAVING: AtomicBool = AtomicBool::new(false);
/// What the shell still has under way on threads of its own (a long copy).
static UNDER_WAY: AtomicI32 = AtomicI32::new(0);

pub(crate) struct Session {
    id: u32,
    found: Found,
    menu: Option<ShellMenu>,
}

struct Helper {
    /// The window menus and dialogs belong to; it's never shown.
    owner: HWND,
    out: File,
    look: look::Looker,
    session: Option<Session>,
}

impl Helper {
    fn say(&mut self, say: &Say) {
        // Project Night Sky gone is no reason to stop here: the reader sees to that.
        let _ = say.write(&mut self.out);
    }

    fn of(&mut self, id: u32) -> Option<&mut Session> {
        self.session.as_mut().filter(|s| s.id == id)
    }

    fn ask(&mut self, ask: Ask) {
        let owner = self.owner;
        match ask {
            Ask::Warm => {
                shell_menu::warm(owner);
                self.look.warm();
                self.say(&Say::Ready);
            }
            Ask::Look { id, top, at } => {
                self.session = None;
                let found = self.look.look(HWND(top as *mut _), at);
                let place = found.as_ref().map(Found::place);
                self.session = found.map(|found| Session { id, found, menu: None });
                self.say(&Say::Looked { id, place });
            }
            Ask::Menu { id } => {
                let read = self.of(id).map(|s| {
                    ShellMenu::read(&s.found, owner).map(|menu| {
                        let lines = menu.lines.clone();
                        s.menu = Some(menu);
                        lines
                    })
                });
                self.say(&match read {
                    Some(Ok(lines)) => Say::Lines { id, behind: 0, lines },
                    Some(Err(e)) => Say::Ran { id, out: Out::Failed(e.code().0) },
                    None => Say::Ran { id, out: Out::Gone },
                });
            }
            Ask::Paths { id } => {
                let paths = self.of(id).map(|s| s.found.paths()).unwrap_or_default();
                self.say(&Say::Paths { id, paths });
            }
            Ask::Run { id, line } => {
                let out = self.of(id).map_or(Out::Gone, |s| verbs::run(s, line, owner));
                self.say(&Say::Ran { id, out });
            }
            Ask::Do { id, verb } => {
                let out = self.of(id).map_or(Out::Gone, |s| verbs::act(s, verb, owner));
                self.say(&Say::Ran { id, out });
            }
            Ask::Drop { id } => {
                if self.of(id).is_some() {
                    self.session = None;
                }
            }
        }
    }

    /// Reads a little more of the open menu: what's behind its lines, then its
    /// pictures. False when there's nothing left to read.
    fn read_on(&mut self) -> bool {
        let Some(s) = self.session.as_mut() else { return false };
        let (id, Some(menu)) = (s.id, s.menu.as_mut()) else { return false };
        let Some(next) = menu.next() else { return false };
        let say = match next {
            shell_menu::Next::Lines(behind, lines) => Say::Lines { id, behind, lines },
            shell_menu::Next::Full => Say::Full { id },
            shell_menu::Next::Icon(line, picture) => Say::Icon { id, line, picture },
        };
        self.say(&say);
        true
    }
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(h, m, w, l) }
}

pub(crate) fn owner_window() -> windows::core::Result<HWND> {
    // SAFETY: window creation on this thread.
    unsafe {
        let instance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?;
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: instance.into(), lpszClassName: w!("NightSky-menu-helper"), ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(WS_EX_TOOLWINDOW, w!("NightSky-menu-helper"), w!("Project Night Sky menus"), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance.into()), None)
    }
}

/// Takes this program's standard input and output for itself. What apps put
/// into menus prints to the output too (Google Drive's does); from here on
/// that goes nowhere, and can't land among what's said to Project Night Sky.
fn take_pipes() -> Option<(File, File)> {
    use windows::Win32::Foundation::{DUPLICATE_CLOSE_SOURCE, DUPLICATE_SAME_ACCESS, DuplicateHandle, GENERIC_READ, GENERIC_WRITE};
    use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};
    use windows::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: each handle is moved to a copy only this program has, which the file owns.
    unsafe {
        let own = |which| -> Option<File> {
            let was = GetStdHandle(which).ok().filter(|h| !h.0.is_null())?;
            let mut copy = HANDLE::default();
            DuplicateHandle(GetCurrentProcess(), was, GetCurrentProcess(), &mut copy, 0, false, DUPLICATE_SAME_ACCESS | DUPLICATE_CLOSE_SOURCE).ok()?;
            Some(File::from_raw_handle(copy.0))
        };
        let (input, output) = (own(STD_INPUT_HANDLE)?, own(STD_OUTPUT_HANDLE)?);
        let nowhere = CreateFileW(w!("NUL"), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).unwrap_or_default();
        for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            let _ = SetStdHandle(which, nowhere);
        }
        Some((input, output))
    }
}

/// Reads what Project Night Sky asks, on a thread of its own, and wakes the main one.
fn listen(input: File) -> Receiver<Ask> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut input = BufReader::new(input);
        let wake = || {
            // SAFETY: posts to our own window.
            let _ = unsafe { PostMessageW(Some(HWND(WINDOW.load(Ordering::Acquire) as *mut _)), WM_ASK, WPARAM(0), LPARAM(0)) };
        };
        while let Ok(ask) = Ask::read(&mut input) {
            if tx.send(ask).is_err() {
                return;
            }
            wake();
        }
        drop(tx);
        wake();
        // Project Night Sky has gone. A main thread that's stuck in some app's menu code
        // ends here; one with a window up or a copy under way is left to it.
        loop {
            std::thread::sleep(STUCK);
            if !shows_anything() && !under_way() && !LEAVING.load(Ordering::Acquire) {
                std::process::exit(1);
            }
        }
    });
    rx
}

/// The thread itself holds one.
fn under_way() -> bool {
    UNDER_WAY.load(Ordering::Acquire) > 1
}

/// Whether a window of this program is on screen: Properties, a copy's
/// progress, Open with.
fn shows_anything() -> bool {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> windows::core::BOOL {
        // SAFETY: `l` is the flag below, for the length of the call.
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            let ours = pid == std::process::id() && IsWindowVisible(h).as_bool();
            if ours {
                *(l.0 as *mut bool) = true;
            }
            (!ours).into()
        }
    }
    let mut found = false;
    // SAFETY: the callback only runs during the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut found as *mut bool as isize)) };
    found
}

/// Handles this thread's messages; false when it's told to end.
pub(crate) fn pump() -> bool {
    let mut msg = MSG::default();
    // SAFETY: standard message pump for this thread.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    true
}

/// Starts COM as the shell wants it, and gives its long jobs something to hold
/// so this program knows one is under way. Kept as long as the thread runs.
pub(crate) fn begin() -> Option<windows::core::IUnknown> {
    use windows::Win32::System::Ole::OleInitialize;
    use windows::Win32::UI::Shell::{SHCreateThreadRef, SHSetInstanceExplorer, SHSetThreadRef};
    // SAFETY: called once on the main thread; the counter is static.
    unsafe {
        let _ = OleInitialize(None);
        let mut held = None;
        let _ = SHCreateThreadRef(UNDER_WAY.as_ptr(), &mut held);
        if let Some(h) = &held {
            SHSetInstanceExplorer(h);
            let _ = SHSetThreadRef(h);
        }
        held
    }
}

fn main() {
    let Some((input, out)) = take_pipes() else { return };
    // SAFETY: before any window is made.
    let _ = unsafe { windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let _busy = begin();
    let Ok(owner) = owner_window() else { return };
    WINDOW.store(owner.0 as isize, Ordering::Release);
    let asks = listen(input);
    let mut helper = Helper { owner, out, look: look::Looker::default(), session: None };
    'on: while pump() {
        loop {
            match asks.try_recv() {
                Ok(ask) => helper.ask(ask),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break 'on,
            }
        }
        if !helper.read_on() {
            // SAFETY: waits on this thread's queue only.
            let _ = unsafe { WaitMessage() };
        }
    }
    let _ = helper.out.flush();
    helper.session = None;
    finish();
}

/// Project Night Sky has gone, or wants another helper: what was copied stays on the
/// clipboard, and what's still open or under way ends first.
fn finish() {
    LEAVING.store(true, Ordering::Release);
    let mut quiet = Instant::now();
    // A moment with nothing, not the first: a window may be about to come up.
    while pump() && quiet.elapsed() < Duration::from_secs(2) {
        if shows_anything() || under_way() {
            quiet = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
