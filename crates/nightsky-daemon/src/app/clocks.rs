//! A quick timer, a stopwatch and the focus timer, each a live activity. They
//! start from a key, a wheel, the knob (the focus timer) or the Activities
//! ring; on the island their buttons add minutes, pause, go on or stop. A
//! timer that's done needs you until you say so. All of them are kept in a
//! small file, so they carry on across a restart of Project Night Sky. Today's focus
//! (the time focused hour by hour, and the length set last) is kept in
//! another, which stays on this PC.

use std::time::{Duration, Instant, SystemTime};

use nightsky_engine::{Action, ClockOp};
use nightsky_ipc::{Value, json};
use windows::Win32::UI::WindowsAndMessaging::KillTimer;

use super::actions::{MOST_TIMER_MINUTES, Outcome};
use super::activities::{Activity, Button, Does, Kind};
use super::{App, TIMER_COUNTDOWN, TIMER_FOCUS_DONE};
use crate::island::time::{ends_at, fmt_time};
use crate::island::{Clock, Phase, Show};
use crate::log;

const TIMER: &str = "clock:timer";
const STOPWATCH: &str = "clock:stopwatch";
pub(super) const FOCUS: &str = "clock:focus";

/// A timer that's done waits this long for you before it goes by itself.
const RANG_STAYS: Duration = Duration::from_secs(3600);

/// What the focus timer's +5 min adds.
const FOCUS_MORE: u16 = 5;

/// One timer: while it runs, when it ends and how long it was set for in all;
/// once it's ended, when, and how long it had been set for, while it waits for you.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Countdown {
    running: Option<(Instant, Duration)>,
    rang: Option<(Instant, Duration)>,
}

impl Countdown {
    /// Minutes onto the timer: a new one, or more on the one running, never
    /// past `most` from now.
    fn add(&mut self, minutes: u16, most: u16, now: Instant) {
        let more = Duration::from_secs(minutes as u64 * 60);
        let most = Duration::from_secs(most as u64 * 60);
        self.running = Some(match self.running {
            Some((end, set)) if end > now => ((end + more).min(now + most), set + more),
            _ => (now + more.min(most), more.min(most)),
        });
        self.rang = None;
    }

    /// A new timer of `seconds` from now (at least one, never past `most`
    /// minutes), whatever ran before.
    fn start(&mut self, seconds: u32, most: u16, now: Instant) {
        let set = Duration::from_secs(u64::from(seconds.clamp(1, u32::from(most) * 60)));
        self.running = Some((now + set, set));
        self.rang = None;
    }

    /// A new timer of `minutes` from now, whatever ran before.
    fn set(&mut self, minutes: u16, now: Instant) {
        let set = Duration::from_secs(minutes as u64 * 60);
        self.running = Some((now + set, set));
        self.rang = None;
    }

    fn stop(&mut self) {
        *self = Self::default();
    }

    /// Its time came: it rings, and waits for you.
    fn ring(&mut self) {
        if let Some((end, set)) = self.running.take() {
            self.rang = Some((end, set));
        }
    }

    /// When it ends, while it runs.
    pub(super) fn ends(&self) -> Option<Instant> {
        self.running.map(|(end, _)| end)
    }

    /// For the file, under `key` and `<key>_rang` (the quick timer keeps its
    /// first names, `timer` and `rang`).
    fn write(&self, out: &mut Value, keys: (&str, &str), at: impl Fn(Instant) -> i64) {
        let pair = |p: Option<(Instant, Duration)>| p.map(|(end, set)| json!({ "end": at(end), "set": set.as_secs() }));
        out[keys.0] = json!(pair(self.running));
        out[keys.1] = json!(pair(self.rang));
    }

    fn read(v: &Value, keys: (&str, &str), now: Instant, at: impl Fn(i64) -> Instant) -> Self {
        let pair = |key: &str| {
            let x = v.get(key)?;
            Some((at(x.get("end")?.as_i64()?), Duration::from_secs(x.get("set")?.as_u64()?)))
        };
        let mut c = Countdown { running: pair(keys.0), rang: pair(keys.1) };
        // One that ended while Project Night Sky was away has rung.
        if c.running.is_some_and(|(end, _)| end <= now) {
            c.ring();
        }
        if c.rang.is_some_and(|(end, _)| now.saturating_duration_since(end) >= RANG_STAYS) {
            c.rang = None;
        }
        c
    }
}

/// Today's focus: the seconds focused in each hour of the day it's for, the
/// sessions counted, and the length set last. A session counts once, as it
/// rings or stops; only its part on that day, and a new day starts afresh.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct FocusLog {
    /// The local day it's for, in days since 1970.
    day: i64,
    seconds: [u32; 24],
    sessions: u16,
    /// The focus length set last, in minutes (0: none yet).
    pub(super) last: u16,
}

/// A session shorter than this isn't one: a start let go at once.
const FOCUS_COUNTS: u64 = 60;

impl FocusLog {
    /// A session of `focused` that ended at `end` (local seconds since
    /// 1970) counts, back from its end, hour by hour.
    fn add(&mut self, end: i64, focused: Duration) {
        let day = end.div_euclid(86_400);
        if day != self.day {
            *self = FocusLog { day, last: self.last, ..FocusLog::default() };
        }
        let mut left = focused.as_secs() as i64;
        let mut at = end.rem_euclid(86_400);
        while left > 0 && at > 0 {
            let hour = (at - 1) / 3600;
            let here = (at - hour * 3600).min(left);
            self.seconds[hour as usize] += here as u32;
            left -= here;
            at -= here;
        }
        if focused.as_secs() >= FOCUS_COUNTS {
            self.sessions += 1;
        }
    }

    /// Minutes focused in each hour from midnight to the hour of `now`
    /// (local seconds), this hour last; empty when none today.
    pub(super) fn today(&self, now: i64) -> Vec<u8> {
        if now.div_euclid(86_400) != self.day || self.seconds.iter().all(|s| *s == 0) {
            return Vec::new();
        }
        let hour = (now.rem_euclid(86_400) / 3600) as usize;
        self.seconds[..=hour].iter().map(|s| s.div_ceil(60).min(60) as u8).collect()
    }

    /// The sessions counted on the day of `now`.
    pub(super) fn sessions(&self, now: i64) -> u16 {
        if now.div_euclid(86_400) == self.day { self.sessions } else { 0 }
    }

    fn to_json(&self) -> Value {
        json!({ "day": self.day, "seconds": self.seconds.to_vec(), "sessions": self.sessions, "last": self.last })
    }

    fn from_json(v: &Value) -> Self {
        let mut log = FocusLog { day: v.get("day").and_then(Value::as_i64).unwrap_or_default(), ..FocusLog::default() };
        for (k, s) in v.get("seconds").and_then(Value::as_array).into_iter().flatten().take(24).enumerate() {
            log.seconds[k] = s.as_u64().unwrap_or_default().min(3600) as u32;
        }
        log.sessions = v.get("sessions").and_then(Value::as_u64).unwrap_or_default().min(u64::from(u16::MAX)) as u16;
        log.last = v.get("last").and_then(Value::as_u64).unwrap_or_default().min(MOST_TIMER_MINUTES as u64) as u16;
        log
    }
}

/// Now in local seconds since 1970.
pub(super) fn local_now() -> i64 {
    now_ms() / 1000 + super::start::local_offset()
}

/// `instant` in local seconds since 1970, from `now` (local seconds `local`).
fn local_at(now: Instant, local: i64, instant: Instant) -> i64 {
    if instant >= now { local + instant.duration_since(now).as_secs() as i64 } else { local - now.duration_since(instant).as_secs() as i64 }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Clocks {
    /// The quick timer.
    countdown: Countdown,
    /// What the quick timer is for, as typed ("Tea"); none for a plain one.
    timer_name: Option<String>,
    /// The focus timer, set by the knob.
    pub(super) focus: Countdown,
    /// The stopwatch: what it had counted before, and since when it's been
    /// counting again (`None`: paused).
    watch: Option<(Duration, Option<Instant>)>,
    /// Today's focus, kept in its own file.
    pub(super) log: FocusLog,
}

impl Clocks {
    /// Starts the stopwatch, or pauses it, or goes on.
    fn toggle_watch(&mut self, now: Instant) {
        self.watch = Some(match self.watch {
            None => (Duration::ZERO, Some(now)),
            Some((counted, Some(since))) => (counted + now.saturating_duration_since(since), None),
            Some((counted, None)) => (counted, Some(now)),
        });
    }

    /// What the stopwatch has counted, up to `now`.
    fn counted(&self, now: Instant) -> Duration {
        match self.watch {
            Some((counted, Some(since))) => counted + now.saturating_duration_since(since),
            Some((counted, None)) => counted,
            None => Duration::ZERO,
        }
    }

    /// For the file: moments as milliseconds since 1970 (`wall` is now's), so
    /// they mean the same thing after a restart.
    fn to_json(&self, now: Instant, wall: i64) -> Value {
        let at = |i: Instant| unix_ms(now, wall, i);
        let mut out = json!({
            "stopwatch": self.watch.map(|(counted, since)| json!({ "counted_ms": counted.as_millis() as u64, "since": since.map(at) })),
            "timer_name": self.timer_name,
        });
        self.countdown.write(&mut out, ("timer", "rang"), at);
        self.focus.write(&mut out, ("focus", "focus_rang"), at);
        out
    }

    fn from_json(v: &Value, now: Instant, wall: i64) -> Self {
        let at = |ms: i64| instant_at(now, wall, ms);
        let watch = v.get("stopwatch").filter(|w| !w.is_null()).and_then(|w| Some((Duration::from_millis(w.get("counted_ms")?.as_u64()?), w.get("since").and_then(Value::as_i64).map(at))));
        let countdown = Countdown::read(v, ("timer", "rang"), now, at);
        // A name outlives its timer only while the timer's still there.
        let timer_name = v.get("timer_name").and_then(Value::as_str).filter(|_| countdown != Countdown::default()).map(str::to_string);
        Clocks { countdown, timer_name, focus: Countdown::read(v, ("focus", "focus_rang"), now, at), watch, log: FocusLog::default() }
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// `i` as milliseconds since 1970, from `now`, which is `wall` on the clock.
fn unix_ms(now: Instant, wall: i64, i: Instant) -> i64 {
    if i >= now { wall + i.duration_since(now).as_millis() as i64 } else { wall - now.duration_since(i).as_millis() as i64 }
}

/// Milliseconds since 1970 as an instant, from `now`, which is `wall` on the clock.
fn instant_at(now: Instant, wall: i64, ms: i64) -> Instant {
    let gap = ms - wall;
    if gap >= 0 { now + Duration::from_millis(gap as u64) } else { now.checked_sub(Duration::from_millis((-gap) as u64)).unwrap_or(now) }
}

/// The clock time `end` was, for a timer that's rung.
fn ended_at(end: Instant) -> String {
    let ago = Instant::now().saturating_duration_since(end).as_secs();
    // `ends_at` counts forward from now; back from a day on is the same time.
    ends_at((24 * 3600 - ago % (24 * 3600)) % (24 * 3600))
}

/// "5 min", "1 min 30 s", "1h 30m": how long a timer was set for.
fn set_for(set: Duration) -> String {
    let secs = set.as_secs();
    if secs < 3600 && !secs.is_multiple_of(60) {
        return if secs < 60 { format!("{secs} s") } else { format!("{} min {} s", secs / 60, secs % 60) };
    }
    let m = secs.div_ceil(60);
    if m < 60 { format!("{m} min") } else if m.is_multiple_of(60) { format!("{}h", m / 60) } else { format!("{}h {}m", m / 60, m % 60) }
}

/// A timer's name as it's shown: "tea" is "Tea".
fn titled(name: &str) -> String {
    let mut chars = name.trim().chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn run(op: ClockOp) -> Does {
    Does::Run(Action::Clock(op))
}

/// The timer while it runs (by its name, if it has one): the time left,
/// and the clock when it ends.
fn counting_down(end: Instant, set: Duration, ends: &str, name: Option<&str>) -> Activity {
    let mut a = Activity::new(TIMER, Kind::Countdown, name.unwrap_or("Timer"));
    a.icon = "timer".into();
    a.clock = Some(Clock::Until(end));
    a.detail = format!("{} · ends at {ends}", set_for(set));
    a.stale = set + RANG_STAYS;
    a.buttons = vec![Button::new("+1 min", "add", run(ClockOp::Countdown(1))), Button::new("Stop", "stop", run(ClockOp::CountdownStop))];
    a
}

/// The timer once it's done: it needs you, and counts how long ago.
fn rung(end: Instant, set: Duration, name: Option<&str>) -> Activity {
    let mut a = Activity::new(TIMER, Kind::Countdown, format!("{} · {}", name.unwrap_or("Timer"), set_for(set)));
    a.icon = "timer".into();
    a.phase = Phase::NeedsYou;
    a.value = "Time's up".into();
    a.detail = format!("Ended at {}", ended_at(end));
    a.stale = RANG_STAYS;
    a.buttons = vec![Button::new("+1 min", "add", run(ClockOp::Countdown(1))), Button::new("Done", "check", run(ClockOp::CountdownStop))];
    a
}

/// The focus timer while it runs: the time left, +5 min and Stop.
fn focusing(end: Instant, set: Duration, ends: &str) -> Activity {
    let mut a = Activity::new(FOCUS, Kind::Countdown, "Focus");
    a.icon = "timer".into();
    a.clock = Some(Clock::Until(end));
    a.detail = format!("{} · ends at {ends}", set_for(set));
    a.stale = set + RANG_STAYS;
    a.buttons = vec![Button::new(&format!("+{FOCUS_MORE} min"), "add", run(ClockOp::Focus(FOCUS_MORE))), Button::new("Stop", "stop", run(ClockOp::FocusStop))];
    a
}

/// The focus timer once it's done: time for a break, until you say so.
fn focus_rung(end: Instant, set: Duration) -> Activity {
    let mut a = Activity::new(FOCUS, Kind::Countdown, format!("Focus · {}", set_for(set)));
    a.icon = "timer".into();
    a.phase = Phase::NeedsYou;
    a.value = "Time's up".into();
    a.detail = format!("Take a break · ended at {}", ended_at(end));
    a.stale = RANG_STAYS;
    a.buttons = vec![Button::new(&format!("+{FOCUS_MORE} min"), "add", run(ClockOp::Focus(FOCUS_MORE))), Button::new("Done", "check", run(ClockOp::FocusStop))];
    a
}

/// The stopwatch: counting, or paused at what it counted.
fn stopwatch(c: &Clocks, now: Instant) -> Option<Activity> {
    let (_, since) = c.watch?;
    let mut a = Activity::new(STOPWATCH, Kind::State, "Stopwatch");
    a.icon = "clock".into();
    a.stale = Duration::from_secs(7 * 86_400);
    let counted = c.counted(now);
    match since {
        Some(_) => {
            a.clock = Some(Clock::Since(now.checked_sub(counted).unwrap_or(now)));
            a.buttons = vec![Button::new("Pause", "pause", run(ClockOp::Stopwatch)), Button::new("Stop", "stop", run(ClockOp::StopwatchStop))];
        }
        None => {
            a.phase = Phase::Paused;
            a.value = fmt_time(counted.as_secs_f64());
            a.detail = "Paused".into();
            a.buttons = vec![Button::new("Go on", "play", run(ClockOp::Stopwatch)), Button::new("Stop", "stop", run(ClockOp::StopwatchStop))];
        }
    }
    Some(a)
}

fn clocks_file() -> std::path::PathBuf {
    crate::paths::log_file().with_file_name("clocks.json")
}

/// `%LOCALAPPDATA%\\Project Night Sky\\focus.json`: today's focus (it stays on this PC).
fn focus_file() -> std::path::PathBuf {
    crate::paths::log_file().with_file_name("focus.json")
}

/// Writes `value` to `path` whole, or not at all.
fn keep(path: &std::path::Path, value: &Value) -> bool {
    let part = path.with_extension("json.part");
    std::fs::write(&part, value.to_string()).and_then(|_| std::fs::rename(&part, path)).is_ok()
}

impl App {
    /// A key, a wheel or a button asked something of a timer or the stopwatch.
    pub(super) fn clock(&mut self, op: ClockOp) -> Outcome {
        let now = Instant::now();
        // A quick timer or stopwatch is only ever an activity: with those off,
        // one started would run unseen.
        if matches!(op, ClockOp::Countdown(_) | ClockOp::Stopwatch) && !self.activity_shown(TIMER) {
            return Err(if self.engine.config().island.activities { "Timers are off in Settings" } else { "Live activities are off in Settings" }.into());
        }
        match op {
            ClockOp::Countdown(minutes) => {
                // More on a timer keeps its name; a new plain one has none.
                if self.clocks.countdown == Countdown::default() {
                    self.clocks.timer_name = None;
                }
                self.clocks.countdown.add(minutes, nightsky_engine::MOST_COUNTDOWN_MINUTES, now);
            }
            ClockOp::CountdownStop => {
                self.clocks.countdown.stop();
                self.clocks.timer_name = None;
            }
            ClockOp::Stopwatch => self.clocks.toggle_watch(now),
            ClockOp::StopwatchStop => self.clocks.watch = None,
            ClockOp::Focus(minutes) => {
                // A new one (not more on one running or rung) is the length set last.
                if self.clocks.focus == Countdown::default() {
                    self.focus_set_last(minutes);
                }
                self.clocks.focus.add(minutes, MOST_TIMER_MINUTES as u16, now);
            }
            ClockOp::FocusStop => {
                self.focus_ran(now);
                self.clocks.focus.stop();
            }
        }
        log::info(format!("clock: {op:?}"));
        self.clocks_changed();
        Ok(None)
    }

    /// A quick timer as typed ("timer 90s tea"): to the second, with its
    /// name, in place of any that ran before.
    pub(super) fn start_timer(&mut self, seconds: u32, name: Option<&str>) -> Outcome {
        if !self.activity_shown(TIMER) {
            return Err(if self.engine.config().island.activities { "Timers are off in Settings" } else { "Live activities are off in Settings" }.into());
        }
        self.clocks.countdown.start(seconds, nightsky_engine::MOST_COUNTDOWN_MINUTES, Instant::now());
        self.clocks.timer_name = name.map(titled).filter(|n| !n.is_empty());
        log::info(format!("clock: a timer of {seconds} s{}", if self.clocks.timer_name.is_some() { ", named" } else { "" }));
        self.clocks_changed();
        Ok(None)
    }

    /// The knob set the focus timer: a new one of `minutes` from now, or none at 0.
    pub(super) fn set_focus(&mut self, minutes: u16) {
        let now = Instant::now();
        self.focus_ran(now);
        match minutes {
            0 => self.clocks.focus.stop(),
            m => {
                let m = m.min(MOST_TIMER_MINUTES as u16);
                self.focus_set_last(m);
                self.clocks.focus.set(m, now);
            }
        }
        self.clocks_changed();
    }

    /// The focus running now ends early, at `now`: what it ran counts.
    fn focus_ran(&mut self, now: Instant) {
        if let Some((end, set)) = self.clocks.focus.running {
            let ran = set.saturating_sub(end.saturating_duration_since(now));
            self.focus_counts(local_at(Instant::now(), local_now(), now), ran);
        }
    }

    /// A session of `focused` ending at `end` (local seconds) counts today.
    fn focus_counts(&mut self, end: i64, focused: Duration) {
        self.clocks.log.add(end, focused);
        log::info(format!("focus: {} min counted", focused.as_secs() / 60));
        self.keep_focus();
    }

    /// The length set last, for the next focus offered.
    fn focus_set_last(&mut self, minutes: u16) {
        if minutes > 0 && self.clocks.log.last != minutes {
            self.clocks.log.last = minutes;
            self.keep_focus();
        }
    }

    fn keep_focus(&self) {
        if !keep(&focus_file(), &self.clocks.log.to_json()) {
            log::warn("focus: couldn't keep today's focus");
        }
    }

    /// Minutes left on the focus timer, rounded up (0 when none runs).
    pub(super) fn focus_left_minutes(&self) -> i32 {
        self.clocks.focus.ends().map_or(0, |t| (t.saturating_duration_since(Instant::now()).as_secs_f32() / 60.0).ceil() as i32)
    }

    /// The quick timer's time is up (or the timer went off early, and is set again).
    pub(super) fn countdown_due(&mut self) {
        let now = Instant::now();
        match self.clocks.countdown.running {
            Some((end, _)) if end > now + Duration::from_millis(250) => {}
            Some(_) => self.clocks.countdown.ring(),
            None => return,
        }
        self.clocks_changed();
    }

    /// The focus timer's time is up. As an activity it waits for you; with
    /// the activity off the island, a notice says so, as it always did.
    pub(super) fn focus_due(&mut self) {
        let now = Instant::now();
        match self.clocks.focus.running {
            Some((end, _)) if end > now + Duration::from_millis(250) => {}
            Some((end, set)) => {
                self.clocks.focus.ring();
                log::info("focus timer: time's up");
                self.focus_counts(local_at(now, local_now(), end), set);
                if !self.focus_is_activity() {
                    self.island.show(Show::Notice { icon: "timer".into(), title: "Focus time is up".into(), text: "Take a break".into() });
                }
            }
            None => return,
        }
        self.clocks_changed();
    }

    /// Whether the focus timer shows as a live activity, rather than as the
    /// island's own timer beside the music.
    pub(super) fn focus_is_activity(&self) -> bool {
        self.activity_shown(FOCUS)
    }

    /// When the focus timer ends, for the island's own timer: only while it
    /// isn't an activity, so it never shows twice.
    pub(super) fn focus_for_island(&self) -> Option<Instant> {
        self.clocks.focus.ends().filter(|_| !self.focus_is_activity())
    }

    /// Reads the timers and the stopwatch back after a restart.
    pub(super) fn start_clocks(&mut self) {
        let read = |path: std::path::PathBuf| std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
        let log = read(focus_file()).map(|v| FocusLog::from_json(&v)).unwrap_or_default();
        let Some(saved) = read(clocks_file()) else {
            self.clocks.log = log;
            return;
        };
        let now = Instant::now();
        self.clocks = Clocks::from_json(&saved, now, now_ms());
        self.clocks.log = log;
        // A focus that ended while Project Night Sky was away counts now: it was
        // running when kept, and has rung since.
        let was_running = saved.get("focus").is_some_and(|f| !f.is_null());
        if let (true, None, Some((end, set))) = (was_running, self.clocks.focus.running, self.clocks.focus.rang) {
            self.focus_counts(local_at(now, local_now(), end), set);
        }
        self.clocks_changed();
    }

    /// The island, the timers' alarms and the file follow what changed.
    pub(super) fn clocks_changed(&mut self) {
        let now = Instant::now();
        // A focus timer that's done waits for you only as an activity: its
        // notice has been and gone.
        if !self.focus_is_activity() {
            self.clocks.focus.rang = None;
        }
        let c = self.clocks.clone();
        let name = c.timer_name.as_deref();
        for (id, timer, alarm) in [(TIMER, c.countdown, TIMER_COUNTDOWN), (FOCUS, c.focus, TIMER_FOCUS_DONE)] {
            match (timer.running, timer.rang) {
                (Some((end, set)), _) => {
                    let ends = ends_at(end.saturating_duration_since(now).as_secs());
                    self.activity(if id == FOCUS { focusing(end, set, &ends) } else { counting_down(end, set, &ends, name) });
                    // Windows' timers go off once here; this one is set for when it ends.
                    self.later(alarm, end.saturating_duration_since(now).as_millis().clamp(1, u32::MAX as u128) as u32);
                }
                (None, Some((end, set))) => self.activity(if id == FOCUS { focus_rung(end, set) } else { rung(end, set, name) }),
                (None, None) => {
                    // SAFETY: a timer on our own window.
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), alarm);
                    }
                    self.activity_gone(id);
                }
            }
        }
        match stopwatch(&c, now) {
            Some(a) => self.activity(a),
            None => self.activity_gone(STOPWATCH),
        }
        // The island's own timer, for when the focus timer isn't an activity.
        self.push_status();
        if !keep(&clocks_file(), &c.to_json(now, now_ms())) {
            log::warn("clock: couldn't keep the timers and stopwatch for a restart");
        }
    }

    /// For the Activities ring: a timer and the stopwatch to start, when
    /// they aren't going already.
    pub(super) fn clock_entries(&self) -> Vec<nightsky_engine::ListEntry> {
        let entry = |label: &str, icon: &str, op: ClockOp| nightsky_engine::ListEntry {
            label: label.into(),
            detail: String::new(),
            icon: icon.into(),
            art: None,
            active: false,
            target: nightsky_engine::Target::Action(Action::Clock(op)),
        };
        let mut out = Vec::new();
        if !self.activity_shown(TIMER) {
            return out;
        }
        // One that rang long enough ago has gone from the island by itself.
        let rang = self.clocks.countdown.rang.is_some_and(|(end, _)| end.elapsed() < RANG_STAYS);
        if self.clocks.countdown.running.is_none() && !rang {
            out.push(entry("Timer · 5 min", "timer", ClockOp::Countdown(5)));
            out.push(entry("Timer · 25 min", "timer", ClockOp::Countdown(25)));
        }
        if self.clocks.watch.is_none() {
            out.push(entry("Stopwatch", "clock", ClockOp::Stopwatch));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10:15 on a made-up day, in local seconds.
    const DAY: i64 = 20_000;
    fn at(h: i64, m: i64) -> i64 {
        DAY * 86_400 + h * 3600 + m * 60
    }

    // The total adds up a finished session: a 25-minute focus that ended at
    // 10:15 is 10 min in the 9 o'clock hour and 15 in the 10.
    #[test]
    fn the_total_adds_up_a_finished_session() {
        let mut log = FocusLog::default();
        log.add(at(10, 15), Duration::from_secs(25 * 60));
        let today = log.today(at(10, 30));
        assert_eq!(today.len(), 11, "midnight to this hour");
        assert_eq!((today[9], today[10]), (10, 15));
        assert_eq!(today.iter().map(|m| u32::from(*m)).sum::<u32>(), 25);
        assert_eq!(log.sessions(at(10, 30)), 1);
        // A second one adds to it.
        log.add(at(11, 0), Duration::from_secs(40 * 60));
        let today = log.today(at(11, 5));
        assert_eq!(today.iter().map(|m| u32::from(*m)).sum::<u32>(), 65);
        assert_eq!((today[10], today[11]), (55, 0));
        assert_eq!(log.sessions(at(11, 5)), 2);
        // A start let go at once isn't a session.
        log.add(at(11, 6), Duration::from_secs(20));
        assert_eq!(log.sessions(at(11, 6)), 2);
    }

    #[test]
    fn a_new_day_starts_afresh_and_keeps_the_last_length() {
        let mut log = FocusLog { last: 40, ..FocusLog::default() };
        log.add(at(9, 0), Duration::from_secs(30 * 60));
        // The next day, nothing yet; then only its own part of one that
        // ran over midnight.
        let tomorrow = at(9, 0) + 86_400;
        assert_eq!(log.today(tomorrow), Vec::<u8>::new());
        assert_eq!(log.sessions(tomorrow), 0);
        log.add(DAY * 86_400 + 86_400 + 10 * 60, Duration::from_secs(30 * 60));
        assert_eq!(log.today(tomorrow), {
            let mut v = vec![0; 10];
            v[0] = 10;
            v
        });
        assert_eq!(log.last, 40);
    }

    #[test]
    fn todays_focus_survives_a_restart() {
        let mut log = FocusLog { last: 35, ..FocusLog::default() };
        log.add(at(14, 20), Duration::from_secs(50 * 60));
        assert_eq!(FocusLog::from_json(&log.to_json()), log);
        assert_eq!(FocusLog::from_json(&json!({})), FocusLog::default());
    }

    #[test]
    fn more_minutes_go_onto_the_timer_that_runs() {
        let now = Instant::now();
        let mut c = Countdown::default();
        c.add(5, 1440, now);
        assert_eq!(c.running, Some((now + Duration::from_secs(300), Duration::from_secs(300))));
        c.add(1, 1440, now + Duration::from_secs(60));
        assert_eq!(c.running, Some((now + Duration::from_secs(360), Duration::from_secs(360))), "+1 min on the end");
        c.ring();
        assert!(c.running.is_none() && c.rang.is_some());
        // +1 min once it's rung is a new minute from now.
        let later = now + Duration::from_secs(400);
        c.add(1, 1440, later);
        assert_eq!((c.running, c.rang), (Some((later + Duration::from_secs(60), Duration::from_secs(60))), None));
    }

    #[test]
    fn the_focus_timer_takes_five_more_minutes_up_to_its_longest() {
        let now = Instant::now();
        let mut f = Countdown::default();
        f.set(25, now);
        assert_eq!(f.ends(), Some(now + Duration::from_secs(25 * 60)));
        f.add(FOCUS_MORE, 240, now + Duration::from_secs(60));
        assert_eq!(f.running, Some((now + Duration::from_secs(30 * 60), Duration::from_secs(30 * 60))), "+5 min on the end");
        // Never past its longest from now.
        f.set(238, now);
        f.add(FOCUS_MORE, 240, now);
        assert_eq!(f.ends(), Some(now + Duration::from_secs(240 * 60)));
        // The knob setting it again starts it afresh, and Stop clears it, rung or not.
        f.ring();
        f.set(10, now);
        assert_eq!((f.ends(), f.rang), (Some(now + Duration::from_secs(600)), None));
        f.ring();
        f.stop();
        assert_eq!(f, Countdown::default());
    }

    #[test]
    fn the_focus_timer_is_an_activity_with_five_more_minutes_and_stop() {
        let end = Instant::now() + Duration::from_secs(25 * 60);
        let a = focusing(end, Duration::from_secs(25 * 60), "18:40");
        assert_eq!((a.id.as_str(), a.kind, a.phase, a.title.as_str(), a.detail.as_str()), (FOCUS, Kind::Countdown, Phase::Running, "Focus", "25 min · ends at 18:40"));
        assert_eq!(a.clock, Some(Clock::Until(end)), "it counts down");
        assert_eq!(a.buttons.iter().map(|b| (b.label.as_str(), b.does.clone())).collect::<Vec<_>>(), [("+5 min", run(ClockOp::Focus(5))), ("Stop", run(ClockOp::FocusStop))]);
        let done = focus_rung(Instant::now(), Duration::from_secs(25 * 60));
        assert_eq!((done.phase, done.title.as_str(), done.value.as_str()), (Phase::NeedsYou, "Focus · 25 min", "Time's up"));
        assert!(done.detail.starts_with("Take a break · ended at "), "{}", done.detail);
        assert_eq!(done.buttons[1].does, run(ClockOp::FocusStop));
    }

    #[test]
    fn the_stopwatch_pauses_and_goes_on_where_it_was() {
        let t0 = Instant::now();
        let mut c = Clocks::default();
        c.toggle_watch(t0);
        assert_eq!(c.counted(t0 + Duration::from_secs(10)), Duration::from_secs(10));
        c.toggle_watch(t0 + Duration::from_secs(10));
        assert_eq!(c.counted(t0 + Duration::from_secs(99)), Duration::from_secs(10), "paused, it holds");
        let paused = stopwatch(&c, t0 + Duration::from_secs(99)).unwrap();
        assert_eq!((paused.phase, paused.value.as_str(), paused.buttons[0].label.as_str()), (Phase::Paused, "0:10", "Go on"));
        c.toggle_watch(t0 + Duration::from_secs(100));
        assert_eq!(c.counted(t0 + Duration::from_secs(105)), Duration::from_secs(15));
    }

    #[test]
    fn a_timer_that_is_done_needs_you_and_says_how_long_it_was() {
        let a = rung(Instant::now(), Duration::from_secs(300), None);
        assert_eq!((a.phase, a.title.as_str(), a.value.as_str()), (Phase::NeedsYou, "Timer · 5 min", "Time's up"));
        assert_eq!(a.buttons[1].does, Does::Run(Action::Clock(ClockOp::CountdownStop)));
        let running = counting_down(Instant::now() + Duration::from_secs(90), Duration::from_secs(5400), "18:40", None);
        assert_eq!(running.detail, "1h 30m · ends at 18:40");
        assert_eq!(set_for(Duration::from_secs(7200)), "2h");
    }

    // "timer 10 tea" makes a timer named Tea, kept to the second it was typed,
    // and its name lasts across a restart and as it rings.
    #[test]
    fn timer_10_tea_makes_a_timer_named_tea() {
        let now = Instant::now();
        let mut c = Clocks::default();
        c.countdown.start(600, 1440, now);
        c.timer_name = Some(titled("tea"));
        let end = c.countdown.ends().unwrap();
        let a = counting_down(end, Duration::from_secs(600), "18:40", c.timer_name.as_deref());
        assert_eq!((a.title.as_str(), a.detail.as_str()), ("Tea", "10 min · ends at 18:40"));
        assert_eq!(rung(end, Duration::from_secs(600), Some("Tea")).title, "Tea · 10 min");
        assert_eq!(counting_down(end, Duration::from_secs(600), "18:40", None).title, "Timer", "a plain one is a Timer");
        // To the second: 90 s is 90 s, not two minutes.
        let mut s = Countdown::default();
        s.start(90, 1440, now);
        assert_eq!(s.running, Some((now + Duration::from_secs(90), Duration::from_secs(90))));
        assert_eq!((set_for(Duration::from_secs(90)), set_for(Duration::from_secs(45))), ("1 min 30 s".into(), "45 s".into()));
        // Kept across a restart, while the timer is.
        let wall = 1_800_000_000_000;
        let saved = c.to_json(now, wall);
        assert_eq!(Clocks::from_json(&saved, now, wall).timer_name.as_deref(), Some("Tea"));
        c.countdown.stop();
        assert_eq!(Clocks::from_json(&c.to_json(now, wall), now, wall).timer_name, None, "no timer, no name");
    }

    #[test]
    fn all_of_them_carry_on_across_a_restart() {
        let now = Instant::now();
        let mut c = Clocks::default();
        c.countdown.add(10, 1440, now);
        c.focus.set(25, now);
        c.toggle_watch(now - Duration::from_secs(30));
        let wall = 1_800_000_000_000;
        let saved = c.to_json(now, wall);
        assert!(saved["timer"].is_object() && saved["focus"].is_object() && saved["rang"].is_null(), "the quick timer keeps its old names: {saved}");
        let back = Clocks::from_json(&saved, now, wall);
        let close = |a: Instant, b: Instant| a.saturating_duration_since(b).max(b.saturating_duration_since(a)) < Duration::from_millis(5);
        let (end, set) = back.countdown.running.unwrap();
        assert!(close(end, now + Duration::from_secs(600)));
        assert_eq!(set, Duration::from_secs(600));
        assert!(close(back.focus.ends().unwrap(), now + Duration::from_secs(1500)));
        let counted = back.counted(now).as_secs_f64();
        assert!((counted - 30.0).abs() < 0.05, "{counted}");
        // A timer that ended while Project Night Sky was away has rung by the time it's back.
        let away = Clocks::from_json(&saved, now + Duration::from_secs(1600), wall + 1_600_000);
        assert!(away.countdown.running.is_none() && away.countdown.rang.is_some());
        assert!(away.focus.running.is_none() && away.focus.rang.is_some());
        // A file from before the focus timer was kept reads as none.
        let old = Clocks::from_json(&json!({ "timer": null, "rang": null, "stopwatch": null }), now, wall);
        assert_eq!(old.focus, Countdown::default());
    }
}
