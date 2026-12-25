//! Live checks of Glass: on its own test app and fresh windows it starts.
//!
//! Each is ignored: it shows windows of its own on the main screen (no
//! focus taken, nothing typed or clicked) and only ever glasses the
//! processes it started (`ONLY`). Build what they need first:
//!
//! ```text
//! cargo build -p nightsky-glass --bins
//! cargo build --profile shell -p nightsky-glass-hook
//! cargo test -p nightsky-daemon glass::tests -- --ignored --test-threads=1
//! ```
//!
//! Pictures are taken only of the test app's own window, after
//! `WindowFromPoint` says it's the one on top there, and are looked at in
//! memory, never saved.

use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use nightsky_engine::{GlassRule, GlassSettings};
use nightsky_glass::dwm;
use nightsky_glass::keep::Readable;
use serde_json::Value;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetClientRect, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsWindowVisible, PostMessageW, RegisterWindowMessageW, SW_HIDE, SW_SHOWNA, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SendMessageW, SetWindowPos, ShowWindow, WM_CLOSE, WM_HOTKEY, WM_SETTINGCHANGE, WindowFromPoint,
};
use windows::core::BOOL;

use super::{DLL_FOR_CHECKS, GLASS_HWND, Glass, KILL_KEY_ID, ONLY, WINDHAWK_UNSEEN, turned_off_file};

const APP_EXE: &str = "nightsky-glass-testapp.exe";
const APP_CLASS: &str = "NightSkyGlassTestApp";
/// The test app's text colour (COLORREF 0x00D04010): R 0x10, G 0x40, B 0xD0.
const BLUE: (u8, u8, u8) = (0x10, 0x40, 0xD0);

/// One check at a time: Glass's thread state, `ONLY` and the kill switch are shared.
static ONE: Mutex<()> = Mutex::new(());

fn one() -> MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|p| p.into_inner())
}

fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("target"))
}

fn app_path() -> PathBuf {
    let p = target_dir().join("debug").join(APP_EXE);
    assert!(p.exists(), "build the test app first: cargo build -p nightsky-glass --bins ({})", p.display());
    p
}

fn dll_path() -> PathBuf {
    let p = target_dir().join("shell").join("nightsky_glass_hook.dll");
    assert!(p.exists(), "build the DLL first: cargo build --profile shell -p nightsky-glass-hook ({})", p.display());
    p
}

fn wait_for<T>(what: &str, timeout: Duration, mut f: impl FnMut() -> Option<T>) -> T {
    let t0 = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(t0.elapsed() < timeout, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn settle(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// The first visible top-level window of `class` in `pid`.
fn window_of(pid: u32, class: Option<&str>) -> Option<isize> {
    struct Find<'a> {
        pid: u32,
        class: Option<&'a str>,
        found: Option<isize>,
    }
    unsafe extern "system" fn each(hwnd: HWND, l: LPARAM) -> BOOL {
        // SAFETY: the pointer is our local `Find`, alive for the enumeration.
        let find = unsafe { &mut *(l.0 as *mut Find) };
        let mut pid = 0u32;
        // SAFETY: plain window queries.
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != find.pid || !IsWindowVisible(hwnd).as_bool() {
                return true.into();
            }
            if let Some(want) = find.class {
                let mut buf = [0u16; 128];
                let n = GetClassNameW(hwnd, &mut buf) as usize;
                if String::from_utf16_lossy(&buf[..n]) != want {
                    return true.into();
                }
            }
        }
        find.found = Some(hwnd.0 as isize);
        false.into()
    }
    let mut find = Find { pid, class, found: None };
    // SAFETY: the callback only reads windows and writes our local.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut find as *mut Find as isize)) };
    find.found
}

/// Processes by file name.
fn pids_named(name: &str) -> Vec<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    let mut out = Vec::new();
    // SAFETY: a snapshot read into a local entry, closed after.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            if String::from_utf16_lossy(&e.szExeFile[..n]).eq_ignore_ascii_case(name) {
                out.push(e.th32ProcessID);
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
    }
    out
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut _)
}

fn message(name: &str) -> u32 {
    // SAFETY: registers (or finds) a message name.
    unsafe { RegisterWindowMessageW(&windows::core::HSTRING::from(name)) }
}

/// A test app this check started: closed with WM_CLOSE when dropped.
struct App {
    child: Child,
    hwnd: isize,
}

impl App {
    fn start(args: &[&str]) -> Self {
        let child = Command::new(app_path()).args(args).spawn().expect("the test app starts");
        let pid = child.id();
        let hwnd = wait_for("the test app's window", Duration::from_secs(10), || window_of(pid, Some(APP_CLASS)));
        Self { child, hwnd }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn post(&self, name: &str) {
        // SAFETY: a post to our own test app's window.
        let _ = unsafe { PostMessageW(Some(hwnd(self.hwnd)), message(name), WPARAM(0), LPARAM(0)) };
    }

    /// Hidden and shown again without being activated: Windows' show event.
    fn reshow(&self) {
        // SAFETY: our own test app's window.
        unsafe {
            let _ = ShowWindow(hwnd(self.hwnd), SW_HIDE);
            settle(100);
            let _ = ShowWindow(hwnd(self.hwnd), SW_SHOWNA);
        }
    }

    fn topmost(&self, on: bool) {
        // SAFETY: our own test app's window; never activated.
        let _ = unsafe { SetWindowPos(hwnd(self.hwnd), Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }

    fn exit_code(&mut self, timeout: Duration) -> Option<u32> {
        let t0 = Instant::now();
        while t0.elapsed() < timeout {
            if let Ok(Some(status)) = self.child.try_wait() {
                return status.code().map(|c| c as u32);
            }
            settle(25);
        }
        None
    }

    fn has_glass_dll(&self) -> bool {
        nightsky_glass::facts::modules(self.pid()).unwrap_or_default().iter().any(|m| m.starts_with("nightsky-glass-") && m.ends_with(".dll"))
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            // SAFETY: a post to our own test app's window.
            let _ = unsafe { PostMessageW(Some(hwnd(self.hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            if self.exit_code(Duration::from_secs(5)).is_none() {
                // Ours, and stuck: ended.
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }
    }
}

/// Glass started for these processes only, with notices collected.
struct Run {
    glass: Glass,
    told: Arc<Mutex<Vec<(String, String, String)>>>,
}

impl Run {
    fn start(settings: GlassSettings, pids: &[u32]) -> Self {
        *ONLY.lock().unwrap() = pids.to_vec();
        *DLL_FOR_CHECKS.lock().unwrap() = Some(dll_path());
        WINDHAWK_UNSEEN.store(true, std::sync::atomic::Ordering::Release);
        // Each check starts with no app turned off by an earlier one.
        let _ = std::fs::remove_file(turned_off_file());
        let told = Arc::new(Mutex::new(Vec::new()));
        let t2 = told.clone();
        let glass = Glass::start(settings, Arc::new(move |icon: &str, title: &str, text: &str| t2.lock().unwrap().push((icon.into(), title.into(), text.into()))));
        wait_for("Glass's thread", Duration::from_secs(5), || (GLASS_HWND.load(std::sync::atomic::Ordering::Acquire) != 0).then_some(()));
        Self { glass, told }
    }

    fn only(&self, pids: &[u32]) {
        *ONLY.lock().unwrap() = pids.to_vec();
    }

    fn status(&self) -> Value {
        self.glass.status_json()
    }

    fn app_status(&self, pid: u32) -> Option<Value> {
        self.status()["apps"].as_array()?.iter().find(|a| a["pid"].as_u64() == Some(pid as u64)).cloned()
    }

    fn wait_inside(&self, pid: u32, state: &str) -> Value {
        let t0 = Instant::now();
        loop {
            if let Some(a) = self.app_status(pid).filter(|a| a["inside"]["state"].as_str() == Some(state)) {
                return a;
            }
            assert!(t0.elapsed() < Duration::from_secs(8), "the inside layer not {state} in {pid}: {}", self.status());
            settle(25);
        }
    }

    fn told(&self) -> Vec<(String, String, String)> {
        self.told.lock().unwrap().clone()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.glass.stop();
        ONLY.lock().unwrap().clear();
    }
}

fn rule(f: impl FnOnce(&mut GlassRule)) -> GlassRule {
    let mut r = GlassRule { on: Some(true), ..GlassRule::default() };
    f(&mut r);
    r
}

fn settings_for(app: &str, r: GlassRule) -> GlassSettings {
    let mut s = GlassSettings { on: true, ..GlassSettings::default() };
    s.apps.insert(app.into(), r);
    s
}

fn look(h: isize) -> Readable {
    dwm::read(h)
}

fn wait_look(h: isize, want: Readable, what: &str) {
    wait_for(what, Duration::from_secs(5), || (look(h) == want).then_some(()));
}

/// The colour-set change Windows broadcasts on a light/dark switch, sent
/// to Glass's own window only.
fn theme_broadcast() {
    let text: Vec<u16> = "ImmersiveColorSet\0".encode_utf16().collect();
    let h = GLASS_HWND.load(std::sync::atomic::Ordering::Acquire);
    // SAFETY: a send within this process; the string outlives the call.
    unsafe { SendMessageW(hwnd(h), WM_SETTINGCHANGE, Some(WPARAM(0)), Some(LPARAM(text.as_ptr() as isize))) };
}

/// The test app's client area as on screen, as (r, g, b) pixels, if its
/// window is the one on top at its corners and middle.
fn picture(app: &App) -> Option<Vec<(u8, u8, u8)>> {
    // SAFETY: plain queries and a screen copy into our own bitmap.
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut rc = RECT::default();
        GetClientRect(hwnd(app.hwnd), &mut rc).ok()?;
        let mut tl = POINT { x: rc.left, y: rc.top };
        let _ = ClientToScreen(hwnd(app.hwnd), &mut tl);
        let (w, h) = ((rc.right - rc.left) as usize, (rc.bottom - rc.top) as usize);
        if w < 100 || h < 100 {
            return None;
        }
        for (dx, dy) in [(4, 4), (w as i32 - 4, 4), (4, h as i32 - 4), (w as i32 - 4, h as i32 - 4), (w as i32 / 2, h as i32 / 2)] {
            let at = WindowFromPoint(POINT { x: tl.x + dx, y: tl.y + dy });
            if at.0 as isize != app.hwnd {
                eprintln!("not ours at {dx},{dy}: {:#x}", at.0 as isize);
                return None;
            }
        }
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let old = SelectObject(mem, bmp.into());
        let ok = BitBlt(mem, 0, 0, w as i32, h as i32, Some(screen), tl.x, tl.y, SRCCOPY).is_ok();
        let px = std::slice::from_raw_parts(bits as *const u8, w * h * 4);
        let out: Vec<(u8, u8, u8)> = px.chunks_exact(4).map(|p| (p[2], p[1], p[0])).collect();
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        ok.then_some(out)
    }
}

struct Seen {
    /// Share of pixels exactly the class background's colour (Windows' window colour).
    plain: f64,
    /// Pixels near the text's blue.
    blue: usize,
}

fn seen(px: &[(u8, u8, u8)]) -> Seen {
    // SAFETY: a plain colour query.
    let c = unsafe { windows::Win32::Graphics::Gdi::GetSysColor(windows::Win32::Graphics::Gdi::COLOR_WINDOW) };
    let window = ((c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8);
    let plain = px.iter().filter(|p| **p == window).count() as f64 / px.len().max(1) as f64;
    let near = |a: u8, b: u8| a.abs_diff(b) <= 40;
    let blue = px.iter().filter(|p| near(p.0, BLUE.0) && near(p.1, BLUE.1) && near(p.2, BLUE.2)).count();
    Seen { plain, blue }
}

// ---- The outside layer -----------------------------------------------------

#[test]
#[ignore = "live: shows a test app of its own (no focus taken) and glasses only it"]
fn outside_applies_reapplies_and_restores_exactly() {
    let _one = one();
    let app = App::start(&["--title", "Glass check: outside", "--at", "80,80"]);
    // The app's own values first: backdrop none, light title (its Reset).
    app.post("NightSky.Glass.Test.Reset");
    let own = Readable { backdrop: Some(1), dark: Some(false), corners: Some(0) };
    wait_look(app.hwnd, own, "the app's own values");

    let glassed = Readable { backdrop: Some(3), dark: Some(true), corners: Some(1) };
    let s = settings_for(APP_EXE, rule(|r| {
        r.backdrop = Some("acrylic".into());
        r.dark = Some("on".into());
        r.corners = Some("square".into());
        r.border = Some("#3a2323".into());
    }));
    let t0 = Instant::now();
    let run = Run::start(s.clone(), &[app.pid()]);
    wait_look(app.hwnd, glassed, "acrylic, dark and square");
    eprintln!("applied in {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0);
    let st = wait_for("the app in status", Duration::from_secs(3), || run.app_status(app.pid()));
    assert_eq!(st["rule"], APP_EXE);
    assert_eq!(st["restored_as_default"], serde_json::json!(["border colour"]));

    // The app resets its own (as Windows Terminal does); shown again, it's glassed again.
    // Its reset leaves the corners as they are.
    let reset = Readable { corners: glassed.corners, ..own };
    app.post("NightSky.Glass.Test.Reset");
    wait_look(app.hwnd, reset, "the app's reset");
    let t0 = Instant::now();
    app.reshow();
    wait_look(app.hwnd, glassed, "glass again after the show event");
    eprintln!("re-applied on show in {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0);

    // And after the colour set changes (File Explorer resets then).
    app.post("NightSky.Glass.Test.Reset");
    wait_look(app.hwnd, reset, "the app's reset");
    let t0 = Instant::now();
    theme_broadcast();
    wait_look(app.hwnd, glassed, "glass again after the theme change");
    eprintln!("re-applied after the theme change in {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0);

    // Glass off: the app's own values back, exactly.
    run.glass.update(GlassSettings { on: false, ..s.clone() });
    wait_look(app.hwnd, own, "the app's own values back");
    wait_for("no windows held", Duration::from_secs(3), || (run.status()["windows"] == 0).then_some(()));

    // On again, then the rule off: the same.
    run.glass.update(s.clone());
    wait_look(app.hwnd, glassed, "glass again");
    let mut off = s.clone();
    off.apps.get_mut(APP_EXE).unwrap().on = Some(false);
    run.glass.update(off);
    wait_look(app.hwnd, own, "the app's own values back with its rule off");

    // On again, then quit: the same.
    run.glass.update(s);
    wait_look(app.hwnd, glassed, "glass again");
    drop(run);
    assert_eq!(look(app.hwnd), own, "quitting gives the app its own values back");
}

#[test]
#[ignore = "live: shows a test app of its own, on the skip list"]
fn never_glasses_the_skip_list() {
    let _one = one();
    let app = App::start(&["--title", "Glass check: skip", "--at", "100,100"]);
    app.post("NightSky.Glass.Test.Reset");
    let own = Readable { backdrop: Some(1), dark: Some(false), corners: Some(0) };
    wait_look(app.hwnd, own, "the app's own values");
    let mut s = settings_for(APP_EXE, rule(|r| r.backdrop = Some("acrylic".into())));
    s.skip.push(APP_EXE.into());
    let run = Run::start(s, &[app.pid()]);
    settle(600);
    assert_eq!(look(app.hwnd), own, "on the skip list, left alone");
    assert_eq!(run.status()["windows"], 0);
}

#[test]
#[ignore = "live: starts a fresh Notepad only when none is running, glasses only it, and closes it with WM_CLOSE"]
fn outside_on_a_fresh_notepad() {
    let _one = one();
    let running = || pids_named("notepad.exe");
    if !running().is_empty() {
        eprintln!("Notepad is running: it's yours, so this check doesn't run");
        return;
    }
    let mut stub = Command::new("notepad.exe").spawn().expect("notepad starts");
    // notepad.exe in System32 may only start the Store's Notepad, also notepad.exe.
    let (pid, h) = wait_for("Notepad's window", Duration::from_secs(15), || running().into_iter().find_map(|p| window_of(p, Some("Notepad")).map(|h| (p, h))));
    settle(800);
    let own = look(h);
    eprintln!("Notepad's own: {own:?}");
    let mut s = GlassSettings { on: true, ..GlassSettings::default() };
    s.default = rule(|r| {
        r.backdrop = Some("acrylic".into());
        r.corners = Some("small".into());
        r.dark = Some("leave".into());
    });
    let run = Run::start(s, &[pid]);
    let glassed = Readable { backdrop: Some(3), dark: own.dark, corners: Some(3) };
    wait_look(h, glassed, "acrylic and small corners on Notepad");
    assert_eq!(wait_for("Notepad in status", Duration::from_secs(3), || run.app_status(pid))["rule"], "default");
    drop(run);
    let back = look(h);
    // SAFETY: a post to the Notepad this check started.
    let _ = unsafe { PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    let _ = stub.wait();
    wait_for("Notepad to close", Duration::from_secs(10), || running().is_empty().then_some(()));
    assert_eq!(back, own, "Notepad's own values back");
}

// ---- The inside layer -------------------------------------------------------

fn inside_settings() -> GlassSettings {
    settings_for(APP_EXE, rule(|r| {
        r.backdrop = Some("acrylic".into());
        r.dark = Some("on".into());
        r.inside = Some(true);
    }))
}

#[test]
#[ignore = "live: loads Project Night Sky's DLL into a test app of its own, shown topmost without focus; looks at its window in memory only"]
fn inside_comes_in_draws_and_leaves() {
    let _one = one();
    let app = App::start(&["--title", "Glass check: inside", "--at", "60,60"]);
    app.topmost(true);
    settle(500);
    let before = picture(&app).map(|px| seen(&px));

    let run = Run::start(inside_settings(), &[app.pid()]);
    let st = run.wait_inside(app.pid(), "hooked");
    eprintln!("inside: {}", st["inside"]);
    assert!(app.has_glass_dll(), "the DLL is in the test app");
    assert!(run.status()["inside"]["kill_key"]["keys"].is_string(), "the kill keys are taken: {}", run.status()["inside"]);
    settle(800);
    let st = run.app_status(app.pid()).unwrap();
    let r = &st["inside"]["recipes"];
    eprintln!("recipes: {r}");
    assert!(r["fill"].as_u64().unwrap_or(0) > 0, "plain backgrounds went clear");
    assert!(r["dark"].as_u64().unwrap_or(0) > 0, "dark colours were given");
    assert_eq!(st["inside"]["panics"], 0);
    let after = picture(&app).map(|px| seen(&px));
    match (&before, &after) {
        (Some(b), Some(a)) => {
            eprintln!("window colour share {:.3} -> {:.3}; blue text pixels {} -> {}", b.plain, a.plain, b.blue, a.blue);
            assert!(b.plain > 0.5, "before, the window was mostly its plain background");
            assert!(a.plain < 0.05, "after, the plain background is gone");
            assert!(a.blue > 50, "the text is still there");
        }
        _ => eprintln!("the test app wasn't on top: no picture, so not looked at"),
    }

    // The app sets its own backdrop and title: kept as Glass has them.
    let glassed = look(app.hwnd);
    app.post("NightSky.Glass.Test.Reset");
    settle(400);
    assert_eq!(look(app.hwnd), glassed, "its own backdrop and title didn't land");
    // Status counts are read when Glass hears of a window: one shown again.
    app.reshow();
    settle(300);
    let keep = run.app_status(app.pid()).unwrap()["inside"]["recipes"]["keep"].as_u64().unwrap_or(0);
    eprintln!("kept: {keep}");
    assert!(keep >= 2, "both were kept");

    // A rule without inside: the DLL leaves, the outside glass stays.
    let mut s = inside_settings();
    s.apps.get_mut(APP_EXE).unwrap().inside = Some(false);
    run.glass.update(s);
    wait_for("the DLL to leave", Duration::from_secs(5), || (!app.has_glass_dll()).then_some(()));
    assert_eq!(look(app.hwnd).backdrop, Some(3));
    let back = picture(&app).map(|px| seen(&px));
    if let (Some(b), Some(n)) = (&before, &back) {
        eprintln!("left: window colour share {:.3}", n.plain);
        assert!(n.plain > b.plain * 0.8, "it draws as before");
    }

    // In again, and pause: it leaves; resume: in again.
    run.glass.update(inside_settings());
    run.wait_inside(app.pid(), "hooked");
    run.glass.pause(true);
    wait_for("the DLL to leave on pause", Duration::from_secs(5), || (!app.has_glass_dll()).then_some(()));
    assert_eq!(run.status()["inside"]["held"], "Project Night Sky is paused");
    run.glass.pause(false);
    app.reshow();
    run.wait_inside(app.pid(), "hooked");
    assert!(app.has_glass_dll());

    // Glass off: it leaves and the app's own look comes back; on again: in again.
    run.glass.update(GlassSettings { on: false, ..inside_settings() });
    wait_for("the DLL to leave with Glass off", Duration::from_secs(5), || (!app.has_glass_dll()).then_some(()));
    run.glass.update(inside_settings());
    run.wait_inside(app.pid(), "hooked");
    assert!(app.has_glass_dll(), "in again after Glass was off and on");

    // Quit: it leaves.
    drop(run);
    wait_for("the DLL to leave on quit", Duration::from_secs(5), || (!app.has_glass_dll()).then_some(()));
    app.topmost(false);
}

#[test]
#[ignore = "live: loads Project Night Sky's DLL into a test app of its own, then fires the kill switch from its keys' message and from Settings"]
fn the_kill_switch_takes_it_out() {
    let _one = one();
    let app = App::start(&["--title", "Glass check: kill switch", "--at", "120,120"]);
    let run = Run::start(inside_settings(), &[app.pid()]);
    run.wait_inside(app.pid(), "hooked");
    assert!(app.has_glass_dll());

    // Its keys: the hotkey's message, as Windows sends it.
    let t0 = Instant::now();
    let h = GLASS_HWND.load(std::sync::atomic::Ordering::Acquire);
    // SAFETY: a post to Glass's own window.
    let _ = unsafe { PostMessageW(Some(hwnd(h)), WM_HOTKEY, WPARAM(KILL_KEY_ID as usize), LPARAM(0)) };
    wait_for("the DLL to leave on the kill keys", Duration::from_secs(5), || (!app.has_glass_dll()).then_some(()));
    eprintln!("left on the kill keys in {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0);
    assert!(run.told().iter().any(|(_, title, _)| title == "Glass: inside layer off"), "the island was told: {:?}", run.told());
    assert_eq!(run.status()["inside"]["held"], "the kill switch");
    app.reshow();
    settle(500);
    assert!(!app.has_glass_dll(), "it stays out");
    assert_eq!(look(app.hwnd).backdrop, Some(3), "the outside glass stays");

    // Back on, then the kill switch from Settings.
    run.glass.revive();
    app.reshow();
    run.wait_inside(app.pid(), "hooked");
    run.glass.kill();
    wait_for("the DLL to leave on the kill switch", Duration::from_secs(5), || (!app.has_glass_dll()).then_some(()));
}

#[test]
#[ignore = "live: crashes test apps of its own twice with Project Night Sky's DLL in them"]
fn two_crashes_turn_the_inside_layer_off() {
    let _one = one();
    let _ = std::fs::remove_file(turned_off_file());
    let run = Run::start(inside_settings(), &[u32::MAX]);
    for n in 1..=2 {
        let mut app = App::start(&["--title", "Glass check: crash", "--at", "140,140"]);
        run.only(&[app.pid()]);
        app.reshow();
        run.wait_inside(app.pid(), "hooked");
        app.post("NightSky.Glass.Test.Crash");
        let code = app.exit_code(Duration::from_secs(5)).expect("it crashed");
        assert_eq!(code, 0xC000_0005, "an access violation");
        let t0 = Instant::now();
        if n == 1 {
            wait_for("the crash counted", Duration::from_secs(5), || run.status()["errors"].as_array().is_some_and(|e| e.iter().any(|x| x.as_str().is_some_and(|x| x.contains("crashed (0xc0000005)")))).then_some(()));
            assert_eq!(run.status()["inside"]["turned_off"], serde_json::json!([]));
        } else {
            wait_for("the island told", Duration::from_secs(5), || (!run.told().is_empty()).then_some(()));
        }
        eprintln!("crash {n} seen in {:.0} ms: turned off {}, told {:?}", t0.elapsed().as_secs_f64() * 1000.0, run.status()["inside"]["turned_off"], run.told());
    }
    let told = run.told();
    assert!(told.iter().any(|(icon, title, _)| icon == "warning" && title == &format!("Glass turned off inside {APP_EXE}")), "the island was told: {told:?}");
    let saved = std::fs::read_to_string(turned_off_file()).unwrap_or_default();
    assert!(saved.contains(APP_EXE), "kept for next time: {saved}");

    // A third: refused, the outside glass still on.
    let app = App::start(&["--title", "Glass check: crash", "--at", "140,140"]);
    run.only(&[app.pid()]);
    app.reshow();
    let st = wait_for("the third app glassed", Duration::from_secs(5), || run.app_status(app.pid()));
    assert_eq!(st["inside"]["state"], "refused");
    assert!(st["inside"]["why"].as_str().unwrap_or("").contains("crashed twice"), "{st}");
    assert!(!app.has_glass_dll());
    assert_eq!(look(app.hwnd).backdrop, Some(3));

    // Allowed again: in.
    let exe = nightsky_glass::facts::exe_of(app.pid()).unwrap();
    run.glass.allow(exe);
    app.reshow();
    run.wait_inside(app.pid(), "hooked");
    drop(app);
    drop(run);
    let _ = std::fs::remove_file(turned_off_file());
}

#[test]
#[ignore = "live: a test app of its own loads a DLL named as BattlEye's (a copy of Windows' version.dll) after Project Night Sky's DLL came in"]
fn an_anti_cheat_loading_late_sends_it_out() {
    let _one = one();
    let dir = std::env::temp_dir().join("nightsky-glass-late-check");
    let _ = std::fs::create_dir_all(&dir);
    let fake = dir.join("BEClient_x64.dll");
    let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    std::fs::copy(system.join("System32").join("version.dll"), &fake).expect("a stand-in made");
    let app = App::start(&["--title", "Glass check: late", "--at", "160,160", "--late", fake.to_str().unwrap()]);
    let run = Run::start(inside_settings(), &[app.pid()]);
    run.wait_inside(app.pid(), "hooked");
    let t0 = Instant::now();
    app.post("NightSky.Glass.Test.Late");
    wait_for("the DLL to leave", Duration::from_secs(5), || (!app.has_glass_dll()).then_some(()));
    eprintln!("left {:.0} ms after the anti-cheat came", t0.elapsed().as_secs_f64() * 1000.0);
    app.reshow();
    let st = wait_for("refused for the anti-cheat", Duration::from_secs(5), || {
        let a = run.app_status(app.pid())?;
        (a["inside"]["state"] == "refused").then_some(a)
    });
    assert!(st["inside"]["why"].as_str().unwrap_or("").to_ascii_lowercase().contains("beclient_x64.dll"), "{st}");
    assert!(!app.has_glass_dll());
    drop(app);
    drop(run);
    let _ = std::fs::remove_file(&fake);
    let _ = std::fs::remove_dir(&dir);
}

#[test]
#[ignore = "live: shows a test app of its own with an outside-only rule"]
fn not_inside_without_a_rule_asking() {
    let _one = one();
    let app = App::start(&["--title", "Glass check: outside only", "--at", "180,180"]);
    let run = Run::start(settings_for(APP_EXE, rule(|r| r.backdrop = Some("mica".into()))), &[app.pid()]);
    wait_for("mica", Duration::from_secs(5), || (look(app.hwnd).backdrop == Some(2)).then_some(()));
    settle(400);
    assert!(!app.has_glass_dll());
    assert!(run.status()["inside"]["kill_key"].is_null(), "no keys taken without an inside rule");
}
