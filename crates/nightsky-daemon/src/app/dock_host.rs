//! The dock: what it shows, the taskbar it replaces and what its clicks do.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use nightsky_win::brightness::Brightness;
use nightsky_win::{focus, input, power};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{OBJID_WINDOW, SetTimer, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS};

use nightsky_ipc::{Value, json};


use super::{App, TIMER_BRIGHTNESS, TIMER_DOCK, WM_APP_CATALOG, WM_APP_ICONS, WM_APP_SYSTEM, window_icon};
use nightsky_engine::StartButton;

use crate::island::{DockCommand, Show, StartSource, Tone};
use crate::{log, paths, tray};

/// Windows opening and closing come in bursts.
const DOCK_SETTLE_MS: u32 = 60;
/// How often windows' titles are read again for the dock's previews.
const TITLES_EVERY: Duration = Duration::from_secs(1);
/// How soon to look again for the brightness a screen hasn't given yet, and how many times.
const BRIGHTNESS_MS: u32 = 300;
const BRIGHTNESS_LOOKS: u8 = 6;

/// The Windows prompt for closing an admin window is up.
static ASKING_ADMIN: AtomicBool = AtomicBool::new(false);
/// The session is ending: the taskbar stays where it is now.
static LEAVING: AtomicBool = AtomicBool::new(false);
/// The other screens' taskbars go as well as the main one's.
static HIDE_OTHERS: AtomicBool = AtomicBool::new(false);

/// Windhawk's taskbar mods. Each works on Windows' own taskbar, which the
/// dock stands in for: while one is on, the dock holds off and Windows'
/// taskbar is back for it (`windhawk_hold`). Those that are on are named in
/// `nightsky status`.
pub(crate) const WINDHAWK_TASKBAR: [&str; 6] = ["taskbar-auto-hide-when-maximized", "taskbar-autohide-better", "taskbar-button-click", "taskbar-dock-animation", "taskbar-icon-size", "windows-11-taskbar-styler"];

/// The Windhawk taskbar mods that are on.
pub(crate) fn windhawk_taskbar() -> Vec<&'static str> {
    WINDHAWK_TASKBAR.into_iter().filter(|m| nightsky_win::window_motion::windhawk_on(m)).collect()
}

/// What you changed about the pinned apps: Windows' own list is never touched.
#[derive(Default)]
struct DockPins {
    /// By key.
    hidden: Vec<String>,
    /// (key, name, what opens it).
    added: Vec<(String, String, String)>,
    /// The pinned apps in the order you put them in, by key.
    order: Vec<String>,
    /// You said yes once to Ctrl and a middle click ending a task.
    end_task_ok: bool,
}

impl DockPins {
    fn file() -> std::path::PathBuf {
        paths::config_dir().join("dock.json")
    }

    fn load() -> Self {
        let Some(v) = std::fs::read_to_string(Self::file()).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return Self::default() };
        let text = |x: &Value| x.as_str().unwrap_or_default().to_string();
        Self {
            hidden: v["hidden"].as_array().map(|a| a.iter().map(text).collect()).unwrap_or_default(),
            added: v["added"].as_array().map(|a| a.iter().map(|x| (text(&x[0]), text(&x[1]), text(&x[2]))).collect()).unwrap_or_default(),
            order: v["order"].as_array().map(|a| a.iter().map(text).collect()).unwrap_or_default(),
            end_task_ok: v["end_task_ok"].as_bool().unwrap_or(false),
        }
    }

    fn save(&self) {
        let _ = std::fs::write(Self::file(), json!({ "hidden": self.hidden, "added": self.added, "order": self.order, "end_task_ok": self.end_task_ok }).to_string());
    }

    /// `key` moved to `place` among `pinned`, the keys as they show now.
    fn moved(&mut self, pinned: &[String], key: &str, place: usize) {
        let mut order: Vec<String> = pinned.iter().filter(|k| *k != key).cloned().collect();
        order.insert(place.min(order.len()), key.to_string());
        self.order = order;
    }

    /// Where a pinned app goes: your order first, then the rest as they came.
    fn rank(&self, key: &str, came: usize) -> usize {
        self.order.iter().position(|k| k == key).unwrap_or(self.order.len() + came)
    }

    /// Takes an app off the dock. One of Windows' pins can only be hidden.
    fn unpin(&mut self, key: &str, windows_pin: bool) {
        self.added.retain(|(k, ..)| k != key);
        if windows_pin && !self.hidden.iter().any(|k| k == key) {
            self.hidden.push(key.to_string());
        }
    }

    /// Puts an app on the dock: one of Windows' pins just stops being hidden.
    fn pin(&mut self, key: &str, name: String, path: Option<String>, windows_pin: bool) {
        self.hidden.retain(|k| k != key);
        if let (false, false, Some(path)) = (windows_pin, self.added.iter().any(|(k, ..)| k == key), path) {
            self.added.push((key.to_string(), name, path));
        }
    }
}

/// When the taskbar's pins last changed: its shortcuts folder, and its pin list.
type PinStamp = (Option<std::time::SystemTime>, u64);

/// How many recent files an app's menu lists.
const RECENT: u32 = 6;

/// How long a Start menu read stands before an app id it lacks looks again.
const SHORTCUTS_AGAIN: Duration = Duration::from_secs(60);

/// What the Start menu knows, read away from the message loop: its shortcuts
/// by the app id they give, and every installed app's name by its app id.
#[derive(Default)]
struct Catalog {
    /// By app id, lowercase.
    shortcuts: HashMap<String, nightsky_win::dock::Shortcut>,
    /// By app id, lowercase: (the id as Windows writes it, the app's name).
    apps: HashMap<String, (String, String)>,
}

impl Catalog {
    fn read() -> Self {
        let apps = nightsky_win::apps::installed()
            .into_iter()
            .filter_map(|(name, open)| {
                let id = open.strip_prefix("shell:AppsFolder\\")?.to_string();
                Some((id.to_lowercase(), (id, name)))
            })
            .collect();
        Self { shortcuts: nightsky_win::dock::shortcuts(), apps }
    }
}

/// A catalog read on its worker, until the app takes it.
static CATALOG: Mutex<Option<Catalog>> = Mutex::new(None);
static READING: AtomicBool = AtomicBool::new(false);

/// The dock's key for an app known by its app id: the same whether it's pinned
/// by Windows, pinned on the dock, or only running, and across its updates.
fn app_key(id: &str) -> String {
    format!("app:{}", id.to_lowercase())
}

/// The first pins on a dock, in its order, as Start's pinned row shows them
/// (the same pins as the dock, the first 8): each by the dock's key, its name
/// and its icon (what it opens, as the dock's icon has it).
fn first_pins(docked: &[Docked]) -> Vec<crate::island::start_parts::Pin> {
    docked.iter().filter(|d| d.pinned).take(ON_START).map(|d| crate::island::start_parts::Pin { key: d.key.clone(), name: d.name.clone(), icon: d.open.clone() }).collect()
}

/// How many of the pins Start shows.
const ON_START: usize = 8;

/// What opens an app known by its app id.
fn apps_folder(id: &str) -> String {
    format!("shell:AppsFolder\\{id}")
}

/// Whether the dock shows every desktop's windows: as you chose ("all",
/// "this"), else as Windows' own taskbar does.
fn dock_shows_all(choice: &str, windows_says: impl Fn() -> bool) -> bool {
    match choice {
        "all" => true,
        "this" => false,
        _ => windows_says(),
    }
}

/// How the dock knows one of the taskbar's pinned apps.
fn pin_key(pin: &nightsky_win::dock::Pin) -> String {
    match &pin.app_id {
        Some(id) if pin.link.to_lowercase().starts_with("shell:appsfolder\\") => app_key(id),
        _ => pin.target.clone().unwrap_or_else(|| pin.link.clone()).to_lowercase(),
    }
}

/// A packaged app's family (name and publisher) from a path inside its
/// install folder, `...\\WindowsApps\\<Name>_<Version>_<Arch>_<Resource>_<Publisher>\\...`.
/// The folder changes with every version; the family doesn't.
fn package_family(path: &str) -> Option<String> {
    let lower = path.to_lowercase();
    let at = lower.find("\\windowsapps\\")? + "\\windowsapps\\".len();
    let folder = path[at..].split('\\').next()?;
    let parts: Vec<&str> = folder.split('_').collect();
    (parts.len() >= 5 && !parts[0].is_empty() && !parts[parts.len() - 1].is_empty()).then(|| format!("{}_{}", parts[0], parts[parts.len() - 1]).to_lowercase())
}

/// The app id of the one installed app in `family`, if there's exactly one.
fn family_app<'a>(family: &str, ids: impl IntoIterator<Item = &'a String>) -> Option<&'a String> {
    let prefix = format!("{family}!");
    let mut found = ids.into_iter().filter(|id| id.to_lowercase().starts_with(&prefix));
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// Pins saved by a program path inside a packaged app's versioned folder, as
/// the dock used to save them: each update left them pointing at nothing and
/// made a second icon. They become the app's id, once, with copies merged.
/// None if nothing changed.
/// One pin of your own: (key, name, what opens it).
type Added = (String, String, String);

fn migrated(added: &[Added], hidden: &[String], ids: &[String]) -> Option<(Vec<Added>, Vec<String>)> {
    let by_family = |path: &str| package_family(path).and_then(|family| family_app(&family, ids));
    let mut changed = false;
    let mut out: Vec<Added> = Vec::new();
    for (key, name, open) in added {
        let entry = match by_family(open).or_else(|| by_family(key)) {
            Some(id) => {
                changed = true;
                (app_key(id), name.clone(), apps_folder(id))
            }
            None => (key.clone(), name.clone(), open.clone()),
        };
        if out.iter().any(|(k, ..)| *k == entry.0) {
            changed = true;
        } else {
            out.push(entry);
        }
    }
    let mut hid: Vec<String> = Vec::new();
    for key in hidden {
        let key = match by_family(key) {
            Some(id) => {
                changed = true;
                app_key(id)
            }
            None => key.clone(),
        };
        if !hid.contains(&key) {
            hid.push(key);
        }
    }
    changed.then_some((out, hid))
}

/// The programs open on the dock, in its order, by the windows they have.
fn running(docked: &[Docked]) -> Vec<String> {
    docked.iter().filter(|d| !d.windows.is_empty()).filter_map(|d| d.runs.clone()).collect()
}

/// An app on the dock.
struct Docked {
    key: String,
    name: String,
    windows: Vec<isize>,
    /// The program its first window runs (`slack.exe`): a pin's own path is
    /// often a shortcut's, an app id's or a launcher's.
    runs: Option<String>,
    open: Option<String>,
    /// The program, for a new window.
    path: Option<String>,
    /// The app id, when it has one: its jump list is kept by it.
    app_id: Option<String>,
    /// Pinned, rather than here only while it runs.
    pinned: bool,
}

/// The dock's state, and the taskbar it stands in for.
#[derive(Default)]
pub(super) struct DockHost {
    /// What the dock holds, by key, and the windows behind each.
    docked: Vec<Docked>,
    /// Windows asking for attention, until they're looked at or gone.
    pub(super) flashing: HashSet<isize>,
    /// Since when each of those last blinked off: a flash comes as on and off
    /// about every half second, so only an off with no on after it ends one.
    pub(super) flash_off: HashMap<isize, Instant>,
    /// Wi-Fi, Bluetooth and the battery, read on a worker.
    pub(super) system: Option<nightsky_win::system::System>,
    /// Quick Settings' other switches, read on a worker.
    pub(super) quick: Option<super::quick::QuickHost>,
    /// The virtual desktops, on their own thread, and what was last seen of them.
    pub(super) desktops: Option<nightsky_win::desktops::Service>,
    pub(super) desks_seen: Option<nightsky_win::desktops::Desktops>,
    /// The app of a window Project Night Sky just sent to another desktop (its icon key),
    /// and when: the island flies its icon there once the move is seen.
    pub(super) desk_moving: Option<(String, std::time::Instant)>,
    /// Apps you've unpinned from the taskbar, and ones you've pinned to it.
    pins: DockPins,
    /// The taskbar's pinned apps, and when its pin list last changed.
    pinned: Option<(PinStamp, Vec<nightsky_win::dock::Pin>)>,
    /// The taskbar auto-hid before the dock took over.
    taskbar_was: Option<bool>,
    /// Brings the taskbar back if Project Night Sky stops without doing so.
    taskbar_guard: Option<std::process::Child>,
    taskbar_hook: Option<HWINEVENTHOOK>,
    /// Explorer's main taskbar when it was last taken, to tell a new one (after
    /// Explorer starts over) from our own tray announcing itself.
    taskbar_seen: Option<isize>,
    /// What the island was last told, so that it only hears what's new.
    sent: Option<Vec<crate::island::DockItem>>,
    sent_screens: Option<Vec<crate::island::ScreenDock>>,
    covered: Option<crate::island::Cover>,
    gaming: Option<bool>,
    /// When titles were last read.
    titles_read: Option<Instant>,
    /// What the Start menu knows, once read.
    catalog: Option<Catalog>,
    /// When the Start menu was last asked for.
    catalog_asked: Option<Instant>,
    /// Looks left for the screen's brightness.
    brightness_looks: u8,
    /// Windows in the order the dock first saw them: clicking an app with
    /// several brings each in turn, in this order.
    seen: Vec<isize>,
    /// The window in front, and the watch on it being maximized or restored.
    front_watch: Option<(isize, HWINEVENTHOOK)>,
    /// Since when an app has been asking for you (the latest to start), and
    /// the windows asking when the dock last looked.
    asked: Option<Instant>,
    asked_seen: HashSet<isize>,
    /// The app Ctrl and a middle click last asked about ending, and when.
    end_asked: Option<(String, Instant)>,
}

/// The window the front watch is on, and what of it the dock goes by (see
/// [`front_state`]).
static FRONT: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static FRONT_STATE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// How long windows settle before the dock looks again (`[dock] hide_wait_ms`).
static SETTLE_MS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(DOCK_SETTLE_MS);
/// The dock hides for a window reaching into it: a move can change that.
static TOUCHES: AtomicBool = AtomicBool::new(false);

/// What of a window decides whether the dock is in its way: maximized,
/// snapped, and (hiding for a touch) whether its frame reaches into the dock.
fn front_state(hwnd: isize) -> u8 {
    use nightsky_win::window;
    let touches = TOUCHES.load(Ordering::Acquire) && crate::island::dock_bar_on(window::monitor_of(hwnd)).is_some_and(|bar| crate::fullscreen::meets(window::frame(hwnd), bar));
    u8::from(window::maximized(hwnd)) | u8::from(window::arranged(hwnd)) << 1 | u8::from(touches) << 2
}

/// The front window moved or changed size: if that maximized, snapped or
/// restored it, or took it into the dock or out, the dock looks again.
unsafe extern "system" fn front_moved(_hook: HWINEVENTHOOK, _event: u32, hwnd: HWND, object: i32, _child: i32, _thread: u32, _time: u32) {
    if object != OBJID_WINDOW.0 || hwnd.0 as isize != FRONT.load(Ordering::Acquire) {
        return;
    }
    let state = front_state(hwnd.0 as isize);
    if FRONT_STATE.swap(state, Ordering::AcqRel) != state {
        let window = HWND(super::WINDOW.load(Ordering::Acquire) as *mut _);
        // SAFETY: a timer on our own window.
        unsafe { SetTimer(Some(window), TIMER_DOCK, SETTLE_MS.load(Ordering::Acquire), None) };
    }
}

impl DockHost {
    pub(super) fn new() -> Self {
        Self { pins: DockPins::load(), ..Self::default() }
    }
}

/// A window was shown: if it's a taskbar coming back, it goes again.
/// Explorer's auto-hide does this on a timer of its own, every few seconds
/// (see nightsky_win::dock), so it's told in the log once, then counted.
unsafe extern "system" fn taskbar_came_back(_hook: HWINEVENTHOOK, _event: u32, hwnd: HWND, object: i32, _child: i32, _thread: u32, _time: u32) {
    use nightsky_win::dock::CameBack;
    if object != OBJID_WINDOW.0 || LEAVING.load(Ordering::Acquire) {
        return;
    }
    let came = nightsky_win::dock::hide_again(hwnd, HIDE_OTHERS.load(Ordering::Acquire));
    if came == CameBack::Other {
        return;
    }
    let said = COMEBACKS.with(|c| c.borrow_mut().came(came == CameBack::PutAway, Instant::now()));
    if let Some(words) = said {
        log::info(words);
    }
}

thread_local! {
    /// The taskbar's comebacks since the log last told of them.
    static COMEBACKS: std::cell::RefCell<Comebacks> = std::cell::RefCell::new(Comebacks::default());
}

/// How often the log tells how many times the taskbar came back.
const COMEBACKS_EVERY: Duration = Duration::from_secs(10 * 60);

/// Counts the taskbar's comebacks for the log: the first is told at once,
/// then a count at most every ten minutes.
#[derive(Default)]
struct Comebacks {
    told: Option<Instant>,
    shown: u32,
    put_away: u32,
}

impl Comebacks {
    /// One more comeback (`put_away`: it was on show and Project Night Sky hid it); the
    /// words for the log, when it's time.
    fn came(&mut self, put_away: bool, now: Instant) -> Option<String> {
        self.shown += 1;
        self.put_away += u32::from(put_away);
        let words = match self.told {
            None => format!("Explorer showed its taskbar again (its auto-hide does this every few seconds); {}", if put_away { "put away" } else { "already away" }),
            Some(at) if now.duration_since(at) >= COMEBACKS_EVERY => {
                format!("Explorer showed its taskbar again {} times in {} min; {} on show, put away behind the windows", self.shown, now.duration_since(at).as_secs() / 60, self.put_away)
            }
            Some(_) => return None,
        };
        self.told = Some(now);
        self.shown = 0;
        self.put_away = 0;
        Some(words)
    }
}

/// Windows is ending the session and nothing runs after this, not even the
/// guard, which goes with everything else. The app may be busy, so this needs
/// none of it. The file stays until the next start: if Explorer is already
/// going it may not keep the change, and then the file still has the truth.
pub(super) fn session_ending() {
    LEAVING.store(true, Ordering::Release);
    if let Some(autohid) = nightsky_win::dock::taskbar_original() {
        nightsky_win::dock::set_taskbar_autohide(autohid);
        nightsky_win::dock::show_taskbars();
    }
}

/// What a new taskbar means for the dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TaskbarNews {
    /// The dock wants it gone and hasn't had the chance.
    Take,
    /// It was taken before Explorer started over.
    PutAway,
    Leave,
}

fn taskbar_news(wanted: bool, taken: bool) -> TaskbarNews {
    match (wanted, taken) {
        (_, true) => TaskbarNews::PutAway,
        (true, false) => TaskbarNews::Take,
        (false, false) => TaskbarNews::Leave,
    }
}

/// An earlier run didn't get to put the taskbar back, and the dock isn't here
/// to keep it away.
fn restore_leftover_taskbar() {
    if let Some(autohid) = nightsky_win::dock::taskbar_original() {
        log::info("putting back the taskbar an earlier run left changed");
        if !nightsky_win::dock::put_taskbar_back(autohid) {
            log::warn("Windows' taskbar isn't up to take it back yet; kept the note of how it was");
        }
    }
}

impl App {
    /// Turns the dock on or off to match the settings. The taskbar goes back
    /// to how it was when the dock goes.
    pub(super) fn sync_dock(&mut self) {
        let (on, keeps) = (self.engine.config().island.dock, self.engine.config().island.dock_keeps_taskbar);
        let others = self.engine.config().island.dock_other_screens != "taskbar";
        let dock = &self.engine.config().dock;
        SETTLE_MS.store(dock.wait_ms(), Ordering::Release);
        TOUCHES.store(dock.hide_mode() == nightsky_engine::DockHide::Touches, Ordering::Release);
        // Win and a number go to the dock while it stands in for the taskbar.
        nightsky_win::alt_tab::set_dock(on && !keeps, self.hwnd.0 as isize, nightsky_win::alt_tab::SWITCH_MESSAGE);
        self.sync_shell_groups();
        if HIDE_OTHERS.swap(others, Ordering::AcqRel) != others && self.dock.taskbar_was.is_some() {
            nightsky_win::dock::hide_taskbars(others);
        }
        nightsky_win::system::read_notes(self.engine.config().island.notifications);
        if on {
            if !keeps && self.dock.taskbar_was.is_none() {
                self.take_taskbar();
            }
            if self.dock.system.is_none() {
                self.dock.system = Some(nightsky_win::system::System::start(self.hwnd.0 as isize, WM_APP_SYSTEM));
            }
            if self.dock.quick.is_none() {
                self.dock.quick = Some(super::quick::QuickHost::start(self.hwnd.0 as isize, WM_APP_SYSTEM));
            }
            // The desktops, for the Desktops panel and an app's Move to.
            self.watch_desktops();
            self.dock.desks_seen = None;
            self.on_desktops();
            self.dock_refresh();
            self.dock_status();
        } else {
            self.island.show(Show::Dock(crate::island::DockShow::Screens(Vec::new())));
            self.island.show(Show::Dock(crate::island::DockShow::Off));
            self.dock.sent = None;
            self.dock.sent_screens = None;
            self.dock.covered = None;
            self.dock.gaming = None;
        }
        if !on || keeps {
            self.restore_taskbar();
            restore_leftover_taskbar();
        }
    }

    /// Puts the taskbar away for as long as the dock is up. Its window really
    /// goes, so nothing can slide over the dock, and if it comes back it's put
    /// away at once. At sign-in Project Night Sky can beat Explorer here: with no taskbar
    /// Windows says it doesn't auto-hide and ignores being told to, so this
    /// waits for Explorer to say it's up.
    fn take_taskbar(&mut self) {
        if nightsky_win::dock::main_taskbar().is_none() {
            log::info("no taskbar yet, it goes when Explorer comes up");
            return;
        }
        // A file left by an earlier run knows better than Windows, which by
        // now shows that run's change.
        let was = nightsky_win::dock::taskbar_original().unwrap_or_else(nightsky_win::dock::taskbar_autohides);
        if let Err(e) = nightsky_win::dock::save_taskbar_original(was) {
            log::warn(format!("couldn't note how the taskbar was: {e}"));
        }
        self.dock.taskbar_was = Some(was);
        self.dock.taskbar_guard = std::env::current_exe().ok().and_then(|exe| {
            nightsky_win::process::spawn_beyond_job(std::process::Command::new(exe).arg("--guard").arg(std::process::id().to_string()).arg(if was { "1" } else { "0" })).ok()
        });
        nightsky_win::dock::set_taskbar_autohide(true);
        nightsky_win::dock::hide_taskbars(HIDE_OTHERS.load(Ordering::Acquire));
        nightsky_win::tray::set(true, self.hwnd.0 as isize, WM_APP_ICONS);
        // The drawer needs the tray, and it's the taskbar that showed it.
        self.watch_taskbar();
    }

    /// Whether a TaskbarCreated is news: Explorer made a new taskbar. Our own
    /// tray announces itself with the same message, and then nothing changed.
    pub(super) fn taskbar_is_new(&self) -> bool {
        let now = nightsky_win::dock::main_taskbar().map(|h| h.0 as isize);
        now.is_some() && now != self.dock.taskbar_seen
    }

    /// Explorer has just made its taskbar, for the first time or after a crash.
    pub(super) fn taskbar_up(&mut self) {
        let island = &self.engine.config().island;
        match taskbar_news(island.dock && !island.dock_keeps_taskbar, self.dock.taskbar_was.is_some()) {
            TaskbarNews::Take => self.take_taskbar(),
            TaskbarNews::PutAway => {
                log::info("Explorer made a new taskbar; put away");
                self.reassert_taskbar();
                self.watch_taskbar();
                // Its apps sent their icons to the new taskbar: ours asks again.
                nightsky_win::tray::announce();
            }
            TaskbarNews::Leave => {}
        }
    }

    /// Something in Windows may have brought the taskbar back or changed its
    /// auto-hide: the screens changed, the PC woke or was unlocked, or its own
    /// settings changed. While the dock has it, it goes again.
    pub(super) fn reassert_taskbar(&mut self) {
        if self.dock.taskbar_was.is_some() {
            if !nightsky_win::dock::taskbar_autohides() {
                nightsky_win::dock::set_taskbar_autohide(true);
            }
            nightsky_win::dock::hide_taskbars(HIDE_OTHERS.load(Ordering::Acquire));
        }
    }

    /// Windows said it's ending the session, then didn't.
    pub(super) fn session_goes_on(&mut self) {
        if LEAVING.swap(false, Ordering::AcqRel) {
            log::info("Windows went on with the session");
            self.reassert_taskbar();
        }
    }

    /// Hears about windows shown by the process that owns the taskbars, and no
    /// other: every tooltip in every app would wake this thread otherwise.
    fn watch_taskbar(&mut self) {
        const EVENT_OBJECT_SHOW: u32 = 0x8002;
        if let Some(hook) = self.dock.taskbar_hook.take() {
            // SAFETY: a hook we set.
            let _ = unsafe { UnhookWinEvent(hook) };
        }
        let pid = nightsky_win::dock::taskbar_process();
        self.dock.taskbar_seen = nightsky_win::dock::main_taskbar().map(|h| h.0 as isize);
        log::info(format!("watching Explorer (pid {pid}) for its taskbar coming back"));
        // SAFETY: the callback only looks at the window it's told about.
        self.dock.taskbar_hook = Some(unsafe { SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(taskbar_came_back), pid, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) });
    }

    pub(super) fn restore_taskbar(&mut self) {
        if let Some(was) = self.dock.taskbar_was.take() {
            if let Some(hook) = self.dock.taskbar_hook.take() {
                // SAFETY: a hook we set.
                let _ = unsafe { UnhookWinEvent(hook) };
            }
            // Back first, while our tray still passes the change on to Explorer.
            if !nightsky_win::dock::put_taskbar_back(was) {
                log::warn("Windows' taskbar isn't up to take it back yet; kept the note of how it was");
            }
            nightsky_win::tray::set(false, 0, 0);
            self.dock.taskbar_seen = None;
            if let Some(mut guard) = self.dock.taskbar_guard.take() {
                let _ = guard.kill();
                let _ = guard.wait();
            }
        }
    }

    /// An app's windows on this desktop, by its key on the dock.
    pub(super) fn dock_windows_of(&self, key: &str) -> Vec<isize> {
        let windows = self.dock.docked.iter().find(|d| d.key == key).map(|d| d.windows.clone()).unwrap_or_default();
        windows.into_iter().filter(|h| nightsky_win::desktops::on_this_desktop(*h)).collect()
    }

    /// Does `what` to the sound of one app on the dock: told its windows'
    /// processes and everyone's.
    fn app_sound<T>(&self, key: &str, what: impl FnOnce(&nightsky_win::audio::Audio, &[u32], &[u32]) -> Option<T>) -> Option<T> {
        let pids = |windows: &[isize]| windows.iter().map(|h| focus::app_pid(*h)).filter(|p| *p != 0).collect::<Vec<u32>>();
        let mine = pids(&self.dock.docked.iter().find(|d| d.key == key)?.windows);
        let apps: Vec<u32> = self.dock.docked.iter().flat_map(|d| pids(&d.windows)).collect();
        what(self.sound.audio.as_ref()?, &mine, &apps)
    }

    /// Brings a window from the dock to the front, going to its desktop first
    /// when it's on another one.
    fn dock_front(&mut self, hwnd: isize) {
        if nightsky_win::desktops::on_this_desktop(hwnd) {
            self.switch_to_front(hwnd);
        } else {
            self.ask_desktops(nightsky_win::desktops::Ask::ShowWindow(hwnd));
        }
    }

    /// A window's key on the dock, as the bar groups it (see `dock_refresh`).
    pub(super) fn window_key(&mut self, window: &focus::SwitchWindow, pins: &[nightsky_win::dock::Pin]) -> String {
        let id = window.app_id.as_deref();
        let pin = id.and_then(|id| pins.iter().find(|p| p.app_id.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(id))));
        let packaged = id.filter(|id| id.contains('!'));
        let shortcut = match (pin, packaged, id) {
            (None, None, Some(id)) => self.shortcut_for(id),
            _ => None,
        };
        match (pin, packaged, &shortcut, id) {
            (Some(pin), ..) => pin_key(pin),
            (None, Some(id), ..) | (None, None, Some(_), Some(id)) => app_key(id),
            _ => window.path.clone().map_or_else(|| format!("window:{}", window.hwnd), |path| path.to_lowercase()),
        }
    }

    /// The dock's apps in its order, as the Apps ring opens them: a packaged app
    /// by its app id, anything else by what the dock opens it with.
    pub(super) fn dock_launchers(&self) -> Vec<nightsky_engine::Launcher> {
        let Some(items) = &self.dock.sent else { return Vec::new() };
        items
            .iter()
            .filter_map(|item| {
                let app = self.dock.docked.iter().find(|d| d.key == item.key)?;
                let path = launcher_target(app)?;
                Some(nightsky_engine::Launcher { name: item.name.clone(), path, art: Some(item.icon.clone()).filter(|i| !i.is_empty()) })
            })
            .collect()
    }

    /// An app's icon clicked: nothing open opens it, its one window comes up or
    /// goes down, and of several each click brings the next. From another
    /// screen's dock, only its windows on that screen.
    fn activate(&mut self, key: &str, screen: Option<isize>) {
        use nightsky_win::window;
        let Some(app) = self.dock.docked.iter().find(|d| d.key == key) else { return };
        let windows: Vec<isize> = app.windows.iter().copied().filter(|h| screen.is_none_or(|s| window::monitor_of(*h) == s)).collect();
        let open = app.open.clone();
        match windows.as_slice() {
            [] => {
                if let Some(open) = &open {
                    self.fly.launched(key.to_string(), app.path.clone());
                    self.open_aside(open);
                }
            }
            [only] => {
                if focus::foreground().is_some_and(|(hwnd, ..)| hwnd == *only) {
                    window::minimize(*only);
                } else {
                    self.dock_front(*only);
                }
            }
            // Several: each click brings the next, in the order they came, so
            // that every one gets its turn.
            several => {
                let mut order = several.to_vec();
                order.sort_by_key(|h| self.dock.seen.iter().position(|s| s == h).unwrap_or(usize::MAX));
                let front = focus::foreground().map(|(hwnd, ..)| hwnd);
                let at = order.iter().position(|h| Some(*h) == front).map_or(0, |i| (i + 1) % order.len());
                self.dock_front(order[at]);
            }
        }
        self.dock_changed();
    }

    /// Opens `files` with an app on the dock, as dropping them on its taskbar
    /// button does. A program is handed them; a packaged app can't be, so
    /// they open as Windows would open them.
    fn open_files(&self, key: &str, files: &[String]) {
        let Some(app) = self.dock.docked.iter().find(|d| d.key == key) else { return };
        let program = app.path.as_deref().filter(|p| p.to_lowercase().ends_with(".exe") && !p.to_lowercase().contains("\\windowsapps\\"));
        match program {
            Some(program) => {
                let args = files.iter().map(|f| format!("\"{f}\"")).collect::<Vec<_>>().join(" ");
                if !nightsky_win::shell::open_with(program, Some(&args)) {
                    log::warn(format!("couldn't open dropped files with {program}"));
                }
            }
            None => {
                for file in files {
                    nightsky_win::shell::open(file);
                }
            }
        }
    }

    /// Win and a number: the app at that place on the dock, as the taskbar
    /// does; with Shift, a new window of it.
    pub(super) fn dock_number(&mut self, what: usize) {
        let place = what & 0xF;
        let Some(key) = place.checked_sub(1).and_then(|at| self.dock.docked.get(at)).map(|d| d.key.clone()) else { return };
        self.on_dock(if what & nightsky_win::alt_tab::DOCK_NEW != 0 { DockCommand::NewWindow(key) } else { DockCommand::Activate(key) });
    }

    /// Watches the window in front for being maximized or restored, which
    /// changes whether the dock is in its way and sends no other news.
    fn watch_front(&mut self, front: Option<isize>) {
        const EVENT_OBJECT_LOCATIONCHANGE: u32 = 0x800B;
        if self.dock.front_watch.as_ref().map(|(h, _)| *h) == front {
            return;
        }
        if let Some((_, hook)) = self.dock.front_watch.take() {
            // SAFETY: a hook we set.
            let _ = unsafe { UnhookWinEvent(hook) };
        }
        FRONT.store(front.unwrap_or(0), Ordering::Release);
        let Some(front) = front else { return };
        FRONT_STATE.store(front_state(front), Ordering::Release);
        let mut pid = 0;
        // SAFETY: reads the window's process id.
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(HWND(front as *mut _), Some(&mut pid)) };
        // SAFETY: the callback only looks at the window it's told about; only
        // that window's process is heard, not every window moving anywhere.
        let hook = unsafe { SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(front_moved), pid, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
        if !hook.is_invalid() {
            self.dock.front_watch = Some((front, hook));
        }
    }

    /// The dock's first pins, in its order, for Start's pinned row: the
    /// dock's own when it's up, else read from the same catalogue.
    pub(super) fn start_pins(&mut self) -> Vec<crate::island::start_parts::Pin> {
        if self.engine.config().island.dock {
            first_pins(&self.dock.docked)
        } else {
            first_pins(&self.pinned_docked())
        }
    }

    /// A pin of Start's pinned row: as a click on the dock has it while the
    /// dock is up; else it opens (an app already open comes forward as
    /// Windows brings it).
    pub(super) fn start_pin(&mut self, key: &str) {
        use crate::island::DockCommand;
        if self.engine.config().island.dock {
            self.on_dock(DockCommand::Activate(key.to_string()));
        } else if let Some(open) = self.pinned_docked().into_iter().find(|d| d.key == key).and_then(|d| d.open) {
            self.open_aside(&open);
        }
    }

    /// An app Start found goes on the dock (Menu's Pin to dock), known as
    /// the taskbar would know its pin: by its app id, else by its program.
    /// False when it was there already.
    pub(super) fn pin_from_start(&mut self, name: &str, open: &str) -> bool {
        let pin = match open.strip_prefix("shell:AppsFolder\\") {
            Some(id) => nightsky_win::dock::Pin { name: name.to_string(), link: open.to_string(), target: None, app_id: Some(id.to_string()) },
            None => nightsky_win::dock::pin_of(name.to_string(), open.to_string()),
        };
        let key = pin_key(&pin);
        if self.pinned_docked().iter().any(|d| d.key == key) {
            return false;
        }
        let windows_pin = self.pins().iter().any(|p| pin_key(p) == key);
        self.dock.pins.pin(&key, name.to_string(), Some(open.to_string()), windows_pin);
        self.dock.pins.save();
        self.dock_refresh();
        true
    }

    /// Whether an app is on Start: one of the first eight pins.
    pub(super) fn pinned_on_start(&mut self, open: &str) -> bool {
        let key = pin_key(&nightsky_win::dock::pin_of(String::new(), open.to_string()));
        self.start_pins().iter().any(|p| p.key == key)
    }

    /// An app goes on Start: pinned, and among the first eight.
    pub(super) fn pin_on_start(&mut self, name: &str, open: &str) {
        self.pin_from_start(name, open);
        let key = pin_key(&nightsky_win::dock::pin_of(name.to_string(), open.to_string()));
        let keys: Vec<String> = self.pinned_docked().into_iter().map(|d| d.key).collect();
        if keys.iter().position(|k| *k == key).is_some_and(|at| at >= ON_START) {
            self.dock.pins.moved(&keys, &key, ON_START - 1);
            self.dock.pins.save();
            self.dock_refresh();
        }
    }

    /// What opens the pin `key` of Start's pinned row.
    pub(super) fn pin_open(&mut self, key: &str) -> Option<String> {
        let docked = if self.engine.config().island.dock { self.dock.docked.iter().find(|d| d.key == key).and_then(|d| d.open.clone().or_else(|| d.path.clone())) } else { None };
        docked.or_else(|| self.pinned_docked().into_iter().find(|d| d.key == key).and_then(|d| d.open))
    }

    /// The dock's pins, from the file again.
    pub(super) fn reload_pins(&mut self) {
        self.dock.pins = DockPins::load();
        self.dock_refresh();
    }

    /// The tray's icons, for the dock.
    pub(super) fn tray_icons(&mut self) {
        use crate::island::{Art, DockShow, TrayItem};
        let items = nightsky_win::tray::icons()
            .into_iter()
            .map(|i| TrayItem { owner: i.owner, id: i.id, tip: i.tip, shows_tip: i.shows_tip, art: Arc::new(Art { pixels: i.pixels, width: 32, height: 32 }) })
            .collect();
        self.island.show(Show::Dock(DockShow::Tray(items)));
    }

    /// Has the Start menu read, on a worker: walking it opens every shortcut,
    /// too slow for the thread the dial is on. A first read, or an app id it
    /// didn't know, at most once a minute.
    fn want_catalog(&mut self, missing: bool) {
        let due = match self.dock.catalog_asked {
            None => true,
            Some(at) => missing && at.elapsed() > SHORTCUTS_AGAIN,
        };
        if !due || READING.swap(true, Ordering::AcqRel) {
            return;
        }
        self.dock.catalog_asked = Some(Instant::now());
        let hwnd = self.hwnd.0 as isize;
        let started = std::thread::Builder::new().name("nightsky-start-menu".into()).spawn(move || {
            // SAFETY: COM for this thread, which reads the Start menu here.
            let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
            let catalog = Catalog::read();
            *CATALOG.lock().unwrap_or_else(|p| p.into_inner()) = Some(catalog);
            READING.store(false, Ordering::Release);
            // SAFETY: posts to our own window; a stale handle only fails.
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd as *mut _)), WM_APP_CATALOG, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0)) };
        });
        if started.is_err() {
            READING.store(false, Ordering::Release);
        }
    }

    /// The Start menu has been read: names, icons and pins can use it.
    pub(super) fn catalog_arrived(&mut self) {
        let Some(catalog) = CATALOG.lock().unwrap_or_else(|p| p.into_inner()).take() else { return };
        self.dock.catalog = Some(catalog);
        self.dock.pinned = None;
        self.migrate_pins();
        self.dock_refresh();
    }

    /// Pins the dock saved by a packaged app's versioned program path move to
    /// the app's id, which outlives its updates.
    fn migrate_pins(&mut self) {
        let Some(catalog) = &self.dock.catalog else { return };
        let ids: Vec<String> = catalog.apps.values().map(|(id, _)| id.clone()).filter(|id| id.contains('!')).collect();
        if let Some((added, hidden)) = migrated(&self.dock.pins.added, &self.dock.pins.hidden, &ids) {
            log::info(format!("dock pins moved to app ids: {} pinned, {} hidden", added.len(), hidden.len()));
            self.dock.pins.added = added;
            self.dock.pins.hidden = hidden;
            self.dock.pins.save();
        }
    }

    /// The Start menu shortcut for a window's app id, as the taskbar names it.
    fn shortcut_for(&mut self, id: &str) -> Option<nightsky_win::dock::Shortcut> {
        let found = self.dock.catalog.as_ref().and_then(|c| c.shortcuts.get(&id.to_lowercase()).cloned());
        if found.is_none() {
            self.want_catalog(true);
        }
        found
    }

    /// An installed app's name, by its app id.
    pub(super) fn app_named(&mut self, id: &str) -> Option<String> {
        let found = self.dock.catalog.as_ref().and_then(|c| c.apps.get(&id.to_lowercase()).map(|(_, name)| name.clone()));
        if found.is_none() {
            self.want_catalog(true);
        }
        found
    }

    /// The taskbar's pinned apps, read again only when its pin list changes:
    /// its shortcuts, and the packaged apps it keeps only by app id.
    pub(super) fn pins(&mut self) -> Vec<nightsky_win::dock::Pin> {
        let taskband = nightsky_win::dock::taskband();
        let stamp = (nightsky_win::dock::pins_changed(), {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            taskband.hash(&mut h);
            self.dock.catalog.is_some().hash(&mut h);
            h.finish()
        });
        if let Some((when, pins)) = &self.dock.pinned {
            if *when == stamp {
                return pins.clone();
            }
        }
        let mut pins = nightsky_win::dock::pinned();
        match &self.dock.catalog {
            Some(catalog) => {
                let ids: Vec<&str> = catalog.apps.values().map(|(id, _)| id.as_str()).filter(|id| id.contains('!')).collect();
                for id in nightsky_win::dock::pinned_packages(&taskband, ids) {
                    let name = catalog.apps.get(&id.to_lowercase()).map(|(_, n)| n.clone()).unwrap_or_default();
                    pins.push(nightsky_win::dock::Pin { name, link: apps_folder(id), target: None, app_id: Some(id.to_string()) });
                }
                pins.sort_by_key(|p| p.name.to_lowercase());
            }
            None => self.want_catalog(false),
        }
        self.dock.pinned = Some((stamp, pins.clone()));
        pins
    }

    /// The dock's pins, in its order: Windows' taskbar pins less the ones
    /// hidden, then the ones added. Read with the dock off too (Start's
    /// pinned row).
    fn pinned_docked(&mut self) -> Vec<Docked> {
        let mut docked: Vec<Docked> = Vec::new();
        for pin in self.pins() {
            let key = pin_key(&pin);
            if self.dock.pins.hidden.contains(&key) {
                continue;
            }
            docked.push(Docked { key, name: pin.name, windows: Vec::new(), runs: None, open: Some(pin.link), path: pin.target, app_id: pin.app_id, pinned: true });
        }
        for (key, name, open) in &self.dock.pins.added {
            if docked.iter().any(|d| d.key == *key) {
                continue;
            }
            let app_id = open.strip_prefix("shell:AppsFolder\\").map(str::to_string);
            docked.push(Docked { key: key.clone(), name: name.clone(), windows: Vec::new(), runs: None, open: Some(open.clone()), path: Some(open.clone()), app_id, pinned: true });
        }
        docked
    }

    /// What's open or pinned, as one icon an app.
    pub(super) fn dock_refresh(&mut self) {
        use crate::island::{DockItem, DockShow};
        if !self.engine.config().island.dock {
            // Nothing watches the windows without the dock: the widgets stay up.
            self.desk.covered(Vec::new());
            return;
        }
        if nightsky_win::tray::any_dead() {
            self.tray_icons();
        }
        let foreground = focus::foreground();
        let front = foreground.as_ref().map(|(hwnd, ..)| *hwnd);
        // A window that starts asking (again) brings the dock up afresh.
        let now = Instant::now();
        let mut flash_check: Option<Duration> = None;
        for (window, off) in std::mem::take(&mut self.dock.flash_off) {
            match flash_left(off, now, nightsky_win::window::blink_ms()) {
                Some(left) => {
                    self.dock.flash_off.insert(window, off);
                    flash_check = Some(flash_check.map_or(left, |at| at.min(left)));
                }
                None => {
                    self.dock.flashing.remove(&window);
                }
            }
        }
        self.dock.flashing.retain(|h| Some(*h) != front && nightsky_win::window::exists(*h));
        self.dock.flash_off.retain(|h, _| self.dock.flashing.contains(h));
        if let Some(left) = flash_check.filter(|_| !self.dock.flash_off.is_empty()) {
            self.later(TIMER_DOCK, left.as_millis().min(10_000) as u32 + 1);
        }
        if self.dock.flashing.is_empty() {
            self.dock.asked = None;
        } else if self.dock.flashing.iter().any(|h| !self.dock.asked_seen.contains(h)) {
            self.dock.asked = Some(now);
        }
        self.dock.asked_seen.clone_from(&self.dock.flashing);
        self.watch_front(front);
        let mut docked: Vec<Docked> = self.pinned_docked();
        let mut items: Vec<DockItem> = docked
            .iter()
            .map(|d| DockItem { key: d.key.clone(), name: d.name.clone(), icon: d.open.clone().unwrap_or_default(), windows: Vec::new(), active: false, pinned: true, flashing: false, progress: None, elsewhere: false })
            .collect();
        let pins = self.pins();
        // Every desktop's windows: this one's show, and others' too when the
        // dock shows every desktop, as Windows' taskbar setting has it.
        let all_desktops = dock_shows_all(&self.engine.config().island.dock_desktops, nightsky_win::desktops::taskbar_shows_all);
        let (here, elsewhere): (Vec<_>, Vec<_>) = focus::taskbar_windows_everywhere().into_iter().partition(|(_, here)| *here);
        let away: Vec<isize> = elsewhere.iter().map(|(w, _)| w.hwnd).collect();
        let (windows, hidden): (Vec<focus::SwitchWindow>, Vec<focus::SwitchWindow>) = if all_desktops {
            (here.into_iter().chain(elsewhere).map(|(w, _)| w).collect(), Vec::new())
        } else {
            (here.into_iter().map(|(w, _)| w).collect(), elsewhere.into_iter().map(|(w, _)| w).collect())
        };
        // Apps by how many windows they have here and elsewhere, for the corner mark.
        let mut counted: std::collections::HashMap<String, (usize, usize)> = std::collections::HashMap::new();
        // Each window on this desktop, top first, as the docks' hiding goes
        // by it: the window in front first if it has no place on the dock.
        let hiding = &self.engine.config().dock;
        let bars = crate::island::dock_bars();
        let bar = |screen: isize| bars.iter().find(|(s, _)| *s == screen).map(|(_, r)| *r);
        let mut seen: Vec<crate::fullscreen::Seen> = windows
            .iter()
            .filter(|w| !away.contains(&w.hwnd) && !w.minimized)
            .map(|w| crate::fullscreen::Seen::read(w.hwnd, w.at, crate::fullscreen::excepted(&hiding.hide_except, w.path.as_deref(), w.app_id.as_deref()), bar))
            .collect();
        if let Some((hwnd, exe, _)) = &foreground {
            if !windows.iter().any(|w| w.hwnd == *hwnd) && !nightsky_win::window::minimized(*hwnd) {
                seen.insert(0, crate::fullscreen::Seen::read(*hwnd, nightsky_win::window::frame(*hwnd), crate::fullscreen::excepted(&hiding.hide_except, Some(exe), None), bar));
            }
        }
        let rules = crate::fullscreen::Rules::of(hiding);
        let task_view = front.is_some_and(nightsky_win::window::task_view);
        let presenting = crate::fullscreen::presenting();
        let main = nightsky_win::window::main_screen();
        let cover_on = |screen: isize| crate::fullscreen::screen_cover(&rules, screen, screen == main, &seen, front, task_view, presenting && screen == main);
        // The desk's widgets rest on screens a maximized or full-screen window hides.
        let mut covered: Vec<isize> = seen.iter().filter(|w| w.maximized || w.full_screen).map(|w| w.screen).collect();
        covered.sort_unstable();
        covered.dedup();
        self.desk.covered(covered);
        let asked_stays = hiding.asked_for().map(|ms| Duration::from_millis(ms.into()));
        // Each window here and its screen (a minimized one's, where it comes back), for the other screens' docks.
        let placed: Vec<(isize, isize)> = windows.iter().filter(|w| !away.contains(&w.hwnd)).map(|w| (w.hwnd, seen.iter().find(|s| s.hwnd == w.hwnd).map_or_else(|| nightsky_win::window::monitor_of(w.hwnd), |s| s.screen))).collect();
        self.dock.seen.retain(|h| windows.iter().any(|w| w.hwnd == *h));
        for window in &windows {
            if !self.dock.seen.contains(&window.hwnd) {
                self.dock.seen.push(window.hwnd);
            }
        }
        for window in windows {
            // A window goes under its app as on the taskbar, by app id: the one
            // the window names (Windhawk's window is drawn by VSCodium.exe but
            // says it's Windhawk), else its package's (Slack, Spotify, Store
            // apps). That's its pin if it has one, else the Start menu's name
            // and icon for it.
            let id = window.app_id.as_deref();
            let pin = id.and_then(|id| pins.iter().find(|p| p.app_id.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(id))));
            let packaged = id.filter(|id| id.contains('!'));
            let shortcut = match (pin, packaged, id) {
                (None, None, Some(id)) => self.shortcut_for(id),
                _ => None,
            };
            // A window whose program can't be read keeps one key as its title changes.
            let key = match (pin, packaged, &shortcut, id) {
                (Some(pin), ..) => pin_key(pin),
                (None, Some(id), ..) | (None, None, Some(_), Some(id)) => app_key(id),
                _ => window.path.clone().map_or_else(|| format!("window:{}", window.hwnd), |path| path.to_lowercase()),
            };
            let entry = counted.entry(key.clone()).or_default();
            if away.contains(&window.hwnd) { entry.1 += 1 } else { entry.0 += 1 }
            let exe = window.path.as_deref().and_then(|p| p.rsplit('\\').next()).unwrap_or_default().to_string();
            let at = match items.iter().position(|i| i.key == key) {
                Some(at) => at,
                None => {
                    let (name, icon, open) = match (packaged, &shortcut) {
                        (Some(id), _) => (self.app_named(id).unwrap_or_else(|| self.named(window.path.as_deref(), &exe)), apps_folder(id), Some(apps_folder(id))),
                        (None, Some(s)) => (s.name.clone(), s.link.clone(), Some(s.link.clone())),
                        (None, None) => (self.named(window.path.as_deref(), &exe), window_icon(&window), None),
                    };
                    items.push(DockItem { key: key.clone(), name: name.clone(), icon, windows: Vec::new(), active: false, pinned: false, flashing: false, progress: None, elsewhere: false });
                    docked.push(Docked { key, name, windows: Vec::new(), runs: None, open, path: window.path.clone(), app_id: window.app_id.clone(), pinned: false });
                    items.len() - 1
                }
            };
            items[at].windows.push((window.hwnd, window.title.clone()));
            items[at].active |= front == Some(window.hwnd);
            items[at].flashing |= self.dock.flashing.contains(&window.hwnd);
            docked[at].windows.push(window.hwnd);
            if docked[at].runs.is_none() {
                docked[at].runs = Some(exe).filter(|e| !e.is_empty());
            }
        }
        // On this desktop only, a pinned app open only on others is marked:
        // its windows there are counted, though they don't show.
        for window in &hidden {
            let key = self.window_key(window, &pins);
            counted.entry(key).or_default().1 += 1;
        }
        for item in items.iter_mut() {
            item.elsewhere = counted.get(&item.key).is_some_and(|(here, there)| *here == 0 && *there > 0);
        }
        // Pinned apps in the order you put them in.
        let pinned = items.iter().take_while(|i| i.pinned).count();
        let mut first: Vec<_> = items.drain(..pinned).zip(docked.drain(..pinned)).enumerate().collect();
        first.sort_by_key(|(came, (item, _))| self.dock.pins.rank(&item.key, *came));
        let rest: Vec<_> = items.drain(..).zip(docked.drain(..)).collect();
        for (_, (item, app)) in first {
            items.push(item);
            docked.push(app);
        }
        for (item, app) in rest {
            items.push(item);
            docked.push(app);
        }
        // Oldest first, not last used first, so a restart can't reorder the bar.
        let mut running: Vec<_> = items.drain(pinned..).zip(docked.drain(pinned..)).collect();
        running.sort_by_cached_key(|(_, app)| app.windows.iter().filter_map(|h| focus::started(*h)).min());
        for (item, app) in running {
            items.push(item);
            docked.push(app);
        }
        // An app's live activity shows on its icon: how far, or that it waits on you.
        for (app, progress, waiting) in self.activity_marks() {
            for item in items.iter_mut().filter(|i| i.key == app || i.key.ends_with(&format!("\\{app}")) || i.key.trim_start_matches("app:") == app) {
                item.progress = item.progress.or(progress);
                item.flashing |= waiting;
            }
        }
        self.dock.docked = docked;
        nightsky_win::tray::stay_on_top();
        self.dock.titles_read = Some(Instant::now());
        // Where Windows' taskbar stays, its extra ones do too, and have the room.
        let island = &self.engine.config().island;
        let screens = if island.dock_other_screens == "dock" && !island.dock_keeps_taskbar { other_screens(&items, &placed, front, &cover_on) } else { Vec::new() };
        if self.dock.sent_screens.as_ref() != Some(&screens) {
            self.dock.sent_screens = Some(screens.clone());
            self.island.show(Show::Dock(DockShow::Screens(screens)));
        }
        if self.dock.sent.as_ref() != Some(&items) {
            self.dock.sent = Some(items.clone());
            self.island.show(Show::Dock(DockShow::Items(items)));
        }
        // Up for an app asking for you, then away again after a while.
        let (covered, again) = asked_for(cover_on(main), self.dock.asked, now, asked_stays);
        if let Some(again) = again {
            self.later(TIMER_DOCK, again.as_millis().min(60_000) as u32 + 1);
        }
        if self.dock.covered.replace(covered) != Some(covered) {
            self.island.show(Show::Dock(DockShow::Hidden(covered)));
        }
        // A video in full screen isn't one of these: it stays as it is above.
        let game = crate::fullscreen::exclusive() || front.is_some_and(focus::looks_like_game);
        if self.dock.gaming.replace(game) != Some(game) {
            self.island.show(Show::Dock(DockShow::Game(game)));
        }
    }

    /// A window's title changed. Everything else about the dock stays as it is,
    /// so this doesn't go through every window, and a title that never stops
    /// changing is read once a second, for the previews that show it.
    pub(super) fn dock_titles(&mut self) {
        use crate::island::DockShow;
        if self.dock.titles_read.is_some_and(|at| at.elapsed() < TITLES_EVERY) {
            return;
        }
        let Some(items) = &mut self.dock.sent else { return };
        self.dock.titles_read = Some(Instant::now());
        let mut changed = false;
        for (hwnd, title) in items.iter_mut().flat_map(|item| &mut item.windows) {
            let now = focus::title(*hwnd);
            if !now.is_empty() && now != *title {
                *title = now;
                changed = true;
            }
        }
        if changed {
            self.island.show(Show::Dock(DockShow::Items(items.clone())));
        }
    }

    /// Whether a window is on the dock.
    pub(super) fn docks(&self, hwnd: isize) -> bool {
        self.dock.docked.iter().any(|d| d.windows.contains(&hwnd))
    }

    /// The screen has had a moment to say how bright it is.
    pub(super) fn brightness_tick(&mut self) {
        if self.actions.brightness.as_ref().is_some_and(|b| b.level().is_some()) {
            self.dock_status();
        } else if self.dock.brightness_looks > 0 {
            self.dock.brightness_looks -= 1;
            self.later(TIMER_BRIGHTNESS, BRIGHTNESS_MS);
        }
    }

    /// What the status cluster and control deck show.
    pub(super) fn dock_status(&mut self) {
        use crate::island::{DockShow, DockStatus};
        self.start_system_news();
        if !self.engine.config().island.dock {
            return;
        }
        if let Some((say, why)) = nightsky_win::system::take_failure() {
            log::warn(format!("system: {say}: {why}"));
            self.island.show(Show::Chip { icon: "warning".into(), label: say, tone: Tone::Alert });
        }
        let system = self.dock.system.as_ref().map(|s| s.status()).unwrap_or_default();
        let (volume, muted) = self.sound.audio.as_ref().and_then(|a| a.master().ok()).unwrap_or((0.0, false));
        let mic_muted = self.sound.audio.as_ref().and_then(|a| a.mic_muted().ok()).unwrap_or(false);
        let outputs = self.sound.audio.as_ref().and_then(|a| a.outputs().ok()).unwrap_or_default().into_iter().map(|o| (o.id, o.name, o.default)).collect();
        let sounds = self.sound.audio.as_ref().and_then(|a| a.app_sounds().ok()).unwrap_or_default();
        let apps = sounds.into_iter().map(|a| crate::island::SoundApp { name: self.named(Some(&a.path), &a.exe), exe: a.exe, path: a.path, level: a.level, muted: a.muted }).collect();
        // Starting this reaches for WMI, so it waits until something shows it.
        let brightness = self.actions.brightness.as_ref().and_then(Brightness::level);
        let status = DockStatus {
            desks: Default::default(),
            wifi_on: system.wifi_on,
            network: system.network,
            networks: system.networks,
            location_off: system.location_off,
            bluetooth_on: system.bluetooth_on,
            paired: system.paired,
            volume,
            muted,
            mic_muted,
            dial: self.device.connected.load(Ordering::Acquire),
            uses_dial: self.uses_dial(),
            links: self.audio.lines(),
            type_wheel: self.engine.config().wheels.get("system").is_some_and(|wheel| wheel.items.iter().any(|item| matches!(item.target, nightsky_engine::Target::Type(_)))),
            brightness,
            battery: system.battery,
            wired: system.wired,
            battery_left: system.battery_left,
            outputs,
            apps,
            notes: system.notes,
            notes_on: self.engine.config().island.notifications,
            quick: self.dock.quick.as_ref().map(super::quick::QuickHost::state).unwrap_or_default(),
            wall: self.everyday.menu.clone(),
            awake: self.awake_state(running(&self.dock.docked)),
            nightsky: {
                let menu = self.menu_state();
                crate::island::NightSkyMenu { icon: self.hwnd.0 as isize, status: menu.status, paused: menu.paused, autostart: menu.autostart, dial: menu.dial }
            },
        };
        self.island.show(Show::Dock(DockShow::Status(Box::new(status))));
    }

    /// Windows came or went, or another came to the front.
    pub(super) fn dock_changed(&self) {
        if self.engine.config().island.dock {
            // SAFETY: a timer on our own window.
            unsafe { SetTimer(Some(self.hwnd), TIMER_DOCK, SETTLE_MS.load(Ordering::Acquire), None) };
        }
    }

    /// Closes windows. One running as administrator refuses, so a small helper
    /// does it as administrator, once Windows has asked you.
    fn close_windows(&self, windows: &[isize]) {
        let refused: Vec<String> = nightsky_win::window::close_all(windows).into_iter().filter(|h| nightsky_win::window::exists(*h)).map(|h| h.to_string()).collect();
        if refused.is_empty() {
            return;
        }
        let Some(helper) = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("nightsky.exe"))) else { return };
        // The dial can't answer the prompt and a chip would run out behind it,
        // so this stays up until the prompt has gone.
        self.island.show(Show::Held(Some(("warning".into(), "Admin window: allow the prompt to close it".into()))));
        // One prompt at a time: another click while it's coming only says so again.
        if ASKING_ADMIN.swap(true, Ordering::AcqRel) {
            return;
        }
        // Windows waits for your answer here, and the dial shouldn't.
        let args = format!("close-window {}", refused.join(" "));
        let island = self.island.clone();
        let windows = windows.to_vec();
        let asked = std::thread::Builder::new().name("nightsky-admin-close".into()).spawn(move || {
            let answer = nightsky_win::shell::run_as_admin(&helper.to_string_lossy(), &args);
            island.show(Show::Held(None));
            let reason = match answer {
                Ok(_) if nightsky_win::window::gone(&windows) => None,
                Ok(_) => Some("It's still open, and may be asking something".to_string()),
                Err(why) => {
                    log::info(format!("closing an admin window wasn't allowed: {why}"));
                    Some(why)
                }
            };
            if let Some(reason) = reason {
                island.show(Show::Failed { label: "Close window".into(), reason });
            }
            ASKING_ADMIN.store(false, Ordering::Release);
        });
        if asked.is_err() {
            self.island.show(Show::Held(None));
            ASKING_ADMIN.store(false, Ordering::Release);
        }
    }

    /// A click on the dock or one of its panels.
    pub(super) fn on_dock(&mut self, command: DockCommand) {
        use DockCommand as C;
        match command {
            C::Tray { owner, id, click } => nightsky_win::tray::click(owner, id, click),
            C::Desk(ask) => self.on_desk(ask),
            C::Act(id, at) => self.act(&id, at),
            C::Wallpaper(action, x) => self.wallpaper_from_dock(&action, x),
            C::WallpaperShow => {
                let key = self.everyday.menu.key.clone();
                self.show_wallpaper(&key);
            }
            C::TrayHover { owner, id, on } => {
                nightsky_win::tray::hover(owner, id, on);
                return;
            }
            C::Keys(keys) => {
                let _ = input::combo(keys);
            }
            C::Start { screen, dial } => match start_press(self.engine.config().start.button(), screen, dial, nightsky_win::window::main_screen) {
                StartPress::Ours { screen, source } => {
                    self.start(source, Some(screen), true);
                    // Pressed with the dial: the dial goes on to drive Start.
                    if source == StartSource::Dial {
                        self.nav_enter(crate::island::Goal::Start);
                    }
                }
                StartPress::Windows => {
                    // The dial let go of the dock for Start: Windows' has no use for it.
                    if dial {
                        self.nav_leave(true);
                    }
                    let _ = input::combo(&[VK_WIN]);
                }
            },
            C::Join(ssid, password) => {
                if let Some(system) = &self.dock.system {
                    system.join(ssid, password);
                }
            }
            C::Leave => {
                if let Some(system) = &self.dock.system {
                    system.leave();
                }
            }
            C::Dismiss(id) => {
                if let Some(system) = &self.dock.system {
                    system.dismiss(id);
                }
            }
            C::Mic => {
                if let Some(audio) = &self.sound.audio {
                    if audio.mic_toggle().is_err() {
                        self.island.show(Show::Chip { icon: "warning".into(), label: "No microphone".into(), tone: Tone::Plain });
                    }
                }
                self.dock_status();
            }
            C::AppVolume(exe, level) => {
                if let (Some(audio), true) = (&self.sound.audio, level.is_finite()) {
                    let _ = audio.set_app(&exe, level);
                }
                return;
            }
            C::AppTurn(key, step) => {
                let level = self.app_sound(&key, |audio, mine, apps| audio.turn_under(mine, apps, step).ok().flatten().map(|level| (level, false)));
                self.island.show(Show::Dock(crate::island::DockShow::AppLevel(key, level)));
                return;
            }
            C::AppHush(key) => {
                let level = self.app_sound(&key, |audio, mine, apps| audio.mute_under(mine, apps).ok().flatten());
                self.island.show(Show::Dock(crate::island::DockShow::AppLevel(key, level)));
                return;
            }
            C::AppMute(exe) => {
                if let Some(audio) = &self.sound.audio {
                    let _ = audio.app_mute_toggle(&exe);
                }
                self.dock_status();
            }
            C::Power(what) => {
                let _ = match what {
                    0 => power::lock(),
                    1 => self.sleep(),
                    2 => power::restart(),
                    3 => power::shut_down(),
                    _ => false,
                };
            }
            C::Wifi(on) => {
                if let Some(system) = &self.dock.system {
                    system.set_wifi(on);
                }
            }
            C::Bluetooth(on) => {
                if let Some(system) = &self.dock.system {
                    system.set_bluetooth(on);
                }
            }
            C::Quick(toggle, on) => {
                if let Some(quick) = &self.dock.quick {
                    quick.set(toggle, on);
                }
            }
            C::Awake(op) => {
                if let Err(why) = self.keep_awake(&op) {
                    self.island.show(Show::Chip { icon: "awake".into(), label: why, tone: Tone::Alert });
                    self.dock_status();
                }
            }
            // The watch on the volume carries these back to the bar.
            C::Volume(level) => {
                if let (Some(audio), true) = (&self.sound.audio, level.is_finite()) {
                    let _ = audio.set_master(level);
                }
            }
            C::Mute => {
                if let Some(audio) = &self.sound.audio {
                    let _ = audio.master_mute_toggle();
                }
            }
            C::WantBrightness => {
                match &self.actions.brightness {
                    // The Fn keys or a monitor's own buttons may have moved it.
                    Some(brightness) => brightness.read_again(),
                    None => self.actions.brightness = Some(Brightness::start()),
                }
                self.dock.brightness_looks = BRIGHTNESS_LOOKS;
                self.later(TIMER_BRIGHTNESS, BRIGHTNESS_MS);
                return;
            }
            // The level the slider is at, not a step from an older reading.
            C::Brightness(level) => {
                if let Some(brightness) = &self.actions.brightness {
                    brightness.set(level.min(100));
                }
            }
            C::OpenNote(id) => {
                let note = self.dock.system.as_ref().and_then(|s| s.status().notes).and_then(|notes| notes.into_iter().find(|n| n.id == id));
                if let Some(note) = note {
                    if !note.app_id.is_empty() {
                        self.open_aside(&format!("shell:AppsFolder\\{}", note.app_id));
                    }
                    if let Some(system) = &self.dock.system {
                        system.dismiss(Some(id));
                    }
                }
            }
            C::Output(id) => {
                if let Some(audio) = &self.sound.audio {
                    let _ = audio.set_default_output(&id);
                }
                self.dock_status();
            }
            C::Focus(hwnd) => {
                self.dock_front(hwnd);
            }
            C::WindowMenu(hwnd, at) => {
                let at = at.unwrap_or_else(|| {
                    let mut p = windows::Win32::Foundation::POINT::default();
                    // SAFETY: writes the pointer's place into `p`.
                    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) };
                    (p.x, p.y)
                });
                // Shown once this is done with the app: see Later::WindowMenu.
                let point = (at.0 as u16 as usize | ((at.1 as u16 as usize) << 16)) as isize;
                // SAFETY: posts to our own window.
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(self.hwnd), super::WM_APP_WINDOW_MENU, windows::Win32::Foundation::WPARAM(hwnd as usize), windows::Win32::Foundation::LPARAM(point)) };
            }
            C::CloseWindow(hwnd) => self.close_windows(&[hwnd]),
            C::Pair(name, true) => self.audio_connect(&name),
            C::Pair(name, false) => self.audio_disconnect(&name),
            C::Repair(name) => self.audio_repair(&name),
            C::Refresh(scan) => {
                if let Some(system) = &self.dock.system {
                    system.refresh(scan);
                }
                if let Some(quick) = &self.dock.quick {
                    quick.look();
                }
                self.dock_status();
            }
            C::NavLeft => {
                self.nav_leave(false);
                return;
            }
            C::WantsText(on) => {
                self.panel_box(on);
                return;
            }
            C::TaskManager => self.open_aside("taskmgr.exe"),
            C::Settings => self.open_settings(),
            C::LocationPage => {
                nightsky_win::shell::open("ms-settings:privacy-location");
            }
            C::NightSky(line) => {
                self.on_command(match line {
                    "settings" => Some(tray::Command::Settings),
                    "pause" => Some(tray::Command::PauseResume),
                    "edit" => Some(tray::Command::EditProfiles),
                    "folder" => Some(tray::Command::OpenFolder),
                    "reload" => Some(tray::Command::Reload),
                    "autostart" => Some(tray::Command::Autostart),
                    "quit" => Some(tray::Command::Quit),
                    _ => None,
                });
                self.dock_status();
            }
            C::Unpin(key) => {
                if !self.dock.docked.iter().any(|d| d.key == key) {
                    return;
                }
                let windows_pin = self.pins().iter().any(|p| pin_key(p) == key);
                self.dock.pins.unpin(&key, windows_pin);
                self.dock.pins.save();
            }
            C::Pin(key) => {
                // What opens it as you know it: its shortcut or app id when it
                // has one (a web app, a packaged app), else its program.
                let Some((name, open)) = self.dock.docked.iter().find(|d| d.key == key).map(|d| (d.name.clone(), d.open.clone().or_else(|| d.path.clone()))) else { return };
                let windows_pin = self.pins().iter().any(|p| pin_key(p) == key);
                self.dock.pins.pin(&key, name, open, windows_pin);
                self.dock.pins.save();
            }
            C::WantRecent(key) => {
                let id = self.dock.docked.iter().find(|d| d.key == key).and_then(|d| d.app_id.clone());
                let files = id.map(|id| nightsky_win::apps::recent(&id, RECENT)).unwrap_or_default();
                self.island.show(Show::Dock(crate::island::DockShow::Recent(key, files)));
                return;
            }
            C::OpenFiles(key, files) => self.open_files(&key, &files),
            C::Raise(key) => {
                if let Some(first) = self.dock.docked.iter().find(|d| d.key == key).and_then(|d| d.windows.first().copied()) {
                    self.dock_front(first);
                }
                return;
            }
            C::MovePin(key, place) => {
                let pinned: Vec<String> = self.dock.sent.iter().flatten().filter(|i| i.pinned).map(|i| i.key.clone()).collect();
                self.dock.pins.moved(&pinned, &key, place);
                self.dock.pins.save();
            }
            C::RunAsAdmin(key) => {
                let target = self.dock.docked.iter().find(|d| d.key == key).and_then(|d| d.open.clone().or_else(|| d.path.clone()));
                if let Some(target) = target {
                    // Windows asks first, and the dial shouldn't wait for that.
                    let island = self.island.clone();
                    let _ = std::thread::Builder::new().name("nightsky-run-as-admin".into()).spawn(move || {
                        if let Err(reason) = nightsky_win::shell::open_as_admin(&target) {
                            island.show(Show::Failed { label: "Run as administrator".into(), reason });
                        }
                    });
                }
            }
            C::NewWindow(key) => {
                if let Some(app) = self.dock.docked.iter().find(|d| d.key == key) {
                    if let Some(open) = app.open.as_ref().or(app.path.as_ref()) {
                        self.open_aside(open);
                    }
                }
            }
            C::Close(key) => {
                if let Some(windows) = self.dock.docked.iter().find(|d| d.key == key).map(|d| d.windows.clone()) {
                    self.close_windows(&windows);
                }
            }
            C::MiddleClose(key) => {
                let group = self.engine.config().dock.group_close();
                if let Some(windows) = self.dock.docked.iter().find(|d| d.key == key).map(|d| closing(group, &d.windows).to_vec()) {
                    if !windows.is_empty() {
                        self.close_windows(&windows);
                    }
                }
            }
            C::EndTask(key) => self.end_task(&key),
            C::Activate(key) => self.activate(&key, None),
            C::ActivateOn(key, screen) => self.activate(&key, Some(screen)),
        }
        self.dock_changed();
    }

    /// Ctrl and a middle click on an app, when that ends its task: the first
    /// time ever it asks to be clicked again, then it never asks again. Only
    /// an app whose windows are all one process of its own.
    fn end_task(&mut self, key: &str) {
        let Some(app) = self.dock.docked.iter().find(|d| d.key == key) else { return };
        let name = app.name.clone();
        let pids: Vec<u32> = app.windows.iter().map(|h| nightsky_win::window::process_id(*h)).collect();
        let pid = match end_target(&pids, app.path.as_deref(), app.app_id.as_deref()) {
            Ok(pid) => pid,
            Err(why) => {
                self.island.show(Show::Failed { label: format!("End {name}"), reason: why.into() });
                return;
            }
        };
        let now = Instant::now();
        if end_step(self.dock.pins.end_task_ok, self.dock.end_asked.as_ref(), key, now) == EndStep::Ask {
            self.dock.end_asked = Some((key.to_string(), now));
            self.island.show(Show::Notice {
                icon: "warning".into(),
                title: format!("End {name}?"),
                text: format!("Ctrl and middle-click it again within {} seconds. Anything unsaved is lost. This is asked only once", END_ASK.as_secs()),
            });
            return;
        }
        self.dock.end_asked = None;
        if !self.dock.pins.end_task_ok {
            self.dock.pins.end_task_ok = true;
            self.dock.pins.save();
        }
        match nightsky_win::process::end(pid) {
            Ok(()) => log::info(format!("ended {name} (pid {pid}) from the dock")),
            Err(why) => {
                log::info(format!("couldn't end {name} (pid {pid}): {why}"));
                self.island.show(Show::Failed { label: format!("End {name}"), reason: why });
            }
        }
    }
}

/// Which of an app's windows a middle click set to close closes: its one
/// window, or of several as `[dock] group` says (the first is the one used last).
fn closing(group: nightsky_engine::DockGroup, windows: &[isize]) -> &[isize] {
    use nightsky_engine::DockGroup;
    match (windows, group) {
        ([_], _) | (_, DockGroup::All) => windows,
        ([first, ..], DockGroup::Front) => std::slice::from_ref(first),
        _ => &[],
    }
}

/// How long the ask before the first task ended waits for the second click.
const END_ASK: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq)]
enum EndStep {
    Ask,
    End,
}

/// Whether Ctrl and a middle click on `key` ends it now, or asks first: it
/// asks until you've said yes once, by a second click on the same app soon after.
fn end_step(said_yes: bool, asked: Option<&(String, Instant)>, key: &str, now: Instant) -> EndStep {
    if said_yes || asked.is_some_and(|(k, at)| k == key && now.saturating_duration_since(*at) < END_ASK) { EndStep::End } else { EndStep::Ask }
}

/// The one process an app's windows belong to, if it may be ended: not a
/// packaged app (its host holds others), not windows of several processes,
/// never Windows' shell or Project Night Sky.
fn end_target(pids: &[u32], path: Option<&str>, app_id: Option<&str>) -> Result<u32, &'static str> {
    let mut each = pids.iter().copied().filter(|p| *p != 0).collect::<Vec<_>>();
    each.sort_unstable();
    each.dedup();
    let file = path.and_then(|p| p.rsplit(['\\', '/']).next()).unwrap_or_default().to_ascii_lowercase();
    if app_id.is_some_and(|id| id.contains('!')) || file == "applicationframehost.exe" {
        return Err("A Store app is ended from Task Manager");
    }
    if file == "explorer.exe" || file.starts_with("nightsky") {
        return Err("That's part of Windows or Project Night Sky");
    }
    match each.as_slice() {
        [] => Err("It has no window open"),
        [one] => Ok(*one),
        _ => Err("Its windows are more than one process"),
    }
}

/// The Win key: Windows' Start menu.
const VK_WIN: u16 = 0x5B;

/// What the dock's Start button does.
#[derive(Debug, PartialEq)]
enum StartPress {
    /// Project Night Sky's Start, on the screen of the dock it was on: open, or shut if it's open there.
    Ours { screen: isize, source: StartSource },
    /// Windows' Start menu, as the Win key opens it.
    Windows,
}

/// What a press on the dock's Start does under `[start] button`: the dock
/// that says no screen is the main one. A click gives Project Night Sky the keyboard by
/// itself; the dial's press doesn't, so it says it was the dial.
fn start_press(button: StartButton, screen: Option<isize>, dial: bool, main: impl FnOnce() -> isize) -> StartPress {
    match button {
        StartButton::Windows => StartPress::Windows,
        StartButton::NightSky => StartPress::Ours { screen: screen.unwrap_or_else(main), source: if dial { StartSource::Dial } else { StartSource::Dock } },
    }
}

/// What opens a dock app from the Apps ring, and finds its window there.
fn launcher_target(app: &Docked) -> Option<String> {
    match &app.app_id {
        Some(id) if id.contains('!') => Some(format!(r"shell:AppsFolder\{id}")),
        _ => app.open.clone().or_else(|| app.path.clone()),
    }
}

/// What each other screen's dock shows: the apps with windows open on it,
/// with only those windows, and whether the window on top there covers the
/// bottom of that screen. The main dock keeps every app, as Windows' main
/// taskbar does with "taskbar where window is open".
/// Something asking for you (since `since`) brings the dock up over a
/// maximized window, as the taskbar does when it auto-hides; never over full
/// screen. With `stays`, only for that long: then it slides away again, the
/// icon still asking. Also how long until it goes, to look again then.
fn asked_for(cover: crate::island::Cover, since: Option<Instant>, now: Instant, stays: Option<Duration>) -> (crate::island::Cover, Option<Duration>) {
    use crate::island::Cover;
    let Some(since) = since.filter(|_| cover == Cover::Maximized) else { return (cover, None) };
    match stays.map(|stays| stays.checked_sub(now.saturating_duration_since(since))) {
        None => (Cover::Open, None),
        Some(Some(left)) if !left.is_zero() => (Cover::Open, Some(left)),
        Some(_) => (cover, None),
    }
}

/// How long until a flash that blinked off at `off` counts as over, or None
/// once it has: a flash blinks on again one blink (`blink_ms`) after it
/// goes off, so with no on in two blinks it has stopped.
fn flash_left(off: Instant, now: Instant, blink_ms: u32) -> Option<Duration> {
    let ends = Duration::from_millis(u64::from(blink_ms.clamp(200, 1500)) * 2);
    ends.checked_sub(now.saturating_duration_since(off)).filter(|left| !left.is_zero())
}

/// Each other screen's dock: its apps, and what its rules say (`cover_on`).
/// `placed`: each window on this desktop and its screen.
fn other_screens(items: &[crate::island::DockItem], placed: &[(isize, isize)], front: Option<isize>, cover_on: &dyn Fn(isize) -> crate::island::Cover) -> Vec<crate::island::ScreenDock> {
    let main = nightsky_win::window::main_screen();
    let screen_of = |hwnd: isize| placed.iter().find(|(h, _)| *h == hwnd).map(|(_, s)| *s);
    nightsky_win::window::screens()
        .into_iter()
        .filter(|s| *s != main)
        .map(|screen| screen_dock(screen, items, &screen_of, cover_on(screen), front))
        .collect()
}

fn screen_dock(screen: isize, items: &[crate::island::DockItem], screen_of: &dyn Fn(isize) -> Option<isize>, cover: crate::island::Cover, front: Option<isize>) -> crate::island::ScreenDock {
    let items = items
        .iter()
        .filter_map(|item| {
            let windows: Vec<(isize, String)> = item.windows.iter().filter(|(h, _)| screen_of(*h) == Some(screen)).cloned().collect();
            (!windows.is_empty()).then(|| crate::island::DockItem { active: windows.iter().any(|(h, _)| Some(*h) == front), windows, ..item.clone() })
        })
        .collect();
    crate::island::ScreenDock { screen, items, cover }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_docks_start_opens_the_start_the_setting_says() {
        const MAIN: isize = 7;
        let main = || MAIN;
        // (setting, the dock's screen, by the dial) → what it does
        let table = [
            (StartButton::NightSky, None, false, StartPress::Ours { screen: MAIN, source: StartSource::Dock }),
            (StartButton::NightSky, Some(42), false, StartPress::Ours { screen: 42, source: StartSource::Dock }),
            (StartButton::NightSky, None, true, StartPress::Ours { screen: MAIN, source: StartSource::Dial }),
            (StartButton::NightSky, Some(42), true, StartPress::Ours { screen: 42, source: StartSource::Dial }),
            (StartButton::Windows, None, false, StartPress::Windows),
            (StartButton::Windows, Some(42), true, StartPress::Windows),
        ];
        for (button, screen, dial, does) in table {
            assert_eq!(start_press(button, screen, dial, main), does, "{button:?} on {screen:?}, dial {dial}");
        }
        // From the setting as written, unset meaning Project Night Sky's.
        let button = |toml: &str| nightsky_engine::Config::parse(toml).unwrap().start.button();
        assert_eq!(start_press(button(""), None, false, main), StartPress::Ours { screen: MAIN, source: StartSource::Dock });
        assert_eq!(start_press(button("[start]\nbutton = \"windows\"\n"), None, false, main), StartPress::Windows);
        assert_eq!(start_press(button("[start]\nbutton = \"nightsky\"\n"), Some(42), false, || unreachable!("a screen given is used")), StartPress::Ours { screen: 42, source: StartSource::Dock });
    }

    #[test]
    fn the_dock_shows_the_desktops_you_chose_else_as_windows_does() {
        assert!(dock_shows_all("all", || false));
        assert!(!dock_shows_all("this", || true));
        assert!(dock_shows_all("windows", || true), "Windows' taskbar shows every desktop");
        assert!(!dock_shows_all("windows", || false));
        assert!(!dock_shows_all("", || false), "unset follows Windows");
    }

    #[test]
    fn the_taskbar_coming_back_is_told_once_then_counted() {
        let mut c = Comebacks::default();
        let start = Instant::now();
        assert!(c.came(true, start).is_some_and(|w| w.ends_with("put away")), "the first is told");
        // Every five seconds for ten minutes: nothing more until the count is due.
        let mut told = Vec::new();
        for i in 1..=120 {
            if let Some(w) = c.came(i % 3 == 0, start + Duration::from_secs(5 * i)) {
                told.push(w);
            }
        }
        assert_eq!(told, ["Explorer showed its taskbar again 120 times in 10 min; 40 on show, put away behind the windows"]);
    }

    #[test]
    fn starts_pinned_row_is_the_docks_first_eight_pins_in_its_order() {
        let docked: Vec<Docked> = ["a", "running", "b", "c", "d", "e", "f", "g", "h", "i"]
            .iter()
            .map(|k| Docked { key: (*k).into(), name: k.to_uppercase(), windows: Vec::new(), runs: None, open: Some(format!("C:\\Pins\\{k}.lnk")), path: None, app_id: None, pinned: *k != "running" })
            .collect();
        let pins = first_pins(&docked);
        let keys: Vec<&str> = pins.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["a", "b", "c", "d", "e", "f", "g", "h"], "pinned only, the first 8");
        assert_eq!((pins[0].name.as_str(), pins[0].icon.as_deref()), ("A", Some("C:\\Pins\\a.lnk")), "its name, and its icon as the dock has it");
    }

    #[test]
    fn keep_awake_offers_what_runs_and_not_what_a_pin_points_at() {
        let app = |path: &str, windows: Vec<isize>, runs: Option<&str>| Docked { key: path.into(), name: "n".into(), windows, runs: runs.map(str::to_string), open: None, path: Some(path.into()), app_id: None, pinned: true };
        let docked = [
            app(r"C:\Example\Update.exe", vec![1], Some("slack.exe")),
            app(r"shell:AppsFolder\Example_1!App", vec![2, 3], Some("Example.exe")),
            app("Zen.lnk", vec![], None),
            app("unread.exe", vec![4], None),
        ];
        assert_eq!(running(&docked), ["slack.exe", "Example.exe"]);
    }

    #[test]
    fn the_apps_ring_opens_a_packaged_app_by_its_id_and_others_as_the_dock_does() {
        let app = |open: Option<&str>, path: Option<&str>, id: Option<&str>| Docked { key: "k".into(), name: "n".into(), windows: Vec::new(), runs: None, open: open.map(str::to_string), path: path.map(str::to_string), app_id: id.map(str::to_string), pinned: true };
        assert_eq!(launcher_target(&app(Some("Slack.lnk"), None, Some("com.tinyspeck.slackdesktop_8yrtsj140pw4g!Slack"))).as_deref(), Some(r"shell:AppsFolder\com.tinyspeck.slackdesktop_8yrtsj140pw4g!Slack"));
        assert_eq!(launcher_target(&app(Some("Zen.lnk"), Some("zen.exe"), Some("F0DC299D809B9700"))).as_deref(), Some("Zen.lnk"));
        assert_eq!(launcher_target(&app(None, Some("zen.exe"), None)).as_deref(), Some("zen.exe"));
        assert_eq!(launcher_target(&app(None, None, None)), None);
    }

    #[test]
    fn another_screens_dock_shows_its_own_windows_and_hides_under_a_maximized_one() {
        let item = |key: &str, windows: Vec<isize>| crate::island::DockItem { key: key.into(), windows: windows.into_iter().map(|h| (h, String::new())).collect(), ..Default::default() };
        let items = [item("a", vec![1, 2]), item("b", vec![3]), item("pinned", vec![])];
        // Top first: window 2 on screen 9 is maximized; 1 and 3 are on the main screen 5.
        use crate::fullscreen::{Rules, Seen, screen_cover};
        use crate::island::Cover;
        let seen = [Seen { hwnd: 2, screen: 9, maximized: true, ..Seen::default() }, Seen { hwnd: 1, screen: 5, ..Seen::default() }, Seen { hwnd: 3, screen: 5, ..Seen::default() }];
        let screen_of = |h: isize| seen.iter().find(|w| w.hwnd == h).map(|w| w.screen);
        let cover_on = |s: isize| screen_cover(&Rules::default(), s, s == 5, &seen, Some(2), false, false);
        let dock = screen_dock(9, &items, &screen_of, cover_on(9), Some(2));
        assert_eq!(dock.items.len(), 1);
        assert_eq!(dock.items[0].key, "a");
        assert_eq!(dock.items[0].windows, [(2, String::new())]);
        assert!(dock.items[0].active && dock.cover == Cover::Maximized);
        let main_side = screen_dock(5, &items, &screen_of, cover_on(5), Some(2));
        assert_eq!(main_side.items.len(), 2);
        assert_eq!(main_side.cover, Cover::Open);
    }

    #[test]
    fn another_screens_dock_stays_away_under_full_screen() {
        use crate::fullscreen::{Rules, Seen, screen_cover};
        use crate::island::Cover;
        let seen = [Seen { hwnd: 2, screen: 9, full_screen: true, ..Seen::default() }, Seen { hwnd: 1, screen: 5, ..Seen::default() }];
        assert_eq!(screen_cover(&Rules::default(), 9, false, &seen, Some(2), false, false), Cover::FullScreen);
        assert_eq!(screen_cover(&Rules::default(), 5, true, &seen, Some(2), false, false), Cover::Open, "only its own screen");
    }

    #[test]
    fn an_app_asking_for_you_brings_the_dock_over_maximized_but_not_full_screen() {
        use crate::island::Cover;
        let now = Instant::now();
        let asked = Some(now);
        assert_eq!(asked_for(Cover::Maximized, asked, now, None), (Cover::Open, None));
        assert_eq!(asked_for(Cover::Maximized, None, now, None), (Cover::Maximized, None));
        assert_eq!(asked_for(Cover::FullScreen, asked, now, None), (Cover::FullScreen, None), "never over full screen");
        assert_eq!(asked_for(Cover::Open, asked, now, Some(Duration::from_millis(1500))), (Cover::Open, None));
    }

    #[test]
    fn a_middle_click_set_to_close_closes_one_window_or_the_group_as_set() {
        use nightsky_engine::DockGroup;
        assert_eq!(closing(DockGroup::Nothing, &[7]), [7], "one window always closes");
        assert_eq!(closing(DockGroup::All, &[7, 8, 9]), [7, 8, 9]);
        assert_eq!(closing(DockGroup::Front, &[7, 8, 9]), [7], "the one used last");
        assert!(closing(DockGroup::Nothing, &[7, 8]).is_empty());
        assert!(closing(DockGroup::All, &[]).is_empty());
    }

    #[test]
    fn windhawks_taskbar_mods_are_the_six_that_change_the_taskbar() {
        assert_eq!(WINDHAWK_TASKBAR, ["taskbar-auto-hide-when-maximized", "taskbar-autohide-better", "taskbar-button-click", "taskbar-dock-animation", "taskbar-icon-size", "windows-11-taskbar-styler"]);
        // Only those that are on are named, and only from that list.
        assert!(windhawk_taskbar().iter().all(|m| WINDHAWK_TASKBAR.contains(m)));
    }

    #[test]
    fn ending_a_task_asks_once_ever_and_only_for_one_process_of_its_own() {
        let now = Instant::now();
        assert_eq!(end_step(false, None, "zen", now), EndStep::Ask, "the first time");
        let asked = ("zen".to_string(), now);
        assert_eq!(end_step(false, Some(&asked), "zen", now + Duration::from_secs(2)), EndStep::End, "clicked again soon");
        assert_eq!(end_step(false, Some(&asked), "zen", now + Duration::from_secs(6)), EndStep::Ask, "too late: asked again");
        assert_eq!(end_step(false, Some(&asked), "vlc", now), EndStep::Ask, "another app");
        assert_eq!(end_step(true, None, "vlc", now), EndStep::End, "said yes once: never asked again");
        assert_eq!(end_target(&[40, 40], Some(r"C:\Tools\Test\notes.exe"), None), Ok(40));
        assert!(end_target(&[40, 41], Some(r"C:\Tools\Test\notes.exe"), None).is_err(), "several processes");
        assert!(end_target(&[], Some(r"C:\Tools\Test\notes.exe"), None).is_err());
        assert!(end_target(&[40], Some(r"C:\Windows\explorer.exe"), None).is_err(), "never the shell");
        assert!(end_target(&[40], Some(r"C:\Program Files\Project Night Sky\nightskyd.exe"), None).is_err(), "never Project Night Sky");
        assert!(end_target(&[40], Some(r"C:\Windows\System32\ApplicationFrameHost.exe"), None).is_err());
        assert!(end_target(&[40], None, Some("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App")).is_err(), "a Store app");
    }

    #[test]
    fn after_coming_up_for_an_app_the_dock_goes_again_after_the_delay() {
        use crate::island::Cover;
        let since = Instant::now();
        let stays = Some(Duration::from_millis(1500));
        let at = |ms: u64| since + Duration::from_millis(ms);
        assert_eq!(asked_for(Cover::Maximized, Some(since), at(0), stays), (Cover::Open, Some(Duration::from_millis(1500))));
        assert_eq!(asked_for(Cover::Maximized, Some(since), at(1000), stays), (Cover::Open, Some(Duration::from_millis(500))), "up, and looked at again when it's due");
        assert_eq!(asked_for(Cover::Maximized, Some(since), at(1500), stays), (Cover::Maximized, None), "away again on time");
        assert_eq!(asked_for(Cover::Maximized, Some(since), at(9000), stays), (Cover::Maximized, None));
        // 0 in the settings: up until it's looked at, as before.
        assert_eq!(asked_for(Cover::Maximized, Some(since), at(9000), None), (Cover::Open, None));
        assert_eq!(nightsky_engine::Config::parse("[dock]\nasked_hide_ms = 0\n").unwrap().dock.asked_for(), None);
    }

    #[test]
    fn a_flash_still_asks_through_its_off_blinks_and_ends_when_it_stays_off() {
        // Measured: on at 3 ms, off at 542, on again at 1072, every 530 ms.
        let off = Instant::now();
        let at = |ms: u64| off + Duration::from_millis(ms);
        assert_eq!(flash_left(off, at(0), 530), Some(Duration::from_millis(1060)));
        assert_eq!(flash_left(off, at(530), 530), Some(Duration::from_millis(530)), "the next on is due: still asking");
        assert_eq!(flash_left(off, at(1060), 530), None, "no on in two blinks: over");
        assert_eq!(flash_left(off, at(5000), 530), None);
        assert_eq!(flash_left(off, at(0), 10_000), Some(Duration::from_millis(3000)), "a slow blink is waited for, up to a point");
    }

    #[test]
    fn a_taskbar_that_comes_up_late_is_taken_then_and_one_taken_before_goes_again() {
        assert_eq!(taskbar_news(true, false), TaskbarNews::Take);
        assert_eq!(taskbar_news(true, true), TaskbarNews::PutAway);
        assert_eq!(taskbar_news(false, false), TaskbarNews::Leave);
    }

    /// This PC's Start menu, taskbar pins and dock pins, read only.
    #[test]
    #[ignore = "reads this PC's Start menu and pins"]
    fn what_this_pc_has_pinned_and_how_the_dock_would_know_it() {
        // SAFETY: COM for this test thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let catalog = Catalog::read();
        let ids: Vec<String> = catalog.apps.values().map(|(id, _)| id.clone()).filter(|id| id.contains('!')).collect();
        println!("{} apps, {} packaged, {} shortcuts with an app id", catalog.apps.len(), ids.len(), catalog.shortcuts.len());
        let taskband = nightsky_win::dock::taskband();
        for id in nightsky_win::dock::pinned_packages(&taskband, ids.iter().map(String::as_str)) {
            println!("taskbar pins packaged {id} ({:?})", catalog.apps.get(&id.to_lowercase()).map(|a| &a.1));
        }
        let pins = DockPins::load();
        println!("dock.json now: {:?} hidden {:?}", pins.added, pins.hidden);
        println!("would become: {:?}", migrated(&pins.added, &pins.hidden, &ids));
    }

    #[test]
    fn a_packaged_app_is_known_by_its_family_whatever_its_version() {
        let old = r"C:\Program Files\WindowsApps\SpotifyAB.SpotifyMusic_1.250.1010.0_x64__zpdnekdrzrea0\Spotify.exe";
        let new = r"c:\program files\windowsapps\spotifyab.spotifymusic_1.262.580.0_x64__zpdnekdrzrea0\spotify.exe";
        assert_eq!(package_family(old).as_deref(), Some("spotifyab.spotifymusic_zpdnekdrzrea0"));
        assert_eq!(package_family(old), package_family(new));
        assert_eq!(package_family(r"C:\Program Files\Zen Browser\zen.exe"), None);
    }

    #[test]
    fn versioned_pins_become_one_pin_by_app_id_and_others_stay() {
        let ids = vec!["SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".to_string(), "com.tinyspeck.slackdesktop_8yrtsj140pw4g!Slack".to_string()];
        let pin = |v: &str| {
            let path = format!(r"C:\Program Files\WindowsApps\SpotifyAB.SpotifyMusic_{v}_x64__zpdnekdrzrea0\Spotify.exe");
            (path.to_lowercase(), "Spotify".to_string(), path)
        };
        let vlc = ("vlc.exe".to_string(), "VLC".to_string(), "vlc.exe".to_string());
        let (added, hidden) = migrated(&[pin("1.250.1010.0"), vlc.clone(), pin("1.262.580.0")], &[], &ids).unwrap();
        assert_eq!(added, vec![("app:spotifyab.spotifymusic_zpdnekdrzrea0!spotify".to_string(), "Spotify".to_string(), r"shell:AppsFolder\SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".to_string()), vlc.clone()]);
        assert!(hidden.is_empty());
        assert_eq!(migrated(&added, &hidden, &ids), None, "a second look changes nothing");
        assert_eq!(migrated(&[vlc], &[], &ids), None);
    }

    #[test]
    fn a_window_and_a_pin_of_one_packaged_app_share_a_key() {
        let pin = nightsky_win::dock::Pin { name: "Spotify".into(), link: r"shell:AppsFolder\SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into(), target: None, app_id: Some("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into()) };
        assert_eq!(pin_key(&pin), app_key("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"));
        let shortcut = nightsky_win::dock::Pin { name: "Zen".into(), link: r"C:\pins\Zen.lnk".into(), target: Some(r"C:\Program Files\Zen Browser\zen.exe".into()), app_id: Some("F0DC299D809B9700".into()) };
        assert_eq!(pin_key(&shortcut), r"c:\program files\zen browser\zen.exe", "shortcut pins keep their key");
    }

    #[test]
    fn a_dragged_pin_keeps_its_new_place_and_new_pins_follow() {
        let mut pins = DockPins::default();
        let now = ["a".to_string(), "b".to_string(), "c".to_string()];
        pins.moved(&now, "c", 0);
        assert_eq!(pins.order, ["c", "a", "b"]);
        assert!(pins.rank("c", 2) < pins.rank("a", 0));
        assert!(pins.rank("new", 0) > pins.rank("b", 1), "one pinned since goes after");
    }

    #[test]
    fn windows_pins_only_hide_and_your_own_only_come_and_go() {
        let mut pins = DockPins::default();
        pins.unpin("zen", true);
        pins.unpin("zen", true);
        assert_eq!(pins.hidden, ["zen"]);
        pins.pin("zen", "Zen".into(), Some("zen.exe".into()), true);
        assert!(pins.hidden.is_empty() && pins.added.is_empty());
        pins.pin("vlc", "VLC".into(), Some("vlc.exe".into()), false);
        pins.pin("vlc", "VLC".into(), Some("vlc.exe".into()), false);
        assert_eq!(pins.added.len(), 1);
        pins.unpin("vlc", false);
        assert!(pins.hidden.is_empty() && pins.added.is_empty());
    }
}
