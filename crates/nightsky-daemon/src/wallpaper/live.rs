//! Project Night Sky's live wallpapers from the background app's side: what each screen
//! should do (the policy, pure and tested) and the host process's keeper.
//!
//! The host (`nightsky-live.exe`) draws; this decides. Per screen it runs, holds
//! its last frame (no drawing at all) or freezes into a still that becomes
//! Windows' own wallpaper. The keeper starts the host, starts it again if it
//! ends, and gives up after three ends in ten minutes, leaving the still.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Child;

/// Whether this app's own live host runs: the wall reads it, with no
/// process scan.
static HOST_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn host_up() -> bool {
    HOST_UP.load(std::sync::atomic::Ordering::Acquire)
}
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightsky_engine::wall_config::{LiveSettings, OnBattery, VideoSettings};
use nightsky_ipc::Server;
use serde_json::{Value, json};

use crate::log;

/// A screen counts as covered past this share hidden by windows (Lively's rule).
pub const COVERED: f32 = 0.95;

#[derive(Clone, Debug, PartialEq)]
pub struct ScreenNow {
    pub id: String,
    /// left, top, right, bottom.
    pub rect: (i32, i32, i32, i32),
    pub hz: u32,
    /// The share of the screen windows hide, 0–1.
    pub covered: f32,
    pub maximised: bool,
    pub full_screen: bool,
    /// Wallpaper Engine (or Lively) has a wallpaper here: one live host at a time.
    pub other_host: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct World {
    pub on_battery: bool,
    pub saver: bool,
    pub locked: bool,
    /// Project Night Sky's lock screen shows it: what covers the desktop doesn't matter.
    pub on_lock: bool,
    pub remote: bool,
    /// A game or presentation owns the display.
    pub exclusive: bool,
    /// The theme moves in held steps: 12 frames a second.
    pub snap: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Run { fps: u32, scale: f32 },
    Hold,
    Freeze,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub id: String,
    pub rect: (i32, i32, i32, i32),
    pub scene: String,
    pub mode: Mode,
    /// Why it isn't running (for Settings), empty when it is.
    pub why: &'static str,
}

fn same_screen(a: &str, b: &str) -> bool {
    a.replace('/', "\\").eq_ignore_ascii_case(&b.replace('/', "\\"))
}

/// The scene for a screen: its own, else the one for all; "" means none.
pub fn scene_for<'a>(s: &'a LiveSettings, screen: &str) -> &'a str {
    s.screen.iter().find(|(k, _)| same_screen(k, screen)).map(|(_, v)| v.as_str()).unwrap_or(&s.scene)
}

/// Whether any screen has a live wallpaper at all.
pub fn wanted_anywhere(s: &LiveSettings) -> bool {
    !s.scene.is_empty() || s.screen.values().any(|v| !v.is_empty())
}

pub fn decide(s: &LiveSettings, screens: &[ScreenNow], w: &World) -> Vec<Want> {
    let run = |n: &ScreenNow| {
        let eco = w.on_battery && s.battery == OnBattery::Eco;
        let mut fps = if eco { s.quality.fps(n.hz).min(24) } else { s.quality.fps(n.hz) };
        if w.snap {
            fps = fps.min(12);
        }
        let scale = s.scale.clamp(0.5, 1.0) * if eco { 0.5 } else { 1.0 };
        Mode::Run { fps, scale }
    };
    screens
        .iter()
        .filter_map(|n| {
            let scene = scene_for(s, &n.id);
            if scene.is_empty() || n.other_host {
                return None;
            }
            let (mode, why) = if w.remote && s.freeze_remote {
                (Mode::Freeze, "remote desktop")
            } else if w.saver && s.freeze_saver {
                (Mode::Freeze, "energy saver")
            } else if w.locked && s.pause_locked {
                (Mode::Hold, "locked")
            } else if w.on_lock && !(w.on_battery && s.battery == OnBattery::Hold) {
                (run(n), "")
            } else if w.exclusive {
                (Mode::Hold, "a game or presentation")
            } else if n.full_screen && s.pause_full_screen {
                (Mode::Hold, "full screen")
            } else if s.pause_covered && (n.maximised || n.covered >= COVERED) {
                (Mode::Hold, "covered")
            } else if w.on_battery && s.battery == OnBattery::Hold {
                (Mode::Hold, "on battery")
            } else {
                (run(n), "")
            };
            Some(Want { id: n.id.clone(), rect: n.rect, scene: scene.to_string(), mode, why })
        })
        .collect()
}

/// The share of `screen` (l, t, r, b) that the rectangles hide together:
/// the exact area of their union inside it.
pub fn coverage(screen: (i32, i32, i32, i32), windows: &[(i32, i32, i32, i32)]) -> f32 {
    let (sl, st, sr, sb) = screen;
    let area = ((sr - sl).max(0) as i64) * ((sb - st).max(0) as i64);
    if area == 0 {
        return 0.0;
    }
    let clipped: Vec<(i32, i32, i32, i32)> = windows.iter().map(|&(l, t, r, b)| (l.max(sl), t.max(st), r.min(sr), b.min(sb))).filter(|&(l, t, r, b)| l < r && t < b).collect();
    if clipped.is_empty() {
        return 0.0;
    }
    let mut xs: Vec<i32> = clipped.iter().flat_map(|r| [r.0, r.2]).collect();
    let mut ys: Vec<i32> = clipped.iter().flat_map(|r| [r.1, r.3]).collect();
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();
    let mut hidden: i64 = 0;
    for xi in 0..xs.len() - 1 {
        for yi in 0..ys.len() - 1 {
            let (cx, cy) = (xs[xi], ys[yi]);
            if clipped.iter().any(|&(l, t, r, b)| l <= cx && cx < r && t <= cy && cy < b) {
                hidden += (xs[xi + 1] - cx) as i64 * (ys[yi + 1] - cy) as i64;
            }
        }
    }
    (hidden as f64 / area as f64) as f32
}

/// The scene that plays a video file.
pub fn video_scene(path: &str) -> String {
    format!("video:{path}")
}

/// The live settings with videos playing on some screens: a video takes
/// its screen's place over the scene chosen for it.
pub fn with_videos(s: &LiveSettings, videos: &BTreeMap<String, String>) -> LiveSettings {
    let mut out = s.clone();
    for (screen, video) in videos {
        out.screen.retain(|k, _| !same_screen(k, screen));
        out.screen.insert(screen.clone(), video_scene(video));
    }
    out
}

/// What the host is told about videos: sound and fit.
pub fn video_message(v: &VideoSettings) -> Value {
    json!({ "op": "live", "do": "video", "sound": v.sound, "volume": v.volume.clamp(0.0, 1.0), "fit": serde_json::to_value(v.fit).unwrap_or(Value::Null) })
}

/// The message that tells the host every screen's state.
pub fn screens_message(wants: &[Want]) -> Value {
    let list: Vec<Value> = wants
        .iter()
        .map(|w| {
            let (mode, fps, scale) = match w.mode {
                Mode::Run { fps, scale } => ("run", fps, scale),
                Mode::Hold => ("hold", 0, 1.0),
                Mode::Freeze => ("freeze", 0, 1.0),
            };
            json!({ "id": w.id, "x": w.rect.0, "y": w.rect.1, "w": w.rect.2 - w.rect.0, "h": w.rect.3 - w.rect.1, "scene": w.scene, "mode": mode, "fps": fps, "scale": scale })
        })
        .collect();
    json!({ "op": "live", "do": "screens", "screens": list })
}

/// Back-off before starting the host again after its `n`th end in a row.
pub fn restart_after(n: usize) -> Duration {
    Duration::from_secs([1, 5, 30].get(n.saturating_sub(1)).copied().unwrap_or(30))
}

/// Three ends in ten minutes: stop trying until the settings change.
pub fn give_up(ends: &[Instant], now: Instant) -> bool {
    ends.iter().filter(|t| now.duration_since(**t) < Duration::from_secs(600)).count() >= 3
}

// ------------------------------------------------------------ the world now

fn screens_now(held_by_engine: &[String]) -> Vec<ScreenNow> {
    let screens = nightsky_win::wallpaper::monitors();
    let windows = nightsky_win::focus::switchable();
    let front = nightsky_win::window::front();
    let front_full = front.filter(|h| nightsky_win::window::full_screen(*h)).map(nightsky_win::window::frame);
    let hz = refresh_hz();
    screens
        .into_iter()
        .map(|s| {
            let rect = (s.rect.0, s.rect.1, s.rect.0 + s.rect.2, s.rect.1 + s.rect.3);
            let inside = |at: (i32, i32, i32, i32)| {
                let (cx, cy) = ((at.0 + at.2) / 2, (at.1 + at.3) / 2);
                cx >= rect.0 && cx < rect.2 && cy >= rect.1 && cy < rect.3
            };
            let mine: Vec<(i32, i32, i32, i32)> = windows.iter().filter(|w| !w.minimized).map(|w| w.at).collect();
            let maximised = windows.iter().any(|w| !w.minimized && inside(w.at) && nightsky_win::window::maximized(w.hwnd));
            let full_screen = front_full.is_some_and(|(x, y, w, h)| inside((x, y, x + w, y + h)));
            ScreenNow {
                covered: coverage(rect, &mine),
                maximised,
                full_screen,
                other_host: held_by_engine.iter().any(|h| same_screen(h, &s.id)),
                id: s.id,
                rect,
                hz,
            }
        })
        .collect()
}

fn refresh_hz() -> u32 {
    use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
    let mut t = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    // SAFETY: fills a local struct sized as asked.
    if unsafe { DwmGetCompositionTimingInfo(windows::Win32::Foundation::HWND::default(), &mut t) }.is_ok() && t.rateRefresh.uiDenominator > 0 {
        return ((t.rateRefresh.uiNumerator as f64 / t.rateRefresh.uiDenominator as f64).round() as u32).clamp(24, 360);
    }
    60
}

fn world_now(snap: bool) -> World {
    use windows::Win32::UI::Shell::{QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_REMOTESESSION};
    // SAFETY: plain queries.
    let (exclusive, remote) = unsafe { (matches!(SHQueryUserNotificationState(), Ok(s) if s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE), GetSystemMetrics(SM_REMOTESESSION) != 0) };
    let on_battery = {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut p = SYSTEM_POWER_STATUS::default();
        // SAFETY: fills a local struct.
        unsafe { GetSystemPowerStatus(&mut p) }.is_ok() && p.ACLineStatus == 0 && p.BatteryFlag & 128 == 0
    };
    let (locked, on_lock) = (nightsky_win::power::session_locked(), crate::lock::wallpaper_plays());
    World { on_battery, saver: nightsky_win::power::saver_on(), locked: locked && !on_lock, on_lock, remote, exclusive, snap }
}

// ---------------------------------------------------------------- the keeper

pub enum Tell {
    Settings { live: Box<LiveSettings>, lat: f64, lon: f64 },
    /// The theme as the host draws it (`look` without the sun and knob).
    Look(Value),
    /// What the host said.
    Note(Value),
    /// Something that changes the policy happened (lock, display, focus).
    Poke,
    /// Play a video on these screens (none: every screen), over its first
    /// frame, which Windows shows now.
    Play { screens: Option<Vec<String>>, video: String },
    /// Stop video on these screens (none: every screen). What Windows shows
    /// stays: the change that follows starts from it.
    Stop(Option<Vec<String>>),
    /// `[wallpaper_video]`.
    Video(Box<VideoSettings>),
}

/// Lets the keeper ask the wallpaper sources for things.
pub type Sources = Sender<super::Ask>;

pub struct Keeper {
    tx: Sender<Tell>,
    status: Arc<Mutex<Value>>,
}

impl Keeper {
    pub fn start(ipc: Arc<Server>, sources: Sources, engine_status: Arc<Mutex<super::Status>>) -> Option<Keeper> {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(json!({ "on": false })));
        let st = status.clone();
        std::thread::Builder::new().name("nightsky-live-keeper".into()).spawn(move || Run::new(ipc, sources, engine_status, st).run(rx)).ok()?;
        Some(Keeper { tx, status })
    }

    pub fn tell(&self, t: Tell) {
        let _ = self.tx.send(t);
    }

    pub fn status(&self) -> Value {
        self.status.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

struct Run {
    ipc: Arc<Server>,
    sources: Sources,
    engine_status: Arc<Mutex<super::Status>>,
    status: Arc<Mutex<Value>>,
    live: LiveSettings,
    lat: f64,
    lon: f64,
    look: Value,
    child: Option<Child>,
    ends: Vec<Instant>,
    in_a_row: usize,
    start_at: Option<Instant>,
    gave_up: bool,
    ready: bool,
    sent: Option<Value>,
    sent_look: Option<(Value, Instant)>,
    wants: Vec<Want>,
    trouble: Option<String>,
    /// Screens whose wallpaper is one of our stills now.
    stills: BTreeMap<String, PathBuf>,
    /// Stills left from before a restart of the background app were given back.
    restored_once: bool,
    /// Screens playing a video (screen id → video), kept across restarts.
    videos: BTreeMap<String, String>,
    video: VideoSettings,
    sent_video: Option<Value>,
    /// When Windows' pictures were last compared with the videos' frames.
    video_look: Option<Instant>,
}

impl Run {
    fn new(ipc: Arc<Server>, sources: Sources, engine_status: Arc<Mutex<super::Status>>, status: Arc<Mutex<Value>>) -> Run {
        Run {
            ipc,
            sources,
            engine_status,
            status,
            live: LiveSettings::default(),
            lat: 45.0,
            lon: 0.0,
            look: json!({}),
            child: None,
            ends: Vec::new(),
            in_a_row: 0,
            start_at: None,
            gave_up: false,
            ready: false,
            sent: None,
            sent_look: None,
            wants: Vec::new(),
            trouble: None,
            stills: BTreeMap::new(),
            restored_once: false,
            videos: crate::everyday::video::playing(),
            video: VideoSettings::default(),
            sent_video: None,
            video_look: None,
        }
    }

    /// The live settings as they apply now: with the videos.
    fn effective(&self) -> LiveSettings {
        with_videos(&self.live, &self.videos)
    }

    fn videos_changed(&mut self) {
        crate::everyday::video::save_playing(&self.videos);
    }

    /// Stops video on screens without giving back what was there before:
    /// a change is on its way, and starts from what Windows shows.
    fn stop_videos(&mut self, screens: Option<&[String]>) {
        let gone: Vec<String> = self.videos.keys().filter(|k| screens.is_none_or(|l| l.iter().any(|s| same_screen(s, k)))).cloned().collect();
        if gone.is_empty() {
            return;
        }
        self.videos = crate::everyday::video::without_video(std::mem::take(&mut self.videos), screens);
        self.videos_changed();
        let had_still: Vec<String> = self.stills.keys().filter(|k| gone.iter().any(|g| same_screen(g, k))).cloned().collect();
        for k in &had_still {
            self.stills.remove(k);
        }
        if !had_still.is_empty() {
            let _ = self.sources.send(super::Ask::LiveForget(had_still));
        }
    }

    /// A video plays only while Windows shows its frame on that screen, and
    /// while no other app's wallpaper is there: anything else means the
    /// wallpaper was changed elsewhere.
    fn check_videos(&mut self, held: &[String]) {
        if self.videos.is_empty() || self.video_look.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) {
            return;
        }
        self.video_look = Some(Instant::now());
        let live_stills = super::root().join("still");
        let gone: Vec<String> = self
            .videos
            .iter()
            .filter(|(screen, video)| {
                if held.iter().any(|h| same_screen(h, screen)) {
                    return true;
                }
                let first = crate::everyday::video::dir().join(crate::everyday::video::still_name(std::path::Path::new(video)));
                nightsky_win::wallpaper::current_on(screen).is_some_and(|now| !crate::everyday::video::still_shows(&now, &first.display().to_string(), &live_stills))
            })
            .map(|(k, _)| k.clone())
            .collect();
        if !gone.is_empty() {
            log::info(format!("video wallpaper: stopped on {} screen(s) changed elsewhere", gone.len()));
            self.stop_videos(Some(&gone));
        }
    }

    fn up(&self) {
        HOST_UP.store(self.child.is_some(), std::sync::atomic::Ordering::Release);
    }

    fn exe() -> Option<PathBuf> {
        let p = std::env::current_exe().ok()?.parent()?.join("nightsky-live.exe");
        p.is_file().then_some(p)
    }

    fn run(mut self, rx: Receiver<Tell>) {
        loop {
            let wait = if wanted_anywhere(&self.effective()) { Duration::from_secs(1) } else { Duration::from_secs(3600) };
            match rx.recv_timeout(wait) {
                Ok(t) => self.on(t),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.stop();
                    return;
                }
            }
            // Gather anything else waiting before one look.
            while let Ok(t) = rx.try_recv() {
                self.on(t);
            }
            self.step();
        }
    }

    fn on(&mut self, t: Tell) {
        match t {
            Tell::Settings { live, lat, lon } => {
                if !live.lock_image {
                    let _ = self.sources.send(super::Ask::LockUndo);
                }
                if *live != self.live {
                    self.gave_up = false;
                    self.ends.clear();
                    self.in_a_row = 0;
                }
                self.live = *live;
                self.lat = lat;
                self.lon = lon;
                self.sent_look = None;
            }
            Tell::Look(l) => {
                self.look = l;
                self.sent_look = None;
            }
            Tell::Poke => {}
            Tell::Play { screens, video } => {
                let all: Vec<String> = nightsky_win::wallpaper::monitors().into_iter().map(|m| m.id).collect();
                self.videos = crate::everyday::video::with_video(std::mem::take(&mut self.videos), &all, screens.as_deref(), &video);
                self.videos_changed();
                self.video_look = Some(Instant::now());
                self.gave_up = false;
                self.ends.clear();
            }
            Tell::Stop(screens) => self.stop_videos(screens.as_deref()),
            Tell::Video(v) => {
                self.video = *v;
                self.sent_video = None;
            }
            Tell::Note(n) => match n.get("note").and_then(Value::as_str).unwrap_or_default() {
                "ready" => {
                    self.ready = true;
                    self.sent = None;
                    self.sent_video = None;
                    self.sent_look = None;
                    self.in_a_row = 0;
                    self.trouble = None;
                }
                "displays" => self.sent = None,
                "trouble" => {
                    let said = n.get("said").and_then(Value::as_str).unwrap_or_default().to_string();
                    log::warn(format!("live wallpaper: {said}"));
                    self.trouble = Some(said);
                }
                "still" if n.get("ok").and_then(Value::as_bool) == Some(true) => {
                    let (Some(id), Some(path)) = (n.get("id").and_then(Value::as_str), n.get("path").and_then(Value::as_str)) else { return };
                    let freeze = n.get("freeze").and_then(Value::as_bool) == Some(true);
                    // A video's first frame is Windows' wallpaper already.
                    let video = self.videos.keys().any(|k| same_screen(k, id));
                    if freeze || (self.live.freeze_still && !video) {
                        self.stills.insert(id.to_string(), PathBuf::from(path));
                        let _ = self.sources.send(super::Ask::LiveStill { screen: id.to_string(), path: PathBuf::from(path) });
                    }
                    // The lock screen shows the first screen's scene.
                    if self.live.lock_image && !freeze && self.wants.first().is_some_and(|w| same_screen(&w.id, id)) {
                        let _ = self.sources.send(super::Ask::LockImage(PathBuf::from(path)));
                    }
                }
                _ => {}
            },
        }
    }

    fn step(&mut self) {
        let now = Instant::now();
        // The host ending is noticed here.
        if let Some(c) = self.child.as_mut()
            && let Ok(Some(code)) = c.try_wait()
        {
            log::warn(format!("live wallpaper host ended ({code})"));
            self.child = None;
            self.up();
            self.ready = false;
            self.ends.push(now);
            self.in_a_row += 1;
            if give_up(&self.ends, now) {
                self.gave_up = true;
                self.trouble = Some("stopped after ending three times in ten minutes".into());
            } else {
                self.start_at = Some(now + restart_after(self.in_a_row));
            }
        }
        let live = self.effective();
        if !wanted_anywhere(&live) {
            if !self.restored_once {
                // A still may be Windows' wallpaper from before this start.
                self.restored_once = true;
                let _ = self.sources.send(super::Ask::LiveRestore(None));
            }
            self.stop();
            self.publish();
            return;
        }
        if self.child.is_none() && !self.gave_up && self.start_at.is_none_or(|t| t <= now) {
            self.start();
        }
        if !self.ready {
            self.publish();
            return;
        }
        let held: Vec<String> = {
            let st = self.engine_status.lock().unwrap_or_else(|p| p.into_inner());
            let running = st.engine.get("running").and_then(Value::as_bool) == Some(true);
            st.engine.get("screens").and_then(Value::as_array).into_iter().flatten().filter(|s| running && !s["item"].is_null()).filter_map(|s| s["screen"].as_str().map(str::to_string)).collect()
        };
        self.check_videos(&held);
        let live = self.effective();
        let snap = self.look.get("snap").and_then(Value::as_bool) == Some(true);
        self.wants = decide(&live, &screens_now(&held), &world_now(snap));
        let vm = video_message(&self.video);
        if self.sent_video.as_ref() != Some(&vm) {
            self.ipc.send_to_kind("live", &vm);
            self.sent_video = Some(vm);
        }
        let msg = screens_message(&self.wants);
        if self.sent.as_ref() != Some(&msg) {
            self.ipc.send_to_kind("live", &msg);
            self.sent = Some(msg);
        }
        // The look: on a change, and each minute for the sun.
        if self.sent_look.as_ref().is_none_or(|(_, at)| now.duration_since(*at) >= Duration::from_secs(60)) {
            let sun = super::solar::sun(super::cache::now_unix() as f64, self.lat, self.lon);
            let mut look = self.look.clone();
            if let Some(o) = look.as_object_mut() {
                o.insert("op".into(), json!("live"));
                o.insert("do".into(), json!("look"));
                o.insert("sun_alt".into(), json!(sun.altitude));
                o.insert("sun_az".into(), json!(sun.azimuth));
                o.insert("knob".into(), json!(self.live.knob.get(&self.live.scene).copied().unwrap_or(0.5)));
            }
            self.ipc.send_to_kind("live", &look);
            self.sent_look = Some((look, now));
        }
        // Screens that no longer have a live wallpaper get theirs back.
        let gone: Vec<String> = self.stills.keys().filter(|k| !self.wants.iter().any(|w| same_screen(&w.id, k))).cloned().collect();
        if !gone.is_empty() {
            for k in &gone {
                self.stills.remove(k);
            }
            let _ = self.sources.send(super::Ask::LiveRestore(Some(gone)));
        }
        self.publish();
    }

    fn start(&mut self) {
        self.start_at = None;
        let Some(exe) = Self::exe() else {
            self.trouble = Some("nightsky-live.exe isn't installed next to Project Night Sky".into());
            self.gave_up = true;
            return;
        };
        let mut cmd = std::process::Command::new(exe);
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        match nightsky_win::process::spawn_beyond_job(&mut cmd) {
            Ok(c) => {
                log::info("live wallpaper host started");
                self.child = Some(c);
                self.up();
                self.ready = false;
            }
            Err(e) => {
                self.trouble = Some(format!("couldn't start the live host: {e}"));
                self.ends.push(Instant::now());
                self.in_a_row += 1;
                self.start_at = Some(Instant::now() + restart_after(self.in_a_row));
            }
        }
    }

    /// Ends the host and gives every screen its own wallpaper back.
    fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            self.ipc.send_to_kind("live", &json!({ "op": "live", "do": "quit" }));
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until && matches!(c.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(50));
            }
            if matches!(c.try_wait(), Ok(None)) {
                let _ = c.kill();
            }
            let _ = c.wait();
        }
        self.up();
        self.ready = false;
        self.sent = None;
        self.wants.clear();
        if !self.stills.is_empty() {
            self.stills.clear();
            let _ = self.sources.send(super::Ask::LiveRestore(None));
            let _ = self.sources.send(super::Ask::LockUndo);
        }
    }

    fn publish(&self) {
        let screens: Vec<Value> = self
            .wants
            .iter()
            .map(|w| {
                let (mode, fps) = match w.mode {
                    Mode::Run { fps, .. } => ("run", fps),
                    Mode::Hold => ("hold", 0),
                    Mode::Freeze => ("freeze", 0),
                };
                json!({ "screen": w.id, "scene": w.scene, "mode": mode, "fps": fps, "why": w.why })
            })
            .collect();
        *self.status.lock().unwrap_or_else(|p| p.into_inner()) = json!({
            "on": wanted_anywhere(&self.effective()),
            "videos": self.videos,
            "running": self.child.is_some() && self.ready,
            "gave_up": self.gave_up,
            "trouble": self.trouble,
            "screens": screens,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightsky_engine::wall_config::Quality;

    fn screen(id: &str) -> ScreenNow {
        ScreenNow { id: id.into(), rect: (0, 0, 2560, 1600), hz: 60, covered: 0.0, maximised: false, full_screen: false, other_host: false }
    }

    fn on(scene: &str) -> LiveSettings {
        LiveSettings { scene: scene.into(), ..Default::default() }
    }

    #[test]
    fn coverage_is_the_exact_union() {
        let s = (0, 0, 100, 100);
        assert_eq!(coverage(s, &[]), 0.0);
        assert_eq!(coverage(s, &[(0, 0, 100, 100)]), 1.0);
        assert_eq!(coverage(s, &[(0, 0, 50, 100), (25, 0, 100, 100)]), 1.0, "overlaps count once");
        assert_eq!(coverage(s, &[(0, 0, 50, 50), (50, 50, 100, 100)]), 0.5);
        assert_eq!(coverage(s, &[(-50, -50, 50, 50)]), 0.25, "clipped to the screen");
        assert_eq!(coverage(s, &[(200, 0, 300, 100)]), 0.0, "another screen");
        // Two windows side by side leaving a 4-pixel strip: not covered.
        let c = coverage((0, 0, 1000, 1000), &[(0, 0, 498, 1000), (502, 0, 1000, 1000)]);
        assert!(c > 0.99 && c < 1.0);
    }

    #[test]
    fn nothing_without_a_scene_and_per_screen_scenes_win() {
        assert!(decide(&on(""), &[screen("A")], &World::default()).is_empty());
        let mut s = on("aurora");
        s.screen.insert("//?/B".into(), "".into());
        s.screen.insert("\\\\?\\C".into(), "hud".into());
        let w = decide(&s, &[screen("A"), screen("\\\\?\\B"), screen("//?/c")], &World::default());
        assert_eq!(w.iter().map(|w| (w.id.as_str(), w.scene.as_str())).collect::<Vec<_>>(), [("A", "aurora"), ("//?/c", "hud")]);
        assert!(wanted_anywhere(&s));
    }

    #[test]
    fn the_rules_in_order() {
        let s = on("mesh");
        let run = |w: World, n: ScreenNow| decide(&s, &[n], &w)[0].mode;
        assert_eq!(run(World::default(), screen("A")), Mode::Run { fps: 30, scale: 1.0 });
        assert_eq!(run(World { snap: true, ..Default::default() }, screen("A")), Mode::Run { fps: 12, scale: 1.0 });
        assert_eq!(run(World { remote: true, locked: true, ..Default::default() }, screen("A")), Mode::Freeze);
        assert_eq!(run(World { saver: true, ..Default::default() }, screen("A")), Mode::Freeze);
        assert_eq!(run(World { locked: true, ..Default::default() }, screen("A")), Mode::Hold);
        assert_eq!(run(World { exclusive: true, ..Default::default() }, screen("A")), Mode::Hold);
        // On Project Night Sky's lock screen only the battery rules are left.
        let on_lock = World { on_lock: true, ..Default::default() };
        let under_a_game = ScreenNow { covered: 1.0, maximised: true, full_screen: true, ..screen("A") };
        assert!(matches!(run(World { exclusive: true, ..on_lock }, under_a_game.clone()), Mode::Run { .. }));
        assert_eq!(run(World { saver: true, ..on_lock }, under_a_game), Mode::Freeze);
        assert_eq!(run(World::default(), ScreenNow { full_screen: true, ..screen("A") }), Mode::Hold);
        assert_eq!(run(World::default(), ScreenNow { covered: 0.96, ..screen("A") }), Mode::Hold);
        assert_eq!(run(World::default(), ScreenNow { covered: 0.9, ..screen("A") }), Mode::Run { fps: 30, scale: 1.0 });
        assert_eq!(run(World::default(), ScreenNow { maximised: true, ..screen("A") }), Mode::Hold);
        assert_eq!(run(World { on_battery: true, ..Default::default() }, screen("A")), Mode::Hold);
        // Another host on the screen: Project Night Sky stays off it.
        assert!(decide(&s, &[ScreenNow { other_host: true, ..screen("A") }], &World::default()).is_empty());
    }

    #[test]
    fn settings_change_the_rules() {
        let s = LiveSettings { scene: "mesh".into(), pause_covered: false, freeze_saver: false, battery: OnBattery::Eco, quality: Quality::Smooth, scale: 0.8, ..Default::default() };
        let run = |w: World, n: ScreenNow| decide(&s, &[n], &w)[0].mode;
        assert_eq!(run(World::default(), ScreenNow { covered: 1.0, ..screen("A") }), Mode::Run { fps: 60, scale: 0.8 });
        assert_eq!(run(World { saver: true, ..Default::default() }, ScreenNow { hz: 144, ..screen("A") }), Mode::Run { fps: 144, scale: 0.8 });
        assert_eq!(run(World { on_battery: true, ..Default::default() }, screen("A")), Mode::Run { fps: 24, scale: 0.4 });
        let held = LiveSettings { battery: OnBattery::Run, ..on("mesh") };
        assert_eq!(decide(&held, &[screen("A")], &World { on_battery: true, ..Default::default() })[0].mode, Mode::Run { fps: 30, scale: 1.0 });
    }

    #[test]
    fn a_video_takes_its_screens_place() {
        let mut s = on("aurora");
        s.screen.insert("\\\\?\\B".into(), "hud".into());
        let videos: BTreeMap<String, String> = [("//?/b".to_string(), "E:\\v.mp4".to_string())].into();
        let eff = with_videos(&s, &videos);
        let w = decide(&eff, &[screen("A"), screen("\\\\?\\B")], &World::default());
        assert_eq!(w.iter().map(|w| w.scene.as_str()).collect::<Vec<_>>(), ["aurora", "video:E:\\v.mp4"]);
        assert!(wanted_anywhere(&with_videos(&on(""), &videos)), "a video alone runs the host");
        // Paused and frozen like the scenes.
        assert_eq!(decide(&eff, &[ScreenNow { full_screen: true, ..screen("//?/b") }], &World::default())[0].mode, Mode::Hold);
        assert_eq!(decide(&eff, &[screen("//?/b")], &World { saver: true, ..Default::default() })[0].mode, Mode::Freeze);
        assert_eq!(decide(&eff, &[screen("//?/b")], &World { locked: true, ..Default::default() })[0].mode, Mode::Hold);
        let m = video_message(&VideoSettings { volume: 3.0, ..Default::default() });
        assert_eq!((m["sound"].as_bool(), m["volume"].as_f64(), m["fit"].as_str()), (Some(false), Some(1.0), Some("fill")));
    }

    #[test]
    fn the_host_message_and_restarts() {
        let w = vec![Want { id: "A".into(), rect: (-1920, 0, 0, 1080), scene: "ink".into(), mode: Mode::Run { fps: 24, scale: 0.5 }, why: "" }];
        let m = screens_message(&w);
        assert_eq!(m["screens"][0]["x"], -1920);
        assert_eq!(m["screens"][0]["w"], 1920);
        assert_eq!(m["screens"][0]["mode"], "run");
        assert_eq!(restart_after(1), Duration::from_secs(1));
        assert_eq!(restart_after(2), Duration::from_secs(5));
        assert_eq!(restart_after(9), Duration::from_secs(30));
        let now = Instant::now() + Duration::from_secs(3600);
        assert!(!give_up(&[now - Duration::from_secs(700), now - Duration::from_secs(10), now], now));
        assert!(give_up(&[now - Duration::from_secs(500), now - Duration::from_secs(10), now], now));
    }
}
