//! What the dial is used for, counted per day, so its wheels can be arranged
//! by real use. It stays on this PC in `%LOCALAPPDATA%\Project Night Sky\usage.json` and
//! is never sent anywhere. It holds only the names of controls and items and
//! where they were used (the context and the app's name): no window titles,
//! page addresses or typed text. Days older than [`KEEP_DAYS`] drop off.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use nightsky_engine::{Effect, TurnKind};
use serde_json::{Value, json};
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::paths;

/// Turns of one thing this close together are one turn.
const ONE_TURN: Duration = Duration::from_millis(1500);
/// The volume turned this soon after a dial function ended: maybe it ended
/// sooner than you thought.
const SURPRISE: Duration = Duration::from_secs(2);

/// What the engine did, read for the counts: which keys, wheel items, turns
/// and dial functions were used, and how each function ended.
#[derive(Default)]
pub struct Tally {
    pub usage: Usage,
    /// What last reached the engine: "click", "key", "turn", "window", "time".
    pub cause: &'static str,
    turning: Option<(String, Instant)>,
    adjusting: Option<String>,
    ended: Option<(String, Instant)>,
    wheel_open: bool,
}

impl Tally {
    pub fn new(on: bool) -> Self {
        Self { usage: Usage::load(on), cause: "key", ..Self::default() }
    }

    /// Counts what one batch of effects says was used, at `place` (the
    /// context and app, as the island names them).
    pub fn effects(&mut self, place: &str, effects: &[Effect]) {
        if !self.usage.on() {
            return;
        }
        let chose = effects.contains(&Effect::WheelChose);
        let by = if chose { "wheel" } else { "key" };
        for effect in effects {
            match effect {
                Effect::Wheel(view) => {
                    let name = if view.typing.is_some() { "Type" } else { view.title.as_str() };
                    if chose {
                        // An item that opens another wheel or ring.
                        self.usage.count(key(place, &format!("wheel: {name}")));
                    } else if !self.wheel_open {
                        self.usage.count(key(place, &format!("open: {name}")));
                    }
                    self.wheel_open = true;
                }
                Effect::WheelClosed => self.wheel_open = false,
                Effect::Did { label, .. } => self.usage.count(key(place, &format!("{by}: {label}"))),
                Effect::ListWanted { title, .. } => self.usage.count(key(place, &format!("{by}: {title}"))),
                Effect::Unavailable { label } => self.usage.count(key(place, &format!("can't: {label}"))),
                Effect::Adjusting { label, .. } => {
                    self.usage.count(key(place, &format!("function: {label}")));
                    self.adjusting = Some(label.clone());
                }
                Effect::AdjustClosed => {
                    if let Some(label) = self.adjusting.take() {
                        self.usage.count(key(place, &format!("{label} ended by {}", self.cause)));
                        self.ended = Some((label, Instant::now()));
                    }
                }
                Effect::Turned { label, kind, .. } if *kind != TurnKind::Adjust => {
                    let again = self.turning.as_ref().is_some_and(|(l, at)| l == label && at.elapsed() < ONE_TURN);
                    if !again {
                        self.usage.count(key(place, &format!("turn: {label}")));
                    }
                    self.turning = Some((label.clone(), Instant::now()));
                    if *kind == TurnKind::Volume {
                        if let Some((ended, _)) = self.ended.take().filter(|(_, at)| at.elapsed() < SURPRISE) {
                            self.usage.count(key(place, &format!("volume right after {ended} ended")));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// How many days are kept.
pub const KEEP_DAYS: i64 = 90;
/// Counts reach the file at most this often (and when Project Night Sky stops).
const SAVE_EVERY: Duration = Duration::from_secs(60);

/// The counts, by day ("2026-11-20"), then by what was used.
#[derive(Default)]
pub struct Usage {
    days: BTreeMap<String, BTreeMap<String, u64>>,
    on: bool,
    dirty: bool,
    saved: Option<Instant>,
}

/// One thing counted: where, and what.
pub fn key(place: &str, what: &str) -> String {
    format!("{place} | {what}")
}

impl Usage {
    /// What was counted before, if counting is on.
    pub fn load(on: bool) -> Self {
        let mut usage = Self { on, ..Self::default() };
        if on {
            if let Some(days) = fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v.get("days").cloned()) {
                usage.days = serde_json::from_value(days).unwrap_or_default();
            }
        }
        usage
    }

    pub fn on(&self) -> bool {
        self.on
    }

    /// Counting switched on or off in Settings. Off forgets nothing on disk:
    /// Clear does that.
    pub fn set_on(&mut self, on: bool) {
        if on && !self.on {
            *self = Self::load(true);
        } else if !on && self.on {
            self.save();
            self.on = false;
            self.days.clear();
        }
    }

    /// One more use of `key` today.
    pub fn count(&mut self, key: String) {
        if !self.on {
            return;
        }
        *self.days.entry(today()).or_default().entry(key).or_insert(0) += 1;
        self.dirty = true;
        if self.saved.is_none_or(|at| at.elapsed() >= SAVE_EVERY) {
            self.save();
        }
    }

    /// Everything counted, the most used first, over the days kept.
    pub fn top(&self, n: usize) -> Vec<(String, u64)> {
        let mut total: BTreeMap<&str, u64> = BTreeMap::new();
        for day in self.days.values() {
            for (k, c) in day {
                *total.entry(k).or_insert(0) += c;
            }
        }
        let mut list: Vec<(String, u64)> = total.into_iter().map(|(k, c)| (k.to_string(), c)).collect();
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        list.truncate(n);
        list
    }

    /// For `nightsky usage` and Settings.
    pub fn report(&self, n: usize) -> Value {
        let top: Vec<Value> = self.top(n).into_iter().map(|(k, c)| json!({ "what": k, "count": c })).collect();
        json!({
            "type": "usage",
            "on": self.on,
            "days": self.days.len(),
            "since": self.days.keys().next(),
            "top": top,
            "file": file().display().to_string(),
        })
    }

    /// Forgets every count, on disk too.
    pub fn clear(&mut self) {
        self.days.clear();
        self.dirty = false;
        let _ = fs::remove_file(file());
    }

    /// Writes what changed, keeping only the days kept.
    pub fn save(&mut self) {
        self.saved = Some(Instant::now());
        if !self.dirty || !self.on {
            return;
        }
        self.dirty = false;
        prune(&mut self.days, &today());
        let text = json!({ "version": 1, "days": self.days }).to_string();
        let path = file();
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        // Written whole, then moved into place, so a crash never leaves half a file.
        let part = path.with_extension("json.part");
        if fs::write(&part, text).and_then(|_| fs::rename(&part, &path)).is_err() {
            crate::log::warn(format!("usage: cannot write {}", path.display()));
        }
    }
}

/// `%LOCALAPPDATA%\\Project Night Sky\\usage.json`.
pub fn file() -> PathBuf {
    paths::log_file().with_file_name("usage.json")
}

fn today() -> String {
    // SAFETY: plain call with no arguments.
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

/// Drops days more than [`KEEP_DAYS`] before `today`, and any that don't read as a date.
fn prune(days: &mut BTreeMap<String, BTreeMap<String, u64>>, today: &str) {
    let Some(now) = day_number(today) else { return };
    days.retain(|d, _| day_number(d).is_some_and(|n| now - n < KEEP_DAYS));
}

/// Days since 1970-01-01 for "YYYY-MM-DD" (the civil calendar).
fn day_number(date: &str) -> Option<i64> {
    let mut parts = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_counts_what_was_used_and_how_a_function_ended() {
        let mut t = Tally { usage: Usage { on: true, saved: Some(Instant::now()), ..Usage::default() }, cause: "key", ..Tally::default() };
        let view = |title: &str| Effect::Wheel(nightsky_engine::WheelView { title: title.into(), ..Default::default() });
        // A wheel opens, the highlight moves twice, Tabs is chosen and turned.
        t.effects("Browser", &[view("Browser")]);
        t.effects("Browser", &[view("Browser")]);
        t.effects("Browser", &[Effect::WheelClosed, Effect::WheelChose, Effect::Adjusting { label: "Tabs".into(), icon: "next_tab".into(), action: nightsky_engine::Action::None }]);
        t.effects("Browser", &[Effect::Turned { label: "Tabs".into(), icon: String::new(), kind: TurnKind::Adjust, right: true }]);
        t.cause = "window";
        t.effects("Browser", &[Effect::AdjustClosed]);
        // Two notches of volume at once are one turn, and right after the end.
        let volume = Effect::Turned { label: "Volume".into(), icon: String::new(), kind: TurnKind::Volume, right: true };
        t.effects("Browser", std::slice::from_ref(&volume));
        t.effects("Browser", &[volume]);
        t.effects("Work · Claude", &[Effect::Did { label: "Undo".into(), icon: String::new() }]);
        let mut top: Vec<(String, u64)> = t.usage.top(20);
        top.sort();
        assert_eq!(
            top,
            [
                ("Browser | Tabs ended by window".to_string(), 1),
                ("Browser | function: Tabs".to_string(), 1),
                ("Browser | open: Browser".to_string(), 1),
                ("Browser | turn: Volume".to_string(), 1),
                ("Browser | volume right after Tabs ended".to_string(), 1),
                ("Work · Claude | key: Undo".to_string(), 1),
            ]
        );
    }

    #[test]
    fn days_count_as_the_calendar_does() {

        assert_eq!(day_number("1970-01-01"), Some(0));
        assert_eq!(day_number("2026-11-20").zip(day_number("2026-08-22")).map(|(a, b)| a - b), Some(90));
        assert_eq!(day_number("2024-03-01").zip(day_number("2024-02-28")).map(|(a, b)| a - b), Some(2));
        assert_eq!(day_number("not a day"), None);
    }

    #[test]
    fn only_ninety_days_are_kept() {
        let mut days = BTreeMap::new();
        for d in ["2026-08-22", "2026-08-23", "2026-11-20", "junk"] {
            days.insert(d.to_string(), BTreeMap::from([("x".to_string(), 1)]));
        }
        prune(&mut days, "2026-11-20");
        assert_eq!(days.keys().map(String::as_str).collect::<Vec<_>>(), ["2026-08-23", "2026-11-20"]);
    }

    #[test]
    fn the_most_used_come_first_over_every_day() {
        let mut u = Usage { on: true, saved: Some(Instant::now()), ..Usage::default() };
        u.days.insert("2026-11-19".into(), BTreeMap::from([("Browser | wheel: Tabs".into(), 3), ("Work | key: Undo".into(), 5)]));
        u.days.insert("2026-11-20".into(), BTreeMap::from([("Browser | wheel: Tabs".into(), 4)]));
        assert_eq!(u.top(2), [("Browser | wheel: Tabs".to_string(), 7), ("Work | key: Undo".to_string(), 5)]);
        // Off, nothing is counted.
        u.on = false;
        u.count(key("Work", "key: Undo"));
        assert_eq!(u.top(9).len(), 2);
    }
}
