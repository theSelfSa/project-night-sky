//! What Start's search finds, gathered from what Project Night Sky already reads: the
//! installed apps and the taskbar's pins, Steam and your own games, the files
//! your apps opened lately, a table of actions, the desktops, the open
//! windows, and the pages and rows of Night Sky Settings (from the same list of
//! settings the app itself is made of).
//!
//! Each source becomes [`Entry`] values for `nightsky-search`. An entry's target
//! says how it runs, with a prefix for its kind ("app:", "file:", ...), and
//! [`run_of`] turns a chosen hit back into the existing way of doing it: a
//! launch, an open, an action the dial already has. Nothing here runs
//! anything, so every rule is tested on made-up data.
//!
//! What was run through Start is counted in `start-usage.json`, next to the
//! dial's `usage.json`: only each thing's name and how lately and often it was
//! run. It stays on this PC.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use nightsky_engine::{Action, AudioTarget, ClockOp, ListEntry, Target as RingTarget};
use nightsky_search::commands::{DesktopTo, Media, Power, Task, Volume};
use nightsky_search::{Act, Command, Entry, Hit, Index, Kind, Use, Uses};
use serde_json::{Value, json};

use crate::island::StartRow;

/// The rows shown for what's typed, at most.
pub(super) const ROWS: usize = 8;
/// How many apps' recent files are read, and how many files from each.
pub(super) const RECENT_APPS: usize = 12;
pub(super) const RECENT_EACH: u32 = 6;
/// One press of "volume up" or "down".
const VOLUME_STEP: i8 = 5;

/// What Start's search can run, as each kind writes its target.
pub(super) const APP: &str = "app:";
pub(super) const GAME: &str = "game:";
pub(super) const FILE: &str = "file:";
pub(super) const FOLDER: &str = "folder:";
pub(super) const ACTION: &str = "action:";
pub(super) const DESKTOP: &str = "desktop:";
pub(super) const WINDOW: &str = "window:";
pub(super) const SETTING: &str = "setting:";

/// The settings app's one list of pages and rows.
const SETTINGS: &str = include_str!("../../../../apps/settings/src/settings.json");

/// The sources that are slow to read (the shell, Steam's folders, jump
/// lists), read on a worker and kept for a while.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Slow {
    /// (name, `shell:AppsFolder\<id>`), as `apps::installed` gives them.
    pub apps: Vec<(String, String)>,
    /// The taskbar's pins, in their order: (name, what opens it, its app id).
    pub pins: Vec<(String, String, Option<String>)>,
    /// Games, as the Games ring lists them.
    pub games: Vec<ListEntry>,
    /// Files apps opened lately: (the app's name, the file's name, its path).
    pub recent: Vec<(String, String, String)>,
    /// Files and folders opened through Start before: whether it's a folder,
    /// and its path.
    pub opened: Vec<(bool, String)>,
}

/// The sources that change all the time, read on each open.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Fresh {
    pub windows: Vec<WindowLine>,
    /// Each desktop's name and its apps, and which one you're on.
    pub desktops: Vec<(String, Vec<String>)>,
    pub current: usize,
}

/// An open window, as the switcher lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct WindowLine {
    pub hwnd: isize,
    pub title: String,
    pub app_id: Option<String>,
    pub path: Option<String>,
    /// Its app's name, as the Start menu or the program says it: none until
    /// looked up, or when there's none.
    pub name: Option<String>,
}

/// A row or a page of Night Sky Settings that search finds.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Spot {
    pub page: String,
    /// The setting's own name, which never changes; none for a page.
    pub id: Option<String>,
    pub title: String,
    pub words: String,
    /// "Dock › Hiding": where it is.
    pub place: String,
    /// Only for those with a dial.
    pub dial: bool,
}

impl Spot {
    /// How `nightsky-settings --page` names it: `dock/hiding#dock.hide`.
    pub fn route(&self) -> String {
        match &self.id {
            Some(id) => format!("{}#{id}", self.page),
            None => self.page.clone(),
        }
    }
}

/// The settings app's rows and pages.
pub(super) fn spots() -> Vec<Spot> {
    spots_from(SETTINGS)
}

fn spots_from(text: &str) -> Vec<Spot> {
    let Ok(json) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    let pages = json["pages"].as_array().cloned().unwrap_or_default();
    let page_of = |id: &str| pages.iter().find(|p| p["id"] == id);
    let label = |id: &str| page_of(id).and_then(|p| p["label"].as_str());
    // A page inside another says both: "Dock › Hiding".
    let place = |id: &str| Some(id.split_once('/').and_then(|(up, _)| label(up)).map_or_else(String::new, |up| format!("{up} › ")) + label(id)?);
    let text = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().to_string();
    let mut out = Vec::new();
    for s in json["settings"].as_array().into_iter().flatten() {
        let (Some(id), Some(page), Some(title)) = (s["id"].as_str(), s["page"].as_str(), s["title"].as_str()) else { continue };
        // Some are only drawn on one app's own page, which a link can't name.
        if s["in"].is_string() {
            continue;
        }
        let Some(place) = place(page) else { continue };
        let dial = s["dial"] == true || page_of(page).is_some_and(|p| p["dial"] == true);
        out.push(Spot { page: page.into(), id: Some(id.into()), title: title.into(), words: text(s, "words"), place, dial });
    }
    // The pages too, but for one a row already stands for by the same name.
    for p in &pages {
        let (Some(id), Some(title)) = (p["id"].as_str(), p["label"].as_str()) else { continue };
        if id == "home" || out.iter().any(|s| s.page == id && s.title == title) {
            continue;
        }
        let Some(place) = place(id) else { continue };
        out.push(Spot { page: id.into(), id: None, title: title.into(), words: text(p, "words"), place, dial: p["dial"] == true });
    }
    out
}

/// What Start finds besides apps and files: things Project Night Sky already does,
/// written as the dial's actions are. (title, more words, action, asks first.)
pub(super) const ACTIONS: &[(&str, &str, &str, bool)] = &[
    ("Windows Start menu", "start menu win key", "keys:win", false),
    ("Lock the PC", "lock screen computer", "system:lock", false),
    ("Sleep", "suspend power", "system:sleep", false),
    ("Restart", "reboot power", "system:restart", true),
    ("Shut down", "power off turn off shutdown", "system:shutdown", true),
    ("Sign out", "log off logout", "system:signout", true),
    ("Empty the recycle bin", "trash bin delete", "system:empty_bin", true),
    ("Show the desktop", "minimise minimize all hide windows", "keys:win+d", false),
    ("Take a screenshot", "snip screen capture print", "keys:win+shift+s", false),
    ("Play or pause", "music media song", "media:play_pause", false),
    ("Next track", "skip song music", "media:next", false),
    ("Previous track", "back song music", "media:previous", false),
    ("Mute", "sound silence quiet", "mute:master", false),
    ("Microphone on or off", "mic mute", "mic:toggle", false),
    ("New desktop", "virtual desktop add", "desktop:new", false),
    ("Desktops", "virtual desktops panel task view", "desktop:panel", false),
    ("Stopwatch", "timer count up", "stopwatch", false),
    ("Copy the sign-in code", "otp verification one-time passcode 2fa", "code:copy", false),
    ("Clipboard", "copied paste history copies pictures", "nightsky:clipboard", false),
    ("Shortcuts", "keys keyboard cheat sheet help hotkeys", "nightsky:keys", false),
    ("Keep awake", "caffeine insomnia stay awake no sleep screen on", "awake:toggle", false),
    ("Keep awake for 1 hour", "caffeine insomnia stay awake no sleep", "awake:60", false),
    ("Keep awake for 2 hours", "caffeine insomnia stay awake no sleep", "awake:120", false),
    ("Wallpapers", "background desktop picture picker change choose", "wallpaper:pick", false),
    ("Next wallpaper", "background desktop picture change", "wallpaper:next", false),
    ("Random wallpaper", "background desktop picture shuffle change", "wallpaper:random", false),
    ("Dashboard", "island system load weather", "nightsky:dashboard", false),
    ("Night Sky Files", "file explorer folders manager", "files:open", false),
    ("Night Sky Settings", "options preferences", "nightsky:settings", false),
    ("Hand the dial back", "pause dial release", "nightsky:handback", false),
];

/// The actions table as entries.
pub(super) fn actions() -> Vec<Entry> {
    ACTIONS.iter().map(|(title, words, does, _)| Entry::new(Kind::Action, *title, format!("{ACTION}{does}")).subtitle("Action").words(*words)).collect()
}

/// Whether running this entry asks first.
fn asks_first(target: &str) -> bool {
    target.strip_prefix(ACTION).is_some_and(|does| ACTIONS.iter().any(|a| a.2 == does && a.3))
}

/// A program's file name, lowercase: `code.exe`.
fn file_name(path: &str) -> String {
    Path::new(path).file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// More words an app answers to, from its id: "WindowsTerminal" from
/// `Microsoft.WindowsTerminal_8wekyb3d8bbwe!App`, "code" from `...\Code.exe`.
fn id_words(id: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    for w in id.split(|c: char| !c.is_alphanumeric()) {
        let lower = w.to_lowercase();
        // A GUID's parts and a Store publisher's hash: long, with digits in.
        let code = w.chars().any(|c| c.is_ascii_digit()) && (w.len() >= 8 || w.chars().all(|c| c.is_ascii_hexdigit()));
        if w.len() < 2 || code || ["exe", "app", "microsoft", "windows", "program", "files", "x86"].contains(&lower.as_str()) || words.contains(&lower) {
            continue;
        }
        words.push(lower);
    }
    words.join(" ")
}

/// Installed apps and the taskbar's pins. A pin is the same app as an
/// installed one of its name, and wins: it's yours, so it weighs more.
pub(super) fn apps(slow: &Slow) -> Vec<Entry> {
    let pinned: HashSet<String> = slow.pins.iter().map(|p| p.0.to_lowercase()).collect();
    let pins = slow.pins.iter().map(|(name, open, id)| Entry::new(Kind::App, name, format!("{APP}{open}")).subtitle("Pinned app").words(id.as_deref().map(id_words).unwrap_or_default()).weight(1.0));
    let installed = slow.apps.iter().filter(|(name, _)| !pinned.contains(&name.to_lowercase())).map(|(name, open)| {
        let id = open.strip_prefix("shell:AppsFolder\\").unwrap_or(open);
        Entry::new(Kind::App, name, format!("{APP}{open}")).subtitle("App").words(id_words(id))
    });
    pins.chain(installed).collect()
}

/// Games, as the Games ring has them: Steam's by their address, yours by
/// their program.
pub(super) fn games(slow: &Slow) -> Vec<Entry> {
    slow.games
        .iter()
        .filter_map(|g| {
            let does = match &g.target {
                RingTarget::Action(Action::Run(t)) => format!("run:{t}"),
                RingTarget::Action(Action::Launch(t)) => format!("launch:{t}"),
                _ => return None,
            };
            let from = if g.detail.is_empty() { "Game".to_string() } else { format!("Game · {}", g.detail) };
            Some(Entry::new(Kind::Game, &g.label, format!("{GAME}{does}")).subtitle(from).words("game play"))
        })
        .collect()
}

/// Recent files and folders, each once, under the app that opened it.
pub(super) fn recent(slow: &Slow) -> Vec<Entry> {
    recent_in(slow, &std::env::var("USERPROFILE").unwrap_or_default())
}

/// The first `n` recent files (not folders) for Start's Today, as the
/// search shows them: name, whole path, and where it is and what opened it.
pub(super) fn recent_files(slow: &Slow, n: usize) -> Vec<crate::island::start_parts::FileItem> {
    recent(slow)
        .into_iter()
        .filter(|e| e.kind == Kind::File)
        .take(n)
        .map(|e| crate::island::start_parts::FileItem { path: e.target.strip_prefix(FILE).unwrap_or(&e.target).to_string(), name: e.title, detail: e.subtitle })
        .collect()
}

/// Recent files and folders for someone whose own folder is `home`: none
/// that live in an app's private folders, each once, shown by a short place
/// and the app that opened it ("Downloads · Notepad"). The whole path stays
/// in the target, for whatever shows it in full.
fn recent_in(slow: &Slow, home: &str) -> Vec<Entry> {
    let mut seen = HashSet::new();
    slow.recent
        .iter()
        .filter(|(_, _, path)| !private(path) && seen.insert(path.to_lowercase()))
        .map(|(app, name, path)| {
            let p = Path::new(path);
            let folder = p.parent().map(|f| f.display().to_string()).unwrap_or_default();
            // A jump list's folders have no extension; reading the disk to be
            // sure would stall on a sleeping drive.
            let (kind, prefix) = if p.extension().is_none() { (Kind::Folder, FOLDER) } else { (Kind::File, FILE) };
            let place = place(&folder, home);
            let shown = if place.is_empty() { app.clone() } else { format!("{place} · {app}") };
            Entry::new(kind, name, format!("{prefix}{path}")).subtitle(shown)
        })
        .collect()
}

/// Whether `path` is inside an app's own private folders: AppData (an app's
/// settings, caches and the copies it makes, such as a chat app's
/// attachments under `AppData\Local\Packages`) or a Store app's install
/// folder. Apps put these in their jump lists, but they aren't yours to open.
fn private(path: &str) -> bool {
    let p = format!("{}\\", path.replace('/', "\\").to_lowercase());
    p.contains("\\appdata\\") || p.contains("\\windowsapps\\")
}

/// A folder said shortly: under your own folder, from there ("Downloads",
/// "Documents\Notes"); elsewhere, from its drive ("E:\Notes"). Longer than
/// three names, the first and the last two with an ellipsis between.
pub(super) fn place(folder: &str, home: &str) -> String {
    let folder = folder.trim_end_matches('\\');
    let home = home.trim_end_matches('\\');
    let under = if home.is_empty() { None } else { folder.get(..home.len()).filter(|f| f.eq_ignore_ascii_case(home)).and_then(|_| folder[home.len()..].strip_prefix('\\')) };
    let (lead, rest) = match under {
        Some(rest) => ("", rest),
        None if folder.eq_ignore_ascii_case(home) && !home.is_empty() => return Path::new(home).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        None if folder.starts_with("\\\\") => ("\\\\", &folder[2..]),
        None => ("", folder),
    };
    let parts: Vec<&str> = rest.split('\\').filter(|s| !s.is_empty()).collect();
    let kept = if parts.len() > 3 { vec![parts[0], "…", parts[parts.len() - 2], parts[parts.len() - 1]] } else { parts };
    let shown = format!("{lead}{}", kept.join("\\"));
    // A drive's own top folder: "E:\", not "E:".
    if shown.ends_with(':') { shown + "\\" } else { shown }
}

/// The desktops, counted from 1 as Windows shows them.
pub(super) fn desktops(fresh: &Fresh) -> Vec<Entry> {
    fresh
        .desktops
        .iter()
        .enumerate()
        .map(|(i, (name, apps))| {
            let here = if i == fresh.current { "You're here".to_string() } else { format!("Desktop {}", i + 1) };
            let shown = if apps.is_empty() { here } else { format!("{here} · {}", apps.join(", ")) };
            Entry::new(Kind::Desktop, name, format!("{DESKTOP}{}", i + 1)).subtitle(shown).words(format!("desktop {}", i + 1))
        })
        .collect()
}

/// How an app is known where Start reads it from (a desktop's apps, a
/// window): by its app id (a packaged app, `shell:AppsFolder\<id>` on a
/// desktop), by its program's path, or already by its name.
#[derive(Debug, PartialEq)]
pub(super) enum AppKnown<'a> {
    Id(&'a str),
    Program(&'a str),
    Named(&'a str),
}

pub(super) fn app_known(key: &str) -> AppKnown<'_> {
    if let Some(id) = key.strip_prefix(r"shell:AppsFolder\") {
        AppKnown::Id(id)
    } else if key.contains('\\') || key.contains('/') {
        AppKnown::Program(key)
    } else {
        AppKnown::Named(key)
    }
}

/// A name found for an app, if it's one a reader gets: never empty, never a
/// path or a `shell:` name.
pub(super) fn shown_name(name: Option<String>) -> Option<String> {
    name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty() && !n.to_lowercase().starts_with("shell:") && !n.contains('\\') && !n.contains('/'))
}

/// The open windows, the last used first.
pub(super) fn windows(fresh: &Fresh) -> Vec<Entry> {
    fresh
        .windows
        .iter()
        .filter(|w| !w.title.trim().is_empty())
        .map(|w| {
            let program = w.name.clone().or_else(|| w.path.as_deref().and_then(|p| Path::new(p).file_stem()).map(|s| s.to_string_lossy().to_string())).unwrap_or_default();
            Entry::new(Kind::Window, &w.title, format!("{WINDOW}{}", w.hwnd)).subtitle(if program.is_empty() { "Window".into() } else { format!("Window · {program}") }).words(program.to_lowercase())
        })
        .collect()
}

/// The settings app's pages.
pub(super) fn settings(spots: &[Spot]) -> Vec<Entry> {
    spots.iter().map(|s| Entry::new(Kind::Setting, &s.title, format!("{SETTING}{}", s.route())).subtitle(format!("Night Sky Settings · {}", s.place)).words(format!("{} {}", s.words, s.place.to_lowercase()))).collect()
}

/// Everything, in one list for the index.
pub(super) fn entries(slow: &Slow, fresh: &Fresh, spots: &[Spot], dial: bool) -> Vec<Entry> {
    let mut all = apps(slow);
    all.extend(games(slow));
    all.extend(actions().into_iter().filter(|a| dial || a.target != "action:nightsky:handback"));
    all.extend(desktops(fresh));
    all.extend(windows(fresh));
    all.extend(recent(slow));
    let known: HashSet<String> = all.iter().map(|e| e.target.to_lowercase()).collect();
    all.extend(super::start_files::opened_entries(&slow.opened, &std::env::var("USERPROFILE").unwrap_or_default()).into_iter().filter(|e| !known.contains(&e.target.to_lowercase())));
    all.extend(settings(spots));
    all
}

/// The app targets that have a window open: a running window lifts its app.
pub(super) fn running(entries: &[Entry], windows: &[WindowLine]) -> Vec<String> {
    let ids: HashSet<String> = windows.iter().filter_map(|w| w.app_id.as_ref()).map(|i| i.to_lowercase()).collect();
    let programs: HashSet<String> = windows.iter().filter_map(|w| w.path.as_deref()).map(file_name).filter(|f| !f.is_empty()).collect();
    entries
        .iter()
        .filter(|e| e.kind == Kind::App)
        .filter(|e| {
            let open = e.target.strip_prefix(APP).unwrap_or_default().to_lowercase();
            let id = open.strip_prefix("shell:appsfolder\\").unwrap_or(&open);
            ids.contains(id) || programs.iter().any(|p| id.ends_with(&format!("\\{p}")))
        })
        .map(|e| e.target.clone())
        .collect()
}

/// Which apps' recent files to read: those used most through Start, then
/// those with a window open, then the pins; at most [`RECENT_APPS`], by the
/// app ids their jump lists go by.
pub(super) fn recent_apps(slow_apps: &[(String, String)], pins: &[(String, String, Option<String>)], used: &[String], windows: &[WindowLine]) -> Vec<(String, String)> {
    let name_of = |id: &str| slow_apps.iter().find(|(_, open)| open.strip_prefix("shell:AppsFolder\\").is_some_and(|i| i.eq_ignore_ascii_case(id))).map(|(n, _)| n.clone());
    let from_uses = used.iter().filter_map(|t| t.strip_prefix(APP)?.strip_prefix("shell:AppsFolder\\").map(str::to_string));
    let from_windows = windows.iter().filter_map(|w| w.app_id.clone());
    let from_pins = pins.iter().filter_map(|p| p.2.clone());
    let mut seen = HashSet::new();
    from_uses
        .chain(from_windows)
        .chain(from_pins)
        .filter(|id| seen.insert(id.to_lowercase()))
        .filter_map(|id| Some((name_of(&id)?, id)))
        .take(RECENT_APPS)
        .collect()
}

/// What running a hit does, by the ways Project Night Sky already has.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Run {
    /// Brings its window up, or opens it (`Job::Launch`).
    Launch(String),
    /// Opens a file, a folder or an address (`Job::Open`).
    Open(String),
    /// Opens it as administrator: Windows asks first.
    Admin(String),
    /// Brings this window to the front, as the switcher does.
    Window(isize),
    /// An action the dial already has.
    Action(Action),
    /// Sets the focus timer to this many minutes from now.
    Focus(u16),
    /// Starts the quick timer for this many seconds, with its name if typed.
    Timer { seconds: u32, name: Option<String> },
    /// Sets the volume to this level, 0 to 100.
    Volume(u8),
    /// Plays sound through the output whose name is like this one.
    Output(String),
    /// Goes to the desktop whose name is like this one.
    Desktop(String),
    /// Opens Night Sky Settings at this route (`--page`).
    Setting(String),
    /// Copies this to the clipboard.
    Copy(String),
    /// Searches the web for these words, at the address in `[start]`.
    Web(String),
    /// Needs more before it can run: this is asked on the line.
    Ask(&'static str),
}

/// What a hit runs; `admin` for Ctrl+Shift+Enter, which only apps and files
/// take. `spots` finds a settings page by name.
pub(super) fn run_of(hit: &Hit, admin: bool, spots: &[Spot]) -> Option<Run> {
    match &hit.act {
        Act::Entry(_) => entry_run(&hit.target, admin),
        Act::Command(c) => Some(command_run(c, spots)),
        Act::Answer { value } => Some(Run::Copy(value.clone())),
        Act::Web { query } => Some(Run::Web(query.clone())),
    }
}

fn entry_run(target: &str, admin: bool) -> Option<Run> {
    let action = |does: &str| Action::parse(does).ok().map(Run::Action);
    if let Some(open) = target.strip_prefix(APP) {
        return Some(if admin { Run::Admin(open.into()) } else { Run::Launch(open.into()) });
    }
    if let Some(path) = target.strip_prefix(FILE) {
        return Some(if admin { Run::Admin(path.into()) } else { Run::Open(path.into()) });
    }
    if let Some(path) = target.strip_prefix(FOLDER) {
        return Some(Run::Open(path.into()));
    }
    if let Some(does) = target.strip_prefix(GAME) {
        return action(does);
    }
    if let Some(does) = target.strip_prefix(ACTION) {
        return action(does);
    }
    if let Some(n) = target.strip_prefix(DESKTOP) {
        return action(&format!("desktop:go:{n}"));
    }
    if let Some(hwnd) = target.strip_prefix(WINDOW) {
        return hwnd.parse().ok().map(Run::Window);
    }
    if let Some(route) = target.strip_prefix(SETTING) {
        return Some(Run::Setting(route.into()));
    }
    None
}

/// A typed command, as what Project Night Sky does already.
pub(super) fn command_run(c: &Command, spots: &[Spot]) -> Run {
    let does = |text: &str| Run::Action(Action::parse(text).unwrap_or(Action::None));
    match &c.task {
        Task::Timer { seconds: None, .. } | Task::Focus { minutes: None } => Run::Ask("How long?"),
        // The quick timer keeps the seconds and the name typed.
        Task::Timer { seconds: Some(s), name } => Run::Timer { seconds: *s, name: name.clone() },
        Task::Focus { minutes: Some(m) } => Run::Focus(*m),
        Task::Stopwatch => Run::Action(Action::Clock(ClockOp::Stopwatch)),
        Task::Desktop(DesktopTo::Number(n)) => does(&format!("desktop:go:{n}")),
        Task::Desktop(DesktopTo::Named(name)) => Run::Desktop(name.clone()),
        Task::Desktop(DesktopTo::New) => does("desktop:new"),
        Task::Desktop(DesktopTo::List) => does("desktop:panel"),
        Task::Volume(Volume::Set(n)) => Run::Volume(*n),
        Task::Volume(Volume::Up) => Run::Action(Action::Volume { target: AudioTarget::Master, delta: VOLUME_STEP }),
        Task::Volume(Volume::Down) => Run::Action(Action::Volume { target: AudioTarget::Master, delta: -VOLUME_STEP }),
        Task::Mute => does("mute:master"),
        Task::Output(name) => Run::Output(name.clone()),
        // One key plays and pauses: the players have no other.
        Task::Media(Media::Play | Media::Pause) => does("media:play_pause"),
        Task::Media(Media::Next) => does("media:next"),
        Task::Media(Media::Previous) => does("media:previous"),
        // Project Night Sky changes its theme only through Settings: it opens at Themes.
        Task::Theme { .. } => Run::Setting("themes".into()),
        Task::Settings(None) => does("nightsky:settings"),
        Task::Settings(Some(page)) => Run::Setting(setting_route(page, spots)),
        Task::Power(Power::Lock) => does("system:lock"),
        Task::Power(Power::Sleep) => does("system:sleep"),
        Task::Power(Power::Restart) => does("system:restart"),
        Task::Power(Power::ShutDown) => does("system:shutdown"),
    }
}

/// The settings page most like `name`: a page by its name, else the best row.
fn setting_route(name: &str, spots: &[Spot]) -> String {
    let wanted = nightsky_search::normalise(name);
    if let Some(s) = spots.iter().find(|s| nightsky_search::normalise(s.place.split(" › ").next().unwrap_or_default()) == wanted) {
        return s.page.split('/').next().unwrap_or_default().to_string();
    }
    let index = Index::build(settings(spots));
    index.query(name, 3).into_iter().find(|h| h.kind == Kind::Setting).and_then(|h| h.target.strip_prefix(SETTING).map(str::to_string)).unwrap_or_default()
}

/// Whether choosing a hit asks first: restart, shut down and the like.
pub(super) fn asks(hit: &Hit) -> bool {
    match &hit.act {
        Act::Command(c) => c.confirm,
        Act::Entry(_) => asks_first(&hit.target),
        _ => false,
    }
}

/// Whether a run is worth counting: things that are there again next time.
/// Windows, desktops, typed commands, sums and web searches aren't.
pub(super) fn counted(hit: &Hit) -> bool {
    matches!(hit.act, Act::Entry(_)) && matches!(hit.kind, Kind::App | Kind::Game | Kind::File | Kind::Folder | Kind::Action | Kind::Setting)
}

/// A hit as a row to draw.
pub(super) fn row(hit: &Hit) -> StartRow {
    StartRow { kind: hit.kind, title: hit.title.clone(), subtitle: hit.subtitle.clone(), icon: icon_of(&hit.target) }
}

/// What a row's icon loads from: an app's `shell:` name or shortcut, or a
/// file or folder's path, as the dock's icons load. Other kinds draw a glyph.
fn icon_of(target: &str) -> Option<String> {
    [APP, FILE, FOLDER].iter().find_map(|p| target.strip_prefix(p)).filter(|rest| !rest.is_empty()).map(str::to_string)
}

/// What's shown before anything is typed: your pins, then what you ran most
/// through Start, then recent files, at most [`ROWS`].
pub(super) fn empty_hits(entries: &[Entry], uses: &Uses, now: u64) -> Vec<Hit> {
    let hit = |i: usize| {
        let e = &entries[i];
        Hit { kind: e.kind, title: e.title.clone(), subtitle: e.subtitle.clone(), target: e.target.clone(), quality: None, act: Act::Entry(i) }
    };
    let mut picked: Vec<usize> = entries.iter().enumerate().filter(|(_, e)| e.kind == Kind::App && e.weight >= 1.0).map(|(i, _)| i).collect();
    let mut used: Vec<(usize, f64)> = entries.iter().enumerate().filter(|(i, e)| !picked.contains(i) && e.kind != Kind::Window && e.kind != Kind::Desktop).map(|(i, e)| (i, uses.score(&e.target, now))).filter(|(_, s)| *s > 0.01).collect();
    used.sort_by(|a, b| b.1.total_cmp(&a.1));
    picked.extend(used.into_iter().map(|(i, _)| i));
    picked.truncate(ROWS.saturating_sub(2).max(1));
    let room = ROWS - picked.len();
    let files: Vec<usize> = entries.iter().enumerate().filter(|(i, e)| matches!(e.kind, Kind::File | Kind::Folder) && !picked.contains(i)).map(|(i, _)| i).take(room).collect();
    picked.extend(files);
    picked.into_iter().map(hit).collect()
}

/// Searches `index` for `line`: the rows, best first, with the web line
/// left out when web search is off.
pub(super) fn query(index: &Index, uses: &Uses, line: &str, web: bool, now: u64) -> Vec<Hit> {
    if line.trim().is_empty() {
        return empty_hits(index.entries(), uses, now);
    }
    let mut hits = index.query(line, ROWS + usize::from(!web));
    if !web {
        hits.retain(|h| h.kind != Kind::Web);
    }
    hits.truncate(ROWS);
    hits
}

/// `%LOCALAPPDATA%\Project Night Sky\start-usage.json`.
pub(super) fn usage_file() -> PathBuf {
    crate::paths::log_file().with_file_name("start-usage.json")
}

/// The uses in a file's text: anything else in it is ignored.
pub(super) fn uses_from(text: &str) -> Uses {
    let mut uses = Uses::new();
    if let Ok(json) = serde_json::from_str::<Value>(text) {
        for (target, u) in json["uses"].as_object().into_iter().flatten() {
            if let (Some(score), Some(at)) = (u["score"].as_f64(), u["at"].as_u64()) {
                uses.insert(target.clone(), Use { score, at });
            }
        }
    }
    uses
}

/// The file's text: each thing's name, with how much and when it was last
/// run. Nothing else.
pub(super) fn uses_text(uses: &Uses) -> String {
    let mut list: Vec<(&str, Use)> = uses.iter().collect();
    list.sort_by(|a, b| a.0.cmp(b.0));
    let map: serde_json::Map<String, Value> = list.into_iter().map(|(t, u)| (t.to_string(), json!({ "score": (u.score * 1000.0).round() / 1000.0, "at": u.at }))).collect();
    serde_json::to_string_pretty(&json!({ "uses": map })).unwrap_or_default()
}

pub(super) fn load_uses() -> Uses {
    std::fs::read_to_string(usage_file()).map(|t| uses_from(&t)).unwrap_or_default()
}

/// Written whole, then moved into place, so a crash never leaves half a file.
pub(super) fn save_uses(uses: &Uses) {
    let path = usage_file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let part = path.with_extension("json.part");
    if std::fs::write(&part, uses_text(uses)).is_ok() {
        let _ = std::fs::rename(&part, &path);
    }
}

/// Reads the slow sources (on a worker: it joins COM). `used` is what Start
/// ran most, for which apps' recent files to read.
pub(super) fn gather(launch: &nightsky_engine::LaunchSettings, used: &[String], windows: &[WindowLine]) -> Slow {
    // SAFETY: joins this worker thread to COM, which the shell's lists need.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let apps = nightsky_win::apps::installed();
    let pins: Vec<(String, String, Option<String>)> = nightsky_win::dock::pinned().into_iter().map(|p| (p.name, p.link, p.app_id)).collect();
    let games = crate::launch::games(launch);
    let mut recent = Vec::new();
    for (name, id) in recent_apps(&apps, &pins, used, windows) {
        recent.extend(nightsky_win::apps::recent(&id, RECENT_EACH).into_iter().map(|(file, path)| (name.clone(), file, path)));
    }
    Slow { apps, pins, games, recent, opened: super::start_files::opened(used) }
}

/// The windows you can switch to, as Start lists them.
pub(super) fn open_windows() -> Vec<WindowLine> {
    nightsky_win::focus::switchable().into_iter().map(|w| WindowLine { hwnd: w.hwnd, title: w.title, app_id: w.app_id, path: w.path, name: None }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightsky_engine::{DesktopOp, OverlayOp, SystemOp};

    const NOW: u64 = 1_796_000_000;

    /// A made-up PC: nobody's real apps, files or windows.
    pub(crate) fn sample_slow() -> Slow {
        Slow {
            apps: vec![
                ("Windows Terminal".into(), "shell:AppsFolder\\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".into()),
                ("Visual Studio Code".into(), "shell:AppsFolder\\Microsoft.VisualStudioCode".into()),
                ("Steam".into(), "shell:AppsFolder\\{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\\Steam\\steam.exe".into()),
                ("Notepad".into(), "shell:AppsFolder\\Microsoft.WindowsNotepad_8wekyb3d8bbwe!App".into()),
                ("Zen Browser".into(), "shell:AppsFolder\\{6D809377-6AF0-444B-8957-A3773F02200E}\\Zen Browser\\zen.exe".into()),
            ],
            pins: vec![("Zen Browser".into(), "C:\\Users\\Sample\\Pins\\Zen Browser.lnk".into(), Some("308046B0AF4A39CB".into()))],
            games: vec![ListEntry { label: "Hollow Peaks".into(), detail: "Steam".into(), icon: "game".into(), art: None, active: false, target: RingTarget::Action(Action::Run("steam://rungameid/123".into())) }],
            recent: vec![
                ("Notepad".into(), "terminal-notes.md".into(), "E:\\Notes\\terminal-notes.md".into()),
                ("Notepad".into(), "terminal-notes.md".into(), "E:\\Notes\\terminal-notes.md".into()),
                ("File Explorer".into(), "Projects".into(), "E:\\Projects".into()),
            ],
            opened: Vec::new(),
        }
    }

    pub(crate) fn sample_fresh() -> Fresh {
        Fresh {
            windows: vec![
                WindowLine { hwnd: 0x1234, title: "notes — Notepad".into(), app_id: Some("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App".into()), path: Some("C:\\Program Files\\WindowsApps\\Notepad\\Notepad.exe".into()), name: None },
                WindowLine { hwnd: 0x5678, title: "Store — Steam".into(), app_id: None, path: Some("C:\\Program Files (x86)\\Steam\\steam.exe".into()), name: None },
                WindowLine { hwnd: 0x9abc, title: String::new(), app_id: None, path: None, name: None },
            ],
            desktops: vec![("Work".into(), vec!["Notepad".into()]), ("Play".into(), vec!["Steam".into()])],
            current: 0,
        }
    }

    fn entry<'a>(list: &'a [Entry], title: &str) -> &'a Entry {
        list.iter().find(|e| e.title == title).unwrap_or_else(|| panic!("no {title}"))
    }

    #[test]
    fn apps_come_from_the_installed_list_and_the_pins_once_each() {
        let list = apps(&sample_slow());
        assert_eq!(list.iter().filter(|e| e.title == "Zen Browser").count(), 1, "a pin is the same app as an installed one");
        let zen = entry(&list, "Zen Browser");
        assert_eq!((zen.weight, zen.target.as_str()), (1.0, "app:C:\\Users\\Sample\\Pins\\Zen Browser.lnk"));
        let term = entry(&list, "Windows Terminal");
        assert_eq!(term.target, "app:shell:AppsFolder\\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App");
        assert_eq!(term.words, "windowsterminal", "the id's own words, without the publisher's code");
        assert_eq!(entry(&list, "Steam").words, "steam", "without the folder's GUID");
    }

    /// A desktop knows its apps by what their icons are found by: a packaged
    /// app as a shell: path to its id, others by their program. Start names
    /// them, or leaves them out: never the path.
    #[test]
    fn an_app_is_named_by_its_id_or_program_and_never_shown_as_a_path() {
        assert_eq!(app_known(r"shell:AppsFolder\Sample.Chat_4f2a9c!App"), AppKnown::Id("Sample.Chat_4f2a9c!App"));
        assert_eq!(app_known(r"C:\Program Files\Sample\sample.exe"), AppKnown::Program(r"C:\Program Files\Sample\sample.exe"));
        assert_eq!(app_known("Zen"), AppKnown::Named("Zen"));
        assert_eq!(shown_name(Some("Sample Chat".into())), Some("Sample Chat".into()));
        for raw in [r"shell:AppsFolder\Sample.Chat_4f2a9c!App", "shell:AppsFolder", r"C:\Sample\sample.exe", "  ", ""] {
            assert_eq!(shown_name(Some(raw.into())), None, "{raw:?} isn't shown");
        }
        assert_eq!(shown_name(None), None);
        // A window's app, named, names its row.
        let mut fresh = sample_fresh();
        fresh.windows[0].name = Some("Notes Pro".into());
        assert_eq!(windows(&fresh)[0].subtitle, "Window · Notes Pro");
    }

    #[test]
    fn games_files_desktops_windows_and_settings_become_entries() {
        let (slow, fresh) = (sample_slow(), sample_fresh());
        let g = games(&slow);
        assert_eq!((g[0].kind, g[0].target.as_str(), g[0].subtitle.as_str()), (Kind::Game, "game:run:steam://rungameid/123", "Game · Steam"));
        let r = recent(&slow);
        assert_eq!(r.len(), 2, "a file in two lists is there once");
        // Start's Today has the files, not the folders, each once.
        let files = recent_files(&slow, 4);
        assert_eq!(files.iter().map(|f| (f.name.as_str(), f.path.as_str())).collect::<Vec<_>>(), [("terminal-notes.md", "E:\\Notes\\terminal-notes.md")]);
        assert_eq!(recent_files(&slow, 0), []);
        assert_eq!((r[0].kind, r[0].target.as_str(), r[0].subtitle.as_str()), (Kind::File, "file:E:\\Notes\\terminal-notes.md", "E:\\Notes · Notepad"));
        assert_eq!((r[1].kind, r[1].target.as_str()), (Kind::Folder, "folder:E:\\Projects"));
        let d = desktops(&fresh);
        assert_eq!((d[0].title.as_str(), d[0].target.as_str(), d[0].subtitle.as_str()), ("Work", "desktop:1", "You're here · Notepad"));
        assert_eq!(d[1].subtitle, "Desktop 2 · Steam");
        let w = windows(&fresh);
        assert_eq!(w.len(), 2, "a window with no title isn't listed");
        assert_eq!((w[0].target.as_str(), w[0].subtitle.as_str()), ("window:4660", "Window · Notepad"));
        let s = settings(&spots());
        let pointers = entry(&s, "Mouse pointers");
        assert_eq!((pointers.target.as_str(), pointers.subtitle.as_str()), ("setting:themes#appearance.pointers", "Night Sky Settings · Themes"));
        let hide = entry(&s, "Hide the dock");
        assert_eq!((hide.target.as_str(), hide.subtitle.as_str()), ("setting:dock/hiding#dock.hide", "Night Sky Settings · Dock › Hiding"));
        assert!(actions().iter().all(|a| a.kind == Kind::Action && a.target.starts_with(ACTION)));
        let back = |dial| entries(&slow, &fresh, &spots(), dial).iter().any(|e| e.target == "action:nightsky:handback");
        assert!(back(true) && !back(false), "nothing of a dial for who has none");
        assert_eq!(entries(&slow, &fresh, &spots(), true).len(), apps(&slow).len() + g.len() + actions().len() + d.len() + w.len() + r.len() + s.len());
    }

    #[test]
    fn every_setting_and_page_the_app_has_is_found() {
        let list = spots();
        let json: Value = serde_json::from_str(SETTINGS).unwrap();
        let (rows, pages) = (json["settings"].as_array().unwrap(), json["pages"].as_array().unwrap());
        let shown = rows.iter().filter(|s| !s["in"].is_string()).count();
        assert!(shown >= 300, "{shown}");
        assert_eq!(list.iter().filter(|s| s.id.is_some()).count(), shown, "every row has a page the settings app knows");
        // Each page is there itself, or as the row of its name.
        for p in pages.iter().filter(|p| p["id"] != "home") {
            assert!(list.iter().any(|s| s.page == p["id"].as_str().unwrap() && s.title == p["label"].as_str().unwrap()), "{}", p["id"]);
        }
        assert!(list.iter().all(|s| !s.title.is_empty() && !s.place.is_empty()));
        // A route says which row, so two of one name are told apart.
        let mut routes: Vec<String> = list.iter().map(Spot::route).collect();
        routes.sort();
        routes.dedup();
        assert_eq!(routes.len(), list.len());
        assert!(routes.contains(&"windows/alt-tab#appearance.switcher".to_string()));
        assert!(list.iter().filter(|s| s.page.starts_with("dial")).all(|s| s.dial));
        assert_eq!(spots_from("not json"), Vec::new());
    }

    #[test]
    fn a_rows_icon_loads_the_way_the_docks_icons_do() {
        let term = r"shell:AppsFolder\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App";
        assert_eq!(icon_of(&format!("app:{term}")).as_deref(), Some(term));
        assert_eq!(icon_of(r"app:C:\Users\Sample\Pins\Zen Browser.lnk").as_deref(), Some(r"C:\Users\Sample\Pins\Zen Browser.lnk"));
        assert_eq!(icon_of(r"file:E:\Notes\terminal-notes.md").as_deref(), Some(r"E:\Notes\terminal-notes.md"));
        assert_eq!(icon_of(r"folder:E:\Projects").as_deref(), Some(r"E:\Projects"));
        for glyph in ["game:steam://rungameid/123", "action:lock", "desktop:2", "window:4660", "setting:themes", "app:"] {
            assert_eq!(icon_of(glyph), None, "{glyph}");
        }
    }

    #[test]
    fn a_setting_opens_at_its_own_row() {
        let all = settings(&spots());
        assert_eq!(run_of(&hit_of(entry(&all, "Snap within")), false, &[]), Some(Run::Setting("windows/snapping#motion.snap".into())));
        assert_eq!(run_of(&hit_of(entry(&all, "Picker and transitions")), false, &[]), Some(Run::Setting("wallpaper/picker".into())));
    }

    #[test]
    fn the_actions_table_runs_what_the_dial_already_has() {
        for (title, _, does, _) in ACTIONS {
            assert!(Action::parse(does).is_ok(), "{title}: {does}");
        }
        let hit = |title: &str| {
            let list = actions();
            let e = entry(&list, title).clone();
            Hit { kind: e.kind, title: e.title, subtitle: e.subtitle, target: e.target, quality: None, act: Act::Entry(0) }
        };
        assert_eq!(run_of(&hit("Windows Start menu"), false, &[]), Some(Run::Action(Action::Keys(vec![0x5B]))));
        assert_eq!(run_of(&hit("Lock the PC"), false, &[]), Some(Run::Action(Action::System(SystemOp::Lock))));
        assert_eq!(run_of(&hit("Night Sky Settings"), false, &[]), Some(Run::Action(Action::Overlay(OverlayOp::Settings))));
        assert_eq!(run_of(&hit("Night Sky Files"), false, &[]), Some(Run::Action(Action::Files(None))));
        assert!(asks(&hit("Restart")) && asks(&hit("Shut down")) && asks(&hit("Empty the recycle bin")));
        assert!(!asks(&hit("Lock the PC")) && !asks(&hit("Play or pause")));
    }

    /// A hit for an entry, as the index makes it.
    fn hit_of(e: &Entry) -> Hit {
        Hit { kind: e.kind, title: e.title.clone(), subtitle: e.subtitle.clone(), target: e.target.clone(), quality: None, act: Act::Entry(0) }
    }

    #[test]
    fn each_kind_runs_by_the_way_nightsky_already_has() {
        let all = entries(&sample_slow(), &sample_fresh(), &spots(), true);
        let run = |title: &str, admin: bool| run_of(&hit_of(entry(&all, title)), admin, &[]);
        let term = "shell:AppsFolder\\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App";
        assert_eq!(run("Windows Terminal", false), Some(Run::Launch(term.into())));
        assert_eq!(run("Windows Terminal", true), Some(Run::Admin(term.into())));
        assert_eq!(run("Hollow Peaks", false), Some(Run::Action(Action::Run("steam://rungameid/123".into()))));
        assert_eq!(run("terminal-notes.md", false), Some(Run::Open("E:\\Notes\\terminal-notes.md".into())));
        assert_eq!(run("terminal-notes.md", true), Some(Run::Admin("E:\\Notes\\terminal-notes.md".into())));
        assert_eq!(run("Projects", true), Some(Run::Open("E:\\Projects".into())), "a folder only opens");
        assert_eq!(run("Play", false), Some(Run::Action(Action::Desktop(DesktopOp::Go(1)))));
        assert_eq!(run("notes — Notepad", false), Some(Run::Window(0x1234)));
        assert_eq!(run("Mouse pointers", false), Some(Run::Setting("themes#appearance.pointers".into())));
        // Lines made from the text: an answer copies, the web searches.
        let index = Index::build(all.clone());
        let hits = index.query("2+2", 4);
        assert_eq!(run_of(&hits[0], false, &[]), Some(Run::Copy("4".into())));
        let web = hits.last().unwrap();
        assert_eq!(run_of(web, false, &[]), Some(Run::Web("2+2".into())));
        assert_eq!(entry_run("nothing:at all", false), None);
        assert_eq!(entry_run("window:junk", false), None);
    }

    #[test]
    fn typed_commands_run_as_nightsky_already_does_them() {
        let spots = spots();
        let run = |text: &str| command_run(&nightsky_search::commands::parse(text).unwrap_or_else(|| panic!("{text}")), &spots);
        assert_eq!(run("timer 10 tea"), Run::Timer { seconds: 600, name: Some("tea".into()) }, "the name is kept");
        assert_eq!(run("timer 90s"), Run::Timer { seconds: 90, name: None }, "and the seconds");
        assert_eq!(run("timer"), Run::Ask("How long?"));
        assert_eq!(run("focus 25"), Run::Focus(25));
        assert_eq!(run("stopwatch"), Run::Action(Action::Clock(ClockOp::Stopwatch)));
        assert_eq!(run("desktop 2"), Run::Action(Action::Desktop(DesktopOp::Go(1))));
        assert_eq!(run("desktop play"), Run::Desktop("play".into()));
        assert_eq!(run("desktop new"), Run::Action(Action::Desktop(DesktopOp::New)));
        assert_eq!(run("desktop"), Run::Action(Action::Desktop(DesktopOp::Panel)));
        assert_eq!(run("volume 40"), Run::Volume(40));
        assert_eq!(run("volume up"), Run::Action(Action::Volume { target: AudioTarget::Master, delta: 5 }));
        assert_eq!(run("mute"), Run::Action(Action::Mute(AudioTarget::Master)));
        assert_eq!(run("pause"), Run::Action(Action::Keys(vec![0xB3])));
        assert_eq!(run("next"), Run::Action(Action::Keys(vec![0xB0])));
        assert_eq!(run("lock"), Run::Action(Action::System(SystemOp::Lock)));
        assert_eq!(run("restart"), Run::Action(Action::System(SystemOp::Restart)));
        assert_eq!(run("settings"), Run::Action(Action::Overlay(OverlayOp::Settings)));
        assert_eq!(run("settings sound"), Run::Setting("sound".into()), "a page by its name");
        assert_eq!(run("settings pointers"), Run::Setting("themes#appearance.pointers".into()), "else the row most like it");
        assert_eq!(run("settings dock"), Run::Setting("dock".into()), "the page itself, not one inside it");
        assert_eq!(run("theme graphite dark"), Run::Setting("themes".into()));
        // Restart and shut down ask first.
        let restart = Index::build(Vec::new()).query("restart", 3);
        assert!(asks(&restart[0]));
    }

    #[test]
    fn a_running_window_lifts_its_own_app_and_recent_files_follow_use() {
        let (slow, fresh) = (sample_slow(), sample_fresh());
        let all = entries(&slow, &fresh, &spots(), true);
        let mut running = running(&all, &fresh.windows);
        running.sort();
        assert_eq!(running, ["app:shell:AppsFolder\\Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "app:shell:AppsFolder\\{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\\Steam\\steam.exe"]);
        let used = vec!["app:shell:AppsFolder\\Microsoft.VisualStudioCode".to_string(), "file:E:\\x.txt".into()];
        let apps = recent_apps(&slow.apps, &slow.pins, &used, &fresh.windows);
        assert_eq!(apps, [("Visual Studio Code".to_string(), "Microsoft.VisualStudioCode".to_string()), ("Notepad".into(), "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App".into())]);
        let many: Vec<String> = (0..40).map(|i| format!("app:shell:AppsFolder\\App{i}")).collect();
        let lots: Vec<(String, String)> = (0..40).map(|i| (format!("App {i}"), format!("shell:AppsFolder\\App{i}"))).collect();
        assert_eq!(recent_apps(&lots, &[], &many, &[]).len(), RECENT_APPS);
    }

    /// Apps put their own private copies in their jump lists (a chat app's
    /// attachment under `AppData\Local\Packages`): those aren't shown. The
    /// rest say shortly where they are, and keep the whole path to open.
    #[test]
    fn recent_files_leave_out_apps_private_folders_and_say_a_short_place() {
        let mut slow = sample_slow();
        slow.recent = [
            ("Chat", "statement.xlsx", r"C:\Users\Sample\AppData\Local\Packages\Sample.ChatDesktop_4f2a9c\LocalState\sessions\9B1E\statement.xlsx"),
            ("Mail", "photo.jpg", r"C:\Users\Sample\AppData\Local\Temp\photo.jpg"),
            ("Editor", "config.json", "C:/Users/Sample/AppData/Roaming/Editor/config.json"),
            ("Store app", "readme.txt", r"C:\Program Files\WindowsApps\Sample.App_1.0_x64\readme.txt"),
            ("Reader", "plan.pdf", r"C:\Users\Sample\Downloads\plan.pdf"),
            ("Notepad", "list.txt", r"c:\users\sample\Documents\Lists\list.txt"),
            ("Code", "notes.md", r"E:\Work\notes\notes.md"),
            ("Code", "plan.md", r"E:\Work\projects\sample\docs\plan.md"),
            ("Reader", "deep.pdf", r"C:\Users\Sample\Documents\A\B\C\deep.pdf"),
            ("Notepad", "todo.txt", r"C:\Users\Sample\todo.txt"),
            ("Notepad", "root.txt", r"D:\root.txt"),
            ("Reader", "shared.pdf", r"\\server\share\team\shared.pdf"),
        ]
        .iter()
        .map(|(app, name, path)| (app.to_string(), name.to_string(), path.to_string()))
        .collect();
        let r = recent_in(&slow, r"C:\Users\Sample");
        let shown: Vec<(&str, &str)> = r.iter().map(|e| (e.title.as_str(), e.subtitle.as_str())).collect();
        assert_eq!(
            shown,
            [
                ("plan.pdf", "Downloads · Reader"),
                ("list.txt", r"Documents\Lists · Notepad"),
                ("notes.md", r"E:\Work\notes · Code"),
                ("plan.md", r"E:\…\sample\docs · Code"),
                ("deep.pdf", r"Documents\…\B\C · Reader"),
                ("todo.txt", "Sample · Notepad"),
                ("root.txt", r"D:\ · Notepad"),
                ("shared.pdf", r"\\server\share\team · Reader"),
            ]
        );
        assert_eq!(r[0].target, r"file:C:\Users\Sample\Downloads\plan.pdf", "the whole path stays to open it");
        // With nothing typed, recent files show, and none of the private ones.
        let index = Index::build(r);
        let hits = query(&index, &Uses::new(), "", false, NOW);
        assert!(hits.iter().any(|h| h.title == "plan.pdf") && !hits.iter().any(|h| ["statement.xlsx", "photo.jpg", "config.json", "readme.txt"].contains(&h.title.as_str())));
    }

    #[test]
    fn nothing_typed_shows_your_pins_what_you_use_and_recent_files() {
        let all = entries(&sample_slow(), &sample_fresh(), &spots(), true);
        let mut uses = Uses::new();
        uses.record("app:shell:AppsFolder\\Microsoft.VisualStudioCode", NOW);
        uses.record("window:4660", NOW);
        let index = Index::build(all);
        let hits = query(&index, &uses, "  ", true, NOW);
        let titles: Vec<&str> = hits.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(titles, ["Zen Browser", "Visual Studio Code", "terminal-notes.md", "Projects"]);
        assert!(hits.len() <= ROWS && hits.iter().all(|h| matches!(h.act, Act::Entry(_))));
    }

    #[test]
    fn typing_finds_each_kind_and_the_web_line_only_when_its_on() {
        let index = Index::build(entries(&sample_slow(), &sample_fresh(), &spots(), true));
        let uses = Uses::new();
        let top = |line: &str| query(&index, &uses, line, true, NOW).into_iter().next().map(|h| (h.kind, h.title)).unwrap();
        assert_eq!(top("ter"), (Kind::App, "Windows Terminal".into()));
        assert_eq!(top("hollow"), (Kind::Game, "Hollow Peaks".into()));
        assert_eq!(top("terminal-notes"), (Kind::File, "terminal-notes.md".into()));
        assert_eq!(top("play").0, Kind::Action, "a typed command comes first");
        assert_eq!(top("work"), (Kind::Desktop, "Work".into()));
        assert_eq!(top("store"), (Kind::Window, "Store — Steam".into()));
        assert_eq!(top("mouse pointers"), (Kind::Setting, "Mouse pointers".into()));
        assert_eq!(top("12*3"), (Kind::Answer, "36".into()));
        let on = query(&index, &uses, "zzzq", true, NOW);
        assert_eq!(on.iter().map(|h| h.kind).collect::<Vec<_>>(), [Kind::Web]);
        assert!(query(&index, &uses, "zzzq", false, NOW).is_empty());
        let ter = query(&index, &uses, "ter", false, NOW);
        assert!(ter.len() <= ROWS && ter.iter().all(|h| h.kind != Kind::Web));
    }

    #[test]
    fn only_lasting_things_are_counted() {
        let all = entries(&sample_slow(), &sample_fresh(), &spots(), true);
        let counts = |title: &str| counted(&hit_of(entry(&all, title)));
        assert!(counts("Windows Terminal") && counts("Hollow Peaks") && counts("terminal-notes.md") && counts("Lock the PC") && counts("Mouse pointers"));
        assert!(!counts("notes — Notepad") && !counts("Work"));
        let lines = Index::build(Vec::new()).query("2+2", 3);
        assert!(lines.iter().all(|h| !counted(h)), "answers and web searches aren't");
    }

    #[test]
    fn the_use_file_holds_names_and_times_and_nothing_else() {
        let mut uses = Uses::new();
        uses.record("app:shell:AppsFolder\\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", NOW);
        uses.record("app:shell:AppsFolder\\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", NOW + 60);
        uses.record("file:E:\\Notes\\terminal-notes.md", NOW);
        let text = uses_text(&uses);
        let json: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json.as_object().unwrap().keys().collect::<Vec<_>>(), ["uses"]);
        for (_, u) in json["uses"].as_object().unwrap() {
            let mut keys: Vec<&String> = u.as_object().unwrap().keys().collect();
            keys.sort();
            assert_eq!(keys, ["at", "score"]);
        }
        let back = uses_from(&text);
        assert_eq!(back.len(), 2);
        let t = "app:shell:AppsFolder\\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App";
        assert!((back.score(t, NOW + 60) - uses.score(t, NOW + 60)).abs() < 0.01);
        // Anything else in the file is left behind; a broken file is no uses.
        let read = uses_from(r#"{"uses":{"a":{"score":1,"at":5,"typed":"secret"},"b":"x"},"other":1}"#);
        assert_eq!(read.len(), 1);
        assert!(!uses_text(&read).contains("secret") && !uses_text(&read).contains("other"));
        assert!(uses_from("{").is_empty());
    }

    /// Start's speed budget: the line and the top hit readable within 300 ms
    /// of an open. The first frame never waits for the index (it's built on a
    /// worker), so the part that counts is building it and answering the
    /// first keys. 3,000 entries, a large PC's worth, built and queried.
    #[test]
    fn results_are_ready_well_within_300_ms() {
        let mut slow = sample_slow();
        for i in 0..2400 {
            slow.apps.push((format!("Sample app {i} tool"), format!("shell:AppsFolder\\Sample.App{i}")));
        }
        for i in 0..400 {
            slow.recent.push(("Notepad".into(), format!("notes {i}.txt"), format!("E:\\Notes\\{i}\\notes {i}.txt")));
        }
        let (fresh, spots) = (sample_fresh(), spots());
        let begun = std::time::Instant::now();
        let all = entries(&slow, &fresh, &spots, true);
        assert!(all.len() >= 2900, "{}", all.len());
        let running = running(&all, &fresh.windows);
        let mut index = Index::build(all);
        index.set_running(running.iter().map(String::as_str));
        index.set_uses(&Uses::new(), NOW);
        let built = begun.elapsed();
        let uses = Uses::new();
        let mut rows = Vec::new();
        for line in ["t", "te", "ter", "term", "termi"] {
            rows = query(&index, &uses, line, true, NOW).iter().map(row).collect();
        }
        let took = begun.elapsed();
        assert_eq!(rows[0].title, "Windows Terminal");
        // Debug builds are several times slower; the budget holds in both.
        assert!(took.as_millis() < 300, "built in {built:?}, five keys answered by {took:?}");
        eprintln!("start search: {} entries built in {built:?}, five keys answered by {took:?}", index.len());
    }
}
