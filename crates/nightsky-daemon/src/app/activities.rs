//! Live activities: what's going on that the island keeps in view, from a
//! download to a call to a coding session. Each source puts its activities
//! here and keeps them up to date; this decides which shows first, sends the
//! island what to draw, marks the apps on the dock, and runs their buttons.

use std::cmp::Reverse;
use std::time::{Duration, Instant};

use nightsky_engine::{Action, Effect, IslandSettings};
use nightsky_ipc::{Value, json};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::{App, TIMER_ACTIVITIES};
use crate::island::{ActivityView, Clock, Phase, Show};

/// What one of an activity's buttons does.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Does {
    /// One of Project Night Sky's actions.
    Run(Action),
    /// Tells the program that started it, over the channel: (its kind, the button's name).
    Tell(String, String),
    /// Opens a file, folder or address.
    Open(String),
    /// Brings up the app's window (by its program's file name).
    Show(String),
    /// Puts it away from the island; it stays in the dashboard while it lasts.
    Hide,
    /// Brings up one window.
    Window(isize),
    /// Brings up one window and does this there (keys the window takes).
    WindowDo(isize, Action),
    /// Repairs a Bluetooth device's sound (by its name), then looks again.
    Repair(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Button {
    pub label: String,
    pub icon: String,
    pub does: Does,
    /// What it does can't be taken back (a restart): the first press asks,
    /// a second within a few seconds does it.
    pub confirm: bool,
}

impl Button {
    pub fn new(label: &str, icon: &str, does: Does) -> Self {
        Self { label: label.into(), icon: icon.into(), does, confirm: false }
    }

    /// One that asks first.
    pub fn asking(mut self) -> Self {
        self.confirm = true;
        self
    }
}

/// How long a button that asks first waits for its second press.
const ASKING: Duration = Duration::from_secs(5);

/// What kind of thing it is, which decides what shows first after anything
/// waiting on you.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Call,
    Countdown,
    Recording,
    Progress,
    Session,
    State,
}

#[derive(Clone, Debug)]
pub(super) struct Activity {
    pub id: String,
    /// The app it belongs to, by its program's file name or app id: its icon,
    /// and its icon on the dock.
    pub app: Option<String>,
    /// Its icon's key (a program path or shell:AppsFolder id), when known.
    pub art: Option<String>,
    pub icon: String,
    pub title: String,
    pub detail: String,
    pub progress: Option<f32>,
    pub value: String,
    pub clock: Option<Clock>,
    pub phase: Phase,
    pub buttons: Vec<Button>,
    pub kind: Kind,
    /// It may take the island; otherwise it's in the dashboard and the ring only.
    pub prominent: bool,
    /// How long it may go without news before it's taken as gone.
    pub stale: Duration,
    started: Instant,
    updated: Instant,
    finished: Option<Instant>,
    hidden: bool,
}

impl Activity {
    pub fn new(id: impl Into<String>, kind: Kind, title: impl Into<String>) -> Self {
        let now = Instant::now();
        Self {
            id: id.into(),
            app: None,
            art: None,
            icon: "notification".into(),
            title: title.into(),
            detail: String::new(),
            progress: None,
            value: String::new(),
            clock: None,
            phase: Phase::Running,
            buttons: Vec::new(),
            kind,
            prominent: true,
            stale: Duration::from_secs(600),
            started: now,
            updated: now,
            finished: None,
            hidden: false,
        }
    }

    fn view(&self, armed: Option<usize>) -> ActivityView {
        let value = match self.phase {
            _ if !self.value.is_empty() => self.value.clone(),
            Phase::NeedsYou => "Needs you".into(),
            Phase::Done => "Done".into(),
            Phase::Failed => "Failed".into(),
            Phase::Paused => "Paused".into(),
            Phase::Running if self.clock.is_some() => String::new(),
            Phase::Running => self.progress.map(|p| format!("{:.0}%", p * 100.0)).unwrap_or_default(),
        };
        ActivityView {
            id: self.id.clone(),
            icon: self.icon.clone(),
            art: self.art.clone(),
            title: self.title.clone(),
            detail: self.detail.clone(),
            progress: self.progress.map(|p| p.clamp(0.0, 1.0)),
            value,
            clock: self.clock,
            phase: self.phase,
            actions: self.buttons.iter().enumerate().map(|(i, b)| if armed == Some(i) { (format!("{}? Again", b.label), "warning".to_string()) } else { (b.label.clone(), b.icon.clone()) }).collect(),
            on_island: self.prominent && !self.hidden,
        }
    }

    /// Which shows first: anything waiting on you, then a call, a countdown in
    /// its last minute, recording, progress, the rest; newest first among equals.
    fn rank(&self, now: Instant) -> (u8, u8, Reverse<Instant>) {
        let waiting = if self.phase == Phase::NeedsYou { 0 } else { 1 };
        let kind = match (self.kind, self.clock) {
            (Kind::Countdown, Some(Clock::Until(at))) if at.saturating_duration_since(now) < Duration::from_secs(60) => 1,
            // A meeting that's started is the one you're late for.
            (Kind::Countdown, Some(Clock::Since(_))) => 1,
            (Kind::Call, _) => 0,
            (Kind::Countdown, _) => 4,
            (Kind::Recording, _) => 2,
            (Kind::Progress, _) => 3,
            (Kind::Session, _) => 3,
            (Kind::State, _) => 5,
        };
        (waiting, kind, Reverse(self.started))
    }
}

/// Whether this is the moment it comes to need you, for the sound: once as
/// it starts waiting on you, not again with each update while it waits, and
/// not for one kept off the island.
fn starts_needing(was: Option<Phase>, now: &Activity) -> bool {
    now.phase == Phase::NeedsYou && now.prominent && was != Some(Phase::NeedsYou)
}

/// Two things needing you at once make one sound.
const SOUND_GAP: Duration = Duration::from_secs(3);

/// How long something done stays to be seen, and something failed.
const DONE_HOLD: Duration = Duration::from_secs(4);
const FAILED_HOLD: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Activities {
    list: Vec<Activity>,
    sent: Option<Vec<ActivityView>>,
    /// The dock's marks as last sent, so the dock is only told of a change.
    marked: Option<Vec<(String, Option<u8>, bool)>>,
    ticking: bool,
    /// A button that asks first, pressed once: (activity, button, when).
    armed: Option<(String, usize, Instant)>,
    /// When the needs-you sound last played.
    sounded: Option<Instant>,
}

/// So many seconds from now, as a script says: any number, however large.
fn ahead(seconds: f64) -> Instant {
    let now = Instant::now();
    Duration::try_from_secs_f64(seconds.max(0.0)).ok().and_then(|d| now.checked_add(d)).unwrap_or(now)
}

/// So many seconds ago. Longer than the PC has been on, it's when it came on.
fn ago(seconds: f64) -> Instant {
    let now = Instant::now();
    let mut past = Duration::try_from_secs_f64(seconds.max(0.0)).unwrap_or_default();
    while !past.is_zero() {
        if let Some(at) = now.checked_sub(past) {
            return at;
        }
        past /= 2;
    }
    now
}

impl Activities {
    /// The list in the order it shows.
    fn ordered(&self) -> Vec<&Activity> {
        let now = Instant::now();
        let mut list: Vec<&Activity> = self.list.iter().collect();
        list.sort_by_key(|a| a.rank(now));
        list
    }

    /// The button of `a` waiting for its second press, if any.
    fn armed_of(&self, a: &Activity) -> Option<usize> {
        self.armed.as_ref().filter(|(id, _, at)| *id == a.id && at.elapsed() < ASKING).map(|(_, i, _)| *i)
    }

    /// Takes away what's been done long enough, failed long enough, or gone
    /// quiet; true if anything went (or a button stopped waiting).
    fn sweep(&mut self) -> bool {
        let lapsed = self.armed.as_ref().is_some_and(|(.., at)| at.elapsed() >= ASKING);
        if lapsed {
            self.armed = None;
        }
        let before = self.list.len() + usize::from(lapsed);
        self.list.retain(|a| match (a.phase, a.finished) {
            (Phase::Done, Some(at)) => at.elapsed() < DONE_HOLD,
            (Phase::Failed, Some(at)) => at.elapsed() < FAILED_HOLD && !a.hidden,
            _ => a.updated.elapsed() < a.stale,
        });
        self.list.len() != before
    }
}

/// Whether the source an activity comes from is switched on, by its id's
/// first part: each source names its activities so.
pub(super) fn source_on(island: &IslandSettings, id: &str) -> bool {
    let (source, rest) = id.split_once(':').unwrap_or((id, ""));
    match source {
        "call" | "ring" => island.activity_calls,
        "dl" => island.activity_downloads,
        "copy" => island.activity_copies,
        "obs" => island.activity_recording,
        "steam" => island.activity_steam,
        "game" => island.game_time,
        "bt" => island.bluetooth,
        "power" => island.battery,
        "clock" => island.activity_timers,
        "awake" => island.activity_awake,
        "code" => island.activity_codes,
        "update" => island.activity_updates,
        "meeting" => island.activity_calendar,
        "popout" => island.activity_popouts,
        // From the channel: the coding agents' hooks and VS Code by the ids they
        // give, everything else (the command line, scripts, your programs) as yours.
        "ipc" if rest.starts_with("claude:") || rest.starts_with("codex:") => island.activity_coding,
        "ipc" if rest.starts_with("vscode-") => island.activity_vscode,
        "ipc" => island.activity_own,
        _ => true,
    }
}

/// Every setting that changes what activities show, to know when one did.
pub(super) fn activity_settings(island: &IslandSettings) -> [bool; 22] {
    let i = island;
    [
        i.activities,
        // Incoming calls are read from notifications only while those are yours to read.
        i.notifications,
        i.activity_calls,
        i.activity_downloads,
        i.activity_copies,
        i.activity_recording,
        i.activity_steam,
        i.game_time,
        i.bluetooth,
        i.battery,
        i.activity_timers,
        i.activity_updates,
        i.activity_calendar,
        i.activity_popouts,
        i.activity_coding,
        i.activity_vscode,
        i.activity_own,
        i.activity_awake,
        i.activity_codes,
        i.dock_rings,
        i.activity_sound,
        i.activities_over_full_screen,
    ]
}

/// What the ring says beside an activity's button: where it's got to. A
/// sign-in code is a secret, and a ring's words go to more places than the
/// island, so that one says whose it is.
fn ring_detail(view: &ActivityView, now: Instant) -> String {
    if view.id == crate::island::SECRET { view.detail.clone() } else { view.value_at(now) }
}

impl App {
    /// Puts an activity up, or brings it up to date. What you put away stays
    /// away, and its clock keeps its start. One from a source that's switched
    /// off isn't put up.
    pub(super) fn activity(&mut self, mut a: Activity) {
        if !source_on(&self.engine.config().island, &a.id) {
            self.activity_gone(&a.id);
            return;
        }
        let now = Instant::now();
        let was = self.activities.list.iter().find(|x| x.id == a.id).map(|x| x.phase);
        let sound = starts_needing(was, &a);
        if let Some(old) = self.activities.list.iter_mut().find(|x| x.id == a.id) {
            a.started = old.started;
            // What you put away stays away, unless it comes to need you.
            a.hidden = old.hidden && !(a.phase == Phase::NeedsYou && old.phase != Phase::NeedsYou);
            // Sources make it afresh each time: the icon found once is kept.
            if a.art.is_none() {
                a.art = old.art.clone();
            }
            a.finished = match a.phase {
                Phase::Done | Phase::Failed => old.finished.or(Some(now)),
                // Going again (a new prompt after a failure): it ends anew later.
                _ => None,
            };
            a.updated = now;
            *old = a;
        } else {
            if matches!(a.phase, Phase::Done | Phase::Failed) {
                a.finished = Some(now);
            }
            if a.art.is_none() {
                a.art = a.app.as_deref().and_then(|app| self.art_for(app));
            }
            self.activities.list.push(a);
        }
        self.push_activities();
        if sound {
            self.needs_you_sound();
        }
    }

    /// Windows' notification sound, once, as something comes to need you;
    /// not in Do not disturb, over a full-screen game or while locked.
    fn needs_you_sound(&mut self) {
        let island = &self.engine.config().island;
        if !(island.activities && island.activity_sound) || super::locked() || crate::fullscreen::busy() || nightsky_win::privacy::dnd() {
            return;
        }
        if self.activities.sounded.is_some_and(|at| at.elapsed() < SOUND_GAP) {
            return;
        }
        self.activities.sounded = Some(Instant::now());
        nightsky_win::shell::notification_sound();
    }

    /// An activity ended: done (or failed) for a moment, then gone.
    pub(super) fn activity_ends(&mut self, id: &str, failed: bool, words: Option<String>) {
        let Some(a) = self.activities.list.iter().find(|x| x.id == id).cloned() else { return };
        let mut a = a;
        a.phase = if failed { Phase::Failed } else { Phase::Done };
        if let Some(words) = words {
            a.detail = words;
        }
        a.buttons.retain(|b| matches!(b.does, Does::Open(_) | Does::Show(_)));
        a.clock = None;
        a.value.clear();
        if !failed && a.progress.is_some() {
            a.progress = Some(1.0);
        }
        self.activity(a);
    }

    /// An activity is gone at once.
    pub(super) fn activity_gone(&mut self, id: &str) {
        let before = self.activities.list.len();
        self.activities.list.retain(|a| a.id != id);
        if self.activities.list.len() != before {
            self.push_activities();
        }
    }

    /// The ids of a source's activities, to end the ones it no longer reports.
    pub(super) fn activities_from(&self, prefix: &str) -> Vec<String> {
        self.activities.list.iter().filter(|a| a.id.starts_with(prefix)).map(|a| a.id.clone()).collect()
    }

    /// An activity as it stands, to change and put back.
    pub(super) fn activity_like(&self, id: &str) -> Option<Activity> {
        self.activities.list.iter().find(|a| a.id == id).cloned()
    }

    /// Whether an activity is up and not yet done or failed.
    pub(super) fn activity_running(&self, id: &str) -> bool {
        self.activities.list.iter().any(|a| a.id == id && !matches!(a.phase, Phase::Done | Phase::Failed))
    }

    /// An activity's clock, to keep it as it's brought up to date.
    pub(super) fn activity_clock(&self, id: &str) -> Option<Clock> {
        self.activities.list.iter().find(|a| a.id == id).and_then(|a| a.clock)
    }

    /// Once a second while there are any: clocks, and what's done going away.
    pub(super) fn activities_tick(&mut self) {
        // Timers here go off once: it's set again below while there are any.
        self.activities.ticking = false;
        if self.activities.sweep() {
            self.push_activities();
        }
        self.keep_ticking();
    }

    fn keep_ticking(&mut self) {
        let want = !self.activities.list.is_empty();
        if want != self.activities.ticking {
            self.activities.ticking = want;
            // SAFETY: a timer on our own window.
            unsafe {
                if want {
                    SetTimer(Some(self.hwnd), TIMER_ACTIVITIES, 1000, None);
                } else {
                    let _ = KillTimer(Some(self.hwnd), TIMER_ACTIVITIES);
                }
            }
        }
    }

    /// The live activities as the island shows them, the one to show first
    /// first; none with live activities off.
    pub(super) fn activity_views(&self) -> Vec<ActivityView> {
        let shown = self.engine.config().island.activities;
        if shown { self.activities.ordered().into_iter().map(|a| a.view(self.activities.armed_of(a))).collect() } else { Vec::new() }
    }

    /// Tells the island, and the dock's icons, what's on now.
    fn push_activities(&mut self) {
        let views = self.activity_views();
        if self.activities.sent.as_ref() != Some(&views) {
            self.activities.sent = Some(views.clone());
            self.island.show(Show::Activities(views));
        }
        // The dock only hears of a change to its marks (a percent, or a need).
        let marks: Vec<(String, Option<u8>, bool)> = self.activity_marks().into_iter().map(|(k, p, n)| (k, p.map(|p| (p * 100.0) as u8), n)).collect();
        if self.activities.marked.as_ref() != Some(&marks) {
            self.activities.marked = Some(marks);
            self.dock_changed();
        }
        self.keep_ticking();
    }

    /// Live activities, or one source of them, were switched on or off: the
    /// island and the dock follow at once.
    pub(super) fn activities_setting_changed(&mut self) {
        let island = self.engine.config().island.clone();
        self.activities.list.retain(|a| source_on(&island, &a.id));
        // Each source is looked at afresh, a calendar switched on read at once.
        self.sources_afresh();
        self.rings_setting_changed();
        self.activities.sent = None;
        self.activities.marked = None;
        self.push_activities();
        // The focus timer moves between its activity and the island's own timer.
        self.clocks_changed();
    }

    /// Whether an activity with this id would be on show now.
    pub(super) fn activity_shown(&self, id: &str) -> bool {
        let island = &self.engine.config().island;
        island.activities && source_on(island, id)
    }

    /// For the dock: each app with an activity, its progress and whether it waits on you.
    pub(super) fn activity_marks(&self) -> Vec<(String, Option<f32>, bool)> {
        let island = &self.engine.config().island;
        if !(island.activities && island.dock_rings) {
            return Vec::new();
        }
        self.activities
            .list
            .iter()
            .filter(|a| !matches!(a.phase, Phase::Done | Phase::Failed))
            .filter_map(|a| Some((a.app.clone()?.to_lowercase(), a.progress, a.phase == Phase::NeedsYou)))
            .collect()
    }

    /// A button on an activity, by its place.
    pub(super) fn act(&mut self, id: &str, index: usize) {
        let Some(a) = self.activities.list.iter().find(|a| a.id == id).cloned() else { return };
        let Some(button) = a.buttons.get(index).cloned() else { return };
        if button.confirm && self.activities.armed_of(&a) != Some(index) {
            // It can't be taken back: once to ask, again to do it.
            self.activities.armed = Some((id.to_string(), index, Instant::now()));
            self.island.show(Show::Notice { icon: "warning".into(), title: format!("{}?", button.label), text: format!("Choose {} again within {} seconds", button.label, ASKING.as_secs()) });
            self.push_activities();
            return;
        }
        self.activities.armed = None;
        match button.does {
            Does::Run(action) => self.apply(vec![Effect::Run(action)]),
            Does::Tell(kind, name) => {
                // "browser@zen.exe": the browser kind, for that browser's bridge only.
                let (kind, only) = kind.split_once('@').map_or((kind.as_str(), None), |(k, o)| (k, Some(o)));
                let mut message = json!({ "type": "activity_action", "id": id, "action": name });
                if let Some(only) = only {
                    message["browser"] = json!(only);
                }
                if let Some(ipc) = &self.ipc {
                    ipc.send_to_kind(kind, &message);
                }
            }
            Does::Open(target) => {
                // "/select,<path>" shows a file in its folder.
                match target.strip_prefix("/select,") {
                    Some(path) => {
                        nightsky_win::shell::show_in_folder(path);
                    }
                    None => {
                        nightsky_win::shell::open(&target);
                    }
                }
            }
            Does::Show(exe) => {
                if let Some(hwnd) = nightsky_win::focus::app_window(&exe) {
                    self.bring_to_front(hwnd);
                }
            }
            Does::Window(hwnd) => {
                self.bring_to_front(hwnd);
            }
            Does::WindowDo(hwnd, action) => {
                if !nightsky_win::window::exists(hwnd) {
                    return;
                }
                // At once, a minimized one too: a flight out of the dock
                // would land after the check below.
                self.bring_to_front_now(hwnd);
                // Keys go to the window in front: let it get there first.
                std::thread::sleep(Duration::from_millis(120));
                if nightsky_win::focus::foreground().is_some_and(|(front, ..)| front == hwnd) {
                    self.apply(vec![Effect::Run(action)]);
                }
            }
            Does::Repair(name) => {
                // It's tried afresh: the failure makes way for what comes of it.
                self.activity_gone(id);
                self.audio_repair(&name);
            }
            Does::Hide => {
                if let Some(a) = self.activities.list.iter_mut().find(|a| a.id == id) {
                    a.hidden = true;
                }
                self.push_activities();
            }
        }
    }

    /// A button on an activity, by its label (the ring: what it showed may
    /// have moved since, but not what it was called).
    pub(super) fn act_named(&mut self, id: &str, label: &str) {
        let index = self.activities.list.iter().find(|a| a.id == id).and_then(|a| a.buttons.iter().position(|b| b.label == label));
        if let Some(index) = index {
            self.act(id, index);
        }
    }

    /// The icon key for an app named by its program or app id.
    fn art_for(&self, app: &str) -> Option<String> {
        if app.contains('!') {
            return Some(format!(r"shell:AppsFolder\{app}"));
        }
        if app.contains('\\') {
            return Some(app.to_string());
        }
        nightsky_win::focus::app_window(app).and_then(nightsky_win::focus::path_of_window)
    }

    /// The ring of activities: each button as a line to choose.
    pub(super) fn activity_entries(&self) -> Vec<nightsky_engine::ListEntry> {
        let mut entries = Vec::new();
        if !self.engine.config().island.activities {
            return entries;
        }
        for a in self.activities.ordered() {
            let view = a.view(None);
            for (i, b) in a.buttons.iter().enumerate() {
                entries.push(nightsky_engine::ListEntry {
                    label: format!("{} · {}", b.label, a.title),
                    detail: ring_detail(&view, Instant::now()),
                    icon: b.icon.clone(),
                    art: a.art.clone(),
                    active: i == 0,
                    target: nightsky_engine::Target::Action(Action::Plugin { kind: "activity".into(), arg: format!("{}\n{}", a.id, b.label) }),
                });
            }
        }
        // Then a timer or the stopwatch to start, from the dial.
        entries.extend(self.clock_entries());
        entries
    }

    /// An activity from a program over the channel (`nightsky activity`, a hook,
    /// an extension, a script). Its id is the program's own, under "ipc:".
    pub(super) fn on_activity_ipc(&mut self, kind: &str, message: &Value) {
        let text = |key: &str| message.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let id = format!("ipc:{}", text("id"));
        if text("id").is_empty() {
            return;
        }
        match text("do").as_str() {
            "end" => {
                let failed = text("phase") == "failed" || message.get("ok").and_then(Value::as_bool) == Some(false);
                let words = message.get("detail").and_then(Value::as_str).map(str::to_string);
                if self.activities.list.iter().any(|a| a.id == id) {
                    self.activity_ends(&id, failed, words);
                }
            }
            "remove" => self.activity_gone(&id),
            _ => {
                let kind_of = match text("kind").as_str() {
                    "call" => Some(Kind::Call),
                    "countdown" => Some(Kind::Countdown),
                    "recording" => Some(Kind::Recording),
                    "session" => Some(Kind::Session),
                    "state" => Some(Kind::State),
                    "progress" => Some(Kind::Progress),
                    _ => None,
                };
                let old = self.activities.list.iter().find(|a| a.id == id).cloned();
                let fresh = old.is_none();
                // What isn't said stays as it was: an update can be only a percent.
                let mut a = old.unwrap_or_else(|| Activity::new(id.clone(), kind_of.unwrap_or(Kind::Progress), text("title")));
                if let Some(k) = kind_of {
                    a.kind = k;
                }
                // A session (a coding agent, a long command) reports when it does
                // something, not on a clock: it may go quiet for a long step.
                if fresh {
                    a.stale = match a.kind {
                        Kind::Session | Kind::Recording | Kind::Call => Duration::from_secs(6 * 3600),
                        _ => a.stale,
                    };
                }
                if let Some(secs) = message.get("stale_seconds").and_then(Value::as_f64) {
                    a.stale = Duration::from_secs_f64(secs.clamp(5.0, 7.0 * 86_400.0));
                }
                for (field, value) in [(&mut a.title, "title"), (&mut a.detail, "detail"), (&mut a.value, "value"), (&mut a.icon, "icon")] {
                    if let Some(v) = message.get(value).and_then(Value::as_str) {
                        *field = v.to_string();
                    }
                }
                if let Some(app) = message.get("app").and_then(Value::as_str) {
                    a.app = Some(app.to_string());
                }
                if let Some(p) = message.get("progress").and_then(Value::as_f64) {
                    // Either 0 to 1 or a percentage.
                    a.progress = Some(if p > 1.0 { p / 100.0 } else { p } as f32);
                }
                // Always a percentage (as `nightsky activity --progress` sends it).
                if let Some(p) = message.get("percent").and_then(Value::as_f64) {
                    a.progress = Some((p / 100.0).clamp(0.0, 1.0) as f32);
                }
                if let Some(secs) = message.get("seconds_left").and_then(Value::as_f64) {
                    a.clock = Some(Clock::Until(ahead(secs)));
                }
                if let Some(secs) = message.get("seconds_in").and_then(Value::as_f64) {
                    a.clock = Some(Clock::Since(ago(secs)));
                }
                a.phase = match text("phase").as_str() {
                    "paused" => Phase::Paused,
                    "needs_you" => Phase::NeedsYou,
                    "done" => Phase::Done,
                    "failed" => Phase::Failed,
                    "running" => Phase::Running,
                    // Not said: as it was, unless it had ended (a set starts it again).
                    _ if matches!(a.phase, Phase::Done | Phase::Failed) => Phase::Running,
                    _ => a.phase,
                };
                if let Some(quiet) = message.get("quiet").and_then(Value::as_bool) {
                    a.prominent = !quiet;
                }
                if let Some(list) = message.get("actions").and_then(Value::as_array) {
                    a.buttons = list
                        .iter()
                        .take(3)
                        .filter_map(|b| {
                            let label = b.get("label").and_then(Value::as_str)?;
                            let icon = b.get("icon").and_then(Value::as_str).unwrap_or("check");
                            let does = match (b.get("run").and_then(Value::as_str), b.get("open").and_then(Value::as_str)) {
                                (Some(run), _) => Does::Run(Action::parse(run).ok()?),
                                (None, Some(open)) => Does::Open(open.to_string()),
                                // "hide" puts it away; anything else is told back to the program, by name.
                                (None, None) if b.get("name").and_then(Value::as_str) == Some("hide") => Does::Hide,
                                (None, None) => Does::Tell(kind.to_string(), b.get("name").and_then(Value::as_str).unwrap_or(label).to_string()),
                            };
                            Some(Button::new(label, icon, does))
                        })
                        .collect();
                }
                self.activity(a);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(phase: Phase, kind: Kind) -> Activity {
        Activity { phase, ..Activity::new("x", kind, "x") }
    }

    #[test]
    fn what_waits_on_you_comes_first_then_calls_then_the_rest() {
        let now = Instant::now();
        let waiting = at(Phase::NeedsYou, Kind::State);
        let call = at(Phase::Running, Kind::Call);
        let download = at(Phase::Running, Kind::Progress);
        let soon = Activity { clock: Some(Clock::Until(now + Duration::from_secs(30))), ..at(Phase::Running, Kind::Countdown) };
        let later = Activity { clock: Some(Clock::Until(now + Duration::from_secs(900))), ..at(Phase::Running, Kind::Countdown) };
        let mut list = [&later, &download, &soon, &call, &waiting];
        list.sort_by_key(|a| a.rank(now));
        assert_eq!(list.map(|a| (a.phase, a.kind)), [(Phase::NeedsYou, Kind::State), (Phase::Running, Kind::Call), (Phase::Running, Kind::Countdown), (Phase::Running, Kind::Progress), (Phase::Running, Kind::Countdown)]);
    }

    #[test]
    fn a_ring_never_says_a_sign_in_code() {
        let code = |id: &str| Activity { value: "482910".into(), detail: "Messages".into(), ..Activity::new(id, Kind::Call, "Sign-in code") }.view(None);
        assert_eq!(ring_detail(&code(crate::island::SECRET), Instant::now()), "Messages");
        assert_eq!(ring_detail(&code("dl:1"), Instant::now()), "482910", "anything else says where it's got to");
    }

    #[test]
    fn its_value_says_where_it_has_got_to() {
        let mut a = Activity { progress: Some(0.456), ..at(Phase::Running, Kind::Progress) };
        assert_eq!(a.view(None).value, "46%");
        a.phase = Phase::NeedsYou;
        assert_eq!(a.view(None).value, "Needs you");
        a.value = "2 min left".into();
        assert_eq!(a.view(None).value, "2 min left");
        let clocked = Activity { clock: Some(Clock::Since(Instant::now() - Duration::from_secs(75))), ..at(Phase::Running, Kind::Call) };
        assert_eq!(clocked.view(None).value_at(Instant::now()), "1:15");
        let hidden = Activity { hidden: true, ..at(Phase::Running, Kind::Call) };
        assert!(!hidden.view(None).on_island, "put away, it leaves the island");
    }

    #[test]
    fn done_stays_a_moment_failed_longer_and_silence_ends_it() {
        let mut list = Activities::default();
        let long_ago = Instant::now() - Duration::from_secs(30);
        list.list.push(Activity { finished: Some(long_ago), ..at(Phase::Done, Kind::Progress) });
        list.list.push(Activity { id: "f".into(), finished: Some(long_ago), ..at(Phase::Failed, Kind::Progress) });
        list.list.push(Activity { id: "q".into(), updated: long_ago, stale: Duration::from_secs(5), ..at(Phase::Running, Kind::Progress) });
        assert!(list.sweep());
        assert_eq!(list.list.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["f"]);
    }

    #[test]
    fn a_button_that_asks_first_says_so_until_it_lapses() {
        let mut list = Activities::default();
        let restart = Button::new("Restart", "restart", Does::Hide).asking();
        let a = Activity { buttons: vec![restart, Button::new("Later", "close", Does::Hide)], ..at(Phase::Running, Kind::State) };
        assert!(a.buttons[0].confirm && !a.buttons[1].confirm);
        list.armed = Some(("x".into(), 0, Instant::now()));
        assert_eq!(list.armed_of(&a), Some(0));
        assert_eq!(a.view(list.armed_of(&a)).actions[0].0, "Restart? Again");
        assert_eq!(a.view(list.armed_of(&a)).actions[1].0, "Later");
        // Unanswered, it goes back to asking afresh.
        list.armed = Some(("x".into(), 0, Instant::now() - ASKING - Duration::from_secs(1)));
        assert_eq!(list.armed_of(&a), None);
        list.list.push(a);
        assert!(list.sweep(), "the lapsed ask is news");
        assert!(list.armed.is_none());
    }

    #[test]
    fn the_sound_plays_once_as_it_comes_to_need_you() {
        let waiting = at(Phase::NeedsYou, Kind::Session);
        assert!(starts_needing(None, &waiting), "new, and waiting on you");
        assert!(starts_needing(Some(Phase::Running), &waiting), "it came to need you");
        assert!(!starts_needing(Some(Phase::NeedsYou), &waiting), "still waiting: no sound again");
        assert!(!starts_needing(None, &at(Phase::Running, Kind::Session)));
        let quiet = Activity { prominent: false, ..at(Phase::NeedsYou, Kind::Session) };
        assert!(!starts_needing(None, &quiet), "kept off the island, kept quiet");
    }

    #[test]
    fn each_source_has_its_own_switch_and_all_are_on_at_first() {
        let on = IslandSettings::default();
        let ids = [
            "call:discord.exe", "ring:whatsapp", "dl:zen.exe:3", "copy:1234", "obs:record", "steam:291550", "game:4242", "bt:airpods", "power:charging", "clock:focus", "awake:on", "code:now", "update:restart",
            "meeting:1:x", "popout:ab", "ipc:claude:s1", "ipc:codex:s2", "ipc:vscode-task-1-1", "ipc:track:9", "ipc:progress:steps", "anything",
        ];
        assert!(ids.iter().all(|id| source_on(&on, id)), "nothing changes until you switch one off");
        assert!(on.dock_rings && !on.activities_over_full_screen, "the dock's rings stay, and the island stays away over full screen, as before");
        let off = |set: fn(&mut IslandSettings)| {
            let mut i = IslandSettings::default();
            set(&mut i);
            ids.iter().filter(|id| !source_on(&i, id)).copied().collect::<Vec<_>>()
        };
        assert_eq!(off(|i| i.activity_calls = false), ["call:discord.exe", "ring:whatsapp"]);
        assert_eq!(off(|i| i.activity_timers = false), ["clock:focus"]);
        assert_eq!(off(|i| i.activity_coding = false), ["ipc:claude:s1", "ipc:codex:s2"]);
        assert_eq!(off(|i| i.activity_vscode = false), ["ipc:vscode-task-1-1"]);
        assert_eq!(off(|i| i.activity_own = false), ["ipc:track:9", "ipc:progress:steps"], "the command line and scripts are yours");
        assert_eq!(off(|i| i.bluetooth = false), ["bt:airpods"]);
        assert_eq!(off(|i| i.battery = false), ["power:charging"]);
        assert_eq!(off(|i| i.game_time = false), ["game:4242"]);
        for set in [
            (|i: &mut IslandSettings| i.activity_downloads = false) as fn(&mut IslandSettings),
            |i| i.activity_copies = false,
            |i| i.activity_recording = false,
            |i| i.activity_steam = false,
            |i| i.activity_updates = false,
            |i| i.activity_calendar = false,
            |i| i.activity_popouts = false,
            |i| i.activity_awake = false,
            |i| i.activity_codes = false,
        ] {
            assert_eq!(off(set).len(), 1, "one source each");
        }
        // Any of them changing is news for the island and the dock.
        let rings = IslandSettings { dock_rings: false, ..Default::default() };
        assert_ne!(activity_settings(&on), activity_settings(&rings));
    }

    #[test]
    fn a_meeting_under_way_comes_before_a_download() {
        let now = Instant::now();
        let started = Activity { clock: Some(Clock::Since(now - Duration::from_secs(120))), ..at(Phase::Running, Kind::Countdown) };
        let download = at(Phase::Running, Kind::Progress);
        assert!(started.rank(now) < download.rank(now));
    }
}
