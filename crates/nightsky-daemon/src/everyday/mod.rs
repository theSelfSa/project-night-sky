//! Everyday wallpapers: sets, rotation per set with a no-repeat shuffle,
//! history and Back, Keep and Never again, the island's chip, and video files.
//!
//! The decisions run on a thread of their own (folder scans and Wallpaper
//! Engine's library never touch the UI thread); what to change to goes to
//! the app as a [`Change`], which sets it the way its kind is set: a picture
//! through the wall thread, a video through its first frame and then
//! nightsky-live, Wallpaper Engine and Lively through their own apps. What
//! landed comes back as [`Ask::Landed`].
//!
//! Next and Previous walk the set in use, in its order (its shuffled deck, or
//! the folders' order), so Previous undoes Next. With no set of your own they
//! walk everything the picker shows, in its order ([`walk`]). What can't be
//! shown now is passed over: Wallpaper Engine's items while it isn't running.
//! Back walks what was actually shown, from any source.

pub mod chip;
pub mod deck;
pub mod folder;
pub mod history;
pub mod library;
#[cfg(test)]
mod live_test;
pub mod schedule;
pub mod sets;
pub mod state;
pub mod video;
pub mod walk;

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightsky_engine::wall_config::{Order, Together, WallSet};
use serde_json::{Value, json};

use history::{History, Shown};
use library::{Entry, Kind, norm, same};
use state::{Everyday, Files, Hidden, HiddenList, set_key};

/// How often rotation looks at the clock (sooner when a change is due).
const TICK: Duration = Duration::from_secs(20);
/// The wallpapers ticked in the picker, kept as this set's picks: while any
/// can show, the whole library's rotation goes through them alone.
pub const TICKED: &str = "Ticked";
/// How long the library is trusted before it's read again.
const LIBRARY_AGE: Duration = Duration::from_secs(120);
/// How long Wallpaper Engine's library is waited for.
const ENGINE_WAIT: Duration = Duration::from_secs(4);
/// How long a screen's change may take to land before the next screen's goes.
const SCREEN_WAIT: Duration = Duration::from_secs(12);
/// For this long after a change lands, history is believed over what's read
/// back: Wallpaper Engine writes what it plays a moment late.
const FRESH: Duration = Duration::from_secs(5);

/// What everyday use reads from the settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub sets: Vec<WallSet>,
    /// `launch.wallpaper_seconds` (or its minutes): Everything's rotation.
    pub legacy_seconds: u32,
    /// The library's folders, and whether to look in their subfolders.
    pub folders: Vec<(PathBuf, bool)>,
    /// Whether you chose them, rather than the one your wallpaper is in standing in.
    pub chosen: bool,
    /// Whether Wallpaper Engine's items are shown at all.
    pub engine: bool,
}

/// What you asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Next,
    Previous,
    Random,
    Back,
    Keep,
    Never,
    UseSet(String),
    /// Straight to this one (from Settings' history).
    Go(String),
    /// A folder just chosen: one of its wallpapers, the rest of them next.
    Folder(PathBuf),
}

/// The picker's part in a change it asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Picked {
    pub effect: Option<crate::wall::effects::Effect>,
    /// The picker's own screen is one of those changing.
    pub here: bool,
}

/// One change for the app to make.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// What it is: a path, `we:<id>` or `lively:<id>`.
    pub key: String,
    pub kind: Kind,
    /// The picture the wall thread sets: the file, or a video's first frame.
    pub file: Option<String>,
    /// The screens it goes to (none: every screen).
    pub screens: Option<Vec<String>>,
    /// Shorter, and a run of them sets only where it rests.
    pub quick: bool,
    pub name: String,
    pub set: String,
    pub source: String,
    /// Back's own change: already in history.
    pub back: bool,
    pub picked: Option<Picked>,
}

/// What the thread asks of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Change(Change),
    /// The pictures Next and Previous would change to now: made ready ahead.
    Ahead(Vec<String>),
    /// Says what an action did (Keep, a set chosen…).
    Said { icon: &'static str, label: String },
    Failed(String),
}

pub type Sink = Box<dyn Fn(Do) + Send>;
pub type Reply = Box<dyn FnOnce(Value) + Send>;

pub enum Ask {
    Settings(Box<Settings>),
    Op(Op),
    /// The theme's light or dark now.
    Dark(bool),
    /// The picker opened or closed.
    Picker(bool),
    /// A change landed (or a live one was asked for).
    Landed { shown: Shown, back: bool },
    /// The picker chose a video: its first frame is made, then it changes.
    Video { path: String, screens: Option<Vec<String>>, picked: Picked },
    Hide(String),
    Unhide(String),
    /// Adds a wallpaper to a set by hand, or takes it out.
    Pick { set: String, key: String, add: bool },
    /// Settings' questions and requests (`{"do": …}`).
    Query { message: Value, reply: Reply },
    /// The library, read again off the thread.
    Library(Gathered),
    /// What the picker shows, in its order: Next and Previous walk it.
    Order(Vec<String>),
    /// A library folder changed.
    Stale,
}

/// The handle the app keeps.
pub struct Service {
    tx: Sender<Ask>,
    status: Arc<Mutex<Value>>,
}

impl Service {
    pub fn start(settings: Settings, sources: Option<Sender<crate::wallpaper::Ask>>, sink: Sink) -> Option<Service> {
        let (tx, rx) = mpsc::channel();
        let me = tx.clone();
        let status = Arc::new(Mutex::new(json!({})));
        let st = status.clone();
        std::thread::Builder::new()
            .name("nightsky-everyday".into())
            .spawn(move || {
                // SAFETY: COM for the wallpaper object on this thread.
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
                }
                let mut w = Worker::new(settings, sources, sink, st, Files::here());
                w.me = Some(me);
                w.run(rx);
            })
            .ok()?;
        Some(Service { tx, status })
    }

    pub fn ask(&self, a: Ask) {
        let _ = self.tx.send(a);
    }

    /// A sender for another thread to ask with.
    pub fn asker(&self) -> Sender<Ask> {
        self.tx.clone()
    }

    pub fn status(&self) -> Value {
        self.status.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// The library as read last.
#[derive(Default)]
struct Lib {
    entries: Vec<Entry>,
    /// Pictures to show when there's nothing else ([`Gathered`]).
    spare: Vec<Entry>,
    /// When it was read; none asks for it to be read again.
    at: Option<Instant>,
    /// Read once: from then on it is used as it is while read again.
    read: bool,
    refreshing: bool,
    /// The folders, watched: a change reads it again.
    watcher: Option<crate::wallpaper::watch::Watcher>,
}

struct Worker {
    settings: Settings,
    sources: Option<Sender<crate::wallpaper::Ask>>,
    sink: Sink,
    status: Arc<Mutex<Value>>,
    files: Files,
    lib: Lib,
    state: Everyday,
    history: History,
    hidden: HiddenList,
    /// Hand picks made in the picker, by set: `picks.json`.
    picks: std::collections::BTreeMap<String, Vec<String>>,
    dark: bool,
    picker_open: bool,
    /// The rotation changed since the loop last looked.
    rewound: bool,
    /// Each screen's own change, one after another.
    queue: VecDeque<Change>,
    queue_sent: Option<Instant>,
    held: Option<&'static str>,
    /// What the screen shows (a picture's original, or Wallpaper Engine's
    /// item), asked each time.
    windows_now: fn() -> Option<String>,
    /// What holds rotation back (a test answers for the screen and power).
    held_by: fn(schedule::Gates) -> Option<&'static str>,
    /// Whether Wallpaper Engine runs, asked each time.
    engine_on: fn() -> bool,
    /// The same for Lively.
    lively_on: fn() -> bool,
    /// Has items of Wallpaper Engine's pose for a full-size still.
    pose: fn(Vec<String>),
    /// The picker's order, as it last showed its cards.
    order: Vec<String>,
    /// Asked for and not landed yet, the last one last: a quick run goes on
    /// from there, and past one that wouldn't open.
    walked: Vec<String>,
    landed_at: Option<Instant>,
    /// What Next and Previous would change to.
    ahead: Vec<Entry>,
    /// This thread's own queue, for the library read off it.
    me: Option<Sender<Ask>>,
}

/// What the screen shows: Wallpaper Engine's item where it plays, else the
/// picture Windows shows, named by what it was made from.
fn windows_now() -> Option<String> {
    crate::wallpaper::engine_still::playing_on(None).or_else(crate::wall::current).map(|p| video::original_of_still(&p).unwrap_or(p))
}

fn now() -> schedule::Now {
    schedule::Now { unix: crate::now::unix() as i64, offset_min: crate::wallpaper::utc_offset_minutes() }
}

impl Worker {
    fn new(settings: Settings, sources: Option<Sender<crate::wallpaper::Ask>>, sink: Sink, status: Arc<Mutex<Value>>, files: Files) -> Worker {
        let picks = std::fs::read(files.dir.join("picks.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Worker {
            settings,
            sources,
            sink,
            status,
            state: files.everyday(),
            history: files.history(),
            hidden: files.hidden(),
            picks,
            files,
            lib: Lib::default(),
            dark: true,
            picker_open: false,
            rewound: false,
            queue: VecDeque::new(),
            queue_sent: None,
            held: None,
            windows_now,
            held_by: schedule::held,
            engine_on: crate::wallpaper::engine::running,
            lively_on: crate::wallpaper::lively::running,
            pose: |ids| crate::wallpaper::pose::ask(ids, None, None),
            order: Vec::new(),
            walked: Vec::new(),
            landed_at: None,
            ahead: Vec::new(),
            me: None,
        }
    }

    fn run(mut self, rx: Receiver<Ask>) {
        self.publish();
        self.watch();
        let now = self.current();
        self.send_ahead(now);
        let mut next_tick = Instant::now() + Duration::from_secs(5);
        loop {
            let wait = next_tick.saturating_duration_since(Instant::now());
            match rx.recv_timeout(wait) {
                Ok(a) => self.on(a),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if Instant::now() >= next_tick {
                self.tick();
                next_tick = Instant::now() + self.due_in().map_or(TICK, |d| d.min(TICK));
            } else if self.rewound {
                // The rotation changed: its wait counts from now.
                next_tick = next_tick.min(Instant::now() + Duration::from_millis(200));
            }
            self.rewound = false;
            // A screen's change that never landed doesn't hold up the others.
            if self.queue_sent.is_some_and(|t| t.elapsed() >= SCREEN_WAIT) {
                self.send_queued();
            }
        }
    }

    fn on(&mut self, a: Ask) {
        match a {
            Ask::Settings(s) => {
                if *s != self.settings {
                    let was = self.active().rotation;
                    self.settings = *s;
                    if self.active().rotation != was {
                        self.restart_wait();
                    }
                    self.lib.at = None;
                    self.watch();
                }
            }
            Ask::Op(op) => self.op(op),
            Ask::Dark(d) => {
                let flipped = d != self.dark;
                self.dark = d;
                if flipped {
                    self.tick();
                }
            }
            Ask::Picker(open) => {
                self.picker_open = open;
                if !open {
                    // Folders may have changed while it was open.
                    self.lib.at = None;
                    // What Next and Previous change to, made ready again.
                    let now = self.current();
                    self.send_ahead(now);
                }
            }
            Ask::Landed { shown, back } => self.landed(shown, back),
            Ask::Video { path, screens, picked } => {
                let e = Entry::of_file(std::path::Path::new(&path), Kind::Video);
                if let Some(c) = self.change_for(&e, screens, false, "", false, Some(picked)) {
                    (self.sink)(Do::Change(c));
                }
            }
            Ask::Hide(key) => {
                self.hide(&key);
            }
            Ask::Unhide(key) => {
                if self.hidden.unhide(&key) {
                    self.files.save_hidden(&self.hidden);
                }
            }
            Ask::Pick { set, key, add } => self.pick(&set, &key, add),
            Ask::Query { message, reply } => reply(self.query(&message)),
            Ask::Order(keys) => self.order = keys,
            Ask::Library(got) => {
                self.lib.take(got);
                self.lib.at = Some(Instant::now());
                self.lib.read = true;
                self.lib.refreshing = false;
            }
            Ask::Stale => {
                self.lib.at = None;
                if self.lib.read {
                    let _ = self.library();
                }
            }
        }
        self.publish();
    }

    // ------------------------------------------------------------- library

    /// The library: read here the first time; after that used as it is
    /// while it is read again on a thread of its own (a change never waits
    /// on a folder scan or on Wallpaper Engine's library).
    fn library(&mut self) -> &[Entry] {
        if self.lib.at.is_none_or(|t| t.elapsed() >= LIBRARY_AGE) {
            match self.me.clone() {
                Some(me) if self.lib.read => {
                    if !self.lib.refreshing {
                        self.lib.refreshing = true;
                        let (settings, sources) = (self.settings.clone(), self.sources.clone());
                        let _ = std::thread::Builder::new().name("nightsky-everyday-library".into()).spawn(move || {
                            // SAFETY: COM for the shell's objects on this thread.
                            let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
                            let _ = me.send(Ask::Library(gather(&settings, sources.as_ref())));
                        });
                    }
                }
                _ => {
                    let got = gather(&self.settings, self.sources.as_ref());
                    self.lib.take(got);
                    self.lib.at = Some(Instant::now());
                    self.lib.read = true;
                }
            }
        }
        &self.lib.entries
    }

    /// Watches the library's folders.
    fn watch(&mut self) {
        let Some(me) = self.me.clone() else { return };
        let mut folders: Vec<PathBuf> = self.settings.folders.iter().map(|(f, _)| f.clone()).collect();
        let mut deep = self.settings.folders.iter().any(|(_, d)| *d);
        for s in &self.settings.sets {
            folders.extend(s.folders.iter().map(PathBuf::from));
            deep |= s.subfolders;
        }
        self.lib.watcher = None;
        if !folders.is_empty() {
            self.lib.watcher = Some(crate::wallpaper::watch::Watcher::start(&folders, deep, move || {
                let _ = me.send(Ask::Stale);
            }));
        }
    }

    /// Tells the app what Next and Previous would change to from `current`
    /// in the set in use, so they are made ready ahead (pictures only).
    fn send_ahead(&mut self, current: Option<String>) {
        let set = self.active();
        let members = self.showable(&set);
        let keys: Vec<String> = members.iter().map(|e| e.key.clone()).collect();
        let peek: Vec<Option<String>> = match set.rotation.order {
            _ if self.whole(&set) => {
                let order = self.walk_order(current.as_deref());
                [1, -1].map(|step| walk::beside(&order, &keys, current.as_deref(), step)).to_vec()
            }
            Order::Shuffle => match self.state.decks.get(&set_key(&set.name)) {
                Some(deck) => {
                    let avoid: Vec<String> = current.iter().cloned().collect();
                    vec![deck.clone().next(&keys, &avoid), deck.clone().previous()]
                }
                None => Vec::new(),
            },
            Order::InOrder => vec![deck::in_order(&keys, current.as_deref(), 1), deck::in_order(&keys, current.as_deref(), -1)],
        };
        let ahead: Vec<Entry> = peek.into_iter().flatten().filter_map(|k| members.iter().find(|e| same(&e.key, &k)).cloned()).collect();
        let paths: Vec<String> = ahead.iter().filter_map(drawn_from).collect();
        if !paths.is_empty() {
            (self.sink)(Do::Ahead(paths));
        }
        self.ahead = ahead;
    }

    /// What comes next has its full-size picture before it's asked for: a
    /// Wallpaper Engine item without one poses for it, off this thread.
    fn ready_ahead(&self) {
        let ids: Vec<String> = self.ahead.iter().filter(|e| e.kind == Kind::Engine).filter_map(|e| e.key.strip_prefix("we:")).map(str::to_string).collect();
        if !ids.is_empty() {
            (self.pose)(ids);
        }
    }
}

/// The picture a change to this one draws, when there is one already.
fn drawn_from(e: &Entry) -> Option<String> {
    let made = |p: PathBuf| p.is_file().then(|| p.display().to_string());
    match e.kind {
        Kind::Still | Kind::Online => Some(e.key.clone()),
        Kind::Video => video::made_still(std::path::Path::new(&e.key)).and_then(made),
        Kind::Engine => crate::wallpaper::engine_still::named(e.key.strip_prefix("we:")?).and_then(made),
        Kind::Lively => None,
    }
}

/// What reading the library found.
#[derive(Default)]
pub struct Gathered {
    entries: Vec<Entry>,
    /// Only when there's nothing but Wallpaper Engine's items (or nothing at
    /// all): pictures that are on this PC anyway, for while it isn't running.
    spare: Vec<Entry>,
}

impl Lib {
    fn take(&mut self, got: Gathered) {
        (self.entries, self.spare) = (got.entries, got.spare);
    }
}

/// Reads the library: the folders, Project Night Sky's online pictures, and the apps'
/// items.
fn gather(settings: &Settings, sources: Option<&Sender<crate::wallpaper::Ask>>) -> Gathered {
    let colours = crate::island::wallpick::load::read_colours();
    let mut folders: Vec<(PathBuf, bool)> = settings.folders.clone();
    for s in &settings.sets {
        folders.extend(s.folders.iter().map(|f| (PathBuf::from(f), s.subfolders)));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (f, deep) in folders {
        for p in library::files_in(&[f], deep) {
            let key = p.display().to_string();
            if !seen.insert(norm(&key)) {
                continue;
            }
            let mut e = Entry::of_file(&p, if library::is_video(&p) { Kind::Video } else { Kind::Still });
            e.colour = colours.get(&key).map(|c| c.1);
            out.push(e);
        }
    }
    let cache = crate::wallpaper::cache::Cache::new(crate::wallpaper::root());
    let mut online: Vec<PathBuf> = cache.items().into_iter().map(|i| i.path).collect();
    if let Ok(kept) = std::fs::read_dir(cache.kept()) {
        online.extend(kept.flatten().map(|e| e.path()));
    }
    for p in online.into_iter().filter(|p| p.is_file() && nightsky_win::wallpaper::is_picture(p)) {
        let key = p.display().to_string();
        if seen.insert(norm(&key)) {
            let mut e = Entry::of_file(&p, Kind::Online);
            e.colour = colours.get(&key).map(|c| c.1);
            out.push(e);
        }
    }
    if settings.engine {
        out.extend(engine_items(sources));
    }
    if crate::wallpaper::lively::find_exe().is_some() {
        out.extend(crate::wallpaper::lively::library().into_iter().map(|i| Entry {
            key: format!("lively:{}", i.id),
            name: i.title,
            folder: "Lively".into(),
            kind: Kind::Lively,
            tags: Vec::new(),
            colour: None,
            modified: 0,
            thumb: i.preview.map(|p| p.display().to_string()),
        }));
    }
    let spare = || folder::spare().into_iter().map(|p| Entry::of_file(&p, if library::is_video(&p) { Kind::Video } else { Kind::Still }));
    let chosen = settings.chosen || settings.sets.iter().any(|s| !s.folders.is_empty());
    if out.len() == 1 && folder::wants_spare(1, chosen) {
        out.extend(spare().filter(|e| seen.insert(norm(&e.key))));
    }
    let spare = if out.iter().all(|e| matches!(e.kind, Kind::Engine | Kind::Lively)) { spare().collect() } else { Vec::new() };
    Gathered { entries: out, spare }
}

fn engine_items(sources: Option<&Sender<crate::wallpaper::Ask>>) -> Vec<Entry> {
    let Some(tx) = sources else { return Vec::new() };
    let (back, answer) = mpsc::channel();
    let reply: crate::wallpaper::Reply = Box::new(move |v| {
        let _ = back.send(v);
    });
    if tx.send(crate::wallpaper::Ask::EngineLibrary { screen: None, reply }).is_err() {
        return Vec::new();
    }
    answer.recv_timeout(ENGINE_WAIT).map(|v| engine_entries(&v)).unwrap_or_default()
}

impl Worker {
    fn favourites(&self) -> HashSet<String> {
        crate::island::wallpick::load::read_favourites().iter().map(|f| norm(f)).collect()
    }

    // ---------------------------------------------------------------- sets

    fn sets(&self) -> Vec<WallSet> {
        sets::all(&self.settings.sets, self.settings.legacy_seconds)
    }

    /// The set in use (Everything when the one named is gone).
    fn active(&self) -> WallSet {
        let all = self.sets();
        sets::find(&all, &self.state.active).or_else(|| all.iter().find(|s| s.is_everything())).cloned().unwrap_or_else(|| sets::everything(0))
    }

    /// For the whole library's rotation: the ticked ones, as a set of their
    /// own with its rotation, while any of them can show now.
    fn ticked_for(&mut self, set: &WallSet) -> Option<WallSet> {
        if !set.is_everything() || self.picks.get(&set_key(TICKED)).is_none_or(Vec::is_empty) {
            return None;
        }
        let ticked = WallSet { name: TICKED.into(), rotation: set.rotation.clone(), ..Default::default() };
        (!self.showable(&ticked).is_empty()).then_some(ticked)
    }

    /// The rotation in use starts its wait again from now.
    fn restart_wait(&mut self) {
        let set = self.active();
        if let Some(mem) = self.state.memory.get_mut(&set_key(&set.name)) {
            mem.since = None;
            self.files.save_everyday(&self.state);
        }
        self.rewound = true;
    }

    /// How long until the rotation in use is due, for one every so many
    /// seconds (the others look every [`TICK`]).
    fn due_in(&self) -> Option<Duration> {
        let set = self.active();
        let r = &set.rotation;
        if r.when != nightsky_engine::wall_config::When::Minutes {
            return None;
        }
        let since = self.state.memory.get(&set_key(&set.name))?.since?;
        let left = since + r.every_s() - crate::now::unix() as i64;
        Some(Duration::from_secs(left.max(1) as u64))
    }

    fn members(&mut self, set: &WallSet) -> Vec<Entry> {
        let mut s = set.clone();
        if let Some(p) = self.picks.get(&set_key(&set.name)) {
            s.items.extend(p.iter().cloned());
        }
        let hidden = self.hidden.keys();
        let favs = self.favourites();
        let lib = self.library().to_vec();
        sets::members(&s, &lib, &hidden, &favs)
    }

    /// The set's members that can be shown now: without Wallpaper Engine's
    /// or Lively's items while it isn't running. The whole library never comes up empty
    /// while there's a picture on this PC.
    fn showable(&mut self, set: &WallSet) -> Vec<Entry> {
        let mut members = self.members(set);
        if members.iter().any(|e| e.kind == Kind::Engine) && !(self.engine_on)() {
            members.retain(|e| e.kind != Kind::Engine);
        }
        if members.iter().any(|e| e.kind == Kind::Lively) && !(self.lively_on)() {
            members.retain(|e| e.kind != Kind::Lively);
        }
        if members.is_empty() && set.is_everything() {
            let hidden = self.hidden.keys();
            members = self.lib.spare.iter().filter(|e| !hidden.contains(&norm(&e.key))).cloned().collect();
        }
        members
    }

    /// Whether this is the built-in whole library: Next and Previous walk it
    /// as the picker shows it (one of your own has its own order).
    fn whole(&self, set: &WallSet) -> bool {
        set.is_everything() && !self.settings.sets.iter().any(WallSet::is_everything)
    }

    /// What Next and Previous walk from `from`: the picker's order when it
    /// showed `from`, else the whole library by name, as the picker sorts it.
    /// Hidden ones and those that can't be shown now keep their places.
    fn walk_order(&self, from: Option<&str>) -> Vec<String> {
        if from.is_some_and(|f| self.order.iter().any(|k| same(k, f))) {
            return self.order.clone();
        }
        walk::by_name(self.lib.entries.iter().chain(&self.lib.spare))
    }

    /// Where the next change goes on from: the last one asked for, landed
    /// yet or not, else what's on screen.
    fn from(&self) -> Option<String> {
        self.walked.last().cloned().or_else(|| self.current())
    }

    /// What's on screen now, as history and the screen say.
    fn current(&self) -> Option<String> {
        let fresh = self.landed_at.is_some_and(|t| t.elapsed() < FRESH);
        match (self.history.now(), (self.windows_now)()) {
            (Some(h), _) if fresh => Some(h.key.clone()),
            // Chosen in Wallpaper Engine itself since.
            (_, Some(w)) if w.starts_with("we:") => Some(w),
            // A picture set elsewhere since: Windows knows better.
            (Some(h), Some(w)) if Entry::kind_of_key(&h.key).is_some_and(Kind::is_file) && !same(&w, &h.key) => Some(w),
            (Some(h), _) => Some(h.key.clone()),
            (None, w) => w,
        }
    }

    // ----------------------------------------------------------- changes

    /// The change for an entry: a video's first frame is made here.
    fn change_for(&self, e: &Entry, screens: Option<Vec<String>>, quick: bool, set: &str, back: bool, picked: Option<Picked>) -> Option<Change> {
        let file = match e.kind {
            Kind::Video => match video::first_frame_still(std::path::Path::new(&e.key)) {
                Ok(f) => Some(f.display().to_string()),
                Err(why) => {
                    crate::log::warn(format!("video wallpaper: {why}"));
                    (self.sink)(Do::Failed(format!("Can't play this video: {why}")));
                    return None;
                }
            },
            Kind::Engine | Kind::Lively => None,
            _ => Some(e.key.clone()),
        };
        Some(Change { key: e.key.clone(), kind: e.kind, file, screens, quick, name: e.name.clone(), set: set.to_string(), source: e.kind.source().to_string(), back, picked })
    }

    /// Changes to the next of `set` (as its rotation orders it), on every
    /// screen, or each screen its own.
    fn advance(&mut self, set: &WallSet, order: Order, together: Together, step: i32) -> bool {
        let members = self.showable(set);
        let keys: Vec<String> = members.iter().map(|e| e.key.clone()).collect();
        let current = self.from();
        let screens: Vec<Option<Vec<String>>> = match together {
            Together::Each => {
                let m = nightsky_win::wallpaper::monitors();
                if m.len() > 1 { m.into_iter().map(|s| Some(vec![s.id])).collect() } else { vec![None] }
            }
            Together::Alike => vec![None],
        };
        let deck_key = set_key(&set.name);
        let mut chosen: Vec<String> = Vec::new();
        for _ in &screens {
            let key = match order {
                Order::Shuffle => {
                    let deck = self.state.decks.entry(deck_key.clone()).or_insert_with(|| deck::Deck::new(crate::now::unix() ^ 0x5EED));
                    if step < 0 {
                        deck.previous()
                    } else {
                        let avoid: Vec<String> = current.iter().cloned().chain(chosen.iter().cloned()).collect();
                        deck.next(&keys, &avoid)
                    }
                }
                Order::InOrder => deck::in_order(&keys, chosen.last().map(String::as_str).or(current.as_deref()), if step < 0 { -1 } else { 1 }),
            };
            match key {
                Some(k) => chosen.push(k),
                None => break,
            }
        }
        if chosen.is_empty() {
            self.files.save_everyday(&self.state);
            return false;
        }
        self.walked.extend(chosen.iter().cloned());
        let mut changes = Vec::new();
        for (key, on) in chosen.iter().zip(screens) {
            if let Some(e) = members.iter().find(|e| same(&e.key, key))
                && let Some(c) = self.change_for(e, on, true, &set.name, false, None)
            {
                changes.push(c);
            }
        }
        self.queue = changes.into();
        self.send_queued();
        // Saved once the change is on its way, and what comes after made ready.
        self.files.save_everyday(&self.state);
        self.send_ahead(chosen.last().cloned());
        true
    }

    /// Next or Previous in the whole library; false when there's nothing.
    fn walk_on(&mut self, set: &WallSet, step: i32) -> bool {
        let members = self.showable(set);
        let keys: Vec<String> = members.iter().map(|e| e.key.clone()).collect();
        let from = self.from();
        let order = self.walk_order(from.as_deref());
        // Nothing the picker showed can be shown now: the whole library.
        let next = walk::beside(&order, &keys, from.as_deref(), step).or_else(|| walk::beside(&walk::by_name(&members), &keys, from.as_deref(), step));
        let Some(e) = next.and_then(|k| members.into_iter().find(|e| same(&e.key, &k))) else { return false };
        if from.as_deref().is_some_and(|f| same(f, &e.key)) {
            (self.sink)(Do::Said { icon: "wallpaper", label: "The only wallpaper: choose a folder for more".into() });
            return true;
        }
        self.show(&e, &set.name);
        true
    }

    /// Changes to `e` at once, and has what comes after it made ready.
    fn show(&mut self, e: &Entry, set: &str) {
        self.walked.push(e.key.clone());
        if let Some(c) = self.change_for(e, None, true, set, false, None) {
            (self.sink)(Do::Change(c));
        }
        self.send_ahead(Some(e.key.clone()));
    }

    fn send_queued(&mut self) {
        self.queue_sent = None;
        if let Some(c) = self.queue.pop_front() {
            (self.sink)(Do::Change(c));
            if !self.queue.is_empty() {
                self.queue_sent = Some(Instant::now());
            }
        }
    }

    fn op(&mut self, op: Op) {
        match op {
            Op::Next | Op::Previous => {
                let set = self.active();
                let step = if op == Op::Next { 1 } else { -1 };
                if self.whole(&set) {
                    if !self.walk_on(&set, step) {
                        (self.sink)(Do::Failed(empty_set(&set)));
                    }
                } else if !self.advance(&set, set.rotation.order, Together::Alike, step) {
                    if op == Op::Previous {
                        // The start of the deck's cycle: what was shown before.
                        self.op(Op::Back);
                    } else {
                        (self.sink)(Do::Failed(empty_set(&set)));
                    }
                }
            }
            Op::Random => {
                let set = self.active();
                let members = self.showable(&set);
                let current = self.from();
                let others: Vec<&Entry> = members.iter().filter(|e| current.as_deref().is_none_or(|c| !same(c, &e.key))).collect();
                if others.is_empty() {
                    (self.sink)(Do::Failed(empty_set(&set)));
                    return;
                }
                let i = (crate::now::unix() ^ (Instant::now().elapsed().as_nanos() as u64).wrapping_mul(0x9E37_79B9)) as usize % others.len();
                let e = others[i].clone();
                self.show(&e, &set.name);
            }
            Op::Folder(dir) => {
                let found: Vec<Entry> = library::files_in(&[dir], true).iter().map(|p| Entry::of_file(p, if library::is_video(p) { Kind::Video } else { Kind::Still })).collect();
                // In the library now; the settings' change has it read again.
                for e in &found {
                    if !self.lib.entries.iter().any(|h| same(&h.key, &e.key)) {
                        self.lib.entries.push(e.clone());
                    }
                }
                let hidden = self.hidden.keys();
                self.order = walk::by_name(&found);
                let first = self.order.iter().find(|k| !hidden.contains(&norm(k))).and_then(|k| found.iter().find(|e| same(&e.key, k))).cloned();
                match first {
                    Some(e) => self.show(&e, ""),
                    None => (self.sink)(Do::Failed("No pictures or videos in that folder".into())),
                }
            }
            Op::Back => {
                let hidden = self.hidden.clone();
                let found = self.history.back(|s| !hidden.contains(&s.key) && usable(&s.key));
                self.files.save_history(&self.history);
                match found {
                    Some(s) => {
                        let kind = Entry::kind_of_key(&s.key).unwrap_or(Kind::Still);
                        let e = Entry { key: s.key.clone(), name: s.name.clone(), folder: String::new(), kind, tags: Vec::new(), colour: None, modified: 0, thumb: None };
                        if let Some(mut c) = self.change_for(&e, s.screens.clone(), true, &s.set, true, None) {
                            c.source = if s.source.is_empty() { c.source } else { s.source };
                            (self.sink)(Do::Change(c));
                        }
                    }
                    None => (self.sink)(Do::Said { icon: "wallpaper", label: "Nothing before this wallpaper".into() }),
                }
            }
            Op::Keep => {
                if self.state.kept.take().is_some() {
                    (self.sink)(Do::Said { icon: "wallpaper", label: "Rotation on again".into() });
                } else {
                    let now = self.current();
                    // An online picture moves out of the cache, never trimmed.
                    if let (Some(tx), Some(k)) = (&self.sources, &now)
                        && k.to_lowercase().contains("\\wallpaper\\cache\\")
                    {
                        let _ = tx.send(crate::wallpaper::Ask::Keep);
                    }
                    self.state.kept = Some(now.unwrap_or_default());
                    (self.sink)(Do::Said { icon: "wallpaper", label: "Kept · rotation paused".into() });
                }
                self.files.save_everyday(&self.state);
            }
            Op::Never => {
                let Some(key) = self.current() else {
                    (self.sink)(Do::Failed("No wallpaper to hide".into()));
                    return;
                };
                let name = self.history.now().filter(|h| same(&h.key, &key)).map(|h| h.name.clone()).unwrap_or_else(|| name_of(&key));
                if self.hide(&key) {
                    (self.sink)(Do::Said { icon: "wallpaper", label: format!("Never again: {name}") });
                }
                if self.state.kept.as_deref().is_some_and(|k| same(k, &key)) {
                    self.state.kept = None;
                    self.files.save_everyday(&self.state);
                }
                self.op(Op::Next);
            }
            Op::UseSet(name) => {
                let all = self.sets();
                let Some(set) = sets::find(&all, &name).cloned() else {
                    (self.sink)(Do::Failed(format!("No wallpaper set named {name}")));
                    return;
                };
                self.state.active = set.name.clone();
                self.state.kept = None;
                let mem = self.state.memory.entry(set_key(&set.name)).or_default();
                schedule::changed(mem, now(), self.dark, nightsky_win::power::signed_in_at());
                self.files.save_everyday(&self.state);
                (self.sink)(Do::Said { icon: "wallpaper", label: format!("Wallpapers: {}", set.name) });
                if !self.advance(&set, set.rotation.order, set.rotation.screens, 1) {
                    (self.sink)(Do::Failed(empty_set(&set)));
                }
            }
            Op::Go(key) => {
                // The library's entry when it has one, so a key or command
                // naming `we:<id>` shows the item's title, not its id.
                let known = self.library().iter().find(|e| same(&e.key, &key)).cloned();
                let e = known.unwrap_or_else(|| {
                    let kind = Entry::kind_of_key(&key).unwrap_or(Kind::Still);
                    let name = self.history.list.iter().find(|h| same(&h.key, &key)).map(|h| h.name.clone()).unwrap_or_else(|| name_of(&key));
                    Entry { key: key.clone(), name, folder: String::new(), kind, tags: Vec::new(), colour: None, modified: 0, thumb: None }
                });
                if !usable(&key) {
                    // Said, not dropped: a dial key or command naming a
                    // file that's gone shows why nothing changed.
                    (self.sink)(Do::Failed(format!("{} isn't there any more", e.name)));
                } else if let Some(c) = self.change_for(&e, None, false, "", false, None) {
                    (self.sink)(Do::Change(c));
                }
            }
        }
    }

    /// Hides a wallpaper; false when it already was.
    fn hide(&mut self, key: &str) -> bool {
        let name = self.history.list.iter().find(|h| same(&h.key, key)).map(|h| h.name.clone()).unwrap_or_else(|| name_of(key));
        if !self.hidden.hide(Hidden { key: key.to_string(), name, at: crate::now::unix() as i64 }) {
            return false;
        }
        self.files.save_hidden(&self.hidden);
        self.history.forget(key);
        self.files.save_history(&self.history);
        true
    }

    fn pick(&mut self, set: &str, key: &str, add: bool) {
        let list = self.picks.entry(set_key(set)).or_default();
        list.retain(|k| !same(k, key));
        if add {
            list.push(key.to_string());
        }
        self.picks.retain(|_, v| !v.is_empty());
        let _ = state::write_whole(&self.files.dir.join("picks.json"), &serde_json::to_vec_pretty(&self.picks).unwrap_or_default());
        if add && set_key(set) != set_key(TICKED) {
            (self.sink)(Do::Said { icon: "wallpaper", label: format!("Added to {set}") });
        }
    }

    fn landed(&mut self, mut shown: Shown, back: bool) {
        // The picker's Wallpaper Engine and Lively items come by key alone.
        if (shown.name.is_empty() || shown.name == shown.key)
            && let Some(e) = self.lib.entries.iter().find(|e| same(&e.key, &shown.key))
        {
            shown.name = e.name.clone();
        }
        // A run goes on from what's still to come; anything else starts anew.
        match self.walked.iter().rposition(|k| same(k, &shown.key)) {
            Some(i) => drop(self.walked.drain(..=i)),
            None => self.walked.clear(),
        }
        self.landed_at = Some(Instant::now());
        if !back {
            self.history.push(shown);
        }
        self.files.save_history(&self.history);
        // Any change starts the rotation's wait again.
        let set = self.active();
        let mem = self.state.memory.entry(set_key(&set.name)).or_default();
        schedule::changed(mem, now(), self.dark, nightsky_win::power::signed_in_at());
        self.files.save_everyday(&self.state);
        if self.queue_sent.is_some() {
            self.send_queued();
        }
        if self.walked.is_empty() {
            let now = self.current();
            self.send_ahead(now);
            self.ready_ahead();
        }
    }

    // ------------------------------------------------------------ rotation

    fn gates(&self) -> schedule::Gates {
        schedule::Gates {
            full_screen: crate::fullscreen::taken(nightsky_win::window::front()),
            saver: nightsky_win::power::saver_on(),
            locked: nightsky_win::power::session_locked(),
            picker: self.picker_open,
            kept: self.state.kept.is_some(),
        }
    }

    fn tick(&mut self) {
        let set = self.active();
        let r = set.rotation.clone();
        self.held = None;
        if r.when == nightsky_engine::wall_config::When::Off {
            self.publish();
            return;
        }
        let (now, dark, signin) = (now(), self.dark, nightsky_win::power::signed_in_at());
        let mem = self.state.memory.entry(set_key(&set.name)).or_default();
        if mem.since.is_none() {
            // A rotation begins: it waits its first interval from now.
            schedule::changed(mem, now, dark, signin);
            self.files.save_everyday(&self.state);
            self.publish();
            return;
        }
        if mem.signin.is_none() {
            mem.signin = signin;
        }
        if mem.dark.is_none() {
            mem.dark = Some(dark);
        }
        if !schedule::due(&r, mem, now, dark, signin) {
            self.publish();
            return;
        }
        if let Some(why) = (self.held_by)(self.gates()) {
            // Due, and stays due until let go: then one change.
            self.held = Some(why);
            self.publish();
            return;
        }
        if !self.queue.is_empty() {
            return;
        }
        let mem = self.state.memory.entry(set_key(&set.name)).or_default();
        // Remembered now, so a set with nothing in it doesn't ask again each tick.
        schedule::changed(mem, now, dark, signin);
        let all = self.sets();
        let from = schedule::drawn_from(&r, now, dark).and_then(|n| sets::find(&all, &n).cloned()).or_else(|| self.ticked_for(&set)).unwrap_or_else(|| set.clone());
        if !self.advance(&from, r.order, r.screens, 1) {
            crate::log::warn(format!("wallpaper rotation: {}", empty_set(&from)));
        }
        self.publish();
    }

    // ------------------------------------------------------------ answers

    fn publish(&self) {
        let set = self.active();
        let deck = self.state.decks.get(&set_key(&set.name));
        let v = json!({
            "set": set.name,
            "rotation": serde_json::to_value(set.rotation.when).unwrap_or(Value::Null),
            "held": self.held,
            "kept": self.state.kept,
            "deck_left": deck.map(|d| d.left.len()),
            "history": self.history.list.len(),
            "hidden": self.hidden.list.len(),
            "last_change": self.state.memory.get(&set_key(&set.name)).and_then(|m| m.since),
        });
        *self.status.lock().unwrap_or_else(|p| p.into_inner()) = v;
    }

    fn query(&mut self, m: &Value) -> Value {
        let text = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let queued = json!({ "ok": true });
        match text("do").as_str() {
            "history" => json!({ "cursor": self.history.cursor, "list": self.history.list.iter().map(|s| json!({
                "key": s.key, "name": s.name, "set": s.set, "source": s.source, "at": s.at, "screens": s.screens,
                "kind": Entry::kind_of_key(&s.key).map(|k| k.word()),
                "picture": picture_of(&s.key),
            })).collect::<Vec<_>>() }),
            "hidden" => json!({ "list": self.hidden.list.iter().map(|h| json!({ "key": h.key, "name": h.name, "at": h.at, "picture": picture_of(&h.key) })).collect::<Vec<_>>() }),
            "sets" => {
                let all = self.sets();
                let active = self.active().name;
                let mut list = Vec::new();
                for s in &all {
                    let members = self.members(s);
                    let mut kinds: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
                    for e in &members {
                        *kinds.entry(e.kind.word()).or_default() += 1;
                    }
                    list.push(json!({
                        "name": s.name,
                        "everything": s.is_everything(),
                        "count": members.len(),
                        "kinds": kinds,
                        "sample": members.iter().filter(|e| e.kind.is_file()).take(6).map(|e| picture_of(&e.key)).collect::<Vec<_>>(),
                        "picks": self.picks.get(&set_key(&s.name)).cloned().unwrap_or_default(),
                    }));
                }
                json!({ "active": active, "sets": list, "ticked": self.picks.get(&set_key(TICKED)).map_or(0, Vec::len) })
            }
            // The picker's view: each set's members (hidden ones too, so
            // "show hidden" finds them in their sets) and the hidden keys.
            "picker" => {
                let favs = self.favourites();
                let lib = self.library().to_vec();
                let none = HashSet::new();
                let sets: Vec<Value> = self
                    .sets()
                    .iter()
                    .filter(|s| !s.is_everything())
                    .map(|s| {
                        let mut s = s.clone();
                        if let Some(p) = self.picks.get(&set_key(&s.name)) {
                            s.items.extend(p.iter().cloned());
                        }
                        json!({ "name": s.name, "members": sets::members(&s, &lib, &none, &favs).iter().map(|e| e.key.clone()).collect::<Vec<_>>() })
                    })
                    .collect();
                json!({ "sets": sets, "hidden": self.hidden.list.iter().map(|h| h.key.clone()).collect::<Vec<_>>(), "ticked": self.picks.get(&set_key(TICKED)).cloned().unwrap_or_default() })
            }
            "unhide" => {
                let ok = self.hidden.unhide(&text("key"));
                if ok {
                    self.files.save_hidden(&self.hidden);
                }
                json!({ "ok": ok })
            }
            "unpick" => {
                self.pick(&text("set"), &text("key"), false);
                queued
            }
            "use_set" => {
                self.op(Op::UseSet(text("name")));
                queued
            }
            // A folder just chosen in Settings: one of its wallpapers now.
            "folder" => {
                self.op(Op::Folder(PathBuf::from(text("path"))));
                json!({ "ok": true })
            }
            "go" => {
                self.op(Op::Go(text("key")));
                queued
            }
            "back" | "keep" | "never" | "next" | "previous" => {
                self.op(match text("do").as_str() {
                    "back" => Op::Back,
                    "keep" => Op::Keep,
                    "never" => Op::Never,
                    "previous" => Op::Previous,
                    _ => Op::Next,
                });
                queued
            }
            "clear_history" => {
                self.history = History::default();
                self.files.save_history(&self.history);
                queued
            }
            _ => {
                self.publish();
                self.status.lock().map(|s| s.clone()).unwrap_or(Value::Null)
            }
        }
    }
}

/// A wallpaper's name from its key.
fn name_of(key: &str) -> String {
    if key.contains(':') && !key.contains('\\') && !key.contains('/') {
        return key.to_string();
    }
    std::path::Path::new(key).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| key.to_string())
}

/// Whether a wallpaper from history can still be shown.
fn usable(key: &str) -> bool {
    match Entry::kind_of_key(key) {
        Some(k) if k.is_file() => std::path::Path::new(key).is_file(),
        Some(_) => true,
        None => false,
    }
}

/// A picture of a wallpaper for Settings: the file, or a video's first frame.
fn picture_of(key: &str) -> Option<String> {
    let p = std::path::Path::new(key);
    if library::is_video(p) {
        return Some(video::dir().join(video::still_name(p)).display().to_string()).filter(|s| std::path::Path::new(s).is_file());
    }
    nightsky_win::wallpaper::is_picture(p).then(|| key.to_string())
}

fn empty_set(set: &WallSet) -> String {
    if set.is_everything() { "No wallpapers to show: choose a wallpaper folder in Project Night Sky settings".into() } else { format!("The set {} has no wallpapers", set.name) }
}

/// Wallpaper Engine's library (as the sources answer for Settings) as entries.
pub fn engine_entries(library: &Value) -> Vec<Entry> {
    library["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let id = i["id"].as_str().filter(|s| !s.is_empty())?;
            Some(Entry {
                key: format!("we:{id}"),
                name: i["title"].as_str().unwrap_or(id).to_string(),
                folder: "Wallpaper Engine".into(),
                kind: Kind::Engine,
                tags: i["tags"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect(),
                colour: i["scheme"].as_str().and_then(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok()),
                modified: 0,
                thumb: i["preview"].as_str().map(str::to_string),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_engine_items_carry_their_tags() {
        let lib = json!({ "items": [{ "id": "9", "title": "Rain", "tags": ["Nature", "Relaxing"], "scheme": "#204080", "preview": "C:\\p.gif" }, { "id": "" }] });
        let e = engine_entries(&lib);
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].key.as_str(), e[0].kind, e[0].colour), ("we:9", Kind::Engine, Some(0x204080)));
        assert!(e[0].has_tag("relaxing", false));
    }

    #[test]
    fn names_and_what_can_still_be_shown() {
        assert_eq!(name_of("D:\\Pics\\Sea at dusk.jpg"), "Sea at dusk");
        assert_eq!(name_of("we:12"), "we:12");
        assert!(usable("we:12") && usable("lively:x"));
        assert!(!usable("D:\\nowhere\\gone.jpg"));
        assert!(!usable("D:\\notes.txt"));
    }

    /// The thread's decisions, with a fake app: Next walks the deck and
    /// Previous undoes it, Back walks history, Keep holds rotation, Never
    /// hides and moves on, a set is chosen by name.
    #[test]
    fn the_thread_decides_as_asked() {
        let dir = std::env::temp_dir().join(format!("nightsky-everyday-thread-{}", std::process::id()));
        let pics = dir.join("pics");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&pics).unwrap();
        for n in ["a", "b", "c"] {
            std::fs::write(pics.join(format!("{n}.png")), b"x").unwrap();
        }
        let said: Arc<Mutex<Vec<Do>>> = Arc::default();
        let s2 = said.clone();
        let settings = Settings { sets: vec![WallSet { name: "Test".into(), folders: vec![pics.display().to_string()], ..Default::default() }], legacy_seconds: 0, chosen: true, folders: vec![], engine: false };
        let mut w = Worker::new(settings, None, Box::new(move |d| s2.lock().unwrap().push(d)), Arc::default(), Files { dir: dir.join("state") });
        w.windows_now = || None;
        let take = || std::mem::take(&mut *said.lock().unwrap());
        let changed = |v: &[Do]| -> Vec<String> { v.iter().filter_map(|d| if let Do::Change(c) = d { Some(name_of(&c.key)) } else { None }).collect() };

        w.op(Op::UseSet("test".into()));
        let first = take();
        assert!(matches!(&first[0], Do::Said { label, .. } if label == "Wallpapers: Test"));
        let one = changed(&first);
        assert_eq!(one.len(), 1);
        let land = |w: &mut Worker, name: &str| w.landed(Shown { key: pics.join(format!("{name}.png")).display().to_string(), name: name.into(), set: "Test".into(), ..Default::default() }, false);
        land(&mut w, &one[0]);
        w.op(Op::Next);
        let two = changed(&take());
        assert_ne!(two, one);
        land(&mut w, &two[0]);
        w.op(Op::Previous);
        assert_eq!(changed(&take()), one, "Previous undoes Next");

        // Back walks history.
        w.op(Op::Back);
        assert_eq!(changed(&take()), one, "the one shown before");

        // Keep holds rotation; again lets it go.
        w.op(Op::Keep);
        assert!(w.gates().kept && schedule::held(w.gates()) == Some("kept"));
        w.op(Op::Keep);
        assert!(!w.gates().kept);
        take();

        // Never hides what's on screen and moves on, and it never comes back.
        land(&mut w, "c");
        w.op(Op::Never);
        let after = take();
        let c = pics.join("c.png").display().to_string();
        assert!(w.hidden.contains(&c));
        assert!(after.iter().any(|d| matches!(d, Do::Said { label, .. } if label == "Never again: c")));
        assert_eq!(changed(&after).len(), 1);
        for _ in 0..6 {
            w.op(Op::Next);
        }
        let next = changed(&take());
        assert_eq!(next.len(), 6);
        assert!(!next.contains(&"c".to_string()), "never again means never: {next:?}");
        assert!(w.history.list.iter().all(|h| !same(&h.key, &c)), "and it's gone from history");
        w.op(Op::UseSet("Nope".into()));
        assert!(matches!(&take()[0], Do::Failed(m) if m.contains("Nope")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Changing on its own every 30 seconds goes through the ticked ones
    /// alone, Wallpaper Engine's and pictures alike, passes over Wallpaper
    /// Engine's while it isn't running, and through everything with none
    /// ticked; the thread wakes when the next one is due.
    #[test]
    fn the_timer_goes_through_the_ticked_ones() {
        let dir = std::env::temp_dir().join(format!("nightsky-everyday-ticked-{}", std::process::id()));
        let pics = dir.join("pics");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&pics).unwrap();
        for n in ["a", "c", "e"] {
            std::fs::write(pics.join(format!("{n}.png")), b"x").unwrap();
        }
        let said: Arc<Mutex<Vec<Do>>> = Arc::default();
        let s2 = said.clone();
        let settings = Settings { sets: vec![], legacy_seconds: 30, chosen: true, folders: vec![(pics.clone(), false)], engine: true };
        let mut w = Worker::new(settings.clone(), None, Box::new(move |d| s2.lock().unwrap().push(d)), Arc::default(), Files { dir: dir.join("state") });
        let files = gather(&settings, None).entries;
        let item = |id: &str| Entry { key: format!("we:{id}"), name: format!("we:{id}"), folder: String::new(), kind: Kind::Engine, tags: Vec::new(), colour: None, modified: 0, thumb: None };
        w.on(Ask::Library(Gathered { entries: files.iter().cloned().chain([item("1"), item("2")]).collect(), spare: Vec::new() }));
        w.windows_now = || None;
        w.engine_on = || true;
        w.pose = |_| {};
        w.held_by = |_| None;
        let take = || std::mem::take(&mut *said.lock().unwrap());
        let c = pics.join("c.png").display().to_string();
        w.pick(TICKED, "we:1", true);
        w.pick(&format!(" {} ", TICKED.to_uppercase()), &c, true);
        assert!(take().is_empty(), "ticking says nothing");
        // Due once the wait has gone by: a change each time, and the next
        // looked for when it's due.
        let mut shown = Vec::new();
        let turn = |w: &mut Worker| -> Option<String> {
            if let Some(m) = w.state.memory.get_mut("everything").and_then(|m| m.since.as_mut()) {
                *m -= 31;
            }
            w.tick();
            let key = take().into_iter().find_map(|d| if let Do::Change(c) = d { Some(c.key) } else { None })?;
            w.landed(Shown { key: key.clone(), name: name_of(&key), ..Default::default() }, false);
            Some(key)
        };
        assert_eq!(turn(&mut w), None, "the first look begins the wait");
        let left = w.due_in().unwrap();
        assert!(left > Duration::from_secs(25) && left <= Duration::from_secs(30), "{left:?}");
        for _ in 0..6 {
            shown.extend(turn(&mut w));
        }
        assert_eq!(shown.len(), 6);
        assert!(shown.iter().all(|k| k == "we:1" || same(k, &c)), "only the ticked: {shown:?}");
        assert!(shown.iter().any(|k| k == "we:1") && shown.iter().any(|k| same(k, &c)), "both kinds: {shown:?}");
        // Wallpaper Engine closed: the ticked picture alone.
        w.engine_on = || false;
        let closed: Vec<String> = (0..3).filter_map(|_| turn(&mut w)).collect();
        assert!(closed.len() == 3 && closed.iter().all(|k| same(k, &c)), "{closed:?}");
        // None ticked: everything.
        w.engine_on = || true;
        w.pick(TICKED, "we:1", false);
        w.pick(TICKED, &c, false);
        let all: HashSet<String> = (0..12).filter_map(|_| turn(&mut w)).collect();
        assert!(all.len() >= 4, "{all:?}");
        // A new wait starts from now.
        w.on(Ask::Settings(Box::new(Settings { legacy_seconds: 3600, ..settings })));
        assert!(w.rewound);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new PC, one picture up and no folder chosen: Windows' own come beside
    /// it, so Next has somewhere to go. A folder you chose stays as it is.
    #[test]
    fn a_single_wallpaper_nobody_chose_a_folder_for_gets_company() {
        let dir = std::env::temp_dir().join(format!("nightsky-everyday-one-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mine.png"), b"x").unwrap();
        let of = |chosen| gather(&Settings { chosen, folders: vec![(dir.clone(), false)], ..Default::default() }, None);
        let count = |g: &Gathered| g.entries.iter().filter(|e| in_dir(&e.key, &dir)).count();
        fn in_dir(key: &str, dir: &std::path::Path) -> bool {
            library::in_folder(key, &dir.display().to_string(), true)
        }
        let others = folder::spare().len();
        let (mine, yours) = (of(false), of(true));
        // Online pictures or Lively's on this PC are company already.
        if yours.entries.len() == 1 {
            assert_eq!((count(&mine), mine.entries.len()), (1, 1 + others));
        }
        assert_eq!(count(&yours), 1);
        assert!(folder::wants_spare(0, true) && !folder::wants_spare(1, true) && !folder::wants_spare(2, false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With no set of your own: Next and Previous walk everything in the
    /// picker's order at once, a quick run going on from the last asked for,
    /// and Wallpaper Engine's items are passed over while it isn't running.
    #[test]
    fn next_walks_the_whole_library_with_and_without_wallpaper_engine() {
        let dir = std::env::temp_dir().join(format!("nightsky-everyday-walk-{}", std::process::id()));
        let pics = dir.join("pics");
        let more = dir.join("more").join("deeper");
        let _ = std::fs::remove_dir_all(&dir);
        for (d, names) in [(&pics, ["a", "c", "e"]), (&more, ["x", "y", "z"])] {
            std::fs::create_dir_all(d).unwrap();
            for n in names {
                std::fs::write(d.join(format!("{n}.png")), b"x").unwrap();
            }
        }
        let said: Arc<Mutex<Vec<Do>>> = Arc::default();
        let s2 = said.clone();
        let settings = Settings { sets: vec![], legacy_seconds: 0, chosen: true, folders: vec![(pics.clone(), true)], engine: true };
        let mut w = Worker::new(settings.clone(), None, Box::new(move |d| s2.lock().unwrap().push(d)), Arc::default(), Files { dir: dir.join("state") });
        let files = gather(&settings, None).entries;
        let item = |id: &str, name: &str| Entry { key: format!("we:{id}"), name: name.into(), folder: String::new(), kind: Kind::Engine, tags: Vec::new(), colour: None, modified: 0, thumb: None };
        let key = |n: &str| if n.starts_with("we:") { n.to_string() } else { pics.join(format!("{n}.png")).display().to_string() };
        let fill = |w: &mut Worker, spare: Vec<Entry>, files: &[Entry]| {
            let entries = files.iter().cloned().chain([item("1", "b"), item("2", "d")]).collect();
            w.on(Ask::Library(Gathered { entries, spare }));
        };
        fill(&mut w, Vec::new(), &files);
        w.windows_now = || None;
        w.engine_on = || true;
        w.pose = |ids| assert!(ids.iter().all(|i| i == "1" || i == "2"));
        let take = || std::mem::take(&mut *said.lock().unwrap());
        let changed = |v: &[Do]| -> Vec<String> { v.iter().filter_map(|d| if let Do::Change(c) = d { Some(name_of(&c.key)) } else { None }).collect() };
        let land = |w: &mut Worker, n: &str| w.landed(Shown { key: key(n), name: n.into(), ..Default::default() }, false);
        let press = |w: &mut Worker, op: Op| {
            w.op(op);
            changed(&take())
        };

        land(&mut w, "a");
        // A run quicker than the changes land goes on all the same.
        let mut run = Vec::new();
        for _ in 0..6 {
            run.extend(press(&mut w, Op::Next));
        }
        assert_eq!(run, ["we:1", "c", "we:2", "e", "a", "we:1"], "by name, round again");
        assert_eq!(press(&mut w, Op::Previous), ["a"]);
        assert_eq!(press(&mut w, Op::Previous), ["e"], "back the way it came");
        land(&mut w, "e");
        assert!(w.walked.is_empty());

        // Wallpaper Engine closed while its item is up: the pictures go on from its place.
        land(&mut w, "we:2");
        w.engine_on = || false;
        assert_eq!(press(&mut w, Op::Next), ["e"]);
        assert_eq!(press(&mut w, Op::Next), ["a"]);
        assert_eq!(press(&mut w, Op::Next), ["c"]);
        let any = press(&mut w, Op::Random).remove(0);
        assert!(!any.starts_with("we:"));
        land(&mut w, &any);

        // The picker's own order, hidden ones keeping their place.
        land(&mut w, "c");
        w.on(Ask::Order(["e", "c", "we:1", "a"].map(key).to_vec()));
        assert_eq!(press(&mut w, Op::Next), ["a"]);
        assert_eq!(press(&mut w, Op::Next), ["e"]);

        // A folder chosen: its first one comes, then the rest of it.
        let chosen = press(&mut w, Op::Folder(dir.join("more")));
        assert_eq!(chosen, ["x"]);
        assert_eq!(press(&mut w, Op::Next), ["y"]);
        assert!(changed(&take()).is_empty());
        w.op(Op::Folder(dir.join("state")));
        assert!(take().iter().any(|d| matches!(d, Do::Failed(_))), "nothing in it");

        // Lively's, installed but closed, are passed over the same way.
        w.lively_on = || false;
        let theirs = Entry { key: "lively:x".into(), kind: Kind::Lively, ..item("1", "aa") };
        fill(&mut w, Vec::new(), &[files.clone(), vec![theirs]].concat());
        w.order.clear();
        w.walked.clear();
        land(&mut w, "a");
        assert_eq!(press(&mut w, Op::Next), ["c"]);
        land(&mut w, "c");

        // Only Wallpaper Engine's, and it's closed: what's on this PC anyway.
        fill(&mut w, files[..1].to_vec(), &[]);
        w.order.clear();
        w.walked.clear();
        assert_eq!(press(&mut w, Op::Next), [files[0].name.clone()]);
        land(&mut w, &files[0].name);
        w.op(Op::Next);
        assert!(take().iter().any(|d| matches!(d, Do::Said { .. })), "the only one says so");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
