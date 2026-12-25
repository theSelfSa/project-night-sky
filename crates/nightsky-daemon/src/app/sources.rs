//! Where live activities come from on their own, without anything set up:
//! calls (any app on the microphone), downloads in the browser, File Explorer's
//! copies, recording in OBS, Steam downloads, a Windows update waiting for a
//! restart, and the next meeting on your calendar. Programs, hooks and scripts
//! add theirs over the channel (see activities.rs).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightsky_engine::Action;
use nightsky_ipc::Value;
use windows::Win32::UI::WindowsAndMessaging::SetTimer;

use super::activities::{Activity, Button, Does, Kind};
use super::calendar::{Meeting, meetings};
use super::looks::{Every, Game, Looks, Wants};
use super::{App, TIMER_SOURCES, WM_APP_LOOKS, WM_APP_MEETINGS, WM_APP_OBS, WM_APP_RINGS};
use crate::integrations::ObsWatch;
use crate::island::{Clock, Phase};

impl Sources {
    /// The meetings read from the calendar link, as last read.
    pub(super) fn meetings(&self) -> Vec<Meeting> {
        self.meetings.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// What the sources keep between looks.
#[derive(Default)]
pub(super) struct Sources {
    /// What's looked for on a thread of its own (looks.rs).
    looks: Option<Looks>,
    /// When Windows Update, the battery and the calendar were last read.
    update: Every,
    battery: Every,
    calendar: Every,
    /// Meetings read from the calendar link, and whether a read is under way.
    meetings: Arc<Mutex<Vec<Meeting>>>,
    reading: Arc<std::sync::atomic::AtomicBool>,
    /// OBS's watcher.
    obs: Option<ObsWatch>,
    /// The connections' settings as they are now, for the watcher.
    settings: Option<Arc<Mutex<nightsky_engine::Integrations>>>,
    /// Bytes a download had last time, and when: for its speed.
    downloads: Vec<(String, u64, Instant)>,
    /// The speed each download last showed, in bytes a second.
    speeds: Vec<(String, f64)>,
    /// Incoming calls' notifications: the watch, the calls it last found, and
    /// whether it may read notifications now.
    rings: Option<nightsky_win::calls::Watch>,
    ringing: Arc<Mutex<Vec<nightsky_win::calls::Ring>>>,
    rings_wanted: Arc<std::sync::atomic::AtomicBool>,
}

/// An incoming call: it needs you, with Open.
fn ring_activity(r: &nightsky_win::calls::Ring) -> Activity {
    let app = if r.app.trim().is_empty() { app_name(&r.app_id) } else { r.app.clone() };
    let mut a = Activity::new(format!("ring:{}", r.id), Kind::Call, format!("Incoming call · {app}"));
    a.icon = "phone".into();
    a.phase = Phase::NeedsYou;
    a.value = "Ringing".into();
    a.detail = r.lines.join(" · ");
    a.app = Some(r.app_id.clone());
    // It goes when its notification does; this is only in case that's never heard.
    a.stale = Duration::from_secs(600);
    a.buttons = vec![Button::new("Open", "window", Does::Open(format!(r"shell:AppsFolder\{}", r.app_id))), Button::new("Put away", "close", Does::Hide)];
    a
}

/// How long a game has been played, as it ends.
fn played(secs: u64) -> String {
    match secs {
        0..60 => "Played under a minute".into(),
        s if s < 3600 => format!("Played {} min", s / 60),
        s => format!("Played {}h {}m", s / 3600, s / 60 % 60),
    }
}

/// How often what's read here is looked at, sooner when a meeting is due.
const LOOK: Duration = Duration::from_secs(30);
/// Between looks at Windows Update, and between reads of the calendar.
const UPDATE: Duration = Duration::from_secs(60);
const CALENDAR: Duration = Duration::from_secs(300);
/// A meeting shows this long before it starts, and this long after.
const BEFORE: i64 = 15 * 60;
const AFTER: i64 = 10 * 60;

/// Apps whose microphone use is a call, by the name `app_name` gives them
/// (programs and Store apps alike).
const CALL_APPS: [&str; 12] = ["Discord", "Teams", "Zoom", "Slack", "Skype", "WhatsApp", "Zen", "Chrome", "Edge", "Firefox", "Brave", "Signal"];

/// A moment in seconds since 1970 as an instant, for a clock.
fn instant_at(unix: i64) -> Instant {
    let gap = unix - crate::now::unix() as i64;
    if gap >= 0 { Instant::now() + Duration::from_secs(gap as u64) } else { Instant::now().checked_sub(Duration::from_secs((-gap) as u64)).unwrap_or_else(Instant::now) }
}

/// A name for an app from its program's file name or its Store package.
fn app_name(program: &str) -> String {
    let base = program.split('_').next().unwrap_or(program);
    let base = base.rsplit('.').find(|p| !p.eq_ignore_ascii_case("exe")).unwrap_or(base);
    let lower = base.to_ascii_lowercase();
    // Store apps' packages say more than the name ("WhatsAppDesktop").
    if lower.contains("whatsapp") {
        return "WhatsApp".into();
    }
    if lower.contains("teams") {
        return "Teams".into();
    }
    match lower.as_str() {
        "zen" => "Zen".into(),
        "chrome" => "Chrome".into(),
        "msedge" => "Edge".into(),
        "zoom" => "Zoom".into(),
        other => {
            let mut c = other.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

fn bytes(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / (1u64 << 30) as f64),
        n if n >= 1 << 20 => format!("{:.0} MB", n as f64 / (1u64 << 20) as f64),
        n => format!("{:.0} KB", n as f64 / 1024.0),
    }
}

fn left(secs: f64) -> String {
    match secs as u64 {
        0..=59 => "under a minute left".into(),
        s if s < 3600 => format!("{} min left", s.div_ceil(60)),
        s => format!("{}h {}m left", s / 3600, s / 60 % 60),
    }
}

/// The next moment something changes for a meeting: its countdown begins, it
/// starts, or it goes.
fn next_turn(list: &[Meeting], now: i64) -> Option<i64> {
    list.iter().flat_map(|m| [m.start - BEFORE, m.start, (m.start + AFTER).min(m.end) + 1]).filter(|t| *t > now).min()
}

/// The meetings that show now: from a while before each starts to a while after.
fn on_now(list: &[Meeting], now: i64) -> Vec<&Meeting> {
    list.iter().filter(|m| m.start - BEFORE <= now && now <= (m.start + AFTER).min(m.end)).collect()
}

/// Where a clock started, by its program: the one already shown stays, as one
/// made again from whole seconds would wobble with every look.
fn steady(was: Option<Clock>, started: Option<Instant>) -> Clock {
    match (was, started) {
        (Some(Clock::Since(was)), Some(at)) if was.max(at) - was.min(at) > Duration::from_secs(2) => Clock::Since(at),
        (Some(was), _) => was,
        (None, at) => Clock::Since(at.unwrap_or_else(Instant::now)),
    }
}

/// A meeting's live activity, known by when it starts and what it's called.
pub(super) fn meeting_id(start: i64, title: &str) -> String {
    format!("meeting:{start}:{title}")
}

impl App {
    /// Starts looking: the thread for what has to be looked for, the timer
    /// for what's read here, and OBS's watcher.
    pub(super) fn start_sources(&mut self) {
        self.sources.looks = Looks::start(self.looks_wanted(), self.hwnd.0 as isize, WM_APP_LOOKS);
        self.sources_afresh();
        let settings = Arc::new(Mutex::new(self.engine.integrations().clone()));
        self.sources.settings = Some(settings.clone());
        let hwnd = self.hwnd.0 as isize;
        self.sources.obs = Some(crate::integrations::watch_obs(settings, self.obs_wanted(), move || {
            // SAFETY: posts to our own window.
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(windows::Win32::Foundation::HWND(hwnd as *mut _)), WM_APP_OBS, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0)) };
        }));
        // Incoming calls, from their notifications: a look whenever Windows'
        // store of them changes, and only while this is wanted.
        let (found, wanted, hwnd) = (self.sources.ringing.clone(), self.sources.rings_wanted.clone(), self.hwnd.0 as isize);
        self.sources.rings = nightsky_win::calls::Watch::start(
            move || wanted.load(std::sync::atomic::Ordering::Acquire),
            move |now| {
                *found.lock().unwrap_or_else(|p| p.into_inner()) = now;
                // SAFETY: posts to our own window.
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(windows::Win32::Foundation::HWND(hwnd as *mut _)), WM_APP_RINGS, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0)) };
            },
            self.codes.ear(self.hwnd.0 as isize),
        );
        self.rings_setting_changed();
    }

    /// Whether incoming calls are looked for: live activities and calls on,
    /// and notifications yours to let Project Night Sky read.
    pub(super) fn rings_setting_changed(&mut self) {
        self.codes_setting_changed();
        let island = &self.engine.config().island;
        let wanted = island.activities && island.activity_calls && island.notifications;
        self.sources.rings_wanted.store(wanted, std::sync::atomic::Ordering::Release);
        if let Some(watch) = &self.sources.rings {
            watch.look();
        }
    }

    /// Calls ringing now, as the watch found them: each one needs you; one
    /// that's stopped ringing (answered, declined, missed) goes.
    pub(super) fn on_rings(&mut self) {
        let now = self.sources.ringing.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let ids: Vec<String> = now.iter().map(|r| format!("ring:{}", r.id)).collect();
        for old in self.activities_from("ring:") {
            if !ids.contains(&old) {
                self.activity_gone(&old);
            }
        }
        for r in &now {
            // Brought up to date only when it changes, so the sound plays once.
            if self.activity_like(&format!("ring:{}", r.id)).is_none_or(|a| a.detail != r.lines.join(" · ")) {
                self.activity(ring_activity(r));
            }
        }
        if !now.is_empty() {
            crate::log::info(format!("calls: {} ringing", now.len()));
        }
    }

    /// The next look is a first one, and soon: everything, the calendar read too.
    pub(super) fn sources_afresh(&mut self) {
        (self.sources.update, self.sources.battery, self.sources.calendar) = Default::default();
        // SAFETY: a timer on our own window.
        unsafe { SetTimer(Some(self.hwnd), TIMER_SOURCES, 100, None) };
        if let Some(looks) = &self.sources.looks {
            looks.hurry();
        }
    }

    /// Back from sleep: a meeting whose time came meanwhile shows at once, and
    /// what's looked for is looked for now. The calendar itself is read with
    /// the next look: the network is seldom back yet, and a read that fails
    /// isn't tried again for five minutes.
    pub(super) fn sources_woke(&mut self) {
        self.look_at_meetings();
        if let Some(looks) = &self.sources.looks {
            looks.hurry();
        }
    }

    /// What's looked for, by the settings. A source switched off isn't
    /// looked at; pop-outs change what the wheels offer whatever's shown.
    fn looks_wanted(&self) -> Wants {
        let config = self.engine.config();
        let island = &config.island;
        Wants {
            browsers: config.settings.browsers.clone(),
            calls: island.activities && island.activity_calls,
            copies: island.activities && island.activity_copies,
            steam: island.activities && island.activity_steam,
            games: island.activities && island.game_time,
            yours: config.launch.games.iter().map(|g| g.path.clone()).collect(),
        }
    }

    /// Windows opened, closed or filled the screen in a way only the shell says.
    pub(super) fn sources_stirred(&self) {
        if let Some(looks) = &self.sources.looks {
            looks.stirred();
        }
    }

    /// The microphone or camera's users changed: they're read at once.
    pub(super) fn on_calls(&mut self) {
        if let Some(looks) = &self.sources.looks {
            looks.calls_changed();
        }
    }

    /// The looks found something new, or what's going on still is.
    pub(super) fn on_looks(&mut self) {
        let Some(found) = self.sources.looks.as_ref().map(Looks::found) else { return };
        self.pop_outs_now(found.pop_outs);
        if !self.engine.config().island.activities {
            return;
        }
        self.show_copies(found.copies);
        self.show_calls(&found.mics, &found.cameras);
        self.show_steam(found.steam);
        self.show_games(found.games);
    }

    /// Whether anything shows what OBS is doing.
    fn obs_wanted(&self) -> bool {
        let island = &self.engine.config().island;
        island.activities && island.activity_recording
    }

    /// The settings changed: the watcher uses the new ones next time it
    /// connects, and looks for OBS only while recording is shown.
    pub(super) fn sources_reloaded(&mut self) {
        if let Some(looks) = &self.sources.looks {
            looks.want(self.looks_wanted());
        }
        if let Some(obs) = &self.sources.obs {
            obs.want(self.obs_wanted());
        }
        if let Some(s) = &self.sources.settings {
            *s.lock().unwrap_or_else(|p| p.into_inner()) = self.engine.integrations().clone();
        }
    }

    /// Every half a minute, and as a meeting's time comes: what's cheap to
    /// read here. Windows Update every minute; the calendar every five.
    pub(super) fn sources_tick(&mut self) {
        let now = Instant::now();
        let island = &self.engine.config().island;
        // Widgets that show meetings read the calendar too.
        let desk_calendar = self.desk.needs(nightsky_widgets::kinds::Need::Meetings);
        let (on, update, calendar) = (island.activities, island.activities && island.activity_updates, island.activities && island.activity_calendar);
        if on && self.sources.battery.due(now, LOOK) {
            self.battery_look();
        }
        if update && self.sources.update.due(now, UPDATE) {
            self.look_at_update();
        }
        if (calendar || desk_calendar) && self.sources.calendar.due(now, CALENDAR) {
            self.read_calendar();
        }
        self.look_at_meetings();
    }

    /// Any app on the microphone is in a call (or listening): one activity each,
    /// with how long, the camera if it's on too, and the mic's mute.
    fn show_calls(&mut self, mics: &[String], cams: &[String]) {
        let ids: Vec<String> = mics.iter().map(|p| format!("call:{}", p.to_lowercase())).collect();
        for old in self.activities_from("call:") {
            if !ids.contains(&old) {
                self.activity_ends(&old, false, Some("Call ended".into()));
            }
        }
        for (program, id) in mics.iter().zip(ids) {
            let name = app_name(program);
            let call = CALL_APPS.contains(&name.as_str());
            let title = if call { format!("In a call · {name}") } else { format!("Microphone · {name}") };
            let camera = cams.iter().any(|c| c.eq_ignore_ascii_case(program));
            let old = self.activity_like(&id).filter(|a| !matches!(a.phase, Phase::Done | Phase::Failed));
            let mut a = Activity::new(id, Kind::Call, title);
            a.icon = if camera { "camera".into() } else { "mic".into() };
            a.detail = if camera { "Camera and microphone on".into() } else { "Microphone on".into() };
            // Its clock keeps where it started.
            a.clock = Some(old.as_ref().and_then(|o| o.clock).unwrap_or(Clock::Since(Instant::now())));
            a.prominent = call;
            a.stale = Duration::from_secs(30);
            match old {
                // Found once: its app and its window stay as they were.
                Some(old) => {
                    a.app = old.app;
                    a.art = old.art;
                    a.buttons = old.buttons;
                }
                None => {
                    // A Store app is named by its package: its window gives its full id.
                    let packaged = !program.to_ascii_lowercase().ends_with(".exe");
                    let found = if packaged { nightsky_win::focus::package_window(program) } else { None };
                    a.app = Some(found.as_ref().map_or_else(|| program.clone(), |(_, id)| id.clone()));
                    let open = match found {
                        Some((hwnd, _)) => Does::Window(hwnd),
                        None => Does::Show(program.clone()),
                    };
                    a.buttons = vec![Button::new("Mute mic", "mic_off", Does::Run(Action::MicToggle)), Button::new("Open", "window", open), Button::new("Put away", "close", Does::Hide)];
                }
            }
            self.activity(a);
        }
    }

    /// Downloads the browser has going: name, how far, how fast, how long left;
    /// one that ended says so, with Open and Show in folder.
    pub(super) fn on_downloads(&mut self, message: &Value) {
        let browser = message.get("browser").and_then(Value::as_str).unwrap_or_default().to_string();
        // Each browser's downloads apart: two count from 1 alike.
        let prefix = format!("dl:{}:", browser.to_lowercase());
        // Its buttons go back to that browser's bridge only.
        let tell = format!("browser@{browser}");
        if let Some(done) = message.get("download_done") {
            let id = format!("{prefix}{}", done.get("id").map(Value::to_string).unwrap_or_default());
            let ok = done.get("ok").and_then(Value::as_bool).unwrap_or(true);
            // Cancelled by you: gone, not failed.
            if done.get("canceled").and_then(Value::as_bool) == Some(true) {
                self.activity_gone(&id);
                return;
            }
            let path = done.get("path").and_then(Value::as_str).unwrap_or_default().to_string();
            if let Some(mut a) = self.activity_like(&id) {
                if ok && !path.is_empty() {
                    a.buttons = vec![Button::new("Open", "open_file", Does::Open(path.clone())), Button::new("Show in folder", "folder", Does::Open(format!("/select,{path}")))];
                    a.detail = "Downloaded".into();
                }
                self.activity(a);
            }
            self.activity_ends(&id, !ok, Some(if ok { "Downloaded".into() } else { "Download stopped".into() }));
            return;
        }
        let Some(list) = message.get("downloads").and_then(Value::as_array) else { return };
        let mut seen = Vec::new();
        for d in list {
            let n = d.get("id").map(Value::to_string).unwrap_or_default();
            let id = format!("{prefix}{n}");
            seen.push(id.clone());
            // A report sent before its end arrived doesn't bring an ended one back.
            if self.activity_like(&id).is_some_and(|a| matches!(a.phase, Phase::Done | Phase::Failed)) {
                continue;
            }
            let name = d.get("name").and_then(Value::as_str).unwrap_or("Download").to_string();
            let (got, total) = (d.get("received").and_then(Value::as_u64).unwrap_or(0), d.get("total").and_then(Value::as_u64).unwrap_or(0));
            let paused = d.get("paused").and_then(Value::as_bool).unwrap_or(false);
            // Its speed, from the last reading.
            let now = Instant::now();
            // Over at least a second and a half, so reports close together don't jolt it.
            let last = self.sources.downloads.iter().find(|(k, ..)| *k == id).cloned();
            let speed = last.as_ref().filter(|(_, _, at)| now.duration_since(*at).as_secs_f64() >= 1.5).map(|(_, before, at)| got.saturating_sub(*before) as f64 / now.duration_since(*at).as_secs_f64());
            if last.is_none() || speed.is_some() {
                self.sources.downloads.retain(|(k, ..)| *k != id);
                self.sources.downloads.push((id.clone(), got, now));
            }
            // Between readings it keeps the speed it said.
            let speed = speed.or_else(|| self.sources.speeds.iter().find(|(k, _)| *k == id).map(|(_, s)| *s));
            if let Some(s) = speed {
                self.sources.speeds.retain(|(k, _)| *k != id);
                self.sources.speeds.push((id.clone(), s));
            }
            let mut a = Activity::new(id.clone(), Kind::Progress, name);
            a.icon = "download".into();
            a.app = (!browser.is_empty()).then(|| browser.clone());
            a.progress = (total > 0).then_some(got as f32 / total as f32);
            let mut detail = if total > 0 { format!("{} of {}", bytes(got), bytes(total)) } else { bytes(got) };
            if let Some(s) = speed.filter(|s| *s > 0.0 && !paused) {
                detail.push_str(&format!(" · {}/s", bytes(s as u64)));
            }
            if let Some(secs) = d.get("left").and_then(Value::as_f64).filter(|_| !paused) {
                detail.push_str(&format!(" · {}", left(secs)));
            }
            a.detail = detail;
            a.phase = if paused { Phase::Paused } else { Phase::Running };
            let toggle = if paused { Button::new("Resume", "play", Does::Tell(tell.clone(), format!("resume:{n}"))) } else { Button::new("Pause", "pause", Does::Tell(tell.clone(), format!("pause:{n}"))) };
            a.buttons = vec![toggle, Button::new("Cancel", "close", Does::Tell(tell.clone(), format!("cancel:{n}"))), Button::new("Put away", "close", Does::Hide)];
            a.stale = Duration::from_secs(20);
            self.activity(a);
        }
        // One that's gone from the list without a word ended somewhere else.
        for old in self.activities_from(&prefix) {
            if !seen.contains(&old) && self.activity_running(&old) {
                self.activity_gone(&old);
            }
        }
        self.sources.downloads.retain(|(k, ..)| !k.starts_with(&prefix) || seen.contains(k));
        self.sources.speeds.retain(|(k, _)| !k.starts_with(&prefix) || seen.contains(k));
    }

    /// File Explorer's copy windows, by their titles ("45% complete").
    fn show_copies(&mut self, copies: Vec<(isize, String)>) {
        let ids: Vec<String> = copies.iter().map(|(h, _)| format!("copy:{h}")).collect();
        for old in self.activities_from("copy:") {
            if !ids.contains(&old) && self.activity_running(&old) {
                self.activity_ends(&old, false, Some("Copied".into()));
            }
        }
        for ((hwnd, title), id) in copies.into_iter().zip(ids) {
            let mut a = Activity::new(id, Kind::Progress, "Copying files");
            a.icon = "copy".into();
            a.app = Some("explorer.exe".into());
            a.progress = nightsky_win::window::copy_share(&title);
            a.detail = title;
            a.buttons = vec![Button::new("Show", "window", Does::Window(hwnd)), Button::new("Put away", "close", Does::Hide)];
            a.stale = Duration::from_secs(10);
            self.activity(a);
        }
    }

    /// Steam games downloading or updating.
    fn show_steam(&mut self, list: Vec<(String, String, u64, u64, bool)>) {
        let ids: Vec<String> = list.iter().map(|(id, ..)| format!("steam:{id}")).collect();
        for old in self.activities_from("steam:") {
            if !ids.contains(&old) && self.activity_running(&old) {
                self.activity_ends(&old, false, Some("Ready to play".into()));
            }
        }
        for ((_, name, done, all, paused), id) in list.into_iter().zip(ids) {
            let mut a = Activity::new(id, Kind::Progress, name);
            a.icon = "game".into();
            a.app = Some("steam.exe".into());
            a.progress = Some(done as f32 / all.max(1) as f32);
            a.phase = if paused { Phase::Paused } else { Phase::Running };
            a.detail = format!("Steam · {} of {}", bytes(done), bytes(all));
            a.buttons = vec![Button::new("Downloads", "download", Does::Open("steam://open/downloads".into())), Button::new("Put away", "close", Does::Hide)];
            a.stale = Duration::from_secs(40);
            self.activity(a);
        }
    }

    /// Games being played, and for how long. A game's clock is from when its
    /// program started, so Project Night Sky starting again doesn't start it again.
    fn show_games(&mut self, games: Vec<Game>) {
        for old in self.activities_from("game:") {
            if self.activity_running(&old) && !games.iter().any(|g| g.id == old) {
                let secs = match self.activity_clock(&old) {
                    Some(Clock::Since(at)) => at.elapsed().as_secs(),
                    _ => 0,
                };
                self.activity_ends(&old, false, Some(played(secs)));
            }
        }
        for g in games {
            let mut a = Activity::new(g.id.clone(), Kind::State, format!("Playing {}", g.name));
            a.icon = "game".into();
            a.app = g.path;
            // From when it started; without its process, from when it was first seen.
            a.clock = Some(steady(self.activity_clock(&g.id), g.started.map(instant_at)));
            a.detail = if g.steam { "Steam".into() } else { "Game".into() };
            a.stale = Duration::from_secs(30);
            a.buttons = match g.window {
                Some(hwnd) => vec![Button::new("Show", "window", Does::Window(hwnd)), Button::new("Put away", "close", Does::Hide)],
                None => vec![Button::new("Put away", "close", Does::Hide)],
            };
            self.activity(a);
        }
    }

    /// A Windows update installed and waiting for a restart.
    fn look_at_update(&mut self) {
        const KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired";
        if nightsky_win::registry::machine_has(KEY) {
            let mut a = Activity::new("update:restart", Kind::State, "Restart to finish updating");
            a.icon = "restart".into();
            a.detail = "Windows installed an update".into();
            a.prominent = false;
            a.stale = Duration::from_secs(180);
            a.buttons = vec![Button::new("Restart", "restart", Does::Run(Action::System(nightsky_engine::SystemOp::Restart))).asking(), Button::new("Later", "close", Does::Hide)];
            self.activity(a);
        } else if self.activity_running("update:restart") {
            self.activity_gone("update:restart");
        }
    }

    /// Reads the calendar link, away from this thread.
    fn read_calendar(&mut self) {
        let url = self.engine.integrations().calendar.url.trim().to_string();
        let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("webcal://")) else {
            if !crate::desk::feed::now().meetings.is_empty() {
                crate::desk::feed::set_meetings(Vec::new());
            }
            return;
        };
        let Some((host, path)) = rest.split_once('/').map(|(h, p)| (h.to_string(), format!("/{p}"))) else { return };
        if self.sources.reading.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return;
        }
        let (store, reading, hwnd) = (self.sources.meetings.clone(), self.sources.reading.clone(), self.hwnd.0 as isize);
        let _ = std::thread::Builder::new().name("nightsky-calendar".into()).spawn(move || {
            // A calendar of years runs to megabytes; all of it or none.
            if let Some(body) = nightsky_win::http::get_up_to(&host, &path, 32 << 20) {
                let now = crate::now::unix() as i64;
                let found = meetings(&String::from_utf8_lossy(&body), now - AFTER, now + 2 * 86_400);
                crate::desk::feed::set_meetings(found.iter().map(|m| crate::desk::feed::Meet { title: m.title.clone(), start: m.start, end: m.end, link: m.link.clone() }).collect());
                *store.lock().unwrap_or_else(|p| p.into_inner()) = found;
                // SAFETY: posts to our own window.
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(windows::Win32::Foundation::HWND(hwnd as *mut _)), WM_APP_MEETINGS, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0)) };
            }
            reading.store(false, std::sync::atomic::Ordering::Release);
        });
    }

    /// The next meeting: a countdown from a quarter of an hour before, Join if
    /// it has a link; on, for a few minutes after it starts. Then waits for
    /// the next look, or the next meeting's time if that's sooner.
    pub(super) fn look_at_meetings(&mut self) {
        let now = crate::now::unix() as i64;
        let list = self.sources.meetings();
        let island = &self.engine.config().island;
        let on = island.activities && island.activity_calendar;
        let wait = next_turn(&list, now).filter(|_| on).map_or(LOOK, |t| LOOK.min(Duration::from_secs((t - now) as u64)));
        // SAFETY: a timer on our own window.
        unsafe { SetTimer(Some(self.hwnd), TIMER_SOURCES, wait.as_millis() as u32, None) };
        if !on {
            return;
        }
        let due = on_now(&list, now);
        let ids: Vec<String> = due.iter().map(|m| meeting_id(m.start, &m.title)).collect();
        for old in self.activities_from("meeting:") {
            if !ids.contains(&old) {
                self.activity_gone(&old);
            }
        }
        for (m, id) in due.into_iter().zip(ids) {
            let started = now >= m.start;
            let mut a = Activity::new(id, Kind::Countdown, m.title.clone());
            a.icon = "calendar".into();
            a.detail = if m.place.is_empty() { if started { "Started".into() } else { "Starting soon".into() } } else { m.place.chars().take(60).collect() };
            let clock = if started { Clock::Since(instant_at(m.start)) } else { Clock::Until(instant_at(m.start)) };
            // Made from whole seconds each look, it would wobble: the one it has stays.
            a.clock = Some(match self.activity_clock(&a.id) {
                Some(old @ Clock::Since(_)) if started => old,
                Some(old @ Clock::Until(_)) if !started => old,
                _ => clock,
            });
            a.buttons = m.link.iter().map(|l| Button::new("Join", "link", Does::Open(l.clone()))).chain([Button::new("Put away", "close", Does::Hide)]).collect();
            a.stale = Duration::from_secs(60);
            self.activity(a);
        }
    }

    /// OBS's watcher heard something: recording or streaming, how long.
    pub(super) fn on_obs(&mut self) {
        let Some(live) = self.sources.obs.as_ref().map(ObsWatch::now) else { return };
        for (id, on, title, toggle) in [("obs:record", live.recording, "Recording", "obs:record"), ("obs:stream", live.streaming, "Streaming", "obs:stream")] {
            match on {
                Some((since, paused)) => {
                    let mut a = Activity::new(id, Kind::Recording, format!("{title} · OBS"));
                    a.icon = if id == "obs:record" { "record".into() } else { "broadcast".into() };
                    a.app = Some("obs64.exe".into());
                    a.clock = Some(Clock::Since(since));
                    a.phase = if paused { Phase::Paused } else { Phase::Running };
                    a.detail = if paused { "Paused".into() } else { "Live".into() };
                    let stop = Action::Plugin { kind: "obs".into(), arg: format!("{}_stop", toggle.trim_start_matches("obs:")) };
                    a.buttons = vec![Button::new("Stop", "stop", Does::Run(stop)), Button::new("Open OBS", "window", Does::Show("obs64.exe".into()))];
                    a.stale = Duration::from_secs(24 * 3600);
                    self.activity(a);
                }
                None if self.activity_running(id) => self.activity_ends(id, false, Some(format!("{title} stopped"))),
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_and_sizes_read_as_people_say_them() {
        assert_eq!(app_name("Discord.exe"), "Discord");
        assert_eq!(app_name("MSTeams_8wekyb3d8bbwe"), "Teams");
        assert_eq!(app_name("5319275A.WhatsAppDesktop_cv1g1gvanyjgm"), "WhatsApp");
        assert!(CALL_APPS.contains(&app_name("MSTeams_8wekyb3d8bbwe").as_str()));
        assert!(CALL_APPS.contains(&app_name("msedge.exe").as_str()));
        assert!(!CALL_APPS.contains(&app_name("audacity.exe").as_str()));
        assert_eq!(app_name("zen.exe"), "Zen");
        assert_eq!(bytes(5 * 1024 * 1024), "5 MB");
        assert_eq!(bytes(3 * (1 << 30) / 2), "1.5 GB");
        assert_eq!(left(30.0), "under a minute left");
        assert_eq!(left(125.0), "3 min left");
        assert_eq!(left(3720.0), "1h 2m left");
    }

    #[test]
    fn an_incoming_call_needs_you_and_opens_its_app() {
        let r = nightsky_win::calls::Ring { id: 41, app: "WhatsApp".into(), app_id: "5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App".into(), lines: vec!["Andrew Bares".into(), "Incoming voice call".into()] };
        let a = ring_activity(&r);
        assert_eq!((a.id.as_str(), a.kind, a.phase, a.title.as_str(), a.detail.as_str()), ("ring:41", Kind::Call, Phase::NeedsYou, "Incoming call · WhatsApp", "Andrew Bares · Incoming voice call"));
        assert_eq!(a.buttons[0].label, "Open");
        assert_eq!(a.buttons[0].does, Does::Open(r"shell:AppsFolder\5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App".into()));
        assert_eq!(a.app.as_deref(), Some(r.app_id.as_str()), "its ring on the dock is the app's");
        // Its app's name from its id when Windows gave none.
        let unnamed = ring_activity(&nightsky_win::calls::Ring { app: String::new(), ..r });
        assert_eq!(unnamed.title, "Incoming call · WhatsApp");
    }

    #[test]
    fn a_game_says_how_long_it_was_played() {
        assert_eq!(played(30), "Played under a minute");
        assert_eq!(played(25 * 60), "Played 25 min");
        assert_eq!(played(3 * 3600 + 7 * 60), "Played 3h 7m");
    }

    #[test]
    fn a_meeting_is_looked_at_as_its_time_comes() {
        let m = |start: i64, end: i64| Meeting { title: String::new(), start, end, place: String::new(), link: None };
        let list = [m(10_000, 13_600), m(20_000, 20_120)];
        assert_eq!(next_turn(&list, 0), Some(10_000 - BEFORE), "its countdown begins");
        assert_eq!(next_turn(&list, 10_000 - BEFORE), Some(10_000), "it starts");
        assert_eq!(next_turn(&list, 10_000), Some(10_000 + AFTER + 1), "it goes");
        assert_eq!(next_turn(&list, 20_000), Some(20_121), "a short one as it ends");
        assert_eq!(next_turn(&list, 30_000), None);
        assert_eq!(next_turn(&[], 0), None);
    }

    #[test]
    fn a_meeting_that_came_due_in_sleep_shows_on_waking() {
        let m = |start: i64, end: i64| Meeting { title: start.to_string(), start, end, place: String::new(), link: None };
        let list = [m(10_000, 13_600), m(11_000, 11_300), m(20_000, 23_600)];
        let shown = |now: i64| on_now(&list, now).iter().map(|m| m.start).collect::<Vec<_>>();
        assert!(shown(10_000 - BEFORE - 60).is_empty(), "as it went to sleep");
        assert_eq!(shown(10_200), [10_000, 11_000], "one under way, one soon");
        assert_eq!(shown(11_301), Vec::<i64>::new(), "both over by then: nothing old comes up");
    }

    #[test]
    fn a_games_clock_holds_still() {
        let t = Instant::now();
        let since = |c: Clock| match c {
            Clock::Since(at) => at,
            _ => panic!("counts up"),
        };
        let was = Clock::Since(t);
        assert_eq!(since(steady(Some(was), Some(t + Duration::from_millis(900)))), t, "whole seconds don't move it");
        assert_eq!(since(steady(Some(was), None)), t);
        let found = t + Duration::from_secs(40);
        assert_eq!(since(steady(Some(was), Some(found))), found, "its program found: from when that started");
        assert_eq!(since(steady(None, Some(found))), found);
    }
}
