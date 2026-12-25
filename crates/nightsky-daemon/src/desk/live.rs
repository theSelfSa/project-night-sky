//! Live checks of the desk on the real desktop, with the widgets kept in a
//! folder of the check's own, test pictures handed in as the wall hands them
//! (the wallpaper itself is never changed), and the editor opened over a
//! stage window of its own. Run them one at a time, under the screen lock:
//! `cargo test --release --bin nightskyd desk::live -- --ignored --nocapture --test-threads=1`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nightsky_widgets::edit::Do;
use serde_json::{Value, json};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, MSG, PM_REMOVE, PeekMessageW, PostMessageW, RegisterClassW, SW_SHOW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WM_KEYDOWN, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::w;

use super::host::{Ask, Desk, Of, Settings};
use crate::wall::fit;

/// A desk whose widgets are kept in a folder of the check's own.
struct Check {
    desk: Option<Desk>,
    dir: PathBuf,
}

impl std::ops::Deref for Check {
    type Target = Desk;
    fn deref(&self) -> &Desk {
        self.desk.as_ref().unwrap()
    }
}

impl Check {
    fn new(name: &str) -> Self {
        as_nightskyd();
        let dir = std::env::temp_dir().join(format!("nightsky-desk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { desk: Some(Desk::start_in(Settings { calendar_set: true, ..Settings::default() }, dir.clone())), dir }
    }

    /// Ends it, and starts another from what it kept.
    fn again(&mut self) {
        self.desk = None;
        std::thread::sleep(Duration::from_millis(700));
        self.desk = Some(Desk::start_in(Settings { calendar_set: true, ..Settings::default() }, self.dir.clone()));
    }

    fn asked(&self, what: Ask) -> Value {
        let (tx, rx) = std::sync::mpsc::channel();
        self.ask(what, move |v| {
            let _ = tx.send(v);
        });
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            pump();
            if let Ok(v) = rx.recv_timeout(Duration::from_millis(5)) {
                return v;
            }
            assert!(Instant::now() < end, "no answer");
        }
    }

    fn does(&self, what: Do) -> Value {
        self.asked(Ask::Do { screen: None, what })
    }

    /// Only these widgets, each where Project Night Sky puts it.
    fn only(&self, kinds: &[&str]) -> Vec<u64> {
        self.does(Do::Clear);
        kinds
            .iter()
            .map(|k| {
                let id = self.does(Do::Add { kind: (*k).into(), at: None })["choose"].as_u64().expect(k);
                self.does(Do::Auto { id, on: true });
                id
            })
            .collect()
    }
}

impl Drop for Check {
    fn drop(&mut self) {
        self.desk = None;
        std::thread::sleep(Duration::from_millis(400));
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A picture `w`×`h`, dark or light, with coarse busy blocks (a mosaic of
/// strong edges, as a photo's detail reads once scaled down) over the top
/// left corner when `busy`, calm everywhere else.
fn picture(w: u32, h: u32, busy: bool, light: bool) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    let base: f32 = if light { 0.85 } else { 0.12 };
    let block = (w / 40).max(4);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let v = if busy && fx < 0.16 && fy < 0.13 {
                let (bx, by) = (x / block, y / block);
                let mut k = bx.wrapping_mul(0x9E37_79B9) ^ by.wrapping_mul(0x85EB_CA6B);
                k ^= k >> 15;
                if k & 1 == 0 { 0.95 } else { 0.05 }
            } else {
                base + 0.04 * fy
            };
            let c = (v.clamp(0.0, 1.0) * 255.0) as u8;
            let i = ((y * w + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[c, c, c, 255]);
        }
    }
    px
}

fn shown(busy: bool, light: bool) -> Vec<crate::wall::Shown> {
    nightsky_win::wallpaper::monitors()
        .into_iter()
        .map(|m| {
            let (w, h) = (m.rect.2, m.rect.3);
            let (pw, ph) = (640u32, (640.0 * h as f32 / w as f32) as u32);
            crate::wall::Shown {
                screen: m.id,
                rect: (m.rect.0, m.rect.1, w, h),
                pixels: Arc::new(picture(pw, ph, busy, light)),
                width: pw,
                height: ph,
                place: fit::Place { dst: fit::Rect::new(0.0, 0.0, f64::from(w), f64::from(h)), tile: false },
            }
        })
        .collect()
}

/// Waits for the status to say `ok`, pumping this thread's windows.
fn wait(desk: &Desk, what: &str, secs: u64, ok: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        pump();
        let s = desk.status_json();
        if ok(&s) {
            return s;
        }
        assert!(Instant::now() < end, "{what}: not in {secs} s; status {s:#}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn pump() {
    let mut msg = MSG::default();
    // SAFETY: this thread's own queue.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn widgets(s: &Value) -> Vec<&Value> {
    s["screens"].as_array().map(|a| a.iter().flat_map(|x| x["widgets"].as_array().into_iter().flatten()).collect()).unwrap_or_default()
}

fn settled(s: &Value) -> bool {
    let w = widgets(s);
    !w.is_empty() && w.iter().all(|w| w["shown"] == true && w["moving"] == false)
}

fn line(s: &Value) -> String {
    s["screens"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| {
            let w = x["widgets"].as_array().map(|a| a.iter().map(|w| format!("{} at {} ink {} contrast {} shade {}{}", w["widget"], w["rect"], w["ink"], w["contrast"], w["shade"], if w["behind"] == true { " behind" } else { "" })).collect::<Vec<_>>().join("; ")).unwrap_or_default();
            format!("screen {} read {}: {w}", x["rect"], x["read"])
        })
        .collect::<Vec<_>>()
        .join("\n  ")
}

/// The process's private memory, in KB.
fn private_kb() -> u64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    // SAFETY: reads into a local struct sized as told.
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(), counters.cb);
    }
    counters.PrivateUsage as u64 / 1024
}

extern "system" fn plain(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: the default handling of our own window's messages.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// A plain window of the check's own, in front, so the editor takes the
/// keyboard from it and not from the user's app.
struct Stage(HWND);

impl Stage {
    /// `shown` false: made but never shown, as the first window of a
    /// program started hidden is (Windows gives it the start's show state).
    fn made(shown: bool) -> Self {
        // SAFETY: a window of the check's own, made and shown on this thread.
        unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class = w!("NightSky-desk-stage");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
            let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("Project Night Sky desk check"), WS_OVERLAPPEDWINDOW, 80, 80, 420, 240, None, None, Some(instance.into()), None).unwrap();
            // The first show takes the starting process's show state (hidden
            // under a hidden start): the second shows it.
            if shown {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            Self(hwnd)
        }
    }
}

/// A stage in another process: this check's program started again as
/// [`stage_in_another_process`]. Windows always lets a program give the
/// keyboard to one of its own windows, so only a stage of another process
/// shows whether the editor gives it back to an app.
struct OtherStage {
    child: std::process::Child,
    hwnd: HWND,
    pid: u32,
}

impl OtherStage {
    /// `pump_ms`: how often its thread takes its messages (an app busy for
    /// a moment, or a script that pumps between sleeps, is slow to take the
    /// keyboard). `shown` false: in front but never shown (see [`Stage::made`]).
    fn new(pump_ms: u64, shown: bool) -> Self {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["desk::live::stage_in_another_process", "--ignored", "--exact", "--nocapture", "--test-threads=1"])
            .env("NIGHTSKY_DESK_STAGE", pump_ms.to_string())
            .env("NIGHTSKY_DESK_STAGE_SHOWN", if shown { "1" } else { "0" })
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the stage's process");
        let out = BufReader::new(child.stdout.take().unwrap());
        let hwnd = out
            .lines()
            .map_while(Result::ok)
            // The harness puts the check's name before it on the same line.
            .find_map(|l| l.split_once("STAGE ").and_then(|(_, h)| h.split_whitespace().next()?.parse::<isize>().ok()))
            .expect("the stage's window");
        let pid = child.id();
        Self { child, hwnd: HWND(hwnd as *mut _), pid }
    }
}

impl Drop for OtherStage {
    /// Its input closes and it ends.
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The other process's side of [`OtherStage`]: a plain window, its handle
/// said on a line, kept until its input closes (or a minute passes).
#[test]
#[ignore = "only the stage of the editor's check, started by it"]
fn stage_in_another_process() {
    use std::io::{Read, Write};
    let Some(pump_ms) = std::env::var("NIGHTSKY_DESK_STAGE").ok().and_then(|v| v.parse::<u64>().ok()) else {
        return;
    };
    let stage = Stage::made(std::env::var("NIGHTSKY_DESK_STAGE_SHOWN").as_deref() != Ok("0"));
    println!("\nSTAGE {}", stage.0.0 as isize);
    let _ = std::io::stdout().flush();
    let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let c = closed.clone();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        c.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let until = Instant::now() + Duration::from_secs(60);
    while !closed.load(std::sync::atomic::Ordering::Relaxed) && Instant::now() < until {
        pump();
        std::thread::sleep(Duration::from_millis(pump_ms));
    }
}

/// The window in front: its handle, class and process.
fn front_window() -> (HWND, String, u32) {
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: plain queries into locals.
    unsafe {
        let w = GetForegroundWindow();
        let mut class = [0u16; 64];
        let n = GetClassNameW(w, &mut class).max(0) as usize;
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        (w, String::from_utf16_lossy(&class[..n]), pid)
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        // SAFETY: the check's own window.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Opens the editor over a stage in another process, leaves it with Esc,
/// and checks the stage has the keyboard again.
fn editor_gives_the_keyboard_back(desk: &Desk, pump_ms: u64, shown: bool) {
    let stage = OtherStage::new(pump_ms, shown);
    assert_ne!(stage.pid, std::process::id(), "the stage is another process's");
    let mut tries = 0;
    while front_window().0 != stage.hwnd && tries < 10 {
        nightsky_win::focus::take_forward(stage.hwnd.0 as isize);
        std::thread::sleep(Duration::from_millis(100));
        tries += 1;
    }
    let front = || front_window().0;
    assert_eq!(front(), stage.hwnd, "the stage is in front before the editor opens");
    desk.edit();
    wait(desk, "the editor opens", 4, |s| s["editing"] == true);
    // SAFETY: a plain lookup by class.
    let page = unsafe { FindWindowW(w!("NightSkyDeskEditor"), None) }.expect("an editor page");
    eprintln!("editor open over a stage pumping every {pump_ms} ms, shown {shown}: page {:#x}", page.0 as isize);
    std::thread::sleep(Duration::from_millis(600));
    // SAFETY: Esc posted to the desk's own window (not typed anywhere).
    let _ = unsafe { PostMessageW(Some(page), WM_KEYDOWN, WPARAM(0x1B), LPARAM(0)) };
    // Closing never waits on the app.
    wait(desk, "Esc leaves the editor", 2, |s| s["editing"] == false);
    // The keyboard goes back to the window that had it, not the desktop
    // or the next window down: watched for a second, it must end there.
    let started = Instant::now();
    let mut seen: Vec<(u128, String, u32)> = Vec::new();
    while started.elapsed() < Duration::from_secs(1) {
        let (w, class, pid) = front_window();
        let class = if w == stage.hwnd { "the stage".to_string() } else { class };
        if seen.last().is_none_or(|l| (l.1.as_str(), l.2) != (class.as_str(), pid)) {
            seen.push((started.elapsed().as_millis(), class, pid));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!("in front after Esc: {seen:?}");
    assert_eq!(front(), stage.hwnd, "the stage is in front again after Esc");
    // The pages, kept off the screens until then, are gone.
    let until = Instant::now() + Duration::from_secs(3);
    // SAFETY: a plain lookup by class.
    while unsafe { FindWindowW(w!("NightSkyDeskEditor"), None) }.is_ok() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    // SAFETY: a plain lookup by class.
    assert!(unsafe { FindWindowW(w!("NightSkyDeskEditor"), None) }.is_err(), "no page left");
    eprintln!("editor left with Esc; the stage has the keyboard again");
    drop(stage);
}

/// A 1 kHz tone of `peak` for `seconds` from this process (the approved
/// −50 dBFS check tone); false if the output refused it.
fn play_tone(seconds: f32, peak: f32) -> bool {
    use windows::Win32::Media::Audio::{AUDCLNT_SHAREMODE_SHARED, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia, eRender};
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    // SAFETY: COM calls on live interfaces; samples go in the buffer Windows lends.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(devices) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return false };
        let Ok(client) = devices.GetDefaultAudioEndpoint(eRender, eMultimedia).and_then(|d| d.Activate::<IAudioClient>(CLSCTX_ALL, None)) else { return false };
        let Ok(format) = client.GetMixFormat() else { return false };
        let (channels, rate, bits) = (usize::from((*format).nChannels), (*format).nSamplesPerSec as f32, (*format).wBitsPerSample);
        let opened = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 2_000_000, 0, format, None);
        CoTaskMemFree(Some(format as *const _));
        if opened.is_err() || bits != 32 {
            return false;
        }
        let (Ok(size), Ok(render)) = (client.GetBufferSize(), client.GetService::<IAudioRenderClient>()) else { return false };
        if client.Start().is_err() {
            return false;
        }
        let total = (seconds * rate) as u32;
        let mut made = 0u32;
        while made < total {
            let free = (size - client.GetCurrentPadding().unwrap_or(size)).min(total - made);
            if free > 0 {
                let Ok(buffer) = render.GetBuffer(free) else { break };
                let buffer = buffer.cast::<f32>();
                for i in 0..free {
                    let at = (made + i) as f32 / rate;
                    let edge = (at / 0.05).min((seconds - at) / 0.05).clamp(0.0, 1.0);
                    let sample = peak * edge * (at * 1000.0 * std::f32::consts::TAU).sin();
                    for c in 0..channels {
                        buffer.add(i as usize * channels + c).write(sample);
                    }
                }
                let _ = render.ReleaseBuffer(free, 0);
                made += free;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(200));
        let _ = client.Stop();
        true
    }
}

/// Aware of each screen's scale, as nightskyd is (else the desk reads every
/// screen at 100% and Windows scales clicks posted to it).
fn as_nightskyd() {
    // SAFETY: a process-wide setting, made before any window.
    let _ = unsafe { windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    // The shell says which screens there are only to a thread with COM.
    // SAFETY: for this check's thread, until it ends.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
}

fn widget<'a>(s: &'a Value, id: &str) -> &'a Value {
    widgets(s).into_iter().find(|w| w["widget"] == id).unwrap_or(&Value::Null)
}

/// A left click posted to the window that takes the pointer for a widget, at
/// (x, y) of its drawing's window, in pixels (not a real click anywhere).
fn click(w: &Value, x: i64, y: i64) {
    use windows::Win32::UI::WindowsAndMessaging::{WM_LBUTTONDOWN, WM_LBUTTONUP};
    let hwnd = HWND(w["pointer"].as_i64().expect("a window for the pointer") as isize as *mut _);
    let n = |a: &str, i: usize| w[a][i].as_i64().unwrap();
    let (x, y) = (x + n("window", 0) - n("hit", 0), y + n("window", 1) - n("hit", 1));
    let at = LPARAM(((y as isize) << 16) | (x as isize & 0xFFFF));
    // SAFETY: messages posted to this process's own windows.
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_LBUTTONDOWN, WPARAM(1), at);
        let _ = PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), at);
    }
}

#[test]
#[ignore = "live: draws on the real desktop and opens the editor"]
fn the_desk_reads_moves_curtains_and_edits_on_the_real_desktop() {
    let started = Instant::now();
    let desk = Check::new("whole");
    let s = wait(&desk, "the clock shows over the wallpaper as it is", 15, |s| s["layer"] == true && settled(s));
    eprintln!("shown in {} ms:\n  {}", started.elapsed().as_millis(), line(&s));

    // A picture is read once its change lands, never during it.
    let before = widgets(&s).iter().map(|w| w["rect"].clone()).collect::<Vec<_>>();
    desk.started(1.2, "C:\\check\\desk-dark-busy.png".into(), shown(true, false));
    std::thread::sleep(Duration::from_millis(1200));
    let during = desk.status_json();
    assert_eq!(widgets(&during).iter().map(|w| w["rect"].clone()).collect::<Vec<_>>(), before, "still where it was");
    desk.landed();
    let dark = wait(&desk, "it's read", 5, |s| s["screens"][0]["read"]["key"] != during["screens"][0]["read"]["key"] && s["screens"][0]["unread"] == Value::Null && settled(s));
    eprintln!("dark, busy in a corner:\n  {}", line(&dark));
    let light_of = |w: &Value| nightsky_theme::luminance(u32::from_str_radix(w["ink"].as_str().unwrap().trim_start_matches('#'), 16).unwrap());
    for w in widgets(&dark) {
        assert!(light_of(w) > 0.4, "light text on a dark picture: {w}");
        assert!(w["contrast"].as_f64().unwrap() >= 3.0, "{w}");
    }
    desk.started(1.2, "C:\\check\\desk-light-calm.png".into(), shown(false, true));
    std::thread::sleep(Duration::from_millis(1300));
    desk.landed();
    let light = wait(&desk, "the light one is read", 5, |s| s["screens"][0]["read"]["key"] != dark["screens"][0]["read"]["key"] && s["screens"][0]["unread"] == Value::Null && settled(s));
    eprintln!("light, calm:\n  {}", line(&light));
    for w in widgets(&light) {
        assert!(light_of(w) < 0.2, "dark text on a light picture: {w}");
        assert!(w["contrast"].as_f64().unwrap() >= 3.0, "{w}");
    }

    // The curtain, and stepping aside.
    desk.curtain(Some(true));
    wait(&desk, "the curtain", 2, |s| s["curtain"] == true);
    desk.curtain(None);
    wait(&desk, "the curtain away", 2, |s| s["curtain"] == false);

    // The editor, over a stage in another process (an app, as far as the
    // desk can tell): one that takes its messages at once, one that takes
    // them only every 400 ms, and one in front but never shown (a program
    // started hidden, as a review's script stage is).
    for (pump_ms, shown) in [(10, true), (400, true), (10, false)] {
        editor_gives_the_keyboard_back(&desk, pump_ms, shown);
    }
    eprintln!("private memory {} KB", private_kb());
}

/// What the settings app is told and what's on the screens are one list,
/// whatever is done, and the same after a restart.
#[test]
#[ignore = "live: shows widgets on the real desktop"]
fn the_list_told_is_what_is_on_the_desktop() {
    let mut desk = Check::new("truth");
    wait(&desk, "the clock shows", 15, |s| s["layer"] == true && settled(s));
    let ids = |v: &Value, key: &str| {
        let mut l: Vec<(u64, String)> = v["screens"][0]["widgets"].as_array().into_iter().flatten().map(|w| (w["id"].as_u64().unwrap(), w[key].as_str().unwrap().to_string())).collect();
        l.sort();
        l
    };
    let same = |desk: &Check, what: &str| {
        let told = desk.asked(Ask::List);
        assert_eq!(told["on"], true);
        let l = ids(&told, "kind");
        wait(desk, what, 4, |s| ids(s, "widget") == l && (l.is_empty() || settled(s)));
        told
    };
    let mut told = same(&desk, "at the start");
    let kinds = ["clock/date", "weather/now", "day/today", "day/todo", "pc/lines", "music/buttons", "more/moon", "more/words", "more/panel"];
    let mut r = 0x2545_F491u32;
    let mut any = |n: usize| {
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        r as usize % n
    };
    for n in 0..60 {
        let l = ids(&told, "kind");
        let id = (!l.is_empty()).then(|| l[any(l.len())].0);
        let what = match (any(8), id) {
            (0..=2, _) | (_, None) => Do::Add { kind: kinds[any(kinds.len())].into(), at: None },
            (3, Some(id)) => Do::Remove { id },
            (4, Some(id)) => Do::Twin { id },
            (5, _) => Do::Undo,
            (6, _) => Do::Redo,
            (_, Some(id)) => Do::Zoom { id, zoom: 0.6 + any(10) as f32 / 10.0, hold: false },
        };
        let said = format!("step {n}: {what:?}");
        desk.does(what);
        told = same(&desk, &said);
    }
    assert_eq!(desk.asked(Ask::Save { screen: None, name: "Mine".into() })["ok"], true);
    let l = ids(&told, "kind");
    desk.does(Do::Ready { name: "Working day".into() });
    assert_ne!(ids(&same(&desk, "a ready-made one"), "kind"), l);
    assert_eq!(desk.asked(Ask::Load { screen: None, name: "Mine".into() })["ok"], true);
    told = same(&desk, "the saved one");
    assert_eq!(ids(&told, "kind").len(), l.len());
    // Off and on again, then a restart.
    desk.update(Settings { on: false, ..Settings::default() });
    wait(&desk, "off", 3, |s| s["on"] == false && widgets(s).is_empty());
    assert_eq!(desk.asked(Ask::List)["screens"], json!([]));
    desk.update(Settings { calendar_set: true, ..Settings::default() });
    let l = ids(&told, "kind");
    assert_eq!(ids(&same(&desk, "on again"), "kind"), l);
    std::thread::sleep(Duration::from_millis(1500));
    desk.again();
    wait(&desk, "it starts again", 15, |s| s["layer"] == true && settled(s));
    assert_eq!(ids(&same(&desk, "after a restart"), "kind"), l);
    eprintln!("60 steps, saved, loaded, off and on, restarted: one list of {}", l.len());
}

#[test]
#[ignore = "shows widgets on the real desktop and plays a quiet tone; run under the screen lock"]
fn music_weather_meetings_and_clicks_on_the_real_desktop() {
    use super::feed::{self, Ask as Asked, Meet, Playing, Sky};
    // What widgets ask is written down here, never sent to a player.
    let asked: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let log = asked.clone();
    feed::on_ask(move |a| {
        log.lock().unwrap().push(match a {
            Asked::Media(c) => format!("media {c:?}"),
            Asked::Open(l) => format!("open {l}"),
            Asked::Run { what, to } => format!("run {} {to}", what.word()),
            Asked::Panel => "panel".into(),
        })
    });
    let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_string();
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let forecast = super::sky::parse(include_bytes!("sky_j1.json"), 12).expect("the fixture parses");
    feed::set_sky(Sky::Got { forecast, at: Instant::now() });
    feed::set_meetings(vec![Meet { title: "Check meeting".into(), start: unix + 5 * 60, end: unix + 35 * 60, link: Some("https://meet.example/check".into()) }]);
    let mut px = Vec::new();
    for y in 0..96u32 {
        for x in 0..96u32 {
            px.extend_from_slice(&[(x * 2) as u8, (y * 2) as u8, 160, 255]);
        }
    }
    feed::set_playing(Some(Playing {
        title: "Check tone".into(),
        artist: "This test".into(),
        app: "nightskyd test".into(),
        app_id: me.clone(),
        playing: true,
        position: Some(0.0),
        duration: Some(30.0),
        read: Instant::now(),
        art: Some(Arc::new(crate::island::Art { pixels: px, width: 96, height: 96 })),
    }));

    let desk = Check::new("feeds");
    let ids = desk.only(&["clock/date", "sound/bars", "weather/now", "day/next"]);
    let s = wait(&desk, "all four widgets show", 15, |s| s["layer"] == true && widgets(s).len() == 4 && settled(s));
    eprintln!("four:\n  {}", line(&s));
    assert_eq!(s["weather"]["place"], "Lisbon", "the weather handed in, not fetched");
    assert_eq!(s["meetings"], 1);

    // The spectrum listens to this process alone.
    let s = wait(&desk, "the spectrum listens to this app", 3, |s| s["spectrum"]["app"] == me.as_str());
    assert_eq!(s["spectrum"]["pid"], std::process::id(), "this process, not the whole output");
    let quiet = s["spectrum"]["peak"].as_f64().unwrap_or(1.0);
    let tone = std::thread::spawn(|| play_tone(2.0, 0.003_162));
    let heard = wait(&desk, "the spectrum hears the tone", 3, |s| s["spectrum"]["peak"].as_f64().unwrap_or(0.0) > 0.1);
    eprintln!("before the tone peak {quiet}, during it {}", heard["spectrum"]["peak"]);
    assert!(tone.join().unwrap(), "the output refused the tone");
    let after = wait(&desk, "the bands fall after it", 4, |s| s["spectrum"]["peak"].as_f64().unwrap_or(1.0) < 0.05);

    let wait_for = |want: &[&str]| {
        let t = Instant::now();
        while asked.lock().unwrap().len() < want.len() && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(std::mem::take(&mut *asked.lock().unwrap()), want);
    };
    let middle = |w: &Value| (w["window"][2].as_i64().unwrap() / 2, w["window"][3].as_i64().unwrap() / 2);
    // A click on a widget does nothing until something is chosen for it.
    let clock = widget(&after, "clock/date").clone();
    let (x, y) = middle(&clock);
    click(&clock, x, y);
    wait_for(&[]);
    for (key, value) in [("click", json!("web")), ("to", json!("example.com"))] {
        desk.does(Do::Set { id: Some(ids[0]), key: key.into(), value, hold: false });
    }
    let s = wait(&desk, "it's drawn again", 3, settled);
    click(widget(&s, "clock/date"), x, y);
    wait_for(&["run web example.com"]);
    // The curtain: nothing is clicked through it.
    desk.curtain(Some(true));
    let s = wait(&desk, "the curtain", 2, |s| s["curtain"] == true);
    click(widget(&s, "clock/date"), x, y);
    wait_for(&[]);
    desk.curtain(Some(false));
    // The music's buttons, and joining a meeting five minutes ahead: every
    // spot of them is tried, and each thing they do is asked for.
    desk.does(Do::Kind { id: ids[1], kind: "music/buttons".into() });
    let s = wait(&desk, "the buttons", 3, |s| widget(s, "music/buttons") != &Value::Null && settled(s));
    let mut did = std::collections::BTreeSet::new();
    for id in ["music/buttons", "day/next"] {
        let w = widget(&s, id).clone();
        let (ww, wh) = (w["window"][2].as_i64().unwrap(), w["window"][3].as_i64().unwrap());
        for y in (0..wh).step_by(9) {
            for x in (0..ww).step_by(9) {
                click(&w, x, y);
            }
        }
        std::thread::sleep(Duration::from_millis(700));
        did.extend(std::mem::take(&mut *asked.lock().unwrap()));
    }
    eprintln!("asked: {did:?}");
    assert_eq!(did.into_iter().collect::<Vec<_>>(), ["media Next", "media Previous", "media Toggle", "open https://meet.example/check"]);

    // Nothing playing: nothing listens.
    feed::set_playing(None);
    wait(&desk, "the spectrum stops", 5, |s| s["spectrum"] == Value::Null);
    eprintln!("private memory {} KB", private_kb());
}

/// A picture `pw` wide in the screen's shape with a slim figure across the
/// clock's right part (`at`, screen pixels) and its head above, and the
/// figure's cutout (straight BGRA: the figure, the rest clear).
fn figure(at: (f32, f32, f32, f32), screen: (i32, i32), pw: u32) -> (Vec<u8>, Vec<u8>, u32, u32) {
    let ph = (pw as f32 * screen.1 as f32 / screen.0 as f32) as u32;
    let k = pw as f32 / screen.0 as f32;
    let (cx, cy) = ((at.0 + at.2 * 0.78) * k, (at.1 + at.3 / 2.0) * k);
    let body = (pw as f32 * 0.04).max(8.0);
    let mut px = vec![0u8; (pw * ph * 4) as usize];
    let mut cut = vec![0u8; (pw * ph * 4) as usize];
    for y in 0..ph {
        for x in 0..pw {
            let (fx, fy) = (x as f32, y as f32);
            let v = fy / ph as f32;
            let mut c = [150.0, 200.0 - 40.0 * v, 235.0 - 60.0 * v];
            let head = (fx - cx).powi(2) + (fy - (cy - body * 1.4)).powi(2) < (body * 0.8).powi(2);
            let torso = (fx - cx).abs() < body / 2.0 && fy > cy - body * 0.6 && fy < ph as f32 * 0.98;
            if head {
                c = [110.0, 150.0, 210.0];
            } else if torso {
                c = [60.0, 40.0, 190.0];
            }
            let i = ((y * pw + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[c[0] as u8, c[1] as u8, c[2] as u8, 255]);
            if head || torso {
                cut[i..i + 4].copy_from_slice(&[c[0] as u8, c[1] as u8, c[2] as u8, 255]);
            }
        }
    }
    (px, cut, pw, ph)
}

/// Your own cutout on the real desktop, kept in a folder of the check's own:
/// a test figure's picture handed in as the wall hands one, its cutout
/// chosen through the channel's path, and a clock set behind the scenery is
/// drawn there; the wall's transitions get the figure's mask; forgotten, the
/// clock is in front again. The wallpaper itself is never changed.
#[test]
#[ignore = "live: shows the clock on the real desktop; run under the screen lock"]
fn the_clock_goes_behind_your_own_cutout_on_the_real_desktop() {
    use super::cutout;
    let desk = Check::new("cutout");
    cutout::use_dir(desk.dir.join("cutouts"));
    let id = desk.only(&["clock/date"])[0];
    let s = wait(&desk, "the clock shows", 15, |s| s["layer"] == true && widgets(s).len() == 1 && settled(s));
    let clock = widget(&s, "clock/date");
    let n = |i: usize| clock["rect"][i].as_f64().unwrap() as f32;
    let scale = s["screens"][0]["scale"].as_f64().unwrap() as f32;
    let at = (n(0) * scale, n(1) * scale, n(2) * scale, n(3) * scale);
    // The figure's picture, as a file and as the wall hands it over.
    let monitors = nightsky_win::wallpaper::monitors();
    let m = &monitors[0];
    let screen = (m.rect.2, m.rect.3);
    let (px, cut, pw, ph) = figure(at, screen, 1280);
    let file = desk.dir.join("desk-figure.png");
    nightsky_win::image::save_png(&file, &px, pw, ph).unwrap();
    let png = desk.dir.join("desk-figure-cutout.png");
    nightsky_win::image::save_png(&png, &cut, pw, ph).unwrap();
    let premultiplied = Arc::new(px);
    let shown: Vec<crate::wall::Shown> = monitors
        .iter()
        .map(|m| {
            let (w, h) = (m.rect.2, m.rect.3);
            crate::wall::Shown { screen: m.id.clone(), rect: (m.rect.0, m.rect.1, w, h), pixels: premultiplied.clone(), width: pw, height: ph, place: fit::Place { dst: fit::Rect::new(0.0, 0.0, f64::from(w), f64::from(h)), tile: false } }
        })
        .collect();
    let path = file.display().to_string();
    let key = cutout::key_of(&path).unwrap();

    desk.started(0.4, path.clone(), shown);
    std::thread::sleep(Duration::from_millis(450));
    desk.landed();
    let s = wait(&desk, "the figure is read once it landed", 5, |s| key.starts_with(s["screens"][0]["read"]["key"].as_str().unwrap_or("-")) && settled(s));
    eprintln!("read in {} ms", s["screens"][0]["read"]["ms"]);
    assert_eq!(s["screens"][0]["read"]["scenery"], false, "no cutout yet");

    let asked = Instant::now();
    cutout::ask(cutout::Target::Picture(path.clone()), Some(png.clone()));
    wait(&desk, "the cutout is used", 10, |s| s["screens"][0]["read"]["scenery"] == true && settled(s));
    eprintln!("cutout used {} ms after asking", asked.elapsed().as_millis());
    assert_eq!(desk.does(Do::Behind { id, on: true })["error"], Value::Null);
    let s = wait(&desk, "the clock goes behind", 5, |s| widget(s, "clock/date")["behind"] == true && settled(s));
    eprintln!("  {}", line(&s));
    assert_eq!(s["screens"][0]["read"]["subject_pixels"], true, "the subject's own pixels are ready to draw");
    let st = cutout::status_json();
    assert_eq!(st["last"]["error"], Value::Null, "{st}");
    assert_eq!(st["kept"], 1);
    let mask = cutout::for_wall(&file).expect("a mask for the wall");
    assert!(mask.usable() && mask.subject().is_some());
    eprintln!("private memory with the cutout: {} KB", private_kb());

    cutout::ask(cutout::Target::Picture(path.clone()), None);
    // It's still meant to be behind, but nothing covers it now.
    wait(&desk, "the clock is whole again", 10, |s| s["screens"][0]["read"]["scenery"] == false && settled(s));
    assert!(cutout::for_wall(&file).is_none());
}

/// Pictures for the gallery, of everything there is, on the wallpaper as it
/// is now: how long each takes. Written to `NIGHTSKY_PICTURES` if it's set.
#[test]
#[ignore = "live: reads the wallpaper and shows a clock on the real desktop"]
fn the_gallery_has_a_picture_of_everything() {
    use base64::Engine as _;
    let desk = Check::new("gallery");
    wait(&desk, "the clock shows", 15, |s| s["layer"] == true && settled(s));
    let all = desk.asked(Ask::Kinds);
    let names = |k: &str| -> Vec<String> { all[k].as_array().unwrap().iter().map(|v| v.as_str().or(v["id"].as_str()).or(v["name"].as_str()).unwrap().to_string()).collect() };
    let mut of: Vec<(String, Of)> = names("kinds").into_iter().map(|n| (n.clone(), Of::Kind(n))).collect();
    of.extend(names("presets").into_iter().map(|n| (n.clone(), Of::Preset { name: n, id: None })));
    of.extend(names("faces").into_iter().map(|n| (n.clone(), Of::Face { name: n, id: None })));
    of.extend(names("ready").into_iter().map(|n| (n.clone(), Of::Ready(n))));
    of.push(("now".into(), Of::Now));
    let into = std::env::var("NIGHTSKY_PICTURES").ok().map(PathBuf::from);
    let mut times = Vec::new();
    for (name, of) in of {
        let t = Instant::now();
        let v = desk.asked(Ask::Picture { of, size: (360, 208) });
        times.push(t.elapsed().as_millis());
        assert_eq!(v["ok"], true, "{name}: {v}");
        let png = base64::engine::general_purpose::STANDARD.decode(v["png"].as_str().unwrap()).unwrap();
        assert!(png.len() > 500, "{name}");
        if let Some(d) = &into {
            std::fs::write(d.join(format!("tile-{}.png", name.replace(['/', ' '], "-"))), png).unwrap();
        }
    }
    let (n, first) = (times.len(), times[0]);
    times.sort_unstable();
    eprintln!("{n} pictures: the first {first} ms, then {} ms in the middle and {} ms at most; private memory {} KB", times[n / 2], times[n - 1], private_kb());
}

/// This process's cycles so far.
fn cycles() -> u64 {
    let mut c = 0;
    // SAFETY: fills a local for this process.
    unsafe { windows::Win32::System::WindowsProgramming::QueryProcessCycleTime(windows::Win32::System::Threading::GetCurrentProcess(), &mut c) }.unwrap();
    c
}

/// What the desk costs at rest, by kind of widget, in percent of one core.
/// Other people's windows may lie over the desktop: the desk draws all the
/// same, as it does under a window that isn't maximized.
#[test]
#[ignore = "live: shows widgets on the real desktop for a minute and measures"]
fn what_widgets_cost_at_rest() {
    as_nightskyd();
    let (c, t, mut k) = (cycles(), Instant::now(), 0u64);
    while t.elapsed() < Duration::from_millis(400) {
        k = std::hint::black_box(k.wrapping_mul(3) + 1);
    }
    let core = (cycles() - c) as f64 / t.elapsed().as_secs_f64();
    super::feed::set_sky(super::feed::Sky::Got { forecast: super::sky::parse(include_bytes!("sky_j1.json"), 12).unwrap(), at: Instant::now() });
    let desk = Check::new("cost");
    wait(&desk, "the clock shows", 15, |s| s["layer"] == true && settled(s));
    let six = ["clock/date", "date/month", "weather/now", "day/todo", "more/moon", "more/words"];
    // The last: music shown while a player says it plays, though nothing sounds.
    let sets: [(&str, &[&str]); 5] = [("none", &[]), ("one clock", &six[..1]), ("six ordinary widgets", &six), ("the PC's meters", &["pc/lines"]), ("music, in silence", &["sound/bars"])];
    for (n, (name, kinds)) in sets.iter().enumerate() {
        if n + 1 == sets.len() {
            super::feed::set_playing(Some(super::feed::Playing { title: "Check".into(), artist: "Check".into(), app: "Check".into(), app_id: "nightsky-check".into(), playing: true, position: None, duration: None, read: Instant::now(), art: None }));
        }
        desk.only(kinds);
        std::thread::sleep(Duration::from_millis(2500));
        let count = |s: &Value| (s["wakes"].as_u64().unwrap_or(0), s["draws"].as_u64().unwrap_or(0));
        let now = || {
            desk.asked(Ask::List);
            std::thread::sleep(Duration::from_millis(200));
            count(&desk.status_json())
        };
        let (before, c, t) = (now(), cycles(), Instant::now());
        std::thread::sleep(Duration::from_secs(7));
        let used = (cycles() - c) as f64 / t.elapsed().as_secs_f64() / core * 100.0;
        let after = now();
        eprintln!("{name}: {used:.3} % of one core, woke {} times, drew {}", after.0 - before.0, after.1 - before.1);
    }
}

/// The same after a while, on the wallpaper that's there: six ordinary
/// widgets, one of them on glass, now, 75 s and 150 s on. Something left
/// waiting for a moment that has passed shows only later.
#[test]
#[ignore = "live: shows widgets on the real desktop for three minutes and measures"]
fn what_widgets_cost_later() {
    as_nightskyd();
    let (c, t, mut k) = (cycles(), Instant::now(), 0u64);
    while t.elapsed() < Duration::from_millis(400) {
        k = std::hint::black_box(k.wrapping_mul(3) + 1);
    }
    let core = (cycles() - c) as f64 / t.elapsed().as_secs_f64();
    super::feed::set_sky(super::feed::Sky::Got { forecast: super::sky::parse(include_bytes!("sky_j1.json"), 12).unwrap(), at: Instant::now() });
    let desk = Check::new("later");
    wait(&desk, "the clock shows", 15, |s| s["layer"] == true && settled(s));
    let ids = desk.only(&["clock/date", "date/month", "weather/now", "day/todo", "more/moon", "more/words"]);
    desk.does(Do::Preset { id: Some(ids[1]), name: "Frosted glass".into() });
    std::thread::sleep(Duration::from_millis(2500));
    let began = Instant::now();
    for at in [0, 75, 150] {
        std::thread::sleep(Duration::from_secs(at).saturating_sub(began.elapsed()));
        let (c, t) = (cycles(), Instant::now());
        std::thread::sleep(Duration::from_secs(20));
        let used = (cycles() - c) as f64 / t.elapsed().as_secs_f64() / core * 100.0;
        let s = desk.status_json();
        eprintln!("at {at} s: {used:.3} % of one core, read {}, widgets {}", s["screens"][0]["read"], s["screens"][0]["widgets"].as_array().map_or(0, Vec::len));
    }
}

/// The longest a clock with seconds stood still, in milliseconds, watched for
/// `secs` seconds from now.
fn longest_stand(desk: &Desk, secs: u64) -> u128 {
    let drawn = || desk.status_json()["draws"].as_u64().unwrap();
    let end = Instant::now() + Duration::from_secs(secs);
    let (mut last, mut at, mut longest, mut looked) = (drawn(), Instant::now(), 0, Instant::now());
    // How long this thread itself was held up: the whole PC was, then.
    let mut held = 0;
    while Instant::now() < end {
        pump();
        std::thread::sleep(Duration::from_millis(20));
        held = held.max(looked.elapsed().as_millis());
        looked = Instant::now();
        let n = drawn();
        if n != last {
            if at.elapsed() > Duration::from_millis(1100) {
                let t = nightsky_win::locale::now();
                eprintln!("  drawn at :{:02}.{:03}, {} ms after the last; this thread was held up for {held} ms at most", t.second, t.ms, at.elapsed().as_millis());
            }
            (last, at, held) = (n, Instant::now(), 0);
        }
        longest = longest.max(at.elapsed().as_millis());
    }
    longest
}

/// A clock with seconds on the real desktop for three minutes, through what
/// once left it standing until the next minute: it never stands for more than
/// a second and a half while it can be seen, and isn't drawn while it can't.
#[test]
#[ignore = "live: shows a clock on the real desktop for three minutes and opens the editor"]
fn seconds_never_stand_still() {
    let desk = Check::new("seconds");
    let id = desk.only(&["clock/outline"])[0];
    desk.does(Do::Set { id: Some(id), key: "seconds".into(), value: json!(true), hold: false });
    let s = wait(&desk, "the clock shows", 15, |s| s["layer"] == true && settled(s));
    // A pixel at each screen's corner, for the screens as the desk knows them.
    let screens: Vec<isize> = s["screens"].as_array().unwrap().iter().map(|s| [0, 1].map(|n| s["rect"][n].as_i64().unwrap() as i32)).map(|[x, y]| super::host::monitor_at((x, y, x + 1, y + 1))).collect();
    assert!(!screens.is_empty());
    let goes = |what: &str, secs: u64| {
        let ms = longest_stand(&desk, secs);
        eprintln!("{what}: watched for {secs} s, stood still for {ms} ms at most");
        assert!(ms <= 1500, "{what}: stood still for {ms} ms");
    };
    for times in 1..=4 {
        desk.covered(screens.clone());
        std::thread::sleep(Duration::from_millis(300));
        let before = desk.status_json()["draws"].clone();
        std::thread::sleep(Duration::from_millis(2500));
        let after = desk.status_json();
        assert_eq!(after["draws"], before, "drawn under a window: {screens:?} are covered, of {after}");
        desk.covered(Vec::new());
        goes(&format!("uncovered, {times}"), 8);
    }
    let stage = Stage::made(true);
    for by_panel in [false, true] {
        desk.edit();
        wait(&desk, "the editor opens", 4, |s| s["editing"] == true);
        std::thread::sleep(Duration::from_millis(1500));
        if by_panel {
            desk.asked(Ask::Close);
        } else {
            // SAFETY: Esc posted to the desk's own window (not typed anywhere).
            let page = unsafe { FindWindowW(w!("NightSkyDeskEditor"), None) }.expect("an editor page");
            // SAFETY: as above.
            let _ = unsafe { PostMessageW(Some(page), WM_KEYDOWN, WPARAM(0x1B), LPARAM(0)) };
        }
        wait(&desk, "the editor closes", 4, |s| s["editing"] == false);
        goes(if by_panel { "closed from the side panel" } else { "closed with Esc" }, 10);
    }
    drop(stage);
    let light = shown(false, true);
    assert_eq!(light.len(), screens.len());
    desk.started(1.2, "C:\\check\\desk-seconds.png".into(), light);
    goes("while the wallpaper changes", 2);
    desk.landed();
    goes("on another wallpaper", 10);
    desk.step_aside(super::Aside::Idle, true);
    std::thread::sleep(Duration::from_secs(2));
    desk.step_aside(super::Aside::Idle, false);
    goes("after the idle screen", 10);
    goes("at rest", 65);
}

/// The app's page at `npm run dev` with `?window=widgets`, on this desk
/// instead of the running Project Night Sky's: its requests come over localhost. Ends
/// with `{"do":"stop"}`, or after `NIGHTSKY_SERVE` seconds.
#[test]
#[ignore = "opens the editor on the real desktop, for the app's page in a browser"]
fn the_panel_in_a_browser() {
    use std::io::{Read, Write};
    let desk = Check::new("panel");
    let door = std::net::TcpListener::bind("127.0.0.1:1521").unwrap();
    door.set_nonblocking(true).unwrap();
    let end = Instant::now() + Duration::from_secs(std::env::var("NIGHTSKY_SERVE").ok().and_then(|s| s.parse().ok()).unwrap_or(600));
    while Instant::now() < end {
        pump();
        let Ok((mut line, _)) = door.accept() else {
            std::thread::sleep(Duration::from_millis(4));
            continue;
        };
        let _ = line.set_nonblocking(false);
        let _ = line.set_read_timeout(Some(Duration::from_secs(2)));
        let (mut got, mut buf) = (Vec::new(), [0u8; 8192]);
        let body = loop {
            let Ok(n) = line.read(&mut buf) else { break None };
            got.extend_from_slice(&buf[..n]);
            if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&got[..at]).to_ascii_lowercase();
                let long: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                if got.len() >= at + 4 + long {
                    break Some(got[at + 4..].to_vec());
                }
            }
            if n == 0 {
                break None;
            }
        };
        let m: Value = body.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        let answer = match m["do"].as_str() {
            Some("stop") => return,
            Some("edit") => {
                desk.edit();
                json!({ "ok": true })
            }
            _ => Ask::of(&m).map_or_else(|| json!({ "ok": false, "error": "Not understood" }), |a| desk.asked(a)),
        };
        let text = answer.to_string();
        let _ = write!(line, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
    }
}

/// The side panel's own window, from a development build of the app
/// (`NIGHTSKY_APP`, with its pages at `npm run dev`), on this desk by a
/// channel of the check's own (`NIGHTSKY_PIPE`, set for this check too).
#[test]
#[ignore = "opens the editor and the app on the real desktop"]
fn the_side_panel_stands_beside() {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetForegroundWindow, GetWindowLongW, GetWindowRect, IsWindowVisible};
    let app = std::env::var("NIGHTSKY_APP").expect("NIGHTSKY_APP: nightsky-settings.exe");
    assert!(std::env::var("NIGHTSKY_PIPE").is_ok_and(|p| p.starts_with("check")), "a channel of its own");
    let desk = Check::new("beside");
    let (tx, asks) = std::sync::mpsc::channel::<(u64, Value)>();
    let tx = std::sync::Mutex::new(tx);
    let ipc = nightsky_ipc::Server::start(
        move |client, _, m| {
            let _ = tx.lock().unwrap().send((client, m));
        },
        |e| println!("channel: {e}"),
    )
    .unwrap();
    let mut told = Value::Null;
    // Answers the app for a while, or until something is so.
    let mut serve = |ms: u64, so: &dyn Fn() -> bool| {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            pump();
            while let Ok((client, m)) = asks.recv_timeout(Duration::from_millis(5)) {
                match m["op"].as_str() {
                    Some("widgets") => {
                        let answer = Ask::of(&m).map_or_else(|| json!({ "ok": false }), |a| desk.asked(a));
                        ipc.send(client, &json!({ "type": "widgets", "answer": answer, "re": m["re"] }));
                    }
                    Some("status") => ipc.send(client, &json!({ "type": "status" })),
                    _ => {}
                }
            }
            let list = desk.asked(Ask::List);
            if list != told {
                ipc.broadcast("widgets", &json!({ "type": "widgets", "list": list }));
                told = list;
            }
            if so() {
                return true;
            }
        }
        false
    };
    let first = desk.does(Do::Ready { name: "Working day".into() });
    assert_eq!(first["ok"], true, "{first}");
    desk.edit();
    serve(1500, &|| false);
    let editor = unsafe { GetForegroundWindow() };
    let mut child = std::os::windows::process::CommandExt::creation_flags(std::process::Command::new(app).arg("--widgets"), 0x0800_0000).spawn().unwrap();
    let panel = || unsafe { FindWindowW(None, w!("Widget editor")) }.ok();
    let seen = || panel().is_some_and(|h| unsafe { IsWindowVisible(h) }.as_bool());
    let rect = || {
        let mut r = RECT::default();
        unsafe { GetWindowRect(panel().unwrap(), &mut r) }.unwrap();
        r
    };
    let began = Instant::now();
    let there = serve(20_000, &seen);
    println!("the panel shows after {} ms", began.elapsed().as_millis());
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert!(there, "no panel");
        serve(2500, &|| false);
        let screen = desk.asked(Ask::List)["screens"][0].clone();
        let wide = screen["rect"][2].as_i64().unwrap() as i32;
        let r = rect();
        println!("it stands at {r:?} of {wide}");
        assert!(r.left > wide / 2 && r.right <= wide, "on the right");
        assert_ne!(unsafe { GetWindowLongW(panel().unwrap(), GWL_EXSTYLE) } & 0x8, 0, "above the editor");
        let front = unsafe { GetForegroundWindow() };
        println!("in front: the editor {}, the panel {}", front == editor, front == panel().unwrap());
        assert!(front == editor, "the editor keeps the keyboard");
        if let Ok(dir) = std::env::var("NIGHTSKY_PICTURES") {
            println!("window {}", panel().unwrap().0 as isize);
            let _ = std::fs::write(PathBuf::from(dir).join("panel.txt"), (panel().unwrap().0 as isize).to_string());
            serve(6000, &|| false);
        }
        // One chosen under it: it goes to the other side.
        let ws = screen["widgets"].as_array().unwrap().clone();
        let id = ws.iter().max_by_key(|w| w["rect"][0].as_f64().unwrap() as i64).unwrap()["id"].as_u64().unwrap();
        let name = screen["screen"].as_str().unwrap().to_string();
        desk.asked(Ask::of(&json!({ "do": "choose", "screen": name, "id": id })).unwrap());
        assert!(serve(3000, &|| rect().left < wide / 2), "it goes left: {:?}", rect());
        // Tried out, it's small; and big again.
        desk.asked(Ask::of(&json!({ "do": "try", "on": true })).unwrap());
        assert!(serve(3000, &|| rect().bottom - rect().top < 200), "small while trying");
        desk.asked(Ask::of(&json!({ "do": "try", "on": false })).unwrap());
        assert!(serve(3000, &|| rect().bottom - rect().top > 400), "back");
        // The editor leaves, and it with it.
        desk.asked(Ask::of(&json!({ "do": "close" })).unwrap());
        assert!(serve(3000, &|| !seen()), "it leaves with the editor");
        // Opened again while it waits.
        desk.edit();
        let again = Instant::now();
        assert!(serve(5000, &seen), "and comes back");
        println!("again after {} ms", again.elapsed().as_millis());
        desk.asked(Ask::of(&json!({ "do": "close" })).unwrap());
        serve(1000, &|| !seen());
    }));
    let _ = child.kill();
    let _ = child.wait();
    if let Err(e) = done {
        std::panic::resume_unwind(e);
    }
}
