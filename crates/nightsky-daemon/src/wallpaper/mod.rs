//! Wallpaper sources: per screen and per desktop pictures, watched folders, the
//! download cache, online pictures of the day, dynamic sets, Wallpaper Engine
//! and Lively, and Project Night Sky's own live wallpapers.
//!
//! The sources run on their own thread (COM, blocking downloads and folder
//! scans never touch the UI thread). The app tells it what changed (settings,
//! the desktop in front, the network) and it sets pictures itself. Transitions
//! and the picker are the switcher's (`wall/`).

pub mod assign;
pub mod cache;
pub mod changes;
pub mod dynamic;
pub mod engine;
pub mod engine_still;
pub mod heic;
pub mod index;
pub mod live;
pub mod lively;
pub mod lock_image;
pub mod online;
pub mod pose;
pub mod solar;
pub mod watch;

use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightsky_engine::wall_config::{Daily, EngineSettings, ScreenMode, WallpaperSources};
use serde_json::{Value, json};

use crate::log;
use online::{Provider, Trouble};

/// What the app tells the sources.
pub enum Ask {
    Settings(Box<WallpaperSources>),
    /// The desktop in front (its id as `{…}`).
    Desktop(String),
    /// Check the picture of the day (start, network back, a new day).
    Daily,
    /// Turn a macOS dynamic HEIC into a set in `folder`, then use it.
    Import { heic: PathBuf, folder: PathBuf },
    /// Set the next online picture now (the dial's "next" on an online source).
    NextOnline,
    /// A watched folder changed.
    Reindex,
    /// Keep the online picture shown: it moves out of the cache, never trimmed.
    Keep,
    /// `[wallpaper_engine]`.
    Engine(EngineSettings),
    /// Show a Wallpaper Engine item on a screen (`None`: every screen).
    EngineOpen { id: String, screen: Option<String>, reply: Reply },
    /// Set one of an item's settings on a screen (`Null`: back to its own).
    EngineProp { id: String, screen: String, key: String, value: Value, reply: Reply },
    /// Take Wallpaper Engine's wallpaper off a screen.
    EngineClose { screen: String, reply: Reply },
    /// Wallpaper Engine's library for Settings, values as on `screen`.
    EngineLibrary { screen: Option<String>, reply: Reply },
    /// Project Night Sky's wish for Wallpaper Engine's and Lively's playback (`None`:
    /// their own rules).
    EnginePlayback(Option<bool>),
    /// Show a Lively wallpaper on a screen.
    LivelyOpen { id: String, screen: String, reply: Reply },
    /// Take Lively's wallpaper off a screen (`None`: all).
    LivelyClose { screen: Option<String>, reply: Reply },
    /// A still of the live wallpaper becomes Windows' wallpaper on a screen
    /// (what was there is kept, to give back).
    LiveStill { screen: String, path: PathBuf },
    /// Give these screens (`None`: all) their own wallpaper back.
    LiveRestore(Option<Vec<String>>),
    /// Forget what these screens showed before a live still: a change is on
    /// its way there, and nothing is given back.
    LiveForget(Vec<String>),
    /// Show a still on the lock screen (at most every few minutes).
    LockImage(PathBuf),
    /// Put the lock screen back as it was, if Project Night Sky changed it.
    LockUndo,
    /// Whether Project Night Sky's own lock screen has Windows' picture, before anything
    /// asks for it.
    LockOwned(bool),
    /// Project Night Sky's own lock screen sets the picture (the caller minds the gap), or
    /// with none gives it back: to the live wallpaper, if that showed there.
    LockScreen { picture: Option<PathBuf>, done: Box<dyn FnOnce(Result<(), String>) + Send> },
}

/// Where an answer goes (the asker's channel client).
pub type Reply = Box<dyn FnOnce(Value) + Send>;

/// What the app can read back at any time.
#[derive(Clone, Debug, Default)]
pub struct Status {
    /// The attribution of the online picture on screen, if one is.
    pub credit: Option<Value>,
    /// The folder pictures, as last indexed.
    pub pictures: usize,
    pub placeholders: usize,
    /// A provider that can't be reached or is busy: (provider, what to say).
    pub trouble: Option<(String, String)>,
    /// The last import's result.
    pub imported: Option<Result<String, String>>,
    /// Wallpaper Engine as last seen.
    pub engine: Value,
    /// Lively as last seen.
    pub lively: Value,
    /// The lock-screen picture: what happened last.
    pub lock: Option<String>,
}

/// The sources' thread.
pub struct Service {
    tx: Sender<Ask>,
    status: Arc<Mutex<Status>>,
    _network: Option<nightsky_win::network::Watch>,
}

impl Service {
    pub fn start(settings: WallpaperSources, engine: EngineSettings) -> Option<Service> {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let s = status.clone();
        let me = tx.clone();
        std::thread::Builder::new()
            .name("nightsky-wall-sources".into())
            .spawn(move || {
                // SAFETY: COM for this thread (the wallpaper object and WIC).
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
                }
                let mut w = Worker::new(settings, s, me);
                w.on(Ask::Engine(engine));
                loop {
                    let wait = w.next_wake().map(|at| at.saturating_duration_since(Instant::now()));
                    let ask = match wait {
                        Some(d) => match rx.recv_timeout(d) {
                            Ok(a) => Some(a),
                            Err(RecvTimeoutError::Timeout) => None,
                            Err(RecvTimeoutError::Disconnected) => return,
                        },
                        None => match rx.recv() {
                            Ok(a) => Some(a),
                            Err(_) => return,
                        },
                    };
                    match ask {
                        Some(a) => w.on(a),
                        None => w.wake(),
                    }
                }
            })
            .ok()?;
        // The network coming back is when the day's picture is checked again.
        let t = tx.clone();
        let network = nightsky_win::network::watch(move |now| {
            if now.connected {
                let _ = t.send(Ask::Daily);
            }
        });
        let _ = tx.send(Ask::Daily);
        Some(Service { tx, status, _network: network })
    }

    pub fn ask(&self, a: Ask) {
        let _ = self.tx.send(a);
    }

    /// A way to ask from another thread.
    pub fn asker(&self) -> Sender<Ask> {
        self.tx.clone()
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub fn status_handle(&self) -> Arc<Mutex<Status>> {
        self.status.clone()
    }

    pub fn sender(&self) -> Sender<Ask> {
        self.tx.clone()
    }
}

/// What each screen showed before a live still took its place.
fn before_path() -> PathBuf {
    root().join("live-before.json")
}

fn read_before() -> std::collections::BTreeMap<String, String> {
    std::fs::read(before_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_before(m: &std::collections::BTreeMap<String, String>) {
    if m.is_empty() {
        let _ = std::fs::remove_file(before_path());
        return;
    }
    let _ = std::fs::create_dir_all(root());
    let tmp = before_path().with_extension("part");
    if std::fs::write(&tmp, serde_json::to_vec_pretty(m).unwrap_or_default()).and_then(|_| std::fs::rename(&tmp, before_path())).is_err() {
        log::warn("live wallpaper: what to give back wasn't saved");
    }
}

/// A desktop that had no picture, only Windows' colour.
const PLAIN: &str = "plain colour";

fn live_still(screen: &str, path: &std::path::Path) {
    let mut before = read_before();
    if !before.keys().any(|k| nightsky_win::wallpaper::same_screen(k, screen)) {
        let now = nightsky_win::wallpaper::current_on(screen).unwrap_or_else(|| if nightsky_win::wallpaper::plain_on(screen) { PLAIN.into() } else { String::new() });
        // Never remember one of our own stills as the wallpaper to give back.
        let ours = now.to_ascii_lowercase().contains(&root().join("still").to_string_lossy().to_ascii_lowercase());
        before.insert(screen.to_string(), if ours { String::new() } else { now });
        write_before(&before);
    }
    if nightsky_win::wallpaper::set_on(screen, &path.to_string_lossy()).is_err() {
        log::warn("live wallpaper: the still wasn't set");
    }
}

fn live_restore(screens: Option<&[String]>) {
    let mut before = read_before();
    let keys: Vec<String> = before.keys().filter(|k| screens.is_none_or(|l| l.iter().any(|s| nightsky_win::wallpaper::same_screen(s, k)))).cloned().collect();
    for k in keys {
        let Some(was) = before.remove(&k) else { continue };
        if was == PLAIN {
            nightsky_win::wallpaper::clear();
        } else if !was.is_empty() && std::path::Path::new(&was).exists() {
            let _ = nightsky_win::wallpaper::set_on(&k, &was);
        }
    }
    write_before(&before);
}

fn answer(r: Result<(), String>) -> Value {
    match r {
        Ok(()) => json!({ "ok": true }),
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

/// `%LOCALAPPDATA%\Project Night Sky\wallpaper`.
pub fn root() -> PathBuf {
    crate::paths::local_dir().join("wallpaper")
}

fn today_local() -> (String, u32) {
    // SAFETY: plain reads of the clock.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay), t.wHour as u32 * 60 + t.wMinute as u32)
}

/// This PC's offset from UTC, in minutes.
pub fn utc_offset_minutes() -> i32 {
    // SAFETY: plain reads of the clock.
    let (l, u) = unsafe { (windows::Win32::System::SystemInformation::GetLocalTime(), windows::Win32::System::SystemInformation::GetSystemTime()) };
    let lm = l.wHour as i32 * 60 + l.wMinute as i32;
    let um = u.wHour as i32 * 60 + u.wMinute as i32;
    let mut d = lm - um;
    if l.wDay != u.wDay {
        d += if (l.wDay > u.wDay && !(l.wDay > 27 && u.wDay == 1)) || (l.wDay == 1 && u.wDay > 27) { 1440 } else { -1440 };
    }
    d
}

struct Worker {
    settings: WallpaperSources,
    status: Arc<Mutex<Status>>,
    me: Sender<Ask>,
    cache: cache::Cache,
    watcher: Option<watch::Watcher>,
    pictures: Vec<index::Picture>,
    desktop: Option<String>,
    /// The day the daily picture was last set, from `daily.json`.
    daily_day: String,
    daily_retry: Option<Instant>,
    backoff: std::collections::HashMap<Provider, online::Backoff>,
    wallhaven: online::Bucket,
    wallhaven_seed: Option<String>,
    /// The dynamic set shown and when to look at it again.
    dynamic: Option<(dynamic::Set, Instant, Option<PathBuf>)>,
    /// The online picture last set (in the cache).
    online_shown: Option<PathBuf>,
    we: engine::Runtime,
    lively_exe: Option<PathBuf>,
    lively_items: Vec<lively::Item>,
    /// What Lively was last told about playing.
    lively_play: Option<bool>,
    lock_set_at: Option<Instant>,
    /// Project Night Sky's own lock screen has the picture: the live wallpaper's waits in
    /// `lock_wanted`.
    lock_owned: bool,
    lock_wanted: Option<PathBuf>,
}

impl Worker {
    fn new(settings: WallpaperSources, status: Arc<Mutex<Status>>, me: Sender<Ask>) -> Self {
        let state: Value = std::fs::read(root().join("daily.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        let mut w = Worker {
            settings: WallpaperSources::default(),
            status,
            me,
            cache: cache::Cache::new(root()),
            watcher: None,
            pictures: Vec::new(),
            desktop: None,
            daily_day: state["day"].as_str().unwrap_or_default().to_string(),
            daily_retry: None,
            backoff: Default::default(),
            wallhaven: online::Bucket::new(40, Duration::from_secs(60)),
            wallhaven_seed: None,
            dynamic: None,
            online_shown: None,
            we: engine::Runtime::new(),
            lively_exe: None,
            lively_items: Vec::new(),
            lively_play: None,
            lock_set_at: None,
            lock_owned: false,
            lock_wanted: None,
        };
        w.find_lively();
        if let Some(c) = state.get("credit").filter(|c| c.is_object()) {
            w.status().credit = Some(c.clone());
        }
        w.apply_settings(settings);
        w
    }

    fn status(&self) -> std::sync::MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn next_wake(&self) -> Option<Instant> {
        [self.daily_retry, self.dynamic.as_ref().map(|d| d.1), self.we.next_wake()].into_iter().flatten().min()
    }

    fn wake(&mut self) {
        let now = Instant::now();
        if self.daily_retry.is_some_and(|t| t <= now) {
            self.daily_retry = None;
            self.daily();
        }
        if self.dynamic.as_ref().is_some_and(|d| d.1 <= now) {
            self.show_dynamic();
        }
        if self.we.next_wake().is_some_and(|t| t <= now) {
            self.we.look(now);
            self.status().engine = self.we.status_json();
        }
    }

    fn on(&mut self, a: Ask) {
        match a {
            Ask::Settings(s) => self.apply_settings(*s),
            Ask::Desktop(id) => {
                if self.desktop.as_deref() != Some(id.as_str()) {
                    self.desktop = Some(id);
                    self.assign();
                }
            }
            Ask::Daily => self.daily(),
            Ask::NextOnline => self.next_online(),
            Ask::Reindex => self.reindex(),
            Ask::Keep => self.keep_shown(),
            Ask::Engine(s) => {
                self.we.set_settings(s);
                self.we.look(Instant::now());
                self.status().engine = self.we.status_json();
            }
            Ask::EngineOpen { id, screen, reply } => reply(answer(self.we.open(&id, screen.as_deref()))),
            Ask::EngineProp { id, screen, key, value, reply } => reply(answer(self.we.set_prop(&id, &screen, &key, value))),
            Ask::EngineClose { screen, reply } => reply(answer(self.we.close(&screen))),
            Ask::EngineLibrary { screen, reply } => reply(self.we.library_json(screen.as_deref())),
            Ask::EnginePlayback(want) => {
                self.we.playback(want);
                // Lively has its own rules too; only a pause we asked for is undone.
                let play = match want {
                    Some(p) => Some(p),
                    None if self.lively_play == Some(false) => Some(true),
                    None => None,
                };
                if let (Some(p), Some(exe)) = (play, &self.lively_exe)
                    && self.lively_play != Some(p)
                    && lively::send(exe, &lively::Control::Play(p)).is_ok()
                {
                    self.lively_play = if want.is_none() { None } else { Some(p) };
                }
            }
            Ask::LiveStill { screen, path } => live_still(&screen, &path),
            Ask::LiveRestore(screens) => live_restore(screens.as_deref()),
            Ask::LiveForget(screens) => {
                let mut before = read_before();
                before.retain(|k, _| !screens.iter().any(|s| nightsky_win::wallpaper::same_screen(s, k)));
                write_before(&before);
            }
            Ask::LockOwned(owned) => self.lock_owned = owned,
            Ask::LockScreen { picture: Some(path), done } => {
                self.lock_owned = true;
                let how = lock_image::show(&path);
                self.status().lock = Some(how.clone().err().unwrap_or_else(|| "showing Project Night Sky's lock screen".into()));
                done(how);
            }
            Ask::LockScreen { picture: None, done } => {
                self.lock_owned = false;
                let wanted = self.lock_wanted.take();
                self.on(Ask::LockUndo);
                self.lock_set_at = None;
                if let Some(path) = wanted {
                    self.on(Ask::LockImage(path));
                }
                done(Ok(()));
            }
            Ask::LockImage(path) if self.lock_owned => self.lock_wanted = Some(path),
            Ask::LockUndo if self.lock_owned => self.lock_wanted = None,
            Ask::LockImage(path) => {
                self.lock_wanted = Some(path.clone());
                if self.lock_set_at.is_none_or(|t| t.elapsed() >= lock_image::MIN_GAP) {
                    let said = match lock_image::show(&path) {
                        Ok(()) => {
                            self.lock_set_at = Some(Instant::now());
                            "showing the live wallpaper".to_string()
                        }
                        Err(e) => {
                            log::warn(format!("lock screen: {e}"));
                            e
                        }
                    };
                    self.status().lock = Some(said);
                }
            }
            Ask::LockUndo => {
                self.lock_wanted = None;
                match lock_image::undo() {
                    Ok(true) => {
                        self.lock_set_at = None;
                        self.status().lock = Some("given back".into());
                    }
                    Ok(false) => {}
                    Err(e) => {
                        log::warn(format!("lock screen undo: {e}"));
                        self.status().lock = Some(e);
                    }
                }
            }
            Ask::LivelyOpen { id, screen, reply } => reply(answer(self.lively_open(&id, &screen))),
            Ask::LivelyClose { screen, reply } => reply(answer(self.lively_close(screen.as_deref()))),
            Ask::Import { heic, folder } => {
                let r = heic::import(&heic, &folder);
                let said = match &r {
                    Ok(set) => Ok(format!("{} frames", set.frames.len())),
                    Err(e) => Err(e.clone()),
                };
                if let Err(e) = &said {
                    log::warn(format!("dynamic import: {e}"));
                }
                self.status().imported = Some(said);
            }
        }
    }

    fn apply_settings(&mut self, s: WallpaperSources) {
        let folders_changed = s.folders != self.settings.folders || s.subfolders != self.settings.subfolders || s.download_placeholders != self.settings.download_placeholders || self.watcher.is_none();
        let assign_changed = s.screen != self.settings.screen || s.desktop != self.settings.desktop || s.screens != self.settings.screens;
        let dynamic_changed = s.dynamic != self.settings.dynamic || s.latitude != self.settings.latitude || s.longitude != self.settings.longitude;
        let daily_changed = s.online != self.settings.online;
        self.settings = s;
        if folders_changed {
            self.reindex();
            let folders: Vec<PathBuf> = self.settings.folders.iter().map(PathBuf::from).collect();
            self.watcher = None;
            if !folders.is_empty() {
                let me = self.me.clone();
                self.watcher = Some(watch::Watcher::start(&folders, self.settings.subfolders, move || {
                    let _ = me.send(Ask::Reindex);
                }));
            }
        }
        if assign_changed {
            self.assign();
        }
        if dynamic_changed {
            self.load_dynamic();
        }
        if daily_changed {
            self.daily();
        }
    }

    fn reindex(&mut self) {
        let folders: Vec<PathBuf> = self.settings.folders.iter().map(PathBuf::from).collect();
        self.pictures = index::scan(&folders, self.settings.subfolders, true);
        let placeholders = self.pictures.iter().filter(|p| p.placeholder).count();
        let mut st = self.status();
        st.pictures = self.pictures.len() - placeholders;
        st.placeholders = placeholders;
    }

    /// Sets the pictures the screen and desktop settings name.
    fn assign(&mut self) {
        let screens: Vec<String> = nightsky_win::wallpaper::monitors().into_iter().map(|s| s.id).collect();
        let Some(plan) = assign::plan(&self.settings, &screens, self.desktop.as_deref()) else { return };
        set(&plan);
    }

    // ---------- dynamic sets ----------

    fn load_dynamic(&mut self) {
        self.dynamic = None;
        if self.settings.dynamic.trim().is_empty() {
            return;
        }
        let path = PathBuf::from(&self.settings.dynamic);
        let folder = path.parent().map(PathBuf::from).unwrap_or_default();
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| dynamic::parse(&t, &folder)) {
            Ok(set) => {
                self.dynamic = Some((set, Instant::now(), None));
                self.show_dynamic();
            }
            Err(e) => log::warn(format!("dynamic set unreadable: {e}")),
        }
    }

    fn show_dynamic(&mut self) {
        let (lat, lon) = (self.settings.latitude, self.settings.longitude);
        let Some((set, at, shown)) = self.dynamic.as_mut() else { return };
        let (_, minute) = today_local();
        let solar = set.frames.iter().any(|f| matches!(f.at, dynamic::At::Sun { .. }));
        let pick = if solar {
            // No place set: a mid-latitude sky at this time zone's longitude.
            let lat = lat.unwrap_or(45.0);
            let lon = lon.unwrap_or(utc_offset_minutes() as f64 / 4.0);
            let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
            dynamic::pick_sun(set, solar::sun(unix, lat, lon))
        } else {
            dynamic::pick_time(set, minute)
        };
        // Without the live host, a frame shows from halfway toward it.
        let i = if pick.toward >= 0.5 { pick.to } else { pick.from };
        let file = set.frames[i].file.clone();
        if shown.as_ref() != Some(&file) {
            if file.exists() && nightsky_win::wallpaper::set(&file.to_string_lossy()) {
                *shown = Some(file);
            } else {
                log::warn("a dynamic set's frame is missing");
            }
        }
        // Look again in 10 minutes at most (frames change slowly).
        *at = Instant::now() + Duration::from_secs(600);
    }

    // ---------- online ----------

    fn daily(&mut self) {
        let p = match self.settings.online.daily {
            Daily::Off => return,
            Daily::Bing => Provider::Bing,
            Daily::Spotlight => Provider::Spotlight,
            Daily::Apod => Provider::Apod,
            Daily::Wallhaven => Provider::Wallhaven,
        };
        let (day, minute) = today_local();
        // A PC left on gets the next one as the day turns.
        let tomorrow = Instant::now() + Duration::from_secs(u64::from(1440u32.saturating_sub(minute)) * 60 + 30);
        if self.daily_day == day {
            self.daily_retry = Some(tomorrow);
            return;
        }
        match self.fetch_and_set(p, true) {
            Ok(()) => {
                self.daily_day = day;
                self.save_daily();
                self.daily_retry = Some(tomorrow);
            }
            // Offline: the network watch says when to try again, and so does the
            // clock: a server that didn't answer is no news from the network.
            Err(Trouble::Offline) => self.daily_retry = Some(Instant::now() + Duration::from_secs(900)),
            Err(_) => self.daily_retry = Some(Instant::now() + Duration::from_secs(3600)),
        }
    }

    fn next_online(&mut self) {
        let o = &self.settings.online;
        let p = if o.wallhaven {
            Provider::Wallhaven
        } else if o.spotlight {
            Provider::Spotlight
        } else if o.bing {
            Provider::Bing
        } else if o.apod {
            Provider::Apod
        } else {
            return;
        };
        let _ = self.fetch_and_set(p, false);
    }

    fn save_daily(&self) {
        let v = json!({ "day": self.daily_day, "credit": self.status().credit.clone() });
        let _ = std::fs::create_dir_all(root());
        let _ = std::fs::write(root().join("daily.json"), v.to_string());
    }

    /// Asks a provider, downloads the first picture not shown before (the
    /// newest for a daily one), stores it with its credit and sets it.
    fn fetch_and_set(&mut self, p: Provider, daily: bool) -> Result<(), Trouble> {
        let now = Instant::now();
        if self.backoff.get(&p).is_some_and(|b| b.waiting(now)) {
            return Err(Trouble::Busy);
        }
        let screens = nightsky_win::wallpaper::monitors();
        let biggest = screens.iter().max_by_key(|s| s.width() as i64 * s.height() as i64).map(|s| (s.width(), s.height()));
        let result = match p {
            Provider::Wallhaven => {
                if !self.wallhaven.take(now) {
                    return Err(Trouble::Busy);
                }
                let o = &self.settings.online;
                let key = nightsky_win::credential::read(WALLHAVEN_KEY);
                let ask = online::WallhavenAsk {
                    query: o.wallhaven_query.clone(),
                    sketchy: o.wallhaven_sketchy,
                    ratios: biggest.map(|(w, h)| vec![ratio(w, h)]).unwrap_or_default(),
                    atleast: biggest.map(|(w, h)| format!("{w}x{h}")),
                    seed: if o.wallhaven_query.trim().is_empty() { None } else { Some(self.wallhaven_seed.clone().unwrap_or_else(seed)) },
                    page: 1,
                    key,
                };
                online::fetch(&online::wallhaven_request(&ask), 2 << 20).and_then(|(s, b)| online::parse_wallhaven(s, &b)).map(|(c, seed)| {
                    self.wallhaven_seed = seed;
                    c
                })
            }
            Provider::Bing => online::fetch(&online::bing_request(&self.settings.online.bing_market), 1 << 20).and_then(|(s, b)| online::parse_bing(s, &b, biggest.is_some_and(|(w, _)| w > 1920))),
            Provider::Spotlight => online::fetch(&online::spotlight_request(""), 1 << 20).and_then(|(s, b)| online::parse_spotlight(s, &b)),
            Provider::Apod => {
                let start = week_ago();
                online::fetch(&online::apod_request(nightsky_win::credential::read(APOD_KEY).as_deref(), &start), 1 << 20).and_then(|(s, b)| online::parse_apod(s, &b))
            }
        };
        let list = match result {
            Ok(l) => l,
            Err(t) => {
                self.trouble(p, &t);
                return Err(t);
            }
        };
        self.backoff.entry(p).or_default().fine();
        // Daily: the newest. Otherwise: the first one not in the cache yet.
        let pick = if daily { list.first() } else { list.iter().find(|c| !self.cache.path_of(p, c).exists()).or(list.first()) };
        let Some(c) = pick.cloned() else { return Err(Trouble::Nothing) };
        let path = self.cache.path_of(p, &c);
        let path = if path.exists() {
            self.cache.touch(&path);
            path
        } else {
            match nightsky_win::http::fetch(&c.host, &c.path, 64 << 20) {
                Some((200, bytes)) if bytes.len() > 1024 => self.cache.store(p, &c, &bytes).map_err(|e| Trouble::Changed(e.to_string()))?,
                Some((429, _)) => {
                    self.trouble(p, &Trouble::Busy);
                    return Err(Trouble::Busy);
                }
                Some((s, _)) => {
                    let t = Trouble::Changed(format!("download answered {s}"));
                    self.trouble(p, &t);
                    return Err(t);
                }
                None => return Err(Trouble::Offline),
            }
        };
        // A picture Windows can't open is never set (no black wallpaper).
        if nightsky_win::wall_io::frame_count(&path).is_none() {
            let _ = std::fs::remove_file(&path);
            return Err(Trouble::Changed("not a picture".into()));
        }
        let ok = if self.settings.screens == ScreenMode::Span {
            set(&assign::Apply::Span(path.to_string_lossy().into_owned()))
        } else {
            nightsky_win::wallpaper::set(&path.to_string_lossy())
        };
        if ok {
            let credit = cache::read_sidecar(&path);
            let mut st = self.status();
            st.credit = credit;
            st.trouble = None;
            drop(st);
            self.online_shown = Some(path.clone());
        }
        let shown: Vec<PathBuf> = vec![path];
        self.cache.trim(self.settings.cache_mb, &shown);
        Ok(())
    }

    fn find_lively(&mut self) {
        self.lively_exe = lively::find_exe();
        self.lively_items = if self.lively_exe.is_some() { lively::library() } else { Vec::new() };
        self.status().lively = lively::status_json(self.lively_exe.as_deref(), &self.lively_items);
    }

    fn lively_open(&mut self, id: &str, screen: &str) -> Result<(), String> {
        self.find_lively();
        let exe = self.lively_exe.clone().ok_or("Lively isn't installed")?;
        let item = self.lively_items.iter().find(|i| i.id == id).ok_or("not in Lively's library")?;
        let ids: Vec<String> = nightsky_win::wallpaper::monitors().into_iter().map(|s| s.id).collect();
        let n = lively::screen_number(&ids, screen).ok_or("no such screen")?;
        lively::send(&exe, &lively::Control::Set { folder: item.folder.clone(), screen: n })
    }

    fn lively_close(&mut self, screen: Option<&str>) -> Result<(), String> {
        let exe = self.lively_exe.clone().ok_or("Lively isn't installed")?;
        let n = match screen {
            Some(s) => {
                let ids: Vec<String> = nightsky_win::wallpaper::monitors().into_iter().map(|s| s.id).collect();
                Some(lively::screen_number(&ids, s).ok_or("no such screen")?)
            }
            None => None,
        };
        lively::send(&exe, &lively::Control::Close { screen: n })
    }

    fn keep_shown(&mut self) {
        let Some(path) = self.online_shown.take().filter(|p| p.exists()) else { return };
        match self.cache.keep(&path) {
            Ok(to) => {
                // Point Windows at the picture's new place, so the setting stays true.
                let to = to.to_string_lossy().into_owned();
                for s in nightsky_win::wallpaper::monitors() {
                    if nightsky_win::wallpaper::current_on(&s.id).is_some_and(|now| nightsky_win::wallpaper::same_screen(&now, &path.to_string_lossy())) {
                        let _ = nightsky_win::wallpaper::set_on(&s.id, &to);
                    }
                }
                self.online_shown = Some(PathBuf::from(to));
            }
            Err(e) => log::warn(format!("keeping a picture: {e}")),
        }
    }

    fn trouble(&mut self, p: Provider, t: &Trouble) {
        let said = match t {
            Trouble::Busy => {
                let wait = self.backoff.entry(p).or_default().busy(Instant::now());
                format!("{} is busy; trying again in {} min", title(p), wait.as_secs().div_ceil(60))
            }
            Trouble::Changed(e) => {
                log::warn(format!("{}: {e}", p.name()));
                format!("{} answered in a way Project Night Sky doesn't know", title(p))
            }
            Trouble::Nothing => format!("{} has no picture today", title(p)),
            Trouble::Offline => return,
        };
        self.status().trouble = Some((p.name().into(), said));
    }
}

/// Where the Wallhaven key and APOD key live in Credential Manager.
pub const WALLHAVEN_KEY: &str = "Project Night Sky/Wallhaven";
pub const APOD_KEY: &str = "Project Night Sky/APOD";

fn title(p: Provider) -> &'static str {
    match p {
        Provider::Wallhaven => "Wallhaven",
        Provider::Bing => "Bing",
        Provider::Spotlight => "Windows Spotlight",
        Provider::Apod => "NASA's picture of the day",
    }
}

/// Wallhaven's ratio for a screen ("16x10").
pub fn ratio(w: i32, h: i32) -> String {
    fn gcd(a: i32, b: i32) -> i32 {
        if b == 0 { a.max(1) } else { gcd(b, a % b) }
    }
    let g = gcd(w.abs(), h.abs());
    let (a, b) = (w / g, h / g);
    // 8x5 is how 16:10 reduces; Wallhaven lists it as 16x10.
    if (a, b) == (8, 5) { "16x10".into() } else { format!("{a}x{b}") }
}

fn seed() -> String {
    let n = Instant::now().elapsed().as_nanos() as u64 ^ std::process::id() as u64 ^ cache::now_unix();
    let abc = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    (0..6).map(|i| abc[((n >> (i * 6)) % abc.len() as u64) as usize] as char).collect()
}

fn week_ago() -> String {
    let unix = cache::now_unix().saturating_sub(7 * 86_400) as i64;
    let days = unix.div_euclid(86_400);
    // Civil from days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

/// Sets a plan through the wallpaper object.
pub fn set(plan: &assign::Apply) -> bool {
    use nightsky_win::wallpaper::{Position, position, set_on, set_position};
    match plan {
        assign::Apply::Same(p) => {
            if position() == Some(Position::Span) {
                set_position(Position::Fill);
            }
            nightsky_win::wallpaper::set(p)
        }
        assign::Apply::Span(p) => set_position(Position::Span) && nightsky_win::wallpaper::set(p),
        assign::Apply::Each(list) => {
            if position() == Some(Position::Span) {
                set_position(Position::Fill);
            }
            list.iter().fold(true, |ok, (screen, p)| set_on(screen, p).is_ok() && ok)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_ratios_as_wallhaven_names_them() {
        assert_eq!(ratio(2560, 1600), "16x10");
        assert_eq!(ratio(1920, 1080), "16x9");
        assert_eq!(ratio(3440, 1440), "43x18");
        assert_eq!(ratio(1080, 1920), "9x16");
    }

    #[test]
    fn seeds_are_six_letters() {
        let s = seed();
        assert_eq!(s.len(), 6);
        assert!(s.chars().all(|c| c.is_ascii_alphanumeric()));
    }

    #[test]
    fn a_week_ago_is_a_date() {
        let d = week_ago();
        assert_eq!(d.len(), 10);
        assert_eq!(&d[4..5], "-");
    }
}
