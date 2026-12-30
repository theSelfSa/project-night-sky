//! Project Night Sky's lock screen, seen from here: this prepares ahead of the lock what
//! the window needs (`nightsky-lock`, which SYSTEM starts when Windows locks),
//! so that nothing waits on Project Night Sky then, and Project Night Sky needn't be running.
//!
//! The design and the wallpaper it shows go into one file and what it says into
//! another, and Windows' own lock screen gets the opening's last picture, so
//! that the PIN page looks like the same screen. The two change together and
//! never while it's locked: at once for a choice of the user's, and for the
//! next one's turn. Only a wallpaper that goes on changing by itself is
//! followed no more than every few minutes, as each time a picture of the whole
//! screen is written and Windows copies its own.

mod choose;
mod facts;
mod world;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use nightsky_engine::lock_config::{LockBehind, LockDesigns, LockSettings};
use nightsky_lock::{note, pack, place};
use nightsky_lockart::{Design, Ground, Layers, Pixels};
use serde_json::{Value, json};

use crate::log;
use crate::wallpaper::Reply;
use choose::State;

/// Changes come in bursts (a theme brings a wallpaper, a wallpaper its
/// cutout): one look once they stop.
const SETTLE: Duration = Duration::from_secs(2);
/// After an unlock Windows and the desktop are busy.
const AFTER_UNLOCK: Duration = Duration::from_secs(2);
/// What nothing tells of, such as a live wallpaper's new still.
const LOOK_AGAIN: Duration = Duration::from_secs(600);
/// What's said is looked at once a minute, and soon after news.
const MINUTE: Duration = Duration::from_secs(60);
const NEWS: Duration = Duration::from_millis(400);
/// As Project Night Sky starts, a design made ready before does until this long after:
/// the next one takes about a second of processor time to make, just when
/// everything else starts too.
const STARTING: Duration = Duration::from_secs(60);
/// After something failed.
const RETRY: Duration = Duration::from_secs(300);
/// While the wallpaper may move behind it: whether it's still up is looked at
/// this often, …
const TEND: Duration = Duration::from_millis(400);
/// … whether the wallpaper still moves this often, which holds this long, …
const CHECK: Duration = Duration::from_secs(60);
const HOLDS: u64 = 150;
/// … and one that doesn't gets this many looks, this far apart.
const LOOKS: u32 = 5;
const LOOK: Duration = Duration::from_secs(2);
/// A design to try whose window never came.
const NEVER_CAME: Duration = Duration::from_secs(20);
/// A wallpaper that keeps changing is followed at once this many times, and
/// from then on this often.
const QUICK: u64 = 4;
const GAP: u64 = crate::wallpaper::lock_image::MIN_GAP.as_secs();
const STATE: &str = "state.json";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub lock: LockSettings,
    pub theme: String,
    pub hour24: bool,
    /// Nothing moves, as everywhere in Project Night Sky.
    pub calm: bool,
    pub city: String,
}

pub enum Tell {
    Settings(Box<Settings>),
    /// The wallpaper, its cutout or the screens changed.
    Look,
    /// It was set up or taken off just now.
    SetUp,
    /// What it says may have changed.
    Facts,
    Locked(bool),
    /// Windows' picture was set, or why it wasn't.
    PictureSet(Result<(), String>),
    /// Prepare a design to try on the desktop (none: the one that's next).
    Try(Option<String>, Reply),
    Status(Reply),
}

static TELL: Mutex<Option<Sender<Tell>>> = Mutex::new(None);

/// Tells the lock screen's thread, if it runs.
pub fn tell(what: Tell) {
    if let Some(tx) = TELL.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        let _ = tx.send(what);
    }
}

/// Whether anyone is there to answer.
pub fn runs() -> bool {
    TELL.lock().unwrap_or_else(|p| p.into_inner()).is_some()
}

static PLAYS: AtomicBool = AtomicBool::new(false);
static DESK: Mutex<Option<crate::desk::Desk>> = Mutex::new(None);

/// Whether Project Night Sky's lock screen, or a design being tried, has the live
/// wallpaper behind it now, on a screen that's lit: it plays on for that.
pub fn wallpaper_plays() -> bool {
    PLAYS.load(Ordering::Relaxed)
}

/// Whose widgets step aside for that.
pub fn set_desk(desk: &crate::desk::Desk) {
    *DESK.lock().unwrap_or_else(|p| p.into_inner()) = Some(desk.clone());
}

/// Whether Project Night Sky's lock screen has Windows' lock screen picture.
pub fn owns_picture(lock: &LockSettings) -> bool {
    lock.on && place::installed().is_some()
}

/// Starts the thread; once.
pub fn start(settings: Settings, pictures: Sender<crate::wallpaper::Ask>) {
    let mut slot = TELL.lock().unwrap_or_else(|p| p.into_inner());
    if slot.is_some() {
        return;
    }
    let Some(folder) = place::prepared_folder() else { return };
    let (tx, rx) = mpsc::channel();
    let me = tx.clone();
    let started = std::thread::Builder::new().name("nightsky-lock-keeper".into()).spawn(move || {
        // SAFETY: this thread's own COM and priority: pictures are decoded and
        // drawn here, and nobody waits for them.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
            let _ = windows::Win32::System::Threading::SetThreadPriority(windows::Win32::System::Threading::GetCurrentThread(), windows::Win32::System::Threading::THREAD_PRIORITY_BELOW_NORMAL);
        }
        let _ = std::fs::remove_dir_all(folder.join(place::TRY));
        let locked = nightsky_win::power::session_locked();
        Keeper::new(world::Windows { pictures, me }, folder, settings, locked, Instant::now()).run(&rx);
    });
    match started {
        Ok(_) => *slot = Some(tx),
        Err(e) => log::warn(format!("lock screen: {e}")),
    }
}

/// Project Night Sky is being uninstalled: Windows' own picture back, and nothing left.
pub fn let_go() {
    // SAFETY: COM for this short-lived process's one thread.
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    let _ = crate::wallpaper::lock_image::undo();
    if let Some(folder) = place::prepared_folder() {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// The wallpaper on the main screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wallpaper {
    pub file: PathBuf,
    /// Which picture it is and its cutout, if it has one: what's made from it
    /// is made again when this changes.
    pub mark: String,
    pub cutout: Option<PathBuf>,
    /// It moves by itself; `file` is its still.
    pub moves: bool,
}

/// Everything outside this module, so that what it does can be tested.
pub trait World {
    fn installed(&self) -> bool;
    fn screen(&self) -> Option<(u32, u32)>;
    fn wallpaper(&self) -> Option<Wallpaper>;
    fn layers(&self, from: &Wallpaper, px: (u32, u32)) -> Result<Layers, String>;
    /// The dark picture for the PIN page, as a file.
    fn still(&self, design: Design, px: (u32, u32), layers: &Layers, to: &Path) -> Result<(), String>;
    /// Windows' lock screen shows `file` (none: what it was before Project Night Sky);
    /// the answer comes as `PictureSet`.
    fn set_picture(&self, file: Option<PathBuf>);
    fn told(&self, s: &Settings) -> pack::Told;
    /// Asks for the weather, if it's time.
    fn weather(&self, city: &str);
    /// Whether the lock screen's window, or the one of a design being tried, is up.
    fn window_up(&self) -> bool;
    /// The display is on, and Windows isn't saving the battery.
    fn lit(&self) -> bool;
    /// The live wallpaper plays for the lock screen, or stops for it.
    fn play(&self, on: bool);
    /// Project Night Sky's widgets leave the desktop, or come back.
    fn widgets_aside(&self, on: bool);
    /// Whether the desktop shows the wallpaper moving, and nothing besides it.
    fn moving(&self) -> Result<(), String>;
    fn unix(&self) -> u64;
    /// "2026-12-22", here.
    fn day(&self) -> String;
}

/// What Windows' picture is to be drawn from.
struct Owed {
    design: Design,
    px: (u32, u32),
    layers: Layers,
}

/// The time the live wallpaper has behind the lock screen or a try.
struct Stage {
    trying: bool,
    since: Instant,
    /// The window was up at some time.
    came: bool,
    playing: bool,
    /// Told to the window: it moves, until then.
    moves: Option<u64>,
    failed: u32,
    check: Instant,
}

/// What everything made by this version is marked with first.
fn version() -> String {
    format!("{}.{} ", env!("CARGO_PKG_VERSION"), nightsky_lockart::DRAWING)
}

struct Keeper<W: World> {
    world: W,
    folder: PathBuf,
    settings: Settings,
    state: State,
    locked: bool,
    /// Set up and turned on, as last seen.
    active: bool,
    /// Unlocked since the design was chosen.
    turn: bool,
    /// The user changed a setting since: that isn't kept waiting.
    chosen: bool,
    /// Until when what's ready does ([`STARTING`]): over once a setting
    /// changed or the PC was unlocked.
    starting: Option<Instant>,
    /// The designs that took turns, as last seen.
    pool: Vec<Design>,
    /// How many pictures Windows hasn't answered for, and the one to give it
    /// once it has: never two at a time.
    asked: u32,
    owed: Option<Owed>,
    /// Until when the wallpaper's quick changes are used up (seconds since 1970).
    used: u64,
    stage: Option<Stage>,
    tend: Instant,
    look: Instant,
    facts: Instant,
    said: Option<pack::Told>,
    trouble: Option<String>,
}

impl<W: World> Keeper<W> {
    fn new(world: W, folder: PathBuf, settings: Settings, locked: bool, now: Instant) -> Self {
        let state = std::fs::read(folder.join(STATE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).map(|v: Value| State::read(&v)).unwrap_or_default();
        Keeper { world, folder, settings, state, locked, active: false, turn: false, chosen: true, starting: Some(now + STARTING), pool: Vec::new(), asked: 0, owed: None, used: 0, stage: None, tend: now, look: now, facts: now, said: None, trouble: None }
    }

    fn run(&mut self, rx: &Receiver<Tell>) {
        loop {
            self.step(Instant::now());
            let mut wait = if self.active { self.look.min(self.facts) } else { self.look };
            if self.stage.is_some() {
                wait = wait.min(self.tend);
            }
            match rx.recv_timeout(wait.saturating_duration_since(Instant::now())) {
                Ok(tell) => self.on(tell, Instant::now()),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn on(&mut self, tell: Tell, now: Instant) {
        match tell {
            Tell::Settings(s) => {
                if *s != self.settings {
                    self.look = now;
                    self.chosen = true;
                    self.starting = None;
                    self.settings = *s;
                    self.facts = now;
                }
            }
            // Never later for it than a choice that's waiting.
            Tell::Look => self.look = if self.chosen { self.look.min(now + SETTLE) } else { now + SETTLE },
            Tell::SetUp => self.look = now,
            Tell::Facts => self.facts = self.facts.min(now + NEWS),
            Tell::Locked(locked) => {
                self.locked = locked;
                self.unstage();
                if self.active && locked {
                    if self.state.moves {
                        self.stage(false, now);
                    }
                    note::add(&self.folder.join(place::SEEN), "Windows said it locked");
                    self.facts = now;
                } else if !locked {
                    self.turn = true;
                    self.starting = None;
                    self.look = if self.chosen { now } else { now + AFTER_UNLOCK };
                }
            }
            Tell::PictureSet(how) => self.picture_set(how, now),
            Tell::Try(design, reply) => reply(match self.prepare_try(design.as_deref()) {
                Ok((d, moves)) => {
                    self.unstage();
                    if moves && !self.locked {
                        self.stage(true, now);
                    }
                    json!({ "ok": true, "design": d.id() })
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }),
            Tell::Status(reply) => reply(self.status()),
        }
    }

    fn step(&mut self, now: Instant) {
        if self.stage.is_some() && self.tend <= now {
            self.tend = now + TEND;
            self.tend_stage(now);
        }
        if self.look <= now {
            self.look = now + LOOK_AGAIN;
            let active = self.settings.lock.on && self.world.installed();
            if active {
                self.active = true;
                self.prepare(now);
            } else {
                self.leave();
            }
        }
        if self.active && self.facts <= now {
            self.facts = now + MINUTE;
            self.say();
        }
    }

    /// The widgets go before the wallpaper may show, not after.
    fn stage(&mut self, trying: bool, now: Instant) {
        self.world.widgets_aside(true);
        self.stage = Some(Stage { trying, since: now, came: false, playing: false, moves: None, failed: 0, check: now });
        self.tend = now;
    }

    fn unstage(&mut self) {
        let Some(s) = self.stage.take() else { return };
        if s.playing {
            self.world.play(false);
        }
        self.world.widgets_aside(false);
        if s.moves.is_some() && !s.trying {
            self.say();
        }
    }

    /// It plays while the window is up on a lit screen, and the window is told
    /// so once it's seen to move with nothing else on the desktop. On the PIN
    /// page and in the dark it stops.
    fn tend_stage(&mut self, now: Instant) {
        let up = self.world.window_up();
        let lit = self.world.lit();
        let unix = self.world.unix();
        let Some(s) = &mut self.stage else { return };
        s.came |= up;
        if s.trying && if s.came { !up } else { now.saturating_duration_since(s.since) > NEVER_CAME } {
            return self.unstage();
        }
        let was = s.moves;
        if !(up && lit) {
            (s.moves, s.failed, s.check) = (None, 0, now);
            if std::mem::replace(&mut s.playing, false) {
                self.world.play(false);
            }
        } else if s.check <= now && s.failed < LOOKS {
            if !std::mem::replace(&mut s.playing, true) {
                self.world.play(true);
            }
            match self.world.moving() {
                Ok(()) => (s.moves, s.failed, s.check) = (Some(unix + HOLDS), 0, now + CHECK),
                Err(why) => {
                    (s.moves, s.failed, s.check) = (None, s.failed + 1, now + LOOK);
                    if s.failed == LOOKS {
                        log::info(format!("lock screen: the wallpaper's still, not itself: {why}"));
                        if !s.trying {
                            note::add(&self.folder.join(place::SEEN), &format!("Project Night Sky gave up on the wallpaper moving: {why}"));
                        }
                        s.playing = false;
                        self.world.play(false);
                    }
                }
            }
        }
        if s.moves != was {
            self.say();
        }
    }

    /// Turned off or taken off: the picture goes back and the folder goes.
    fn leave(&mut self) {
        let there = self.folder.join(pack::SCENE).exists() || self.state != State::default();
        if self.active || there {
            log::info("lock screen: off, Windows' own picture goes back");
            self.asked += 1;
            self.world.set_picture(None);
            for name in [pack::SCENE, pack::FACTS, STATE, PICTURES[0], PICTURES[1]] {
                let _ = std::fs::remove_file(self.folder.join(name));
            }
        }
        self.unstage();
        self.active = false;
        self.state = State::default();
        self.owed = None;
        self.pool.clear();
        self.said = None;
        self.trouble = None;
    }

    /// The design for the next lock and what it's made from, if that isn't
    /// what's prepared already.
    fn prepare(&mut self, now: Instant) {
        // Locked, it stays as it is, unless there's nothing at all.
        let missing = !self.folder.join(pack::SCENE).exists();
        if self.locked && !missing {
            return;
        }
        let Some(px) = self.world.screen() else { return };
        let wallpaper = self.world.wallpaper();
        let cutout = wallpaper.as_ref().is_some_and(|w| w.cutout.is_some());
        let pool = choose::pool(&self.settings.lock, &self.settings.theme, cutout);
        let unix = self.world.unix();
        let day = self.world.day();
        let mut next = choose::next(&self.state, &pool, self.settings.lock.change, self.turn, &day, unix.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        // One that was just picked is the one to see next, whoever's turn it is.
        if self.settings.lock.designs == LockDesigns::Picks
            && !self.pool.is_empty()
            && let Some(new) = pool.iter().rev().find(|d| !self.pool.contains(d))
        {
            choose::now(&mut next, *new, &day);
        }
        let Some(design) = next.design else { return };
        let (wallpaper, ground) = self.stands_on(design, wallpaper);
        next.moves = ground == Ground::Clear;
        next.made = format!("{}{} {ground:?} {}x{} {}", version(), design.id(), px.0, px.1, wallpaper.as_ref().map_or("", |w| w.mark.as_str()));
        if next.made == self.state.made && !missing {
            (self.turn, self.chosen, self.pool) = (false, false, pool);
            self.state = next;
            self.keep();
            return;
        }
        // One this version made (another's may not even be read any more),
        // of those that may be shown.
        let does = !missing && self.state.made.starts_with(&version()) && self.state.design.is_some_and(|d| pool.contains(&d));
        if let Some(until) = self.starting.filter(|&at| now < at && does) {
            // What's ready is the next one: nobody waits for another.
            self.chosen = false;
            self.look = until;
            return;
        }
        self.starting = None;
        if !(self.chosen || self.turn || missing) {
            let free = self.used.saturating_sub(GAP * (QUICK - 1));
            if unix < free {
                self.look = now + Duration::from_secs(free - unix);
                return;
            }
            self.used = self.used.max(unix) + GAP;
        }
        let made = wallpaper.as_ref().map_or(Ok(Layers::default()), |w| self.world.layers(w, px)).and_then(|l| {
            let layers = Layers { ground, ..l };
            pack::write_scene(&self.folder, design, &layers).map_err(|e| e.to_string())?;
            Ok(layers)
        });
        match made {
            Ok(layers) => {
                log::info(format!("lock screen: {} is next", design.id()));
                (self.turn, self.chosen, self.pool) = (false, false, pool);
                self.state = next;
                self.owed = Some(Owed { design, px, layers });
                self.picture(now);
            }
            Err(e) => self.failed(e, now),
        }
    }

    /// Gives Windows the picture that goes with the design, once it has
    /// answered for the last one.
    fn picture(&mut self, now: Instant) {
        if self.asked > 0 {
            return;
        }
        let Some(Owed { design, px, layers }) = self.owed.take() else { return };
        // Another name each time: Windows may hold on to the last one's.
        let at = |name: &str| std::fs::metadata(self.folder.join(name)).and_then(|m| m.modified()).ok();
        let picture = self.folder.join(PICTURES[usize::from(at(PICTURES[0]) > at(PICTURES[1]))]);
        match self.world.still(design, px, &layers, &picture) {
            Ok(()) => {
                self.asked += 1;
                self.world.set_picture(Some(picture));
            }
            Err(e) => {
                // The design is there; the next look makes both again.
                self.state.made.clear();
                self.failed(e, now);
            }
        }
    }

    /// The wallpaper a design shows, if it does, and how.
    fn stands_on(&self, design: Design, wallpaper: Option<Wallpaper>) -> (Option<Wallpaper>, Ground) {
        match wallpaper {
            Some(w) if self.settings.lock.behind == LockBehind::Wallpaper => {
                let ground = if w.moves { Ground::Clear } else { Ground::Wallpaper };
                // Only Depth and its like, over a picture that stays, put its
                // subject in front.
                let cutout = w.cutout.clone().filter(|_| !w.moves && design.shows_wallpaper());
                (Some(Wallpaper { cutout, ..w }), ground)
            }
            w => (w.filter(|_| design.shows_wallpaper()), Ground::Own),
        }
    }

    /// Windows has the picture, or wouldn't take it (Spotlight shows there): the
    /// design is there all the same.
    fn picture_set(&mut self, how: Result<(), String>, now: Instant) {
        self.asked = self.asked.saturating_sub(1);
        if !self.active {
            return;
        }
        self.trouble = how.err();
        self.picture(now);
        // Kept only now: ended before this, the next run makes both again.
        if self.asked == 0 && self.owed.is_none() && self.state.design.is_some() {
            self.keep();
        }
    }

    fn keep(&self) {
        let text = self.state.json().to_string();
        let file = self.folder.join(STATE);
        if std::fs::read_to_string(&file).is_ok_and(|was| was == text) {
            return;
        }
        if let Err(e) = std::fs::write(file, text) {
            log::warn(format!("lock screen: what's next wasn't kept: {e}"));
        }
    }

    fn failed(&mut self, why: String, now: Instant) {
        log::warn(format!("lock screen: {why}"));
        self.trouble = Some(why);
        self.look = now + RETRY;
    }

    fn say(&mut self) {
        if self.settings.lock.weather {
            self.world.weather(&self.settings.city);
        }
        let mut told = self.world.told(&self.settings);
        if let Some(s) = &self.stage {
            told.moves = s.moves.map(|until| pack::Until { what: (), until });
            if s.trying {
                let _ = pack::write_facts(&self.folder.join(place::TRY), &told);
                told.moves = None;
            }
        }
        if !self.active {
            return;
        }
        if self.said.as_ref().is_some_and(|was| !facts::worth_writing(was, &told, self.world.unix())) && self.folder.join(pack::FACTS).exists() {
            return;
        }
        let written = std::fs::create_dir_all(&self.folder).and_then(|()| pack::write_facts(&self.folder, &told));
        match written {
            Ok(()) => self.said = Some(told),
            Err(e) => log::warn(format!("lock screen: what it says wasn't written: {e}")),
        }
    }

    /// The design to try, in a folder of its own.
    fn prepare_try(&self, design: Option<&str>) -> Result<(Design, bool), String> {
        let px = self.world.screen().ok_or("no screen was found")?;
        let wallpaper = self.world.wallpaper();
        let design = match design.filter(|d| !d.is_empty()) {
            Some(id) => Design::of_id(id).ok_or("there's no such design")?,
            None => {
                let pool = choose::pool(&self.settings.lock, &self.settings.theme, wallpaper.as_ref().is_some_and(|w| w.cutout.is_some()));
                self.state.design.filter(|d| pool.contains(d)).unwrap_or(pool[0])
            }
        };
        let (wallpaper, ground) = self.stands_on(design, wallpaper);
        let layers = Layers { ground, ..wallpaper.map_or(Ok(Layers::default()), |w| self.world.layers(&w, px))? };
        let folder = self.folder.join(place::TRY);
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        pack::write_facts(&folder, &self.world.told(&self.settings)).map_err(|e| e.to_string())?;
        pack::write_scene(&folder, design, &layers).map_err(|e| e.to_string())?;
        Ok((design, ground == Ground::Clear))
    }

    fn status(&self) -> Value {
        let cutout = self.world.wallpaper().is_some_and(|w| w.cutout.is_some());
        json!({
            "ok": true,
            "on": self.settings.lock.on,
            "installed": self.world.installed(),
            "design": self.state.design.map(Design::id),
            // Still being got ready: a choice that came while it's locked.
            "waiting": self.chosen,
            "theme_design": Design::for_theme(&self.settings.theme, cutout).id(),
            "picture_mode": crate::wallpaper::lock_image::picture_mode(),
            "moves": self.state.moves,
            "trouble": self.trouble,
        })
    }
}

/// The pictures for the PIN page, by turns.
const PICTURES: [&str; 2] = ["pin-a.jpg", "pin-b.jpg"];

/// For the app: the settings as the lock screen needs them.
pub fn settings_of(config: &nightsky_engine::Config, calm: bool) -> Settings {
    let mut lock = config.lock.clone();
    lock.weather &= config.island.weather;
    Settings { lock, theme: config.theme_id().into(), hour24: config.desk.hour24().unwrap_or_else(nightsky_win::locale::hour24), calm, city: config.island.weather_city.clone() }
}

#[cfg(test)]
mod tests;
