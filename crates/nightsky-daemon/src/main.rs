//! Project Night Sky background app (`nightskyd.exe`). One message-loop thread runs the
//! engine and all actions; one device thread owns the dial session; one thread
//! watches the settings file. It waits on events and doesn't poll while idle.

#![windows_subsystem = "windows"]
// Checks measure in tuples and tell a helper everything at once, and start
// apps that outlive them.
#![cfg_attr(test, allow(clippy::type_complexity, clippy::too_many_arguments, clippy::zombie_processes))]

mod app;
mod desk;
mod device;
mod everyday;
mod fullscreen;
mod glass;
mod integrations;
mod island;
mod launch;
mod log;
mod lock;
mod lyrics;
mod media_worker;
mod menu_helper;
mod mod_overlays;
mod mods;
mod now;
mod paths;
mod pointers;
mod script;
mod steps;
mod tray;
mod usage;
mod vibe;
#[cfg(test)]
mod vram;
mod wall;
mod wallpaper;
mod watch;

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject};
use windows::core::{PCWSTR, w};

/// One instance per user session.
const INSTANCE: PCWSTR = w!("Local\\NightSky-background-app");
/// Held by a guard while it puts things back.
const GUARDING: PCWSTR = w!("Local\\NightSky-guard");
/// A guard's work is a moment: this is more than enough to see it done.
const GUARD_LIMIT_MS: u32 = 3000;
/// How long the scheduled task gets to bring Project Night Sky up.
const TASK_START_LIMIT: Duration = Duration::from_secs(5);
/// A mark older than this is from some other run.
const MARK_LIMIT: Duration = Duration::from_secs(60);

/// The tests draw on many threads at once too: before the first of them.
#[cfg(test)]
#[used]
#[unsafe(link_section = ".CRT$XCU")]
static KEEP_OUT: extern "C" fn() = {
    extern "C" fn first() {
        nightsky_win::process::keep_hooks_out();
    }
    first
};

fn main() {
    nightsky_win::process::keep_hooks_out();
    // Design check: `nightskyd --preview <folder>` renders island samples to files.
    let args: Vec<String> = std::env::args().collect();
    if let [_, flag, dir] = args.as_slice() {
        if flag == "--preview" {
            preview(std::path::Path::new(dir));
            return;
        }
        // Waits for Project Night Sky to end, then brings Windows' pointers back.
        if flag == "--guard-pointers" {
            wait_for(dir.parse().unwrap_or(0));
            unless_superseded(nightsky_win::pointers::restore);
            return;
        }
        // Brings back other apps' windows window motion hid for a moment:
        // any past its deadline while Project Night Sky runs, and all when it ends.
        if flag == "--guard-windows" {
            nightsky_win::hide::guard(&paths::hidden_file(), paths::HIDDEN_TABLE, dir.parse().unwrap_or(0));
            return;
        }
        // Design check: what each theme signature costs to draw, as a table.
        if flag == "--cost" {
            cost(std::path::Path::new(dir));
            return;
        }
        // The pictures in Settings' theme browser.
        if flag == "--thumbnails" {
            thumbnails(std::path::Path::new(dir), None);
            return;
        }
    }
    // Project Night Sky is being removed: what it changed for the look in Windows and in
    // other apps goes back.
    if matches!(args.as_slice(), [_, flag] if flag == "--let-go") {
        vibe::windows_mode::let_go();
        vibe::exports::let_go();
        lock::let_go();
        return;
    }
    // Project Night Sky was forced to stop and took its guards with it: what they'd have done.
    if matches!(args.as_slice(), [_, flag] if flag == "--put-back") {
        nightsky_win::pointers::restore();
        nightsky_win::hide::reveal_left(&paths::hidden_file(), paths::HIDDEN_TABLE);
        return;
    }
    // The same pictures in the mode asked for, for a design check.
    if let [_, flag, dir, mode] = args.as_slice() {
        if flag == "--thumbnails" {
            thumbnails(std::path::Path::new(dir), Some(if mode == "light" { nightsky_theme::Mode::Light } else { nightsky_theme::Mode::Dark }));
            return;
        }
    }
    // The dock's guard: waits for Project Night Sky to end, then brings the taskbar back.
    if let [_, flag, pid, autohide] = args.as_slice() {
        if flag == "--guard" {
            guard(pid.parse().unwrap_or(0), autohide == "1");
            return;
        }
    }
    log::init(&paths::log_file());
    log::catch_panics();
    nightsky_win::process::dump_crashes(&paths::log_file().with_file_name("crash.dmp"));
    let Some(instance) = take_instance() else {
        log::info("already running, this start does nothing");
        return;
    };
    let just_moved = std::fs::metadata(paths::left_job_mark()).and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age < MARK_LIMIT));
    let _ = std::fs::remove_file(paths::left_job_mark());
    let in_danger = nightsky_win::process::job().1;
    if should_move(in_danger, just_moved, nightsky_win::task::exists) {
        if move_to_task(instance) {
            return;
        }
        if take_instance().is_none() {
            return;
        }
    } else if in_danger {
        log::warn("in a job that kills Project Night Sky when it closes, with no way out of it");
    }
    // SAFETY: process-wide setting made once at startup, before any window.
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    log::info(format!("Project Night Sky {} starting, {}", env!("CARGO_PKG_VERSION"), origin()));
    while_guarding(|| ());
    // A window an earlier run hid for a moment, and never brought back
    // (it died, and so did its guard), shows again.
    let left = nightsky_win::hide::reveal_left(&paths::hidden_file(), paths::HIDDEN_TABLE);
    if left > 0 {
        log::warn(format!("brought back {left} window(s) an earlier run left hidden"));
    }
    // And those it left on top or see-through.
    nightsky_win::window_tools::restore_all();
    log::began(&paths::running_mark());
    if let Err(e) = app::run() {
        log::error(format!("stopped: {e}"));
    }
    log::ended(&paths::running_mark());
    log::info("Project Night Sky stopped");
}

/// Takes the session's one instance; `None` when another Project Night Sky has it. Kept
/// for the life of the process.
fn take_instance() -> Option<HANDLE> {
    // SAFETY: a named mutex, closed here when it isn't ours.
    unsafe {
        let mutex = CreateMutexW(None, true, INSTANCE).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(mutex);
            return None;
        }
        Some(mutex)
    }
}

/// Whether to start again through the scheduled task: a job that kills on
/// closing would take Project Night Sky down with whatever started it. Once only, in
/// case the task lands in such a job too.
fn should_move(in_danger: bool, just_moved: bool, task_exists: impl FnOnce() -> bool) -> bool {
    in_danger && !just_moved && task_exists()
}

/// Lets go of the instance and has the task start Project Night Sky. True if it came up;
/// if not, this run carries on, inside the job.
fn move_to_task(instance: HANDLE) -> bool {
    log::info("in a job that kills Project Night Sky when it closes, starting again through the task");
    let _ = std::fs::write(paths::left_job_mark(), std::process::id().to_string());
    // SAFETY: our own handle, not used again.
    let _ = unsafe { CloseHandle(instance) };
    let started = nightsky_win::task::start();
    let up = started.is_ok() && came_up();
    if up {
        log::info("the task took over");
    } else {
        let _ = std::fs::remove_file(paths::left_job_mark());
        log::warn(format!("the task didn't take over, carrying on in the job: {}", started.err().unwrap_or_else(|| "it never came up".into())));
    }
    up
}

/// Waits for another Project Night Sky to hold the instance.
fn came_up() -> bool {
    let until = Instant::now() + TASK_START_LIMIT;
    while Instant::now() < until {
        if is_running() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Who started this run, for when it ends by itself.
fn origin() -> String {
    let parent = nightsky_win::process::parent().unwrap_or_else(|| "a process that's gone".into());
    match nightsky_win::process::job() {
        (_, true) => format!("started by {parent}, in a job that kills it on closing"),
        (true, false) => format!("started by {parent}, in a job"),
        _ => format!("started by {parent}"),
    }
}

/// Typing as the dial would drive it: a word with its bar, its letters with
/// one being changed, the layer bar, and digits.
fn typing_samples() -> Vec<(&'static str, Vec<island::Show>)> {
    use nightsky_engine::{Config, Effect, Engine};
    use nightsky_protocol::Control as C;
    struct Dial {
        e: Engine,
        t: u64,
        shown: Option<island::Show>,
    }
    impl Dial {
        fn at(&mut self, gap: u64, control: C, pressed: bool) {
            self.t += gap;
            for fx in self.e.on_input(control, pressed, self.t) {
                if let Effect::Wheel(v) = fx {
                    self.shown = Some(island::Show::Wheel(v));
                }
            }
        }
        fn tap(&mut self, keys: &[C]) {
            for k in keys {
                self.at(300, *k, true);
                self.at(100, *k, false);
            }
        }
        fn take(&mut self) -> Vec<island::Show> {
            self.shown.take().into_iter().collect()
        }
    }
    let mut d = Dial { e: Engine::new(Config::defaults()), t: 0, shown: None };
    // System wheel → Type.
    d.at(100, C::SideLeftLower, true);
    for _ in 0..3 {
        d.at(150, C::KnobRight, true);
    }
    d.at(150, C::SideLeftLower, false);
    // "Can you", then "tom" with its bar.
    d.tap(&[C::TopLeft, C::TopLeft, C::TopRight, C::SideLeftUpper, C::SideRightLower, C::TopRight, C::SideRightLower, C::SideLeftUpper, C::SideRightUpper, C::TopRight, C::TopRight]);
    let words = d.take();
    // Its letters: the caret moved on, the letter before it being changed.
    d.at(700, C::KnobPress, true);
    d.at(300, C::KnobRight, true);
    d.at(700, C::KnobPress, true);
    d.at(300, C::KnobRight, true);
    let letters = d.take();
    // Put in; a double click opens the layer bar.
    d.tap(&[C::SideLeftUpper]);
    d.at(700, C::KnobPress, true);
    d.at(100, C::KnobPress, true);
    let layers = d.take();
    // 123: 5:30.
    d.at(300, C::KnobRight, true);
    d.at(300, C::KnobRight, true);
    d.tap(&[C::SideLeftUpper, C::TopMiddle]);
    d.at(300, C::KnobRight, true);
    d.tap(&[C::SideRightLower, C::TopLeft]);
    d.at(300, C::KnobRight, true);
    d.at(300, C::KnobRight, true);
    d.tap(&[C::SideRightUpper]);
    let digits = d.take();
    vec![("type-words", words), ("type-letters", letters), ("type-layers", layers), ("type-123", digits)]
}

fn wait_for(pid: u32) {
    use windows::Win32::System::Threading::{INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    // SAFETY: waits on a process handle that lasts as long as this one.
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(process, INFINITE);
        }
    }
}

fn guard(pid: u32, autohide: bool) {
    wait_for(pid);
    // Windows window motion hid for a moment come back first, also at
    // sign-out. The windows' own guard does this too; whichever is first.
    nightsky_win::hide::reveal_left(&paths::hidden_file(), paths::HIDDEN_TABLE);
    nightsky_win::window_tools::restore_all();
    // At sign-out Explorer goes too: what's put back now would be lost, and
    // the note of how it was has to stay for the next start.
    if nightsky_win::dock::session_ending() {
        return;
    }
    unless_superseded(|| {
        nightsky_win::dock::put_taskbar_back(autohide);
    });
}

/// Runs `work` while no guard is at work, as a guard. A new run holds the
/// instance and then passes through here, so a guard either sees that run and
/// stands aside, or finishes before the run touches anything.
fn while_guarding(work: impl FnOnce()) {
    // SAFETY: a named mutex, closed here.
    unsafe {
        let Ok(mutex) = CreateMutexW(None, false, GUARDING) else { return work() };
        let held = WaitForSingleObject(mutex, GUARD_LIMIT_MS) == WAIT_OBJECT_0;
        work();
        if held {
            let _ = ReleaseMutex(mutex);
        }
        let _ = CloseHandle(mutex);
    }
}

/// What a guard does once Project Night Sky has stopped, unless a new run has taken over:
/// then it would undo what that run just set, and the run looks after it.
fn unless_superseded(work: impl FnOnce()) {
    while_guarding(|| {
        if !is_running() {
            work();
        }
    });
}

/// Whether a Project Night Sky holds the instance.
fn is_running() -> bool {
    // SAFETY: opens a named mutex and closes it.
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, INSTANCE) } {
        Ok(mutex) => {
            let _ = unsafe { CloseHandle(mutex) };
            true
        }
        Err(_) => false,
    }
}

fn thumbnails(dir: &std::path::Path, asked: Option<nightsky_theme::Mode>) {
    // SAFETY: process-wide setting made before any window, and COM for this thread.
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    let mine = nightsky_theme::store::packs(&paths::themes_dir());
    let ids = nightsky_theme::builtins().iter().chain(&mine).map(|p| p.id.clone()).collect::<Vec<_>>();
    // In the mode the themes are used in: a Light user sees Light cards.
    let mode = asked.unwrap_or_else(|| paths::load_config().map_or(nightsky_theme::Mode::Dark, |config| paths::mode(&config)));
    // A theme with only a light look shows that look, as it does when chosen.
    let themes = ids.iter().map(|id| nightsky_theme::resolve_for(id, &mine, mode).0).collect::<Vec<_>>();
    let config = nightsky_engine::Config::defaults();
    if let Err(e) = island::thumbnails(dir, &themes, island::sample_wheel(&config), island::Show::Status { dial_battery: Some(82), timer_until: None }) {
        eprintln!("thumbnails failed: {e}");
    }
}

fn cost(out: &std::path::Path) {
    // SAFETY: process-wide setting made before any window, and COM for this thread.
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    let config = nightsky_engine::Config::defaults();
    let status = island::Show::Status { dial_battery: Some(82), timer_until: None };
    let notice = island::Show::Notice { icon: "notification".into(), title: "Build finished".into(), text: "Everything passed".into() };
    if let Err(e) = island::cost(out, island::sample_wheel(&config), status, notice) {
        eprintln!("cost failed: {e}");
    }
}

fn preview(dir: &std::path::Path) {
    use nightsky_engine::{Config, Context, Engine, Focus, WheelItem, WheelView};
    use island::{NowPlaying, Show};
    // SAFETY: process-wide setting made before any window.
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    // Start: NIGHTSKY_PREVIEW_START=all (every style, theme and look at 1366 and 2560), a
    // style's id, or names such as start-deck-graphite-dark-1920@125@200, comma-separated;
    // NIGHTSKY_PREVIEW_START_THEMES=graphite,washi keeps to those themes. Only Start, then.
    // Without it, two Start pictures come with the rest.
    let start = std::env::var("NIGHTSKY_PREVIEW_START").ok();
    let start_themes: Vec<String> = std::env::var("NIGHTSKY_PREVIEW_START_THEMES").map(|t| t.split(',').map(|id| id.trim().to_string()).filter(|id| !id.is_empty()).collect()).unwrap_or_default();
    // SAFETY: COM for this thread, for the PNG encoder.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    match island::start_previews(dir, start.as_deref().unwrap_or("start-deck-graphite-dark-1366,start-deck-washi-light-2560@150"), &start_themes) {
        Ok(n) => println!("{n} Start previews"),
        Err(e) => eprintln!("Start previews failed: {e}"),
    }
    if start.is_some() {
        return;
    }
    // NIGHTSKY_PREVIEW_ART=<picture> gives the media samples a cover (to check wide and tall art).
    let art = std::env::var_os("NIGHTSKY_PREVIEW_ART").and_then(|path| std::fs::read(path).ok()).and_then(|bytes| {
        // SAFETY: COM for this thread, which only decodes here.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        nightsky_win::image::decode(&bytes, 192).map(|(pixels, width, height)| std::sync::Arc::new(island::Art { pixels, width, height }))
    });
    let engine = Engine::new(Config::defaults());
    let system = engine.config().wheels["system"]
        .items
        .iter()
        .map(|i| WheelItem { label: i.name(), icon: i.icon.clone().unwrap_or_default(), enabled: true, ..Default::default() })
        .collect::<Vec<_>>();
    let mut video = Engine::new(Config::defaults());
    video.set_focus(&Focus { exe: "mpc-hc64.exe".into(), title: "film".into(), playing: Some(Context::Video), ..Focus::default() });
    let wheel = |index, items: Vec<WheelItem>, title: &str| Show::Wheel(WheelView { title: title.into(), items, index, sticky: false, rotating: false, ..Default::default() });
    let video_items = video.config().contexts[&Context::Video]
        .wheel
        .iter()
        .enumerate()
        .map(|(n, i)| WheelItem { label: i.name(), icon: i.icon.clone().unwrap_or_default(), enabled: n % 3 != 2, ..Default::default() })
        .collect::<Vec<_>>();
    // Rotating rings with what this PC really has: its Steam games and wallpapers.
    // SAFETY: COM for this thread, which loads the pictures here.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let launch = nightsky_engine::LaunchSettings::default();
    let ring = |entries: Vec<nightsky_engine::ListEntry>, index: Option<usize>, title: &str| {
        let mut shows: Vec<Show> = entries
            .iter()
            .filter_map(|e| e.art.clone())
            .take(40)
            .map(|key| {
                let art = nightsky_win::thumbs::load(&key, 176).map(|(pixels, width, height)| std::sync::Arc::new(island::Art { pixels, width, height }));
                Show::Art { key, art, shelf: island::Shelf::Covers }
            })
            .collect();
        let items = entries
            .into_iter()
            .map(|e| WheelItem { label: e.label, icon: e.icon, enabled: true, detail: e.detail, art: e.art, active: e.active })
            .collect::<Vec<_>>();
        shows.push(Show::Wheel(WheelView { title: title.into(), index: index.filter(|i| *i < items.len()), items, sticky: true, rotating: true, ..Default::default() }));
        shows
    };
    let apps = ["E:\\Apps\\Venuta\\app.exe", "C:\\Program Files\\Zen Browser\\zen.exe", "C:\\Windows\\explorer.exe", "shell:AppsFolder\\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", "shell:AppsFolder\\Claude_pzs8sxrjxfjjc!Claude"]
        .iter()
        .zip(["Venuta", "Zen", "File Explorer", "Terminal", "Claude"])
        .map(|(path, name)| nightsky_engine::ListEntry { label: name.into(), detail: String::new(), icon: "apps".into(), art: Some(path.to_string()), active: name == "Zen", target: nightsky_engine::Target::Switch(None) })
        .collect::<Vec<_>>();
    // The Unit wheel at moments of its animation ("@ms"), tapped open with its idle clock running.
    let unit = |end: Option<bool>| {
        let mut v = vec![
            Show::Status { dial_battery: Some(82), timer_until: None },
            Show::Wheel(WheelView { title: "System".into(), items: system.clone(), index: Some(1), sticky: true, closes_in: Some(4800), ..Default::default() }),
        ];
        v.extend(end.map(|chosen| Show::WheelEnd { chosen }));
        v
    };
    // Music and the focus timer at once.
    let activities = {
        let np = NowPlaying { title: "Low Tide".into(), artist: "Harbour Lights".into(), app: "Venuta".into(), playing: true, position: Some(64.0), duration: Some(243.0), art: art.clone() };
        vec![Show::Media(Some(np.clone())), Show::Status { dial_battery: Some(82), timer_until: Some(std::time::Instant::now() + std::time::Duration::from_secs(1490)) }, Show::NowPlaying(np)]
    };
    let samples: Vec<(&str, Vec<Show>)> = vec![
        ("unit@90", unit(None)),
        ("unit@200", unit(None)),
        ("unit@320", unit(None)),
        ("unit@2500", unit(None)),
        ("unit-fire@40", unit(Some(true))),
        ("unit-fire@180", unit(Some(true))),
        ("unit-fire@380", unit(Some(true))),
        ("unit-cancel@160", unit(Some(false))),
        ("volume", vec![Show::Volume { level: Some(0.42), muted: false, label: "Volume".into(), right: true, at_limit: false }]),
        ("volume-own", vec![Show::Volume { level: None, muted: false, label: "Venuta volume".into(), right: true, at_limit: false }]),
        ("did", vec![Show::Did { icon: "rewind".into(), label: "Back 10 s".into() }]),
        ("unavailable", vec![Show::Unavailable { label: "Captions".into(), app: "MPC".into() }]),
        ("scrub", vec![Show::Scrub { right: true, position: Some(754.0), duration: Some(2710.0) }]),
        ("adjust", vec![Show::Adjust { icon: "timer".into(), label: "Focus timer".into(), value: Some("25 min".into()), detail: None }]),
        ("adjust-tabs", vec![Show::Adjust { icon: "next_tab".into(), label: "Tabs".into(), value: None, detail: Some("Rust docs".into()) }]),
        ("wheel-none", vec![wheel(None, system.clone(), "System")]),
        ("wheel-chosen", vec![wheel(Some(1), system.clone(), "System")]),
        ("wheel-video", vec![wheel(Some(0), video_items, "MPC")]),
        ("ring-games", ring(launch::games(&launch), Some(1), "Games")),
        ("ring-cancel", ring(launch::games(&launch), None, "Games")),
        ("ring-apps", ring(apps, Some(1), "Apps")),
        ("ring-layouts", ring(launch::layouts(), Some(1), "Layout")),
        ("confirm", vec![Show::Confirm { icon: "restart".into(), label: "Restart".into(), until: std::time::Instant::now() + std::time::Duration::from_secs(5) }]),
        ("now-playing", vec![Show::NowPlaying(NowPlaying { title: "Low Tide".into(), artist: "Harbour Lights".into(), app: "Venuta".into(), playing: true, position: Some(64.0), duration: Some(243.0), art: art.clone() })]),
        ("activities", activities.clone()),
        ("activities-swapped", activities.clone()),
        ("notice", vec![Show::Notice { icon: "notification".into(), title: "Claude Code · nightsky".into(), text: "done".into() }]),
        ("context", vec![Show::Context { icon: "theater".into(), label: "Video · YouTube".into() }]),
        ("chip", vec![Show::Chip { icon: "bluetooth".into(), label: "WH-1000XM5 · 80%".into(), tone: island::Tone::Good }]),
        ("clipboard", vec![Show::Clipboard { text: "cargo build --release -p nightsky-daemon".into(), image: art.clone() }]),
        ("dots", vec![Show::Privacy { mic: true, camera: true }]),
        ("dots-with-volume", vec![Show::Privacy { mic: true, camera: false }, Show::Volume { level: Some(0.7), muted: false, label: "Volume".into(), right: true, at_limit: false }]),
    ];
    // The dashboard, one sample per pane (the number is how far it was scrolled).
    let facts = vec![
        Show::Media(Some(NowPlaying { title: "Low Tide".into(), artist: "Harbour Lights".into(), app: "Venuta".into(), playing: true, position: Some(64.0), duration: Some(243.0), art: art.clone() })),
        Show::Weather(island::Weather { temp_c: 28, feels_c: 30, text: "Partly cloudy".into(), place: "Lisbon".into(), icon: "cloud".into(), humidity: Some(62), wind_kmh: Some(11), high: Some(31), low: Some(21) }),
        Show::Status { dial_battery: Some(82), timer_until: Some(std::time::Instant::now() + std::time::Duration::from_secs(1490)) },
    ];
    let mut samples = samples;
    let typing = typing_samples();
    // NIGHTSKY_PREVIEW_ISLAND=sumi: the island's states in that theme, some mid-move.
    if let Ok(id) = std::env::var("NIGHTSKY_PREVIEW_ISLAND") {
        let notice = samples.iter().find(|(name, _)| *name == "notice").map(|(_, s)| s.clone()).unwrap_or_default();
        for ms in [60, 100, 160, 220] {
            let name: &'static str = Box::leak(format!("notice@{ms}").into_boxed_str());
            samples.push((name, notice.clone()));
        }
        let keep = ["activities", "activities-swapped", "volume", "did", "chip", "notice", "now-playing", "confirm", "clipboard", "scrub", "adjust", "unavailable", "context", "dashboard-0", "dashboard-1", "dashboard-3", "notice@60", "notice@100", "notice@160", "notice@220"];
        samples.retain(|(name, _)| keep.contains(name));
        for sample in &mut samples {
            sample.0 = Box::leak(format!("theme-{id}.{}", sample.0).into_boxed_str());
        }
    }
    // NIGHTSKY_PREVIEW_THEMES=1: every colour suit, as the System wheel, Games and Type.
    if std::env::var_os("NIGHTSKY_PREVIEW_THEMES").is_some() {
        let games = ring(launch::games(&launch), Some(1), "Games");
        let words = typing.iter().find(|(name, _)| *name == "type-words").map_or_else(Vec::new, |(_, shows)| shows.clone());
        let status = Show::Status { dial_battery: Some(82), timer_until: None };
        samples.clear();
        for id in nightsky_theme::builtins().iter().map(|p| p.id.as_str()) {
            let suit = [("", unit(None)), (".games", games.clone()), (".type", words.clone())];
            for (part, shows) in suit {
                let name: &'static str = Box::leak(format!("theme-{id}{part}").into_boxed_str());
                let mut shows = shows;
                shows.insert(0, status.clone());
                samples.push((name, shows));
            }
        }
    }
    samples.extend(typing);
    // The Sofa sizes, of what's on the island and the wheel.
    let notice = samples.iter().find(|(name, _)| *name == "notice").map_or_else(Vec::new, |(_, shows)| shows.clone());
    let volume = samples.iter().find(|(name, _)| *name == "volume").map_or_else(Vec::new, |(_, shows)| shows.clone());
    for (name, shows) in [("sofa-150.unit", unit(None)), ("sofa-200.unit", unit(None)), ("sofa-150.notice", notice.clone()), ("sofa-200.notice", notice), ("sofa-200.volume", volume)] {
        samples.push((name, shows));
    }
    for name in ["dashboard-0", "dashboard-1", "dashboard-2", "dashboard-3"] {
        samples.push((name, facts.clone()));
    }
    let _ = engine;
    if let Err(e) = island::dial_samples(dir) {
        eprintln!("dial samples failed: {e}");
    }
    if let Err(e) = island::preview(dir, &samples) {
        eprintln!("preview failed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::should_move;

    #[test]
    fn it_leaves_a_killing_job_once_and_only_through_a_task() {
        assert!(should_move(true, false, || true));
        assert!(!should_move(false, false, || panic!("no need to ask")));
        assert!(!should_move(true, true, || panic!("no need to ask")));
        assert!(!should_move(true, false, || false));
    }
}