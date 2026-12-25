//! Live tests of the shell path, in the real explorer. Ignored: each one
//! attaches `nightsky-shell.dll` (built first with
//! `cargo build --profile shell -p nightsky-shell`) and sends keys.
//!
//! Keys go only to the test's own topmost window, checked in front before
//! each one: Win, Ctrl+Esc, Win+S, Win+N and Win+A; and Esc only to Windows' own
//! Start or Search, or the shell's panel Win+N or Win+A opens, when one is in
//! front. A test ends with explorer as it found it, and says so.
//!
//!   cargo test -p nightsky-win --release shell_start::live -- --ignored --test-threads=1 --nocapture

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{FILE_MAP_READ, MapViewOfFile, OpenFileMappingW};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetClassNameW, GetForegroundWindow, GetMessageW, GetPropW, HC_ACTION, InternalGetWindowText, IsWindowVisible, KBDLLHOOKSTRUCT, MSG,
    PM_REMOVE, PeekMessageW, PostThreadMessageW, RegisterClassW, SetForegroundWindow, SetPropW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WINDOW_EX_STYLE, WM_KEYUP, WM_QUIT, WM_SYSKEYUP, WNDCLASSW,
    WS_CAPTION, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU, WS_VISIBLE,
};
use windows::core::{HSTRING, w};

use super::shared::*;

static STARTS: AtomicU32 = AtomicU32::new(0);
static SEARCHES: AtomicU32 = AtomicU32::new(0);
static PANELS: AtomicU32 = AtomicU32::new(0);
/// Quick Settings, told with [`super::PANEL_QUICK`].
static QUICKS: AtomicU32 = AtomicU32::new(0);

fn say(s: impl AsRef<str>) {
    println!("{} {}", chrono_ms(), s.as_ref());
}

fn chrono_ms() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: no arguments.
    let t = unsafe { GetLocalTime() };
    format!("{:02}:{:02}:{:02}.{:03}", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

/// The DLL as built, copied into a folder of the test's own under
/// `target` (the session's AppData may not be what explorer sees).
fn dll_in(name: &str) -> (PathBuf, PathBuf) {
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("target");
    let built = std::env::var_os("NIGHTSKY_SHELL_DLL").map_or_else(|| target.join("shell").join("nightsky_shell.dll"), PathBuf::from);
    assert!(built.exists(), "build it first: cargo build --profile shell -p nightsky-shell ({})", built.display());
    let dir = target.join("shell-live").join(name);
    let _ = std::fs::create_dir_all(&dir);
    let dll = dir.join(super::DLL_NAME);
    std::fs::copy(&built, &dll).unwrap();
    (dll, dir.join("nightsky-shell.log"))
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == crate::alt_tab::START_MESSAGE {
        TOLD.lock().unwrap().push(w.0);
        if w.0 & crate::alt_tab::SEARCH != 0 {
            SEARCHES.fetch_add(1, Ordering::SeqCst);
        } else {
            STARTS.fetch_add(1, Ordering::SeqCst);
        }
        say(format!("Project Night Sky's window told: START_MESSAGE wParam {:#x} time {}", w.0, l.0));
        return LRESULT(0);
    }
    if msg == super::PANEL_MESSAGE {
        if w.0 == super::PANEL_QUICK {
            QUICKS.fetch_add(1, Ordering::SeqCst);
        } else {
            PANELS.fetch_add(1, Ordering::SeqCst);
        }
        say(format!("Project Night Sky's window told: PANEL_MESSAGE wParam {:#x} time {}", w.0, l.0));
        return LRESULT(0);
    }
    // SAFETY: the default for everything else.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

/// The test's own window, standing in for Project Night Sky's, topmost and in front.
fn test_window() -> HWND {
    // SAFETY: a window class and window of this test's own.
    unsafe {
        let instance = GetModuleHandleW(None).unwrap();
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: w!("NightSky-shell-test"), ..Default::default() };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOPMOST.0),
            w!("NightSky-shell-test"),
            w!("Project Night Sky shell test window"),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            120,
            120,
            380,
            140,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .unwrap();
        pump(hwnd, 150);
        let _ = SetForegroundWindow(hwnd);
        pump(hwnd, 300);
        hwnd
    }
}

/// Runs the window's messages for `ms`, beating as Project Night Sky's loop does.
fn pump(hwnd: HWND, ms: u64) {
    pump_as(hwnd, ms, true);
}

/// [`pump`]; without `beating`, the window answers Windows but its beat
/// stops, as a stuck Project Night Sky's does: what the hooks read as stuck.
fn pump_as(hwnd: HWND, ms: u64, beating: bool) {
    let until = Instant::now() + Duration::from_millis(ms);
    loop {
        if beating {
            beat(hwnd);
        }
        let mut msg = MSG::default();
        // SAFETY: this thread's own queue.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if Instant::now() >= until {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn beat(hwnd: HWND) {
    crate::alt_tab::pump_beat();
    // SAFETY: our own window.
    let _ = unsafe { SetPropW(hwnd, w!("NightSky-pump"), Some(HANDLE(crate::alt_tab::now_ms() as usize as *mut _))) };
}

/// Pumps until `done`, up to `ms`; how long it took.
fn pump_until(hwnd: HWND, ms: u64, done: impl Fn() -> bool) -> Option<u128> {
    let since = Instant::now();
    while since.elapsed() < Duration::from_millis(ms) {
        if done() {
            return Some(since.elapsed().as_millis());
        }
        pump(hwnd, 10);
    }
    done().then(|| since.elapsed().as_millis())
}

fn key(vk: u16, up: bool) -> INPUT {
    let extended = if vk == 0x5B { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: extended | if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } } }
}

fn class_and_title(hwnd: HWND) -> (String, String) {
    let (mut c, mut t) = ([0u16; 64], [0u16; 64]);
    // SAFETY: plain window queries with the buffers' lengths.
    let (cn, tn) = unsafe { (GetClassNameW(hwnd, &mut c), InternalGetWindowText(hwnd, &mut t)) };
    (String::from_utf16_lossy(&c[..cn.max(0) as usize]), String::from_utf16_lossy(&t[..tn.max(0) as usize]))
}

/// Sends `name`'s keys, only with the test window in front.
fn press(hwnd: HWND, name: &str) {
    press_as(hwnd, name, 0);
}

/// [`press`], each key with `tag` as its extra information.
fn press_as(hwnd: HWND, name: &str, tag: usize) {
    // SAFETY: no arguments.
    let front = unsafe { GetForegroundWindow() };
    assert_eq!(front, hwnd, "not sending {name}: in front is {:?}, not the test window", class_and_title(front));
    let keys: Vec<INPUT> = match name {
        "win" => vec![key(0x5B, false), key(0x5B, true)],
        "ctrl+esc" => vec![key(0xA2, false), key(0x1B, false), key(0x1B, true), key(0xA2, true)],
        "win+s" => vec![key(0x5B, false), key(0x53, false), key(0x53, true), key(0x5B, true)],
        "win+n" => vec![key(0x5B, false), key(0x4E, false), key(0x4E, true), key(0x5B, true)],
        "win+a" => vec![key(0x5B, false), key(0x41, false), key(0x41, true), key(0x5B, true)],
        _ => panic!("no such keys"),
    }
    .into_iter()
    .map(|mut k| {
        k.Anonymous.ki.dwExtraInfo = tag;
        k
    })
    .collect();
    say(format!("send {name}"));
    // SAFETY: inputs of our own making.
    let sent = unsafe { SendInput(&keys, size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, keys.len());
}

/// Esc, only when Windows' own Start or Search is in front.
fn esc_windows_panel() -> bool {
    // SAFETY: no arguments.
    let front = unsafe { GetForegroundWindow() };
    let (class, title) = class_and_title(front);
    if class != "Windows.UI.Core.CoreWindow" || !(title == "Start" || title == "Search") {
        say(format!("no Esc: in front is {class}|{title}"));
        return false;
    }
    say(format!("send esc to Windows' {title}"));
    // SAFETY: inputs of our own making.
    unsafe { SendInput(&[key(0x1B, false), key(0x1B, true)], size_of::<INPUT>() as i32) };
    true
}

/// Windows' `title` panel ("Start" or "Search") shows: visible, not cloaked.
fn panel_showing(title: &str) -> bool {
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    // SAFETY: plain window queries.
    unsafe {
        let Ok(hwnd) = FindWindowW(w!("Windows.UI.Core.CoreWindow"), &HSTRING::from(title)) else { return false };
        let mut cloaked = 0u32;
        let read = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
        IsWindowVisible(hwnd).as_bool() && read.is_ok() && cloaked == 0
    }
}

/// The `nightsky-shell-*` modules in explorer, as their file names.
fn loaded_in_explorer() -> Vec<String> {
    let Some((_, _, pid)) = super::explorer_tray() else { return Vec::new() };
    for _ in 0..5 {
        // SAFETY: a snapshot of explorer's modules, closed here.
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid) else {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            let mut entry = MODULEENTRY32W { dwSize: size_of::<MODULEENTRY32W>() as u32, ..Default::default() };
            let mut found = Vec::new();
            let mut more = Module32FirstW(snap, &mut entry).is_ok();
            while more {
                let len = entry.szModule.iter().position(|&c| c == 0).unwrap_or(entry.szModule.len());
                let name = String::from_utf16_lossy(&entry.szModule[..len]);
                if name.to_ascii_lowercase().starts_with("nightsky-shell") {
                    found.push(name);
                }
                more = Module32NextW(snap, &mut entry).is_ok();
            }
            let _ = CloseHandle(snap);
            return found;
        }
    }
    panic!("explorer's modules couldn't be read");
}

/// Watches Windows' panels while pumping for `ms`: whether either showed.
fn watch(hwnd: HWND, ms: u64) -> bool {
    let mut showed = false;
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        if panel_showing("Start") || panel_showing("Search") {
            showed = true;
        }
        pump(hwnd, 25);
    }
    showed
}

/// Windows' `title` panel opens for `keys` (the shell path let go), and Esc
/// closes it again.
fn windows_opens(hwnd: HWND, keys: &str, title: &str) {
    press(hwnd, keys);
    let opened = pump_until(hwnd, 2000, || panel_showing(title));
    say(format!("Windows' {title} after {keys}: {opened:?} ms"));
    std::thread::sleep(Duration::from_millis(300));
    let closed = esc_windows_panel() && pump_until(hwnd, 2000, || !panel_showing(title)).is_some();
    assert!(opened.is_some(), "Windows' {title} should open for {keys}");
    assert!(closed, "Windows' {title} should close with Esc");
    // SAFETY: back to the test window for the next key.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
}

fn print_status(what: &str) {
    let s = super::status();
    say(format!(
        "{what}: attached {} state {} mode {} explorer {} tasklist {:?} removed {:?} refused {:?} missing {:?} remade {:?} restore_failed {:?} own {:?} own_failed {:?} error {:?}",
        s.attached, s.state, s.mode, s.explorer_pid, s.tasklist, s.removed, s.refused, s.missing, s.remade, s.restore_failed, s.own, s.own_failed, s.error
    ));
}

fn print_log(log: &PathBuf) {
    if let Ok(text) = std::fs::read_to_string(log) {
        for line in text.lines() {
            say(format!("  dll: {line}"));
        }
    }
}

/// The K1 proof: attached, Win and Ctrl+Esc reach Project Night Sky's window and
/// Windows' panel never shows; let go, explorer has its own Start back.
#[test]
#[ignore = "live: attaches to the real explorer and sends Win and Ctrl+Esc to its own window"]
fn attached_win_and_ctrl_esc_reach_nightsky_and_detached_they_are_windows() {
    super::set_groups(0);
    super::set_pass(false);
    let (dll, log) = dll_in("take");
    let _ = std::fs::remove_file(&log);
    let hwnd = test_window();
    assert!(!panel_showing("Start") && !panel_showing("Search"), "Windows' panel is open already");
    super::set(true, hwnd.0 as isize, &dll, &log);
    let took = pump_until(hwnd, 6000, super::live);
    print_status("after attach");
    assert!(took.is_some(), "not attached");
    say(format!("attached in {took:?} ms; loaded in explorer: {:?}", loaded_in_explorer()));
    // SAFETY: back in front, after the attach.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    for keys in ["win", "ctrl+esc", "win", "ctrl+esc"] {
        let before = STARTS.load(Ordering::SeqCst);
        press(hwnd, keys);
        let showed = watch(hwnd, 700);
        let told = STARTS.load(Ordering::SeqCst) - before;
        say(format!("{keys}: Project Night Sky told {told}, Windows' panel showed: {showed}"));
        assert_eq!(told, 1, "{keys} should reach Project Night Sky's window once");
        assert!(!showed, "Windows' panel showed for {keys}");
    }
    print_status("before letting go");
    let since = Instant::now();
    super::stop();
    say(format!("stop took {} ms", since.elapsed().as_millis()));
    let unloaded = pump_until(hwnd, 3000, || loaded_in_explorer().is_empty());
    say(format!("DLL out of explorer: {unloaded:?} ms after stop"));
    print_log(&log);
    assert!(unloaded.is_some(), "the DLL is still in explorer");
    // SAFETY: back in front.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    let before = STARTS.load(Ordering::SeqCst);
    windows_opens(hwnd, "win", "Start");
    assert_eq!(STARTS.load(Ordering::SeqCst), before, "let go, nothing reaches Project Night Sky");
    // SAFETY: our own window.
    let _ = unsafe { DestroyWindow(hwnd) };
}

/// A Project Night Sky that dies attached: explorer lives, the DLL lets go by itself
/// within about a second, and Windows' Start (and Search) work again.
#[test]
#[ignore = "live: attaches through a child process, kills it, then sends Win to its own window"]
fn a_killed_nightsky_gives_start_back_to_windows() {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    let explorer_before = super::explorer_tray().map(|e| e.2);
    let exe = std::env::current_exe().unwrap();
    let mut child = std::process::Command::new(exe)
        .args(["--ignored", "--exact", "shell_start::live::child_nightsky", "--nocapture", "--test-threads=1"])
        .env("NIGHTSKY_SHELL_CHILD", "1")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let stdout = child.stdout.take().unwrap();
    let lines = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
            println!("  child: {line}");
            let _ = lines.0.send(line);
        }
    });
    let attached = loop {
        match lines.1.recv_timeout(Duration::from_secs(20)) {
            Ok(line) if line.contains("CHILD ATTACHED") => break true,
            Ok(line) if line.contains("CHILD FAILED") => break false,
            Ok(_) => {}
            Err(_) => break false,
        }
    };
    // Its shared view, read from here: the DLL's state after the kill.
    // SAFETY: opens and maps the child's mapping read-only.
    let view = unsafe {
        let mapping = OpenFileMappingW(FILE_MAP_READ.0, false, &HSTRING::from(mapping_name(pid))).unwrap();
        MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, size_of::<Shared>())
    };
    let shared = || unsafe { &*(view.Value as *const Shared) };
    say(format!("child {pid} attached: {attached}, DLL state {}; loaded: {:?}", state_name(shared().state.load(Ordering::SeqCst)), loaded_in_explorer()));
    if !attached {
        let _ = child.kill();
        panic!("the child didn't attach");
    }
    let killed = Instant::now();
    // SAFETY: our own child.
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE, false, pid).unwrap();
        TerminateProcess(process, 9).unwrap();
        let _ = CloseHandle(process);
    }
    let _ = child.wait();
    let hwnd = test_window();
    let let_go = pump_until(hwnd, 3000, || matches!(shared().state.load(Ordering::SeqCst), ST_DETACHED | ST_LEAKED));
    say(format!("DLL state {} {:?} ms after the kill", state_name(shared().state.load(Ordering::SeqCst)), let_go.map(|_| killed.elapsed().as_millis())));
    let unloaded = pump_until(hwnd, 3000, || loaded_in_explorer().is_empty());
    say(format!("DLL out of explorer {:?} ms after the kill", unloaded.map(|_| killed.elapsed().as_millis())));
    let explorer_after = super::explorer_tray().map(|e| e.2);
    say(format!("explorer before {explorer_before:?}, after {explorer_after:?}"));
    print_log(&dll_in("child").1);
    assert_eq!(explorer_before, explorer_after, "explorer must live on");
    assert!(let_go.is_some() && killed.elapsed() < Duration::from_secs(4), "the DLL should let go by itself");
    assert!(unloaded.is_some());
    // SAFETY: back in front.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    windows_opens(hwnd, "win", "Start");
    windows_opens(hwnd, "win+s", "Search");
    // SAFETY: our own window.
    let _ = unsafe { DestroyWindow(hwnd) };
}

/// The child of [`a_killed_nightsky_gives_start_back_to_windows`]: attaches
/// with Win+S and the numbers taken, says so, and waits to be killed.
#[test]
#[ignore = "live: only as the child of a_killed_nightsky_gives_start_back_to_windows"]
fn child_nightsky() {
    if std::env::var_os("NIGHTSKY_SHELL_CHILD").is_none() {
        return;
    }
    let (dll, log) = dll_in("child");
    let _ = std::fs::remove_file(&log);
    let hwnd = test_window();
    super::set_groups(super::WANT_SEARCH | super::WANT_NUMBERS);
    super::set(true, hwnd.0 as isize, &dll, &log);
    let took = pump_until(hwnd, 6000, || super::live() && super::own() == super::WANT_SEARCH | super::WANT_NUMBERS);
    print_status("child");
    println!("{}", if took.is_some() { "CHILD ATTACHED" } else { "CHILD FAILED" });
    pump(hwnd, 60_000);
}

/// An update while explorer holds the DLL: the installer's file is free to
/// replace, the loaded copy is held (so it had to be a copy), and the next
/// attach loads the new one and deletes the old.
#[test]
#[ignore = "live: attaches to the real explorer twice; sends no keys"]
fn an_update_replaces_the_dll_while_explorer_holds_it() {
    let (dll, log) = dll_in("update");
    let hwnd = test_window();
    super::set(true, hwnd.0 as isize, &dll, &log);
    assert!(pump_until(hwnd, 6000, super::live).is_some(), "not attached");
    let first = loaded_in_explorer();
    say(format!("loaded: {first:?}"));
    assert_eq!(first.len(), 1);
    let first_path = dll.with_file_name("shell").join(&first[0]);
    // The installer writes the new version over nightsky-shell.dll.
    let mut bytes = std::fs::read(&dll).unwrap();
    bytes.extend_from_slice(b"\0a newer build\0");
    std::fs::write(&dll, &bytes).expect("the installer's file must be free to replace");
    let held = std::fs::remove_file(&first_path);
    say(format!("deleting the loaded copy: {held:?}"));
    assert!(held.is_err(), "explorer holds the copy it loaded");
    super::stop();
    assert!(pump_until(hwnd, 3000, || loaded_in_explorer().is_empty()).is_some());
    super::set(true, hwnd.0 as isize, &dll, &log);
    assert!(pump_until(hwnd, 6000, super::live).is_some(), "not attached again");
    let second = loaded_in_explorer();
    say(format!("loaded after the update: {second:?}; the old copy is still there: {}", first_path.exists()));
    super::stop();
    assert!(pump_until(hwnd, 3000, || loaded_in_explorer().is_empty()).is_some());
    assert_eq!(second.len(), 1);
    assert_ne!(second, first, "the new build is loaded");
    assert!(!first_path.exists(), "the old copy was deleted once explorer let go of it");
    // SAFETY: our own window.
    let _ = unsafe { DestroyWindow(hwnd) };
}

/// The K2 proof: Win+S is Project Night Sky's own hotkey, explorer's taken from it,
/// and reaches Project Night Sky's window ready to search with Windows' Search shut;
/// passing (a game, paused), Win+S and Win are Windows' again; taking
/// again, Win+S is Project Night Sky's.
#[test]
#[ignore = "live: attaches to the real explorer and sends Win+S and Win to its own window"]
fn win_s_reaches_nightsky_and_passing_gives_it_back_to_windows() {
    use super::{WANT_NUMBERS, WANT_SEARCH};
    let (dll, log) = dll_in("search");
    let _ = std::fs::remove_file(&log);
    let hwnd = test_window();
    assert!(!panel_showing("Start") && !panel_showing("Search"), "Windows' panel is open already");
    super::set_pass(false);
    super::set_groups(WANT_SEARCH | WANT_NUMBERS);
    super::set(true, hwnd.0 as isize, &dll, &log);
    let took = pump_until(hwnd, 6000, || super::live() && super::own() == WANT_SEARCH | WANT_NUMBERS);
    print_status("after attach");
    assert!(took.is_some(), "not attached with Win+S and the numbers");
    // SAFETY: back in front, after the attach.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    let taken = |keys: &str, searches: u32, starts: u32| {
        let (s0, t0) = (SEARCHES.load(Ordering::SeqCst), STARTS.load(Ordering::SeqCst));
        press(hwnd, keys);
        let showed = watch(hwnd, 700);
        let (s, t) = (SEARCHES.load(Ordering::SeqCst) - s0, STARTS.load(Ordering::SeqCst) - t0);
        say(format!("{keys}: Project Night Sky told search {s}, start {t}; Windows' panel showed: {showed}"));
        assert_eq!((s, t), (searches, starts), "{keys}");
        assert!(!showed, "Windows' panel showed for {keys}");
    };
    taken("win+s", 1, 0);
    taken("win+s", 1, 0);
    taken("win", 0, 1);
    super::set_pass(true);
    let passed = pump_until(hwnd, 3000, || super::own() == 0 && super::status().mode == "pass");
    print_status("passing");
    assert!(passed.is_some(), "not passing");
    let (s0, t0) = (SEARCHES.load(Ordering::SeqCst), STARTS.load(Ordering::SeqCst));
    windows_opens(hwnd, "win+s", "Search");
    windows_opens(hwnd, "win", "Start");
    assert_eq!((SEARCHES.load(Ordering::SeqCst), STARTS.load(Ordering::SeqCst)), (s0, t0), "passing, nothing reaches Project Night Sky");
    super::set_pass(false);
    assert!(pump_until(hwnd, 3000, || super::own() == WANT_SEARCH | WANT_NUMBERS).is_some(), "not taking again");
    print_status("taking again");
    // SAFETY: back in front.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    taken("win+s", 1, 0);
    super::stop();
    assert!(pump_until(hwnd, 3000, || loaded_in_explorer().is_empty()).is_some(), "the DLL is still in explorer");
    print_log(&log);
    super::set_groups(0);
    // SAFETY: back in front.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    windows_opens(hwnd, "win+s", "Search");
    // SAFETY: our own window.
    let _ = unsafe { DestroyWindow(hwnd) };
}

/// What Project Night Sky's window was told, as START_MESSAGE's wParam, in order.
static TOLD: Mutex<Vec<usize>> = Mutex::new(Vec::new());
/// The mask key (0xE8) and Esc, as every hook in the session heard them.
static HEARD: Mutex<Vec<(u16, bool)>> = Mutex::new(Vec::new());

unsafe extern "system" fn hear(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, `l` points at the key's details.
        let key = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        if key.vkCode == 0xE8 || key.vkCode == 0x1B {
            HEARD.lock().unwrap().push((key.vkCode as u16, matches!(w.0 as u32, WM_KEYUP | WM_SYSKEYUP)));
        }
    }
    // SAFETY: passes every key on unchanged.
    unsafe { CallNextHookEx(None, code, w, l) }
}

/// A keyboard hook of the test's own, on a thread of its own, that only
/// listens: the mask and Esc, whoever sends them. Its thread's id, to end it.
fn listen_for_mask_and_esc() -> u32 {
    let (ready, started) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // SAFETY: the hook lives and ends on this thread, whose loop runs it.
        unsafe {
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hear), GetModuleHandleW(None).ok().map(Into::into), 0).unwrap();
            let _ = ready.send(GetCurrentThreadId());
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
            let _ = UnhookWindowsHookEx(hook);
        }
    });
    started.recv_timeout(Duration::from_secs(2)).unwrap()
}

/// The K3 proof. The shell path live: the keyboard hook leaves Win alone (no
/// mask, and Night Sky Keys isn't told Win is Project Night Sky's), and explorer alone
/// tells Project Night Sky. No DLL to attach: the path is the hook, which takes Win as
/// it always did: the mask, Project Night Sky told, Windows' Start shut.
#[test]
#[ignore = "live: runs the keyboard hook, attaches to the real explorer and sends Win (tagged as typed) to its own window"]
fn the_hook_is_only_the_fallback_to_the_shell() {
    use crate::alt_tab::testing::{TAG, TAGGED_REAL};
    super::set_groups(0);
    super::set_pass(false);
    let (dll, log) = dll_in("fallback");
    let _ = std::fs::remove_file(&log);
    let hwnd = test_window();
    assert!(!panel_showing("Start") && !panel_showing("Search"), "Windows' panel is open already");
    let listener = listen_for_mask_and_esc();
    // The hook as Project Night Sky runs it, counting the test's tagged keys as typed.
    TAGGED_REAL.store(true, Ordering::Relaxed);
    crate::alt_tab::set_win(true, hwnd.0 as isize);
    // SAFETY: a property of our own window.
    let win_is_nightskys = || !unsafe { GetPropW(hwnd, crate::alt_tab::TAKING_WIN) }.is_invalid();
    let mut failures = Vec::new();
    // Each press: what Project Night Sky was told, what was heard, whether Windows' panel showed.
    let presses = |what: &str, failures: &mut Vec<String>, from_shell: bool, masked: bool| {
        for n in 1..=2 {
            TOLD.lock().unwrap().clear();
            HEARD.lock().unwrap().clear();
            press_as(hwnd, "win", TAG);
            let showed = watch(hwnd, 900);
            let told = TOLD.lock().unwrap().clone();
            let heard = HEARD.lock().unwrap().clone();
            let masks = heard.iter().filter(|k| k.0 == 0xE8).count();
            let escs = heard.iter().filter(|k| k.0 == 0x1B).count();
            let ok = told.len() == 1 && told.iter().all(|w| (w & FROM_SHELL != 0) == from_shell) && (masks > 0) == masked && escs == 0 && !showed;
            say(format!(
                "{what}, Win {n}: Project Night Sky told {told:x?}; mask keys heard {masks}, Esc {escs}; Windows' panel showed: {showed}{}",
                if ok { "" } else { "  <- WRONG" }
            ));
            if !ok {
                failures.push(format!("{what}, Win {n}"));
            }
            if showed && panel_showing("Start") {
                esc_windows_panel();
                pump_until(hwnd, 2000, || !panel_showing("Start"));
                // SAFETY: back to the test window.
                let _ = unsafe { SetForegroundWindow(hwnd) };
            }
            pump(hwnd, 300);
        }
    };
    say(format!("the hook on, the shell path off: Night Sky Keys told Win is Project Night Sky's: {}", win_is_nightskys()));
    // The shell path live.
    super::set(true, hwnd.0 as isize, &dll, &log);
    let took = pump_until(hwnd, 6000, super::live);
    print_status("after attach");
    assert!(took.is_some(), "not attached");
    let keys_told = win_is_nightskys();
    say(format!("path: shell (live {}); Night Sky Keys told Win is Project Night Sky's: {keys_told}", super::live()));
    if keys_told {
        failures.push("live, Night Sky Keys still told Win is Project Night Sky's".into());
    }
    // SAFETY: back in front, after the attach.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    presses("shell live", &mut failures, true, false);
    super::stop();
    assert!(pump_until(hwnd, 3000, || loaded_in_explorer().is_empty()).is_some(), "the DLL is still in explorer");
    print_log(&log);
    // The shell can't attach: no DLL where Project Night Sky looks.
    let missing = dll.with_file_name("absent").join(super::DLL_NAME);
    super::set(true, hwnd.0 as isize, &missing, &log);
    pump(hwnd, 1500);
    print_status("no DLL");
    let keys_told = win_is_nightskys();
    say(format!("path: {} (live {}); Night Sky Keys told Win is Project Night Sky's: {keys_told}", if super::live() { "shell" } else { "hook" }, super::live()));
    assert!(!super::live() && loaded_in_explorer().is_empty(), "no DLL, nothing attached");
    if !keys_told {
        failures.push("the hook's path, Night Sky Keys not told Win is Project Night Sky's".into());
    }
    // SAFETY: back in front.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    presses("hook fallback", &mut failures, false, true);
    // As it was found: the hook off, the shell path off, Windows' Start Windows'.
    super::stop();
    crate::alt_tab::set_win(false, hwnd.0 as isize);
    TAGGED_REAL.store(false, Ordering::Relaxed);
    // SAFETY: a message to the listener's own thread.
    let _ = unsafe { PostThreadMessageW(listener, WM_QUIT, WPARAM(0), LPARAM(0)) };
    pump(hwnd, 300);
    // SAFETY: back in front.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    windows_opens(hwnd, "win", "Start");
    // SAFETY: our own window.
    let _ = unsafe { DestroyWindow(hwnd) };
    assert!(failures.is_empty(), "wrong: {failures:?}");
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalFindAtomW(name: *const u16) -> u16;
}

/// The atom SystemTray names Win+N's id with, now.
fn win_n_atom() -> u16 {
    // SAFETY: a 0-ended name.
    unsafe { GlobalFindAtomW(HSTRING::from("NotificationCenterHotkey").as_ptr()) }
}

/// Whether Win+N is held by someone: a hotkey of the test's own for it, made
/// and at once dropped, fails with 1409. 0 when it was free (and is again).
fn win_n_held() -> u32 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey};
    // SAFETY: a thread hotkey of this thread, dropped at once.
    match unsafe { RegisterHotKey(None, 0xBEE, HOT_KEY_MODIFIERS(0x8 | 0x4000), 0x4E) } {
        Ok(()) => {
            // SAFETY: the one just made.
            let _ = unsafe { UnregisterHotKey(None, 0xBEE) };
            0
        }
        Err(e) => (e.code().0 & 0xFFFF) as u32,
    }
}

/// The shell's window in front, if one is: a XAML window, or one of
/// ShellExperienceHost's or ShellHost's (where the notification centre and
/// the calendar live, by build). As (class, title, program).
fn shell_front(test: HWND) -> Option<(String, String, String)> {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    // SAFETY: no arguments.
    let front = unsafe { GetForegroundWindow() };
    if front.is_invalid() || front == test {
        return None;
    }
    let (class, title) = class_and_title(front);
    let mut pid = 0;
    // SAFETY: a plain window query.
    unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
    let exe = super::exe_of(pid).unwrap_or_default();
    let shell = class == "Windows.UI.Core.CoreWindow" || ["ShellExperienceHost.exe", "ShellHost.exe"].iter().any(|s| exe.eq_ignore_ascii_case(s));
    shell.then_some((class, title, exe))
}

/// Pumps for `ms`: the shell's window that came to the front meanwhile, if any.
fn watch_shell(hwnd: HWND, ms: u64) -> Option<(String, String, String)> {
    let until = Instant::now() + Duration::from_millis(ms);
    let mut seen = None;
    while Instant::now() < until {
        seen = seen.or_else(|| shell_front(hwnd));
        pump(hwnd, 25);
    }
    seen
}

/// Windows' own panel opens for Win+N (the shell path let go), and Esc,
/// sent only while it's in front, closes it again.
fn windows_notify_opens(hwnd: HWND) {
    press(hwnd, "win+n");
    let opened = pump_until(hwnd, 2000, || shell_front(hwnd).is_some());
    let front = shell_front(hwnd);
    say(format!("Windows' panel after win+n: {opened:?} ms, in front: {front:?}"));
    std::thread::sleep(Duration::from_millis(300));
    let closed = match shell_front(hwnd) {
        Some((class, title, exe)) => {
            say(format!("send esc to {exe} {class}|{title}"));
            // SAFETY: inputs of our own making, to the shell's panel in front.
            unsafe { SendInput(&[key(0x1B, false), key(0x1B, true)], size_of::<INPUT>() as i32) };
            pump_until(hwnd, 2000, || shell_front(hwnd).is_none()).is_some()
        }
        None => false,
    };
    assert!(opened.is_some(), "Windows' panel should open for Win+N");
    assert!(closed, "Windows' panel should close with Esc");
    // SAFETY: back to the test window for the next key.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
}

/// Attached with Win+N: SystemTray's is taken from explorer (its atom's id, as
/// status says) and Project Night Sky's own is in its place, each Win+N tells Project Night Sky's
/// window the clock's panel once, and no panel of Windows' comes to the front.
/// Passing (a game, paused), Win+N is held by explorer again and opens Windows'
/// panel; taking again, it's Project Night Sky's; stopped, the DLL is out of explorer and
/// Win+N is explorer's.
#[test]
#[ignore = "live: attaches to the real explorer and sends Win+N to its own window"]
fn win_n_reaches_nightsky_and_passing_gives_it_back_to_windows() {
    use super::WANT_NOTIFY;
    let atom = win_n_atom();
    say(format!("NotificationCenterHotkey is atom {atom}; Win+N held before: {}", win_n_held()));
    assert!(atom >= 0xC000, "SystemTray's atom for Win+N isn't there");
    assert_eq!(win_n_held(), 1409, "explorer should hold Win+N before the test");
    let (dll, log) = dll_in("notify");
    let _ = std::fs::remove_file(&log);
    let hwnd = test_window();
    assert!(shell_front(hwnd).is_none(), "a shell panel is in front already");
    super::set_pass(false);
    super::set_groups(WANT_NOTIFY);
    super::set(true, hwnd.0 as isize, &dll, &log);
    let took = pump_until(hwnd, 6000, || super::live() && super::own() == WANT_NOTIFY);
    print_status("after attach");
    let status = super::status();
    assert!(took.is_some(), "not attached with Win+N");
    let removed = format!("Win+N ({atom})");
    assert!(status.removed.contains(&removed) || status.remade.contains(&removed), "explorer's Win+N should be taken under its atom: {:?}", status.removed);
    assert_eq!(status.own, ["Win+N"]);
    // SAFETY: back in front, after the attach.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    let taken = || {
        let before = PANELS.load(Ordering::SeqCst);
        press(hwnd, "win+n");
        let showed = watch_shell(hwnd, 700);
        let told = PANELS.load(Ordering::SeqCst) - before;
        say(format!("win+n: Project Night Sky told the clock's panel {told}; the shell's window in front: {showed:?}"));
        assert_eq!(told, 1, "Win+N should reach Project Night Sky's window once");
        assert!(showed.is_none(), "Windows' panel came up for Win+N: {showed:?}");
    };
    taken();
    taken();
    super::set_pass(true);
    let passed = pump_until(hwnd, 3000, || super::own() == 0 && super::status().mode == "pass");
    print_status("passing");
    assert!(passed.is_some(), "not passing");
    assert_eq!(win_n_held(), 1409, "passing, explorer should hold Win+N again");
    let before = PANELS.load(Ordering::SeqCst);
    windows_notify_opens(hwnd);
    assert_eq!(PANELS.load(Ordering::SeqCst), before, "passing, nothing reaches Project Night Sky");
    super::set_pass(false);
    assert!(pump_until(hwnd, 3000, || super::own() == WANT_NOTIFY).is_some(), "not taking again");
    print_status("taking again");
    // SAFETY: back in front.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    taken();
    super::stop();
    assert!(pump_until(hwnd, 3000, || loaded_in_explorer().is_empty()).is_some(), "the DLL is still in explorer");
    print_log(&log);
    super::set_groups(0);
    assert_eq!(win_n_held(), 1409, "stopped, explorer should hold Win+N again");
    // SAFETY: back in front.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    windows_notify_opens(hwnd);
    // SAFETY: our own window.
    let _ = unsafe { DestroyWindow(hwnd) };
}

/// Whether Win+A is held by someone (ShellHost): as [`win_n_held`].
fn win_a_held() -> u32 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey};
    // SAFETY: a thread hotkey of this thread, dropped at once.
    match unsafe { RegisterHotKey(None, 0xBEA, HOT_KEY_MODIFIERS(0x8 | 0x4000), 0x41) } {
        Ok(()) => {
            // SAFETY: the one just made.
            let _ = unsafe { UnregisterHotKey(None, 0xBEA) };
            0
        }
        Err(e) => (e.code().0 & 0xFFFF) as u32,
    }
}

/// Project Night Sky's Start (the installed one's, or any) is showing.
fn nightsky_start_showing() -> bool {
    // SAFETY: plain window queries.
    unsafe { FindWindowW(w!("NightSky-start"), None) }.is_ok_and(|h| unsafe { IsWindowVisible(h) }.as_bool())
}

/// Win+A while taken: told once as Quick Settings, and no panel of Windows'
/// (ShellHost's, or a Start) comes up.
fn win_a_taken(hwnd: HWND) {
    let before = QUICKS.load(Ordering::SeqCst);
    let nightsky_start = nightsky_start_showing();
    press(hwnd, "win+a");
    let mut start = false;
    let until = Instant::now() + Duration::from_millis(700);
    let mut showed = None;
    while Instant::now() < until {
        showed = showed.or_else(|| shell_front(hwnd));
        start |= panel_showing("Start") || (!nightsky_start && nightsky_start_showing());
        pump(hwnd, 25);
    }
    let told = QUICKS.load(Ordering::SeqCst) - before;
    say(format!("win+a: Quick Settings told {told}; the shell's window in front: {showed:?}; a Start came up: {start}"));
    assert_eq!(told, 1, "Win+A should reach Project Night Sky's window once");
    assert!(showed.is_none(), "Windows' panel came up for Win+A: {showed:?}");
    assert!(!start, "Win going up after Win+A opened a Start: the mask didn't hold");
}

/// [`shell_front`], only while its window shows: Quick settings, closed,
/// stays the front window, hidden.
fn shell_shown(test: HWND) -> Option<(String, String, String)> {
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    // SAFETY: no arguments.
    let front = unsafe { GetForegroundWindow() };
    let mut cloaked = 0u32;
    // SAFETY: plain window queries.
    let shows = unsafe { IsWindowVisible(front).as_bool() && DwmGetWindowAttribute(front, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4).is_ok() && cloaked == 0 };
    shell_front(test).filter(|_| shows)
}

/// Win+A while given back: Windows' Quick settings (ShellHost) opens and
/// nothing reaches Project Night Sky; Esc, sent only while it's in front, closes it.
/// `beat`: the window beats meanwhile (false: no beat until the panel is
/// seen, so the hook still reads Project Night Sky as stuck).
fn win_a_windows(hwnd: HWND, beat: bool) {
    let before = QUICKS.load(Ordering::SeqCst);
    press(hwnd, "win+a");
    let since = Instant::now();
    while since.elapsed() < Duration::from_millis(2000) && shell_shown(hwnd).is_none() {
        pump_as(hwnd, 10, beat);
    }
    let opened = shell_shown(hwnd).map(|_| since.elapsed().as_millis());
    let front = shell_shown(hwnd);
    say(format!("Windows' panel after win+a: {opened:?} ms, in front: {front:?}"));
    std::thread::sleep(Duration::from_millis(300));
    let closed = match shell_shown(hwnd) {
        Some((class, title, exe)) => {
            say(format!("send esc to {exe} {class}|{title}"));
            // SAFETY: inputs of our own making, to the shell's panel in front.
            unsafe { SendInput(&[key(0x1B, false), key(0x1B, true)], size_of::<INPUT>() as i32) };
            pump_until(hwnd, 2000, || shell_shown(hwnd).is_none()).is_some()
        }
        None => false,
    };
    pump(hwnd, 200);
    assert_eq!(QUICKS.load(Ordering::SeqCst), before, "given back, nothing reaches Project Night Sky");
    assert!(opened.is_some(), "Windows' panel should open for Win+A");
    assert!(front.is_some_and(|(_, _, exe)| exe.eq_ignore_ascii_case("ShellHost.exe")), "Windows' Win+A panel is ShellHost's");
    assert!(closed, "Windows' panel should close with Esc");
    // Its window hides but keeps the keyboard: taken back as Project Night Sky takes
    // the front from any window.
    let back = crate::focus::bring_forward_now(hwnd.0 as isize);
    pump(hwnd, 300);
    // SAFETY: no arguments.
    let front_now = unsafe { GetForegroundWindow() };
    say(format!("test window back in front: {back}, in front {:?}", class_and_title(front_now)));
    assert_eq!(front_now, hwnd, "the test window should be back in front");
}

/// ShellHost holds Win+A before, during and after (it's never touched). Taken
/// by the keyboard hook, each Win+A tells Project Night Sky's window Quick Settings once,
/// no panel of Windows' comes up and Win going up opens no Start. Given back,
/// Windows' own panel opens: a game holds the screen; Project Night Sky's loop is stuck;
/// switched off (as paused, or quit, when the hook goes with the process).
/// Taken again after each.
#[test]
#[ignore = "live: runs the keyboard hook and sends Win+A to its own window; Windows' Quick settings opens and is closed with Esc"]
fn win_a_reaches_nightsky_and_is_given_back_for_a_game_a_stall_and_off() {
    use crate::alt_tab::{leave_to_windows, quick_taken, set_quick};
    assert_eq!(win_a_held(), 1409, "ShellHost should hold Win+A before the test");
    let hwnd = test_window();
    assert!(shell_front(hwnd).is_none(), "a shell panel is in front already");
    leave_to_windows(false);
    set_quick(true, hwnd.0 as isize);
    assert!(quick_taken(), "the hook should be taking Win+A");
    // SAFETY: back in front, after the hook started.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    win_a_taken(hwnd);
    win_a_taken(hwnd);
    assert_eq!(win_a_held(), 1409, "taken, ShellHost still holds Win+A");

    say("a game holds the screen");
    leave_to_windows(true);
    assert!(!quick_taken());
    win_a_windows(hwnd, true);
    leave_to_windows(false);
    win_a_taken(hwnd);

    say("Project Night Sky's loop stuck: no beat for 3 s");
    pump_as(hwnd, 3000, false);
    win_a_windows(hwnd, false);
    pump(hwnd, 100);
    win_a_taken(hwnd);

    say("switched off: paused, or quit");
    set_quick(false, hwnd.0 as isize);
    assert!(!quick_taken());
    win_a_windows(hwnd, true);
    set_quick(true, hwnd.0 as isize);
    // SAFETY: back in front.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    pump(hwnd, 300);
    win_a_taken(hwnd);
    set_quick(false, hwnd.0 as isize);
    assert_eq!(win_a_held(), 1409, "after, ShellHost holds Win+A as before");
    // SAFETY: our own window.
    let _ = unsafe { DestroyWindow(hwnd) };
}
