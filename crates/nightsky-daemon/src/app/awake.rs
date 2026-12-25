//! Keep awake: the PC and its screen stay on until you say so, for a while,
//! or for as long as a program runs. Windows' own power request does it, so
//! nothing here works meanwhile but one timer, or a wait on the program. A
//! small mark on the island says until when; it's a live activity too, kept
//! to the dashboard, with Stop. It ends by itself on a low battery, and says
//! so, and is let go when Project Night Sky is paused or ends.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use nightsky_engine::{Action, AwakeOp, MOST_AWAKE_MINUTES};
use nightsky_win::awake::{Following, Held};
use nightsky_win::power;
use windows::Win32::UI::WindowsAndMessaging::KillTimer;

use super::actions::Outcome;
use super::activities::{Activity, Button, Does, Kind};
use super::{App, TIMER_AWAKE, WM_APP_LET_SLEEP};
use crate::island::time::ends_at;
use crate::island::{AwakeState, Show, Tone};
use crate::log;

const ID: &str = "awake:on";
/// What the button on its activity adds.
const MORE: u16 = 60;
/// Programs offered in Quick Settings.
const OFFERED: usize = 4;

/// The PC is kept awake now: Project Night Sky's own idle clock stays away as well.
static ON: AtomicBool = AtomicBool::new(false);

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Until when.
#[derive(Clone, Debug, PartialEq)]
enum Until {
    /// You turn it off.
    You,
    At(Instant),
    /// The program with this file name ends; and what it's called.
    Ends { exe: String, name: String },
}

impl Until {
    /// Beside the cup on the island: "until 23:40".
    fn mark(&self, now: Instant) -> String {
        match self {
            Until::You => "On".into(),
            Until::At(end) => format!("until {}", clock(*end, now)),
            Until::Ends { name, .. } => format!("with {}", short(name)),
        }
    }

    /// On its tile and in the dashboard.
    fn words(&self, now: Instant) -> String {
        match self {
            Until::You => "Until you turn it off".into(),
            Until::At(end) => format!("Until {}", clock(*end, now)),
            Until::Ends { name, .. } => format!("While {name} runs"),
        }
    }
}

fn clock(end: Instant, now: Instant) -> String {
    ends_at(end.saturating_duration_since(now).as_secs())
}

/// A program's name, no longer than the mark has room for.
fn short(name: &str) -> String {
    if name.chars().count() <= 14 { name.into() } else { format!("{}…", name.chars().take(13).collect::<String>().trim_end()) }
}

/// What's asked for, worked out: on until then, or off.
fn wanted(op: &AwakeOp, now: Instant, held: Option<&Until>, minutes: u16) -> Option<Until> {
    let minutes_from = |from: Instant, m: u16| Until::At((from + Duration::from_secs(u64::from(m) * 60)).min(now + Duration::from_secs(u64::from(MOST_AWAKE_MINUTES) * 60)));
    match op {
        AwakeOp::Toggle if held.is_some() => None,
        AwakeOp::Toggle if minutes > 0 => Some(minutes_from(now, minutes)),
        AwakeOp::Toggle | AwakeOp::On => Some(Until::You),
        AwakeOp::Off => None,
        AwakeOp::For(m) => Some(minutes_from(now, *m)),
        // Longer than it was, or from now when it had no end to move.
        AwakeOp::More(m) => match held {
            Some(Until::At(end)) => Some(minutes_from((*end).max(now), *m)),
            _ => Some(minutes_from(now, *m)),
        },
        // The program is found by whoever asks.
        AwakeOp::While(_) => held.cloned(),
    }
}

/// How long until it ends by itself, if a time does it.
fn left(until: &Until, now: Instant) -> Option<Duration> {
    if let Until::At(end) = until { Some(end.saturating_duration_since(now)) } else { None }
}

/// On battery, and at or under the mark.
fn too_low(battery: Option<(u8, bool)>, mark: u8) -> bool {
    battery.is_some_and(|(percent, on_charger)| !on_charger && percent <= mark)
}

/// The battery now: (percent, on the charger). None without one.
fn battery() -> Option<(u8, bool)> {
    if !power::has_battery() {
        return None;
    }
    power::charge().map(|c| (c.percent, c.on_charger))
}

#[derive(Default)]
pub(super) struct Awake {
    held: Option<(Until, Held)>,
    following: Option<Following>,
}

fn run(op: AwakeOp) -> Does {
    Does::Run(Action::Awake(op))
}

/// In the dashboard and the dial's ring only: on the island it's the mark.
fn activity(until: &Until, screen: bool, now: Instant) -> Activity {
    let mut a = Activity::new(ID, Kind::State, "Keep awake");
    a.icon = "awake".into();
    a.prominent = false;
    a.stale = Duration::from_secs(7 * 86_400);
    a.value = "On".into();
    a.detail = if screen { until.words(now) } else { format!("{} · the screen may sleep", until.words(now)) };
    if matches!(until, Until::At(_)) {
        a.buttons.push(Button::new("+1 hour", "add", run(AwakeOp::More(MORE))));
    }
    a.buttons.push(Button::new("Stop", "stop", run(AwakeOp::Off)));
    a
}

impl App {
    /// A key, a wheel, Quick Settings or a button asked for it.
    pub(super) fn keep_awake(&mut self, op: &AwakeOp) -> Outcome {
        let now = Instant::now();
        let settings = self.engine.config().awake.clone();
        let until = match op {
            AwakeOp::While(exe) => {
                let (exe, name) = self.awake_app(exe.as_deref())?;
                Some(Until::Ends { exe, name })
            }
            _ => wanted(op, now, self.awake.held.as_ref().map(|(u, _)| u), settings.minutes),
        };
        let Some(until) = until else {
            if self.awake.held.is_some() {
                self.let_sleep("off");
                self.island.show(Show::Did { icon: "awake".into(), label: "The PC may sleep again".into() });
            }
            return Ok(None);
        };
        if self.paused() {
            return Err("Project Night Sky is paused".into());
        }
        if let Some((percent, _)) = battery().filter(|b| too_low(Some(*b), settings.low_battery)) {
            return Err(format!("The battery is at {percent}%. Plug in the charger first"));
        }
        // Followed before the PC is held: one that has just ended holds nothing.
        let following = match &until {
            Until::Ends { exe, name } => {
                let hwnd = self.hwnd.0 as isize;
                let told = move || {
                    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
                    // SAFETY: posts to our own window; a closed one only fails.
                    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd as *mut _)), WM_APP_LET_SLEEP, WPARAM(0), LPARAM(0)) };
                };
                Some(nightsky_win::awake::follow(exe, told).ok_or(format!("{name} isn't running"))?)
            }
            _ => None,
        };
        let mut held = match self.awake.held.take() {
            Some((_, held)) => held,
            None => Held::new(settings.screen, "Keep awake is on in Project Night Sky").map_err(|e| {
                log::warn(format!("awake: Windows refused ({e})"));
                "Windows didn't allow it".to_string()
            })?,
        };
        held.set_screen(settings.screen);
        self.awake.held = Some((until, held));
        self.awake.following = following;
        ON.store(true, Ordering::Relaxed);
        log::info(format!("awake: {}", match op { AwakeOp::While(_) => "while a program runs".into(), op => format!("{op:?}") }));
        self.awake_changed();
        let words = self.awake.held.as_ref().map(|(u, _)| u.words(now)).unwrap_or_default();
        self.island.show(Show::Chip { icon: "awake".into(), label: format!("Staying awake · {}", lower(&words)), tone: Tone::Good });
        Ok(None)
    }

    /// The program asked for, by its file name, or the one in front: its file
    /// name and what it's called.
    fn awake_app(&mut self, exe: Option<&str>) -> std::result::Result<(String, String), String> {
        let exe = match exe {
            Some(exe) => exe.to_string(),
            None => self.focus.front.exe.clone(),
        };
        // The desktop and the taskbar are File Explorer, which always runs.
        if exe.is_empty() || exe.eq_ignore_ascii_case("explorer.exe") {
            return Err("Open the app you want first".into());
        }
        let name = self.app_name(&exe);
        Ok((exe, name))
    }

    /// Lets the PC sleep again, saying nothing.
    pub(super) fn let_sleep(&mut self, why: &str) {
        self.awake.following = None;
        if self.awake.held.take().is_none() {
            return;
        }
        ON.store(false, Ordering::Relaxed);
        log::info(format!("awake: let go ({why})"));
        self.awake_changed();
    }

    /// The island's mark, the activity, the tile and the timer follow.
    fn awake_changed(&mut self) {
        let now = Instant::now();
        match self.awake.held.as_ref().map(|(until, held)| (until.clone(), held.screen())) {
            Some((until, screen)) => {
                match &until {
                    Until::At(end) => self.later(TIMER_AWAKE, end.saturating_duration_since(now).as_millis().clamp(1, u32::MAX as u128) as u32),
                    _ => self.stop_awake_timer(),
                }
                self.island.show(Show::Awake(Some(until.mark(now))));
                self.activity(activity(&until, screen, now));
            }
            None => {
                self.stop_awake_timer();
                self.island.show(Show::Awake(None));
                self.activity_gone(ID);
            }
        }
        self.dock_status();
    }

    fn stop_awake_timer(&self) {
        // SAFETY: a timer on our own window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_AWAKE);
        }
    }

    /// Its time is up; or the timer went off early, or the PC slept, and it's
    /// set again for what's left.
    pub(super) fn awake_due(&mut self) {
        match self.awake.held.as_ref().and_then(|(until, _)| left(until, Instant::now())) {
            Some(left) if left > Duration::from_millis(250) => self.later(TIMER_AWAKE, left.as_millis().clamp(1, u32::MAX as u128) as u32),
            Some(_) => {
                self.let_sleep("its time is up");
                self.island.show(Show::Chip { icon: "awake".into(), label: "Time's up · the PC may sleep again".into(), tone: Tone::Plain });
            }
            None => {}
        }
    }

    /// The program it was for has ended.
    pub(super) fn awake_app_ended(&mut self) {
        // One asked for since is another matter: its own word comes later.
        if self.awake.following.as_ref().is_some_and(|f| !f.done()) {
            return;
        }
        if let Some(Until::Ends { name, .. }) = self.awake.held.as_ref().map(|(until, _)| until.clone()) {
            self.let_sleep("its program ended");
            self.island.show(Show::Chip { icon: "awake".into(), label: format!("{name} closed · the PC may sleep again"), tone: Tone::Plain });
        }
    }

    /// The battery or the charger changed.
    pub(super) fn awake_battery(&mut self) {
        if self.awake.held.is_none() {
            return;
        }
        let now = battery();
        if too_low(now, self.engine.config().awake.low_battery) {
            let percent = now.map_or(0, |b| b.0);
            self.let_sleep("the battery is low");
            self.island.show(Show::Notice { icon: "battery".into(), title: "Keep awake ended".into(), text: format!("Battery at {percent}%, the PC may sleep") });
        }
    }

    /// Settings changed: the screen follows at once, and the low mark counts now.
    pub(super) fn awake_settings_changed(&mut self) {
        let screen = self.engine.config().awake.screen;
        let changed = match &mut self.awake.held {
            Some((_, held)) if held.screen() != screen => {
                held.set_screen(screen);
                true
            }
            _ => false,
        };
        if changed {
            self.awake_changed();
        }
        self.awake_battery();
    }

    /// For Quick Settings: until when, and the programs open now.
    pub(super) fn awake_state(&self, open: Vec<String>) -> AwakeState {
        let mut apps: Vec<(String, String)> = Vec::new();
        for exe in open {
            if !exe.eq_ignore_ascii_case("explorer.exe") && !apps.iter().any(|(e, _)| e.eq_ignore_ascii_case(&exe)) {
                let name = self.app_name(&exe);
                apps.push((exe, name));
            }
        }
        apps.truncate(OFFERED);
        let until = self.awake.held.as_ref().map(|(u, _)| u);
        AwakeState {
            offered: true,
            until: until.map(|u| match u {
                Until::You => "On".into(),
                Until::At(_) => u.words(Instant::now()),
                Until::Ends { name, .. } => format!("With {name}"),
            }),
            by_hand: matches!(until, Some(Until::You)),
            with: until.and_then(|u| if let Until::Ends { exe, .. } = u { Some(exe.clone()) } else { None }),
            apps,
        }
    }
}

/// "Until 23:40" in the middle of a line.
fn lower(words: &str) -> String {
    let mut chars = words.chars();
    chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(now: Instant, minutes: u64) -> Option<Until> {
        Some(Until::At(now + Duration::from_secs(minutes * 60)))
    }

    #[test]
    fn the_key_turns_it_on_as_settings_say_and_off_again() {
        let now = Instant::now();
        assert_eq!(wanted(&AwakeOp::Toggle, now, None, 0), Some(Until::You));
        assert_eq!(wanted(&AwakeOp::Toggle, now, None, 90), at(now, 90));
        for held in [Until::You, at(now, 5).unwrap(), Until::Ends { exe: "a.exe".into(), name: "A".into() }] {
            assert_eq!(wanted(&AwakeOp::Toggle, now, Some(&held), 90), None, "on in any way, the key turns it off");
            assert_eq!(wanted(&AwakeOp::Off, now, Some(&held), 90), None);
            assert_eq!(wanted(&AwakeOp::On, now, Some(&held), 90), Some(Until::You));
        }
    }

    #[test]
    fn for_two_hours_is_from_now_and_an_hour_more_from_its_end() {
        let now = Instant::now();
        let held = at(now, 60).unwrap();
        assert_eq!(wanted(&AwakeOp::For(120), now, Some(&held), 0), at(now, 120), "not three");
        assert_eq!(wanted(&AwakeOp::More(60), now, Some(&held), 0), at(now, 120));
        assert_eq!(wanted(&AwakeOp::More(60), now, Some(&Until::You), 0), at(now, 60));
        let long = at(now, 23 * 60 + 30).unwrap();
        assert_eq!(wanted(&AwakeOp::More(60), now, Some(&long), 0), at(now, 24 * 60), "never past a day");
    }

    #[test]
    fn after_a_sleep_only_whats_left_is_waited_for() {
        let now = Instant::now();
        let held = at(now, 60).unwrap();
        let minutes = |m: u64| now + Duration::from_secs(m * 60);
        assert_eq!(left(&held, minutes(45)), Some(Duration::from_secs(15 * 60)));
        assert_eq!(left(&held, minutes(90)), Some(Duration::ZERO), "it slept past its end");
        assert_eq!(left(&Until::You, now), None);
    }

    #[test]
    fn a_low_battery_ends_it_and_the_charger_doesnt() {
        assert!(too_low(Some((20, false)), 20) && too_low(Some((3, false)), 20));
        assert!(!too_low(Some((21, false)), 20), "over the mark");
        assert!(!too_low(Some((5, true)), 20), "charging");
        assert!(!too_low(None, 20), "a desktop PC has none");
    }

    #[test]
    fn the_mark_says_until_when() {
        let now = Instant::now();
        assert_eq!(Until::You.mark(now), "On");
        assert_eq!(at(now, 60).unwrap().mark(now), format!("until {}", ends_at(3600)));
        let blender = Until::Ends { exe: "blender.exe".into(), name: "Blender".into() };
        assert_eq!((blender.mark(now).as_str(), blender.words(now).as_str()), ("with Blender", "While Blender runs"));
        assert_eq!(short("Adobe After Effects 2026"), "Adobe After E…");
        assert_eq!(lower("Until 23:40"), "until 23:40");
    }

    #[test]
    fn its_activity_keeps_to_the_dashboard_with_stop_on_it() {
        let now = Instant::now();
        let a = activity(&at(now, 60).unwrap(), true, now);
        assert!(!a.prominent, "the island has the mark instead");
        assert_eq!(a.buttons.iter().map(|b| b.label.as_str()).collect::<Vec<_>>(), ["+1 hour", "Stop"]);
        let a = activity(&Until::You, false, now);
        assert_eq!(a.buttons.len(), 1, "no hour to add to no end");
        assert!(a.detail.contains("the screen may sleep"));
    }
}
