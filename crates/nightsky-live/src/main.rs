//! Project Night Sky's live wallpapers, in their own process.
//!
//! The background app starts this, tells it what each screen should show and
//! whether it runs, holds or freezes, and watches it. Its windows sit on the
//! desktop under the icons (`nightsky_win::desktop_layer`); it draws on its
//! own thread. If its window thread ever stalls, it exits at once: its
//! windows are attached to Explorer's desktop, and only their end frees it.

#![windows_subsystem = "windows"]

mod proto;
mod render;
mod scenes;
mod video;

use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nightsky_win::desktop_layer::{Child, Host, Layer, Note, Rect, Wanted};
use serde_json::{Value, json};

use proto::{In, Look, Mode, Screen};
use render::{Cmd, Renderer, Said, Spec};
use scenes::Frame;

enum Event {
    App(In),
    AppGone,
    Layer(Note),
    Render(Said),
    Tick,
}

/// The channel back to the background app.
#[derive(Clone)]
struct Out(Arc<Mutex<Option<nightsky_ipc::Client>>>);

impl Out {
    fn say(&self, name: &str, rest: Value) {
        if let Some(c) = self.0.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
            let _ = c.send(&proto::note(name, rest));
        }
    }
}

fn single_instance() -> bool {
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    // SAFETY: a named mutex, held (leaked) for the life of the process.
    unsafe {
        let made = CreateMutexW(None, true, windows::core::w!("Local\\NightSky-live"));
        made.is_ok() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}

fn still_path(key: u64, n: u32) -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Project Night Sky").join("wallpaper").join("still");
    std::fs::create_dir_all(&dir).ok()?;
    // Two names in turn: Windows keeps a wallpaper by its path.
    Some(dir.join(format!("{key:016x}-{}.jpg", n % 2)))
}

/// The PC's state for the HUD: (cpu 0–1, battery 0–1 or -1, charging).
struct Pc {
    last: Option<(u64, u64)>,
}

impl Pc {
    fn read(&mut self) -> (f32, f32, bool) {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        use windows::Win32::System::Threading::GetSystemTimes;
        let ft = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        let mut cpu = 0.0;
        // SAFETY: plain reads into our own structs.
        unsafe {
            if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
                let (i, t) = (ft(idle), ft(kernel) + ft(user));
                if let Some((li, lt)) = self.last
                    && t > lt
                {
                    cpu = 1.0 - (i.saturating_sub(li)) as f32 / (t - lt) as f32;
                }
                self.last = Some((i, t));
            }
            let mut p = SYSTEM_POWER_STATUS::default();
            if GetSystemPowerStatus(&mut p).is_ok() && p.BatteryFlag & 128 == 0 && p.BatteryLifePercent <= 100 {
                return (cpu.clamp(0.0, 1.0), p.BatteryLifePercent as f32 / 100.0, p.ACLineStatus == 1);
            }
        }
        (cpu.clamp(0.0, 1.0), -1.0, false)
    }
}

fn frame_of(look: &Look, pc: (f32, f32, bool)) -> Frame {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let fallback = ["#09060B", "#F6E7D8", "#FFB347", "#FF3A4C", "#62D0FF"];
    let c = |i: usize| look.colours[i].or_else(|| scenes::colour(fallback[i])).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    // SAFETY: a plain read of the clock.
    let t = unsafe { GetLocalTime() };
    Frame {
        screen: c(0),
        ink: c(1),
        accent: c(2),
        signal: c(3),
        cool: c(4),
        grain: look.grain,
        scanlines: look.scanlines,
        snap: if look.snap { 1.0 } else { 0.0 },
        knob: look.knob,
        sun_alt: look.sun_alt,
        sun_az: look.sun_az,
        cpu: pc.0,
        battery: pc.1,
        charging: if pc.2 { 1.0 } else { 0.0 },
        hours: t.wHour as f32,
        minutes: t.wMinute as f32,
        seconds: t.wSecond as f32,
        ..Default::default()
    }
}

struct Live {
    host: Host,
    renderer: Renderer,
    out: Out,
    screens: Vec<Screen>,
    look: Look,
    children: HashMap<u64, Child>,
    /// Screens whose current scene has drawn its first frame.
    shown: HashSet<u64>,
    /// Screens frozen into a still: no window, no drawing.
    frozen: HashSet<u64>,
    /// Stills asked for: key → (screen id, for a freeze).
    stills: HashMap<u64, (String, bool)>,
    still_count: u32,
    /// What the layer and the renderer were last told.
    told: (Vec<Wanted>, Vec<Spec>),
}

impl Live {
    fn seed(key: u64) -> f32 {
        (key % 1000) as f32 / 1000.0
    }

    /// Tells the desktop layer which windows to keep, and the renderer what
    /// to draw in them.
    fn sync(&mut self) {
        let wanted: Vec<Wanted> = self
            .screens
            .iter()
            .map(|s| (proto::key_of(&s.id), s))
            .filter(|(k, _)| !self.frozen.contains(k))
            .map(|(key, s)| Wanted { key, rect: Rect { x: s.x, y: s.y, w: s.w, h: s.h }, layer: Layer::BelowIcons, visible: self.shown.contains(&key) })
            .collect();
        if wanted != self.told.0 {
            self.host.want(wanted.clone());
            self.told.0 = wanted;
        }
        let specs: Vec<Spec> = self
            .screens
            .iter()
            .filter_map(|s| {
                let key = proto::key_of(&s.id);
                let child = self.children.get(&key).filter(|_| !self.frozen.contains(&key))?;
                Some(Spec {
                    key,
                    hwnd: child.hwnd,
                    w: s.w as u32,
                    h: s.h as u32,
                    scene: s.scene.clone(),
                    fps: if s.mode == Mode::Run { s.fps.max(1) } else { 0 },
                    scale: s.scale,
                    seed: Self::seed(key),
                })
            })
            .collect();
        if specs != self.told.1 {
            self.renderer.send(Cmd::Place(specs.clone()));
            self.told.1 = specs;
        }
    }

    fn ask_still(&mut self, id: &str, freeze: bool) {
        let key = proto::key_of(id);
        let Some(s) = self.screens.iter().find(|s| s.id == id) else { return };
        if self.stills.contains_key(&key) {
            return;
        }
        let Some(path) = still_path(key, self.still_count) else { return };
        self.still_count += 1;
        self.stills.insert(key, (id.to_string(), freeze));
        self.renderer.send(Cmd::Still { key, w: s.w as u32, h: s.h as u32, scene: s.scene.clone(), seed: Self::seed(key), path });
    }

    fn on(&mut self, e: Event) -> bool {
        match e {
            Event::AppGone | Event::App(In::Quit) => return false,
            Event::App(In::Look(l)) => {
                self.look = l;
                self.renderer.send(Cmd::Constants(frame_of(&self.look, (0.0, -1.0, false))));
            }
            Event::App(In::Still(id)) => self.ask_still(&id, false),
            Event::App(In::Video(v)) => self.renderer.send(Cmd::Video(v)),
            Event::App(In::Screens(list)) => {
                // A new scene on a screen draws its first frame again before it shows.
                for s in &list {
                    let key = proto::key_of(&s.id);
                    if self.screens.iter().find(|o| o.id == s.id).is_none_or(|o| o.scene != s.scene || (o.w, o.h) != (s.w, s.h)) {
                        self.shown.remove(&key);
                        self.frozen.remove(&key);
                    }
                    if s.mode != Mode::Freeze {
                        self.frozen.remove(&key);
                    }
                }
                self.screens = list;
                let freeze: Vec<String> = self.screens.iter().filter(|s| s.mode == Mode::Freeze && !self.frozen.contains(&proto::key_of(&s.id))).map(|s| s.id.clone()).collect();
                for id in freeze {
                    self.ask_still(&id, true);
                }
                self.sync();
            }
            Event::Layer(Note::Placed(children)) => {
                self.children = children.into_iter().map(|c| (c.key, c)).collect();
                self.sync();
            }
            Event::Layer(Note::Lost) => {
                self.children.clear();
                self.shown.clear();
                self.told.1.clear();
                self.renderer.send(Cmd::Place(Vec::new()));
                self.sync();
            }
            Event::Layer(Note::NoDesktop) => self.out.say("trouble", json!({ "said": "no desktop to draw on" })),
            Event::Layer(Note::Displays) => self.out.say("displays", json!({})),
            Event::Layer(Note::Stalled { ms }) => {
                // Our windows hold Explorer's desktop while this thread is stuck:
                // the only sure release is to go.
                self.out.say("trouble", json!({ "said": format!("window thread stalled {ms} ms; leaving") }));
                std::process::exit(3);
            }
            Event::Layer(_) => {}
            Event::Render(Said::FirstFrame(key)) => {
                self.shown.insert(key);
                self.sync();
                if let Some((id, scene)) = self.screens.iter().find(|s| proto::key_of(&s.id) == key).map(|s| (s.id.clone(), s.scene.clone())) {
                    self.out.say("first_frame", json!({ "id": id }));
                    // A still of the new scene, so Task View and the lock screen
                    // match (a video's first frame is Windows' wallpaper already).
                    if video::path_of(&scene).is_none() {
                        self.ask_still(&id, false);
                    }
                }
            }
            Event::Render(Said::Still { key, path, ok }) => {
                if let Some((id, freeze)) = self.stills.remove(&key) {
                    if ok && freeze && self.screens.iter().any(|s| s.id == id && s.mode == Mode::Freeze) {
                        self.frozen.insert(key);
                        self.sync();
                    }
                    self.out.say("still", json!({ "id": id, "path": path.to_string_lossy(), "ok": ok, "freeze": freeze }));
                }
            }
            Event::Render(Said::Trouble(t)) => self.out.say("trouble", json!({ "said": t })),
            Event::Render(Said::Lost) => {
                // Project Night Sky starts it again, on the card as it is then.
                self.out.say("trouble", json!({ "said": "the graphics card was reset; starting again" }));
                std::process::exit(6);
            }
            Event::Tick => {}
        }
        true
    }
}

fn main() {
    nightsky_win::process::keep_hooks_out();
    // SAFETY: process-wide DPI awareness, before any window.
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if !single_instance() {
        return;
    }
    let Ok(mut listen) = nightsky_ipc::Client::connect("live") else { std::process::exit(2) };
    let out = Out(Arc::new(Mutex::new(nightsky_ipc::Client::connect("live-out").ok())));
    let (tx, rx) = mpsc::channel::<Event>();

    let t = tx.clone();
    std::thread::Builder::new()
        .name("nightsky-live-listen".into())
        .spawn(move || {
            loop {
                match listen.recv() {
                    Ok(Some(v)) => {
                        if let Some(m) = proto::parse(&v) {
                            let _ = t.send(Event::App(m));
                        }
                    }
                    _ => {
                        let _ = t.send(Event::AppGone);
                        return;
                    }
                }
            }
        })
        .ok();
    let t = tx.clone();
    let Some(renderer) = Renderer::start(move |s| {
        let _ = t.send(Event::Render(s));
    }) else {
        out.say("trouble", json!({ "said": "no render thread" }));
        std::process::exit(4);
    };
    let t = Mutex::new(tx.clone());
    let Some(host) = Host::start("nightsky-live", move |n| {
        let _ = t.lock().unwrap_or_else(|p| p.into_inner()).send(Event::Layer(n));
    }) else {
        out.say("trouble", json!({ "said": "no desktop layer" }));
        std::process::exit(5);
    };
    let t = tx.clone();
    std::thread::Builder::new()
        .name("nightsky-live-tick".into())
        .spawn(move || {
            while t.send(Event::Tick).is_ok() {
                std::thread::sleep(Duration::from_secs(1));
            }
        })
        .ok();

    let mut live = Live {
        host,
        renderer,
        out: out.clone(),
        screens: Vec::new(),
        look: Look { colours: [None; 5], grain: 0.0, scanlines: 0.0, snap: false, knob: 0.5, sun_alt: 30.0, sun_az: 180.0 },
        children: HashMap::new(),
        shown: HashSet::new(),
        frozen: HashSet::new(),
        stills: HashMap::new(),
        still_count: 0,
        told: (Vec::new(), Vec::new()),
    };
    let mut pc = Pc { last: None };
    out.say("ready", json!({ "scenes": scenes::SCENES.iter().map(|s| json!({ "id": s.0, "name": s.1 })).collect::<Vec<_>>() }));
    while let Ok(e) = rx.recv() {
        if matches!(e, Event::Tick) {
            live.renderer.send(Cmd::Constants(frame_of(&live.look, pc.read())));
            continue;
        }
        if !live.on(e) {
            break;
        }
    }
    // Windows go with the host; the renderer stops on drop.
    drop(live);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    /// On the real desktop: a small window in the top-left corner, under the
    /// icons, drawn for a few seconds, then gone. Run only while holding the
    /// screen lock; it changes nothing that stays.
    #[test]
    #[ignore = "live: draws a small test window on the real desktop"]
    fn real_desktop_draws_paces_holds_and_freezes() {
        let (tx, rx) = mpsc::channel::<Event>();
        let t = tx.clone();
        let renderer = Renderer::start(move |s| {
            let _ = t.send(Event::Render(s));
        })
        .expect("renderer");
        let t = Mutex::new(tx.clone());
        let host = Host::start("nightsky-live-test", move |n| {
            let _ = t.lock().unwrap().send(Event::Layer(n));
        })
        .expect("desktop layer");
        let mut live = Live {
            host,
            renderer,
            out: Out(Arc::new(Mutex::new(None))),
            screens: Vec::new(),
            look: Look { colours: [None; 5], grain: 0.1, scanlines: 0.0, snap: false, knob: 0.5, sun_alt: 20.0, sun_az: 150.0 },
            children: HashMap::new(),
            shown: HashSet::new(),
            frozen: HashSet::new(),
            stills: HashMap::new(),
            still_count: 0,
            told: (Vec::new(), Vec::new()),
        };
        live.on(Event::App(In::Look(live.look.clone())));
        let screen = |mode: Mode, fps: u32| Screen { id: "TEST-SCREEN".into(), x: 0, y: 0, w: 320, h: 200, scene: "synth".into(), mode, fps, scale: 1.0 };
        let t0 = Instant::now();
        live.on(Event::App(In::Screens(vec![screen(Mode::Run, 30)])));
        let pump = |live: &mut Live, for_ms: u64| {
            let until = Instant::now() + Duration::from_millis(for_ms);
            let mut seen = Vec::new();
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                if let Ok(e) = rx.recv_timeout(left) {
                    match &e {
                        Event::Render(Said::FirstFrame(_)) => seen.push(format!("first frame {:?}", t0.elapsed())),
                        Event::Render(Said::Still { ok, .. }) => seen.push(format!("still ok={ok} {:?}", t0.elapsed())),
                        Event::Render(Said::Trouble(t)) => seen.push(format!("trouble {t}")),
                        Event::Layer(Note::Placed(c)) => seen.push(format!("placed {} {:?}", c.len(), t0.elapsed())),
                        _ => {}
                    }
                    live.on(e);
                }
            }
            seen
        };
        let seen = pump(&mut live, 1200);
        println!("{seen:?}");
        assert!(seen.iter().any(|s| s.starts_with("first frame")), "drew");
        // Our window sits after DefView, before WorkerW.
        let (progman, defview) = nightsky_win::desktop_layer::find_shell();
        assert!(progman != 0 && defview != 0);
        let ours = live.children.values().next().expect("placed").hwnd;
        let order = {
            use windows::Win32::UI::WindowsAndMessaging::{GW_HWNDNEXT, GetWindow};
            let mut after_defview = false;
            let mut w = windows::Win32::Foundation::HWND(defview as *mut c_void);
            // SAFETY: plain window walking.
            unsafe {
                while let Ok(n) = GetWindow(w, GW_HWNDNEXT) {
                    if n.is_invalid() {
                        break;
                    }
                    if n.0 as isize == ours {
                        after_defview = true;
                        break;
                    }
                    w = n;
                }
            }
            after_defview
        };
        assert!(order, "under the icons");
        // Pacing: about 30 a second.
        let a = render::PRESENTS.load(Ordering::Relaxed);
        pump(&mut live, 2000);
        let per_s = (render::PRESENTS.load(Ordering::Relaxed) - a) as f64 / 2.0;
        println!("running: {per_s} presents a second");
        assert!((25.0..=33.0).contains(&per_s), "{per_s}");
        // Hold: nothing drawn.
        live.on(Event::App(In::Screens(vec![screen(Mode::Hold, 0)])));
        pump(&mut live, 200);
        let a = render::PRESENTS.load(Ordering::Relaxed);
        pump(&mut live, 1000);
        let held = render::PRESENTS.load(Ordering::Relaxed) - a;
        println!("held: {held} presents in 1 s");
        assert_eq!(held, 0);
        // Freeze: a still is written and the window goes.
        live.on(Event::App(In::Screens(vec![screen(Mode::Freeze, 0)])));
        let seen = pump(&mut live, 1500);
        println!("{seen:?}");
        assert!(seen.iter().any(|s| s.starts_with("still ok=true")));
        assert!(live.frozen.contains(&proto::key_of("TEST-SCREEN")));
        pump(&mut live, 300);
        assert!(live.host.children().is_empty(), "the frozen screen's window is gone");
        let path = still_path(proto::key_of("TEST-SCREEN"), 0).unwrap();
        println!("still {} bytes", std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(still_path(proto::key_of("TEST-SCREEN"), 1).unwrap());
        drop(live);
    }

    /// On the real desktop: a test video in a small window in the top-left
    /// corner, under the icons: it plays at its own pace, round and round,
    /// holds, plays again, and freezes into a still of its frame. Run only
    /// while holding the screen lock; it changes nothing that stays.
    #[test]
    #[ignore = "live: plays a test video in a small window on the real desktop"]
    fn real_desktop_plays_holds_and_freezes_a_video() {
        // SAFETY: COM for reading the still back (WIC) on this test thread.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let dir = std::env::temp_dir().join(format!("nightsky-live-video-desk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mp4");
        // Two seconds at 30 a second: it goes round more than once below.
        nightsky_win::video::write_test_clip(&clip, 320, 200, 60, 30).unwrap();
        let (tx, rx) = mpsc::channel::<Event>();
        let t = tx.clone();
        let renderer = Renderer::start(move |s| {
            let _ = t.send(Event::Render(s));
        })
        .expect("renderer");
        let t = Mutex::new(tx.clone());
        let host = Host::start("nightsky-live-test", move |n| {
            let _ = t.lock().unwrap().send(Event::Layer(n));
        })
        .expect("desktop layer");
        let mut live = Live {
            host,
            renderer,
            out: Out(Arc::new(Mutex::new(None))),
            screens: Vec::new(),
            look: Look { colours: [None; 5], grain: 0.0, scanlines: 0.0, snap: false, knob: 0.5, sun_alt: 20.0, sun_az: 150.0 },
            children: HashMap::new(),
            shown: HashSet::new(),
            frozen: HashSet::new(),
            stills: HashMap::new(),
            still_count: 0,
            told: (Vec::new(), Vec::new()),
        };
        live.on(Event::App(In::Look(live.look.clone())));
        live.on(Event::App(In::Video(proto::VideoLook::default())));
        let scene = format!("video:{}", clip.display());
        let screen = |mode: Mode| Screen { id: "TEST-VIDEO".into(), x: 0, y: 0, w: 320, h: 200, scene: scene.clone(), mode, fps: 30, scale: 1.0 };
        let t0 = Instant::now();
        let pump = |live: &mut Live, for_ms: u64| {
            let until = Instant::now() + Duration::from_millis(for_ms);
            let mut seen = Vec::new();
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                if let Ok(e) = rx.recv_timeout(left) {
                    match &e {
                        Event::Render(Said::FirstFrame(_)) => seen.push(format!("first frame {:?}", t0.elapsed())),
                        Event::Render(Said::Still { ok, path, .. }) => seen.push(format!("still ok={ok} {} {:?}", path.display(), t0.elapsed())),
                        Event::Render(Said::Trouble(t)) => seen.push(format!("trouble {t}")),
                        _ => {}
                    }
                    live.on(e);
                }
            }
            seen
        };
        live.on(Event::App(In::Screens(vec![screen(Mode::Run)])));
        let seen = pump(&mut live, 1500);
        println!("{seen:?}");
        assert!(seen.iter().any(|s| s.starts_with("first frame")), "played");
        assert!(!seen.iter().any(|s| s.starts_with("still")), "no still of a video's first frame: Windows has it already");
        let rate = |live: &mut Live, ms: u64| {
            let a = render::PRESENTS.load(Ordering::Relaxed);
            pump(live, ms);
            (render::PRESENTS.load(Ordering::Relaxed) - a) as f64 * 1000.0 / ms as f64
        };
        // Its own 30 a second, through the loop's turn at 2 s.
        let per_s = rate(&mut live, 2500);
        println!("playing: {per_s:.1} frames a second");
        assert!((24.0..=34.0).contains(&per_s), "{per_s}");
        live.on(Event::App(In::Screens(vec![screen(Mode::Hold)])));
        pump(&mut live, 200);
        let held = rate(&mut live, 1000);
        println!("held: {held} frames a second");
        assert_eq!(held, 0.0);
        live.on(Event::App(In::Screens(vec![screen(Mode::Run)])));
        pump(&mut live, 300);
        let again = rate(&mut live, 1000);
        println!("playing again: {again:.1} frames a second");
        assert!(again > 20.0, "{again}");
        // Fit: drawn again with bars (the screen and video share a shape, so no bars show).
        live.on(Event::App(In::Video(proto::VideoLook { fit: proto::Fit::Fit, ..Default::default() })));
        pump(&mut live, 300);
        live.on(Event::App(In::Screens(vec![screen(Mode::Freeze)])));
        let seen = pump(&mut live, 1500);
        println!("{seen:?}");
        assert!(seen.iter().any(|s| s.starts_with("still ok=true")), "{seen:?}");
        assert!(live.frozen.contains(&proto::key_of("TEST-VIDEO")));
        pump(&mut live, 300);
        assert!(live.host.children().is_empty(), "the frozen screen's window is gone");
        let still = still_path(proto::key_of("TEST-VIDEO"), 0).unwrap();
        let d = nightsky_win::picture::decode(&still.display().to_string(), |w, h| (w, h)).expect("the still opens");
        assert_eq!((d.width, d.height), (320, 200));
        // The clip's quarters are there: red-ish top left, yellow-ish bottom right.
        let px = |x: u32, y: u32| {
            let i = ((y * d.width + x) * 4) as usize;
            [d.pixels[i + 2], d.pixels[i + 1], d.pixels[i]]
        };
        println!("still: top left {:?}, bottom right {:?}", px(40, 40), px(280, 160));
        assert!(px(40, 40)[0] > 150 && px(40, 40)[2] < 100);
        assert!(px(280, 160)[0] > 150 && px(280, 160)[1] > 130);
        for n in 0..2 {
            let _ = std::fs::remove_file(still_path(proto::key_of("TEST-VIDEO"), n).unwrap());
        }
        drop(live);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
