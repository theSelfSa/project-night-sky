//! A safe landing: however Project Night Sky ends, Windows' own desktop is back.
//!
//! One guard, a second process of this program, waits beside it. When it ends,
//! asked to or not, the guard puts back what ours stood in for: windows hidden
//! for a moment, the pointers and the taskbar. A crash starts it again, unless
//! it keeps crashing; then it stays off and you're asked. One that no longer
//! answers is ended first. And because the guard isn't the one that's stuck,
//! the keys that close everything ([`KEYS`]) are its own.

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nightsky_win::{answers, dock, hide, process, window_tools};
#[cfg(not(test))]
use nightsky_win::{pointers, shell::question, task};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{
    CreateMutexW, GetExitCodeProcess, OpenMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE, TerminateProcess,
    WaitForSingleObject,
};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, PostMessageW, QS_ALLINPUT, WM_CLOSE, WM_HOTKEY};
use windows::core::{PCWSTR, w};

use crate::{log, paths, vibe};
// The tests write down what would be done, and touch nothing of Windows'.
#[cfg(test)]
pub use tests::{put_back, question, start};

/// One instance per user session.
pub const INSTANCE: PCWSTR = if cfg!(test) { w!("Local\\NightSky-background-app-test") } else { w!("Local\\NightSky-background-app") };
/// Held by a guard while it puts things back.
const GUARDING: PCWSTR = if cfg!(test) { w!("Local\\NightSky-guard-test") } else { w!("Local\\NightSky-guard") };
/// A guard's work is a moment: this is more than enough to see it done.
const GUARD_LIMIT_MS: u32 = 3000;

/// Closes everything, whatever is stuck. Not a letter: AltGr is Ctrl+Alt, and
/// types characters with those.
pub const KEYS: &str = "Ctrl+Alt+Shift+Esc";
const KEYS_ID: i32 = 1;

/// How often the guard looks whether it answers, …
const LOOK_MS: u32 = if cfg!(test) { 1200 } else { 10_000 };
/// … how many looks in a row find nothing before it's ended, …
const LOOKS: u32 = 3;
/// … and how many when it has never yet run its loop: it's still starting.
const LOOKS_AT_START: u32 = 12;

/// `WM_CLOSE` with this: you want Windows' own back, also what outlives
/// Project Night Sky on purpose. Without it (an update), it's back in a moment.
pub const FOR_GOOD: usize = 1;
/// How long it gets to stop by itself, and when it isn't answering anyway.
const STOP: Duration = Duration::from_secs(4);
const STOP_STUCK: Duration = Duration::from_secs(1);
/// Its loop runs once a second.
const STUCK_MS: u64 = 2500;

const PUT_BACK_TRIES: u32 = 10;

/// The exit codes the guard and [`close`] end it with, and Task Manager's.
const CODE_CLOSED: u32 = 0x4E53_0001;
const CODE_FROZEN: u32 = 0x4E53_0002;
const CODE_BY_HAND: u32 = 1;

/// A crash after these many in this long, and it stays off.
const CRASHES: usize = 2;
const CRASHES_IN: u64 = 600;
/// A start this soon after a crash is the guard's.
const JUST_NOW: u64 = 60;

// ---------------------------------------------------------------- the guard

/// Starts the guard for this process, whose main window is `window`. Through a
/// second process that leaves at once: "End process tree" then ends this one
/// and not its guard.
pub fn post_guard(window: isize) {
    let started = std::env::current_exe().and_then(|exe| process::spawn_beyond_job(Command::new(exe).args(["--post-guard", &std::process::id().to_string(), &window.to_string()])));
    match started {
        Ok(mut child) => {
            // It's gone in a moment; waited for elsewhere, so it leaves nothing behind.
            let _ = std::thread::Builder::new().name("nightsky-guard".into()).stack_size(64 * 1024).spawn(move || child.wait());
        }
        Err(e) => log::warn(format!("no guard, so nothing puts the taskbar back if this crashes: {e}")),
    }
}

/// The second process of [`post_guard`].
pub fn pass_on(pid: &str, window: &str) {
    if let Ok(exe) = std::env::current_exe() {
        // Meant to outlive this process, which leaves next.
        #[allow(clippy::zombie_processes)]
        let _ = process::spawn_beyond_job(Command::new(exe).args(["--guard", pid, window]));
    }
}

/// Another process, to wait for and to end.
struct Other(HANDLE);

impl Other {
    fn open(pid: u32) -> Option<Self> {
        // SAFETY: the handle is closed on drop.
        unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, false, pid) }.ok().map(Self)
    }

    fn gone_in(&self, limit: Duration) -> bool {
        // SAFETY: waits on our own handle.
        unsafe { WaitForSingleObject(self.0, limit.as_millis() as u32) == WAIT_OBJECT_0 }
    }

    fn end(&self, code: u32) {
        // SAFETY: a process of this program, ended because it no longer stops by itself.
        let _ = unsafe { TerminateProcess(self.0, code) };
        self.gone_in(Duration::from_secs(3));
    }

    fn code(&self) -> u32 {
        let mut code = 0;
        // SAFETY: writes to a stack value.
        let _ = unsafe { GetExitCodeProcess(self.0, &mut code) };
        code
    }
}

impl Drop for Other {
    fn drop(&mut self) {
        // SAFETY: our own handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// How it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// Asked to, or ended by hand in Task Manager: it stays off.
    Wanted,
    /// By itself, or because it no longer answered.
    Crashed,
}

/// `stopped`: it said itself that it was done. A crash can't.
fn how_it_ended(code: u32, stopped: bool) -> End {
    match code {
        _ if stopped => End::Wanted,
        CODE_CLOSED | CODE_BY_HAND => End::Wanted,
        _ => End::Crashed,
    }
}

/// Looks in a row that found nothing.
#[derive(Default)]
struct Watch {
    last: u64,
    quiet: u32,
}

impl Watch {
    /// `beat` is when its loop last ran, `None` once it's closing; `answers`
    /// says whether its windows do. Counted in looks, not in time: a PC that
    /// slept meanwhile hasn't been looked at.
    fn frozen(&mut self, beat: Option<u64>, answers: impl FnOnce() -> bool) -> bool {
        let Some(beat) = beat else {
            self.quiet = 0;
            return false;
        };
        let runs = beat != self.last && beat != 0;
        self.last = beat;
        if runs && answers() {
            self.quiet = 0;
            return false;
        }
        self.quiet += 1;
        self.quiet >= if beat == 0 { LOOKS_AT_START } else { LOOKS }
    }
}

/// The guard's whole life.
pub fn guard(pid: u32, window: isize) {
    log::init(&paths::log_file());
    // For its questions. SAFETY: made once, before any window.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let Some(it) = Other::open(pid) else {
        // Gone already, and nobody knows how.
        put_back_after();
        return;
    };
    let keys = Keys::take();
    let mut watch = Watch::default();
    loop {
        // SAFETY: waits on a handle that lives past the call, and on this thread's messages.
        let woke = unsafe { MsgWaitForMultipleObjects(Some(&[it.0]), false, LOOK_MS, QS_ALLINPUT) };
        if woke == WAIT_OBJECT_0 {
            break;
        }
        if keys.pressed() {
            log::info(format!("{KEYS}: closing everything"));
            drop(keys);
            close_it(window, pid);
            if question("Project Night Sky is closed", "Windows' own taskbar, Start and Alt+Tab are back.\n\nTo have Project Night Sky back later, open it from Start.\n\nStart it again now?") {
                start();
            }
            return;
        }
        if woke.0 == WAIT_OBJECT_0.0 + 1 {
            continue;
        }
        if watch.frozen(answers::beat(window), || answers::answers(pid)) {
            log::error(format!("Project Night Sky (process {pid}) hasn't answered {} times in a row, ending it", watch.quiet));
            if let Err(e) = process::dump(pid, &paths::log_file().with_file_name("frozen.dmp")) {
                log::warn(format!("no dump of it: {e}"));
            }
            it.end(CODE_FROZEN);
            break;
        }
    }
    // Asked for by a new run too, which the old guard mustn't hold.
    drop(keys);
    let code = it.code();
    // Its own mark goes when it stops; one with another process in it is a newer run's.
    let stopped = std::fs::read_to_string(paths::running_mark()).map_or(true, |left| left.trim() != pid.to_string());
    if !put_back_after() || how_it_ended(code, stopped) == End::Wanted {
        return;
    }
    log::error(format!("Project Night Sky ended by itself, code {code:#010x}; Windows' own desktop is back"));
    let (again, kept) = after_a_crash(&std::fs::read_to_string(crashes_file()).unwrap_or_default(), now());
    let _ = std::fs::write(crashes_file(), kept);
    if again {
        start();
        return;
    }
    log::error("it keeps crashing, so it stays off");
    let text = "It stopped by itself several times in ten minutes, so it's off now. Windows' own taskbar, Start and Alt+Tab are back.\n\nYour settings are safe. To have it back later, or to copy a report of what happened, open Project Night Sky from Start and look under Help.\n\nStart it again now?";
    if question("Project Night Sky stopped", text) {
        let _ = std::fs::remove_file(crashes_file());
        start();
    }
}

/// [`KEYS`], for as long as this lasts. A program that has them keeps them.
struct Keys(bool);

impl Keys {
    fn take() -> Self {
        // SAFETY: keys for this thread, given back on drop.
        let had = unsafe { RegisterHotKey(None, KEYS_ID, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, u32::from(VK_ESCAPE.0)) };
        if let Err(e) = &had {
            log::warn(format!("{KEYS} belongs to another program: {}", e.message()));
        }
        Self(had.is_ok())
    }

    fn pressed(&self) -> bool {
        let (mut m, mut pressed) = (MSG::default(), false);
        // SAFETY: this thread's own messages.
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            pressed |= m.message == WM_HOTKEY && m.wParam.0 == KEYS_ID as usize;
        }
        pressed
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: keys this thread took.
            let _ = unsafe { UnregisterHotKey(None, KEYS_ID) };
        }
    }
}

// ---------------------------------------------------------------- after a crash

fn crashes_file() -> PathBuf {
    paths::log_file().with_file_name("crashes")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn times(kept: &str) -> impl Iterator<Item = u64> + '_ {
    kept.lines().filter_map(|l| l.trim().parse().ok())
}

/// It crashed `now`: whether to start it again, and what to keep in the file.
fn after_a_crash(kept: &str, now: u64) -> (bool, String) {
    let mut lately: Vec<u64> = times(kept).filter(|t| now.abs_diff(*t) < CRASHES_IN).collect();
    let again = lately.len() < CRASHES;
    lately.push(now);
    (again, lately.iter().map(|t| format!("{t}\n")).collect())
}

/// Whether this run was started because the last one crashed.
pub fn after_crash() -> bool {
    let now = now();
    times(&std::fs::read_to_string(crashes_file()).unwrap_or_default()).any(|t| now.abs_diff(t) < JUST_NOW)
}

/// Starts it the way signing in does; a build with no task, directly.
#[cfg(not(test))]
fn start() {
    if task::exists() && task::start().is_ok() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        // Meant to outlive this process, which leaves next.
        #[allow(clippy::zombie_processes)]
        let _ = process::spawn_beyond_job(&mut Command::new(exe));
    }
}

// ---------------------------------------------------------------- putting back

/// Everything Project Night Sky stands in for, back as Windows has it. False
/// when Windows' taskbar isn't up to take it back yet; the note of how it was
/// stays, and the next to look does it.
#[cfg(not(test))]
pub fn put_back() -> bool {
    reveal();
    pointers::restore();
    let back = dock::taskbar_original().is_none_or(dock::put_taskbar_back);
    dock::show_taskbars();
    back
}

/// Other apps' windows, as they were: hidden for a moment, on top or see-through.
fn reveal() {
    if cfg!(test) {
        return;
    }
    hide::reveal_left(&paths::hidden_file(), paths::HIDDEN_TABLE);
    window_tools::restore_all();
}

/// [`put_back`] once it has ended. False when that isn't this one's to do:
/// Windows is signing out, or a new run has taken over.
fn put_back_after() -> bool {
    // First, also at sign-out. The windows' own guard does this too; whichever is first.
    reveal();
    // At sign-out Explorer goes too: what's put back now would be lost, and
    // the note of how it was has to stay for the next start.
    if dock::session_ending() {
        return false;
    }
    // Explorer may be starting over just now, and its taskbar with it.
    for _ in 0..PUT_BACK_TRIES {
        let mut back = None;
        unless_superseded(|| back = Some(put_back()));
        match back {
            None => return false,
            Some(true) => break,
            Some(false) => std::thread::sleep(Duration::from_secs(1)),
        }
    }
    true
}

/// Closes Project Night Sky and gives Windows its own desktop back, whatever
/// state it's in: it's asked, and ended if it doesn't go.
pub fn close() -> bool {
    let (window, pid) = answers::main_window().unwrap_or_default();
    close_it(window, pid)
}

fn close_it(window: isize, pid: u32) -> bool {
    if let Some(it) = Other::open(pid) {
        // SAFETY: posts to a window that may be gone, which only fails.
        let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_CLOSE, WPARAM(FOR_GOOD), LPARAM(0)) };
        // SAFETY: a plain query.
        let tick = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
        let stuck = answers::beat(window).is_some_and(|b| tick.saturating_sub(b) > STUCK_MS);
        if !it.gone_in(if stuck { STOP_STUCK } else { STOP }) {
            log::warn("it didn't stop when asked, ending it");
            it.end(CODE_CLOSED);
        }
    }
    let_go();
    let mut back = true;
    // The guard may be at it too: this waits for it, and does it once more.
    unless_superseded(|| back = put_back());
    back
}

/// What outlives Project Night Sky on purpose while it only restarts: Windows'
/// own light and dark, if they followed it. The next start has them follow again.
pub fn let_go() {
    if cfg!(test) {
        return;
    }
    vibe::windows_mode::let_go();
}

/// Runs `work` while no guard is at work, as a guard. A new run holds the
/// instance and then passes through here, so a guard either sees that run and
/// stands aside, or finishes before the run touches anything.
pub fn while_guarding(work: impl FnOnce()) {
    // SAFETY: a named mutex, closed here.
    unsafe {
        let Ok(mutex) = CreateMutexW(None, false, GUARDING) else { return work() };
        let held = WaitForSingleObject(mutex, GUARD_LIMIT_MS) == WAIT_OBJECT_0;
        work();
        if held {
            let _ = ReleaseMutex(mutex);
        }
        let _ = CloseHandle(mutex);
    }
}

/// What's done once Project Night Sky has stopped, unless a new run has taken
/// over: then it would undo what that run just set, and the run looks after it.
pub fn unless_superseded(work: impl FnOnce()) {
    while_guarding(|| {
        if !is_running() {
            work();
        }
    });
}

/// Whether a Project Night Sky holds the instance.
pub fn is_running() -> bool {
    // SAFETY: opens a named mutex and closes it.
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, INSTANCE) } {
        Ok(mutex) => {
            let _ = unsafe { CloseHandle(mutex) };
            true
        }
        Err(_) => false,
    }
}

/// Waits for another Project Night Sky to hold the instance.
pub fn comes_up(limit: Duration) -> bool {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        if is_running() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the guard did, in its own words, in a folder of the test's.
    pub fn did(what: &str) -> bool {
        use std::io::Write;
        let file = std::fs::OpenOptions::new().create(true).append(true).open(paths::log_file().with_file_name("did"));
        file.and_then(|mut f| writeln!(f, "{what}")).is_ok()
    }

    pub fn put_back() -> bool {
        did("back")
    }

    pub fn start() {
        did("start");
    }

    pub fn question(title: &str, _: &str) -> bool {
        did(&format!("asked: {title}"));
        false
    }

    /// Runs one of the two below as a process of its own, its files in `home`.
    fn as_process(home: &std::path::Path, which: &str, args: &str) -> std::process::Child {
        let test = format!("landing::tests::{which}");
        Command::new(std::env::current_exe().unwrap()).args([&test, "--exact", "--ignored", "--nocapture"]).env("LOCALAPPDATA", home).env("NIGHTSKY_LANDING", args).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap()
    }

    fn beats(h: HWND) {
        // SAFETY: a plain query.
        answers::note(h.0 as isize, unsafe { windows::Win32::System::SystemInformation::GetTickCount64() });
    }

    fn threads(pid: u32) -> Vec<u32> {
        use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
        let mut all = Vec::new();
        // SAFETY: the entry says its own size; the snapshot is closed here.
        unsafe {
            let shot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
            let mut e = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
            let mut more = Thread32First(shot, &mut e).is_ok();
            while more {
                if e.th32OwnerProcessID == pid {
                    all.push(e.th32ThreadID);
                }
                more = Thread32Next(shot, &mut e).is_ok();
            }
            let _ = CloseHandle(shot);
        }
        all
    }

    /// Stands in for Project Night Sky: a window that says when its loop last
    /// ran, until it does what it's told to.
    #[test]
    #[ignore = "run by the test below, in a process of its own"]
    fn stand_in() {
        use windows::Win32::Foundation::LRESULT;
        use windows::Win32::UI::WindowsAndMessaging::*;
        unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
            // SAFETY: the test's own window.
            unsafe {
                match m {
                    WM_TIMER => beats(h),
                    WM_CLOSE => {
                        assert_eq!(wp.0, FOR_GOOD);
                        let _ = DestroyWindow(h);
                    }
                    WM_DESTROY => PostQuitMessage(0),
                    _ => return DefWindowProcW(h, m, wp, l),
                }
            }
            LRESULT(0)
        }
        let Ok(ends) = std::env::var("NIGHTSKY_LANDING") else { return };
        let mark = paths::running_mark();
        log::began(&mark);
        // SAFETY: a hidden window of this process's own.
        unsafe {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("NightSky-landing-test"), ..Default::default() });
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("NightSky-landing-test"), w!(""), WS_OVERLAPPED, 0, 0, 0, 0, None, None, None, None).unwrap();
            beats(h);
            SetTimer(Some(h), 1, 200, None);
            std::fs::write(mark.with_file_name("window"), (h.0 as isize).to_string()).unwrap();
            let began = Instant::now();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
                if began.elapsed() > Duration::from_millis(1500) {
                    match ends.as_str() {
                        "crash" => windows::Win32::System::Threading::ExitProcess(0xC000_0005),
                        "freeze" | "freeze and keys" => std::thread::sleep(Duration::from_secs(60)),
                        "stop" => _ = DestroyWindow(h),
                        _ => {}
                    }
                }
                if began.elapsed() > Duration::from_secs(30) {
                    return;
                }
            }
        }
        log::ended(&mark);
    }

    #[test]
    #[ignore = "run by the test below, in a process of its own"]
    fn guarding() {
        if let Ok(args) = std::env::var("NIGHTSKY_LANDING") {
            let (pid, window) = args.split_once(' ').unwrap();
            guard(pid.parse().unwrap(), window.parse().unwrap());
        }
    }

    /// The real guard beside a stand-in, each in a process of its own, for
    /// every way it can end. Nothing of Windows' is touched: what the guard
    /// would do is written down.
    fn ends(home: &std::path::Path, how: &str, kept: Option<&str>) -> (String, u32) {
        let _ = std::fs::remove_dir_all(home);
        let ours = home.join("Project Night Sky");
        std::fs::create_dir_all(&ours).unwrap();
        if let Some(kept) = kept {
            std::fs::write(ours.join("crashes"), kept).unwrap();
        }
        let mut it = as_process(home, "stand_in", how);
        let until = Instant::now() + Duration::from_secs(10);
        let window = loop {
            match std::fs::read_to_string(ours.join("window")).ok().filter(|t| !t.is_empty()) {
                Some(window) => break window,
                None => assert!(Instant::now() < until, "the stand-in never came up"),
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut guard = as_process(home, "guarding", &format!("{} {window}", it.id()));
        if how == "by hand" {
            std::thread::sleep(Duration::from_millis(700));
            it.kill().unwrap();
        }
        if how.ends_with("keys") {
            // As the keys come: to the thread that took them, wherever it is in the process.
            std::thread::sleep(Duration::from_millis(2500));
            for thread in threads(guard.id()) {
                // SAFETY: a message to a process of this test's.
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW(thread, WM_HOTKEY, WPARAM(KEYS_ID as usize), LPARAM(0)) };
            }
        }
        let code = it.wait().unwrap().code().unwrap() as u32;
        assert!(guard.wait().unwrap().success());
        let did = std::fs::read_to_string(ours.join("did")).unwrap_or_default().trim().replace('\n', ", ");
        let _ = std::fs::remove_dir_all(home);
        (did, code)
    }

    #[test]
    fn however_it_ends_windows_own_desktop_is_back() {
        let home = |n: &str| std::env::temp_dir().join(format!("nightsky-landing-{}-{n}", std::process::id()));
        let lately = format!("{0}\n{0}\n", now());
        // One after the other where the keys are taken: a program has them once.
        let all: Vec<(&str, &str, Option<&str>, (&str, u32))> = vec![
            ("stops", "stop", None, ("back", 0)),
            ("crashes", "crash", None, ("back, start", 0xC000_0005)),
            ("keeps", "crash", Some(&lately), ("back, asked: Project Night Sky stopped", 0xC000_0005)),
            ("by-hand", "by hand", None, ("back", 1)),
            ("freezes", "freeze", None, ("back, start", CODE_FROZEN)),
            ("keys", "keys", None, ("back, asked: Project Night Sky is closed", 0)),
            ("stuck-keys", "freeze and keys", None, ("back, asked: Project Night Sky is closed", CODE_CLOSED)),
        ];
        std::thread::scope(|s| {
            let runs: Vec<_> = all.iter().map(|(n, how, kept, want)| (n, want, s.spawn(move || ends(&home(n), how, *kept)))).collect();
            for (name, want, run) in runs {
                let (did, code) = run.join().unwrap();
                assert_eq!((did.as_str(), code), *want, "{name}");
            }
        });
    }

    #[test]
    fn only_what_nobody_asked_for_is_a_crash() {
        assert_eq!(how_it_ended(0, true), End::Wanted);
        assert_eq!(how_it_ended(1, false), End::Wanted, "Task Manager");
        assert_eq!(how_it_ended(CODE_CLOSED, false), End::Wanted);
        assert_eq!(how_it_ended(CODE_FROZEN, false), End::Crashed);
        assert_eq!(how_it_ended(0xC000_0005, false), End::Crashed, "a fault");
        assert_eq!(how_it_ended(0xC000_0409, false), End::Crashed, "a panic");
        assert_eq!(how_it_ended(0xC000_0005, true), End::Wanted, "it was done, and fell over on its way out");
    }

    #[test]
    fn it_starts_again_twice_and_then_stays_off_until_ten_minutes_pass() {
        let (again, kept) = after_a_crash("", 1000);
        assert!(again);
        let (again, kept) = after_a_crash(&kept, 1100);
        assert!(again);
        let (again, kept) = after_a_crash(&kept, 1200);
        assert!(!again);
        assert_eq!(times(&kept).count(), 3);
        assert!(!after_a_crash(&kept, 1590).0);
        let (again, kept) = after_a_crash(&kept, 1850);
        assert!(again, "the others are more than ten minutes old: {kept}");
        assert!(after_a_crash("not a number\n\n", 5).0);
    }

    #[test]
    fn it_is_frozen_after_three_looks_in_a_row_that_find_nothing() {
        let (yes, no) = (|| true, || false);
        let mut w = Watch::default();
        assert!(!w.frozen(Some(10), yes));
        assert!(!w.frozen(Some(10), yes));
        assert!(!w.frozen(Some(10), yes));
        assert!(!w.frozen(Some(20), yes), "it runs again: from the start");
        assert!(!w.frozen(Some(30), no), "its loop runs, and a window on another thread is stuck");
        assert!(!w.frozen(Some(40), no));
        assert!(w.frozen(Some(50), no));
        let mut w = Watch::default();
        assert!(!w.frozen(Some(10), yes));
        assert!(!w.frozen(None, || unreachable!()), "it's closing");
        assert!((1..LOOKS_AT_START).all(|_| !w.frozen(Some(0), || unreachable!())));
        assert!(w.frozen(Some(0), || unreachable!()), "it never got as far as its loop");
    }
}
