//! Island sources: what Windows reports by itself, and the switches for it.

use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

use nightsky_win::power;

use super::App;
use super::activities::{Activity, Button, Does, Kind};
use super::sound::watch_volume;
use super::work::Job;
use crate::island::{Island, Phase, Show, Tone};
use crate::log;

/// Which island sources show, switched live from the settings.
#[derive(Default)]
pub(super) struct Signals {
    clipboard: AtomicBool,
    dots: Mutex<Dots>,
    pub(super) bluetooth: AtomicBool,
    pub(super) caps_lock: AtomicBool,
    pub(super) num_lock: AtomicBool,
    pub(super) brightness: AtomicBool,
    battery: AtomicBool,
}

/// The microphone and camera dots: whether they're wanted, and what's in use.
#[derive(Clone, Copy, Default)]
struct Dots {
    wanted: bool,
    mic: bool,
    camera: bool,
}

impl Signals {
    pub(super) fn set(&self, s: &nightsky_engine::IslandSettings) {
        let on = |flag: &AtomicBool, value: bool| flag.store(s.enabled && value, Ordering::Release);
        on(&self.clipboard, s.clipboard);
        // The island itself knows whether it's on, and keeps them for when it is.
        self.dots.lock().unwrap_or_else(|p| p.into_inner()).wanted = s.privacy_dots;
        on(&self.bluetooth, s.bluetooth);
        on(&self.caps_lock, s.caps_lock);
        on(&self.num_lock, s.num_lock);
        on(&self.brightness, s.brightness);
        on(&self.battery, s.battery);
    }

    /// What's in use, as Windows says it now; whether the dots are wanted.
    fn in_use(&self, state: &nightsky_win::privacy::State) -> bool {
        let mut dots = self.dots.lock().unwrap_or_else(|p| p.into_inner());
        (dots.mic, dots.camera) = (state.mic, state.camera);
        dots.wanted
    }

    /// Shows the dots as they should be now, whichever changed last: what's in
    /// use, or the setting.
    pub(super) fn show_dots(&self, show: impl FnOnce(Show)) {
        let dots = self.dots.lock().unwrap_or_else(|p| p.into_inner());
        show(Show::Privacy { mic: dots.wanted && dots.mic, camera: dots.wanted && dots.camera });
    }

    pub(super) fn on(flag: &AtomicBool) -> bool {
        flag.load(Ordering::Acquire)
    }
}

/// What Windows tells Project Night Sky about without asking: volume from anywhere,
/// Bluetooth devices, mic and camera use, Do Not Disturb, the clipboard,
/// Caps Lock and the battery. All of it arrives as events; every source is
/// registered once and `signals` decides (live) which ones show.
pub(super) fn start_signals(
    island: &Island,
    signals: &Arc<Signals>,
    hwnd: isize,
) -> (Option<nightsky_win::volume_watch::VolumeWatch>, Option<nightsky_win::bluetooth::BluetoothWatch>) {
    use nightsky_win::{bluetooth, clipboard, keyboard, privacy};
    let volume = watch_volume(island);

    // The app decides what each change means, so it's only passed on from here.
    let bt = bluetooth::watch(move |change| {
        super::audio_devices::link_news(change);
        // SAFETY: posting to our own window from a Windows thread.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(windows::Win32::Foundation::HWND(hwnd as *mut _)), super::WM_APP_LINK, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0)) };
    })
    .map_err(|e| log::warn(format!("Bluetooth changes unavailable: {e}")))
    .ok();

    let (shown, flags) = (island.clone(), signals.clone());
    let first = privacy::read();
    signals.in_use(&first);
    signals.show_dots(|dots| island.show(dots));
    let dnd_before = AtomicBool::new(first.dnd);
    privacy::watch(move |state| {
        // SAFETY: posts to the app's window; it reads who's using them.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(windows::Win32::Foundation::HWND(hwnd as *mut _)), super::WM_APP_CALLS, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0)) };
        let on = flags.in_use(&state);
        flags.show_dots(|dots| shown.show(dots));
        if dnd_before.swap(state.dnd, Ordering::AcqRel) != state.dnd && on {
            let label = if state.dnd { "Do not disturb on" } else { "Do not disturb off" };
            shown.show(Show::Chip { icon: "dnd".into(), label: label.into(), tone: Tone::Plain });
        }
    });
    if !clipboard::listen(hwnd) {
        log::warn("clipboard previews unavailable");
    }
    if !keyboard::listen(hwnd) {
        log::warn("Caps Lock chip unavailable");
    }
    watch_brightness(island, signals);
    if power::has_battery() {
        power::listen(hwnd);
    }
    (volume, bt)
}

/// Changes Project Night Sky didn't make within this long are the keys'.
const BRIGHTNESS_ECHO: std::time::Duration = std::time::Duration::from_millis(1500);

/// The brightness keys: Windows raises an event as the level changes, and a
/// change that isn't Project Night Sky's own echo shows as a bar. Registered once; the
/// switch is read as each change comes.
fn watch_brightness(island: &Island, signals: &Arc<Signals>) {
    let (shown, flags) = (island.clone(), signals.clone());
    let watching = nightsky_win::brightness::watch(move |level| {
        if let Some(show) = brightness_banner(Signals::on(&flags.brightness), nightsky_win::brightness::ours_lately(BRIGHTNESS_ECHO), level) {
            shown.show(show);
        }
    });
    if !watching {
        log::info("brightness keys: this screen reports no brightness changes");
    }
}

/// What a brightness change shows: a bar with its level, unless it's off or
/// Project Night Sky's own change coming back.
fn brightness_banner(on: bool, ours: bool, level: u32) -> Option<Show> {
    (on && !ours).then(|| Show::Level { icon: "brightness".into(), label: "Brightness".into(), level: level.min(100) as f32 / 100.0 })
}

/// A lock key's note: what it says, and how warm its icon is.
pub(super) fn lock_chip(key: &str, on: bool) -> Show {
    let icon = if key == "Num Lock" { "keyboard" } else { "caps" };
    Show::Chip { icon: icon.into(), label: format!("{key} {}", if on { "on" } else { "off" }), tone: if on { Tone::Warm } else { Tone::Plain } }
}

/// A battery went to or under 20%, or 10%, just now.
pub(super) fn ran_low(before: u8, now: u8) -> bool {
    LOW_AT.iter().any(|mark| before > *mark && now <= *mark)
}

/// The battery's live activities: charging, and running low.
const CHARGING: &str = "power:charging";
const LOW: &str = "power:low:";

/// Where the battery is low enough to say so, highest first.
const LOW_AT: [u8; 2] = [20, 10];

/// The low mark the battery is at or under, unplugged.
fn low_mark(c: &power::Charge) -> Option<u8> {
    (!c.on_charger).then(|| LOW_AT.iter().rev().copied().find(|mark| c.percent <= *mark)).flatten()
}

/// Charging, as a quiet live activity: how full, and when it will be.
/// `full_at` turns seconds from now into a clock time.
fn charging(c: &power::Charge, full_at: impl Fn(u64) -> String) -> Activity {
    let mut a = Activity::new(CHARGING, Kind::Progress, "Charging");
    a.icon = "charging".into();
    a.progress = Some(c.percent as f32 / 100.0);
    a.detail = match c.to_full {
        Some(secs) => format!("Full at {}", full_at(secs)),
        None => "Plugged in".into(),
    };
    // The plug-in chip says it once; after that it's in the dashboard and the ring.
    a.prominent = false;
    // Windows reports each percent: a long quiet stretch is a charge held, not news lost.
    a.stale = std::time::Duration::from_secs(6 * 3600);
    a.buttons = vec![Button::new("Power settings", "battery", Does::Open("ms-settings:powersleep".into()))];
    a
}

/// Running low, as something that needs you until the charger goes in.
fn running_low(mark: u8, percent: u8) -> Activity {
    let mut a = Activity::new(format!("{LOW}{mark}"), Kind::State, "Battery low");
    a.icon = "battery".into();
    a.phase = Phase::NeedsYou;
    a.value = format!("{percent}%");
    a.detail = if mark <= 10 { "Plug in the charger soon".into() } else { "Plug in the charger".into() };
    a.stale = std::time::Duration::from_secs(24 * 3600);
    a.buttons = vec![Button::new("Energy saver", "battery", Does::Open("ms-settings:batterysaver".into())), Button::new("Put away", "close", Does::Hide)];
    a
}

/// The laptop's battery as Windows last reported it.
#[derive(Default)]
pub(super) struct BatteryState {
    on_charger: Option<bool>,
    percent: Option<u8>,
}

impl App {
    /// A copy: a one-line preview, or a thumbnail of a copied picture.
    pub(super) fn on_clipboard(&mut self) {
        let (show, keep) = (Signals::on(&self.signals.clipboard), self.keeps_copies());
        if show || keep {
            self.work.send(Job::Clipboard { show, keep });
        }
    }

    /// Charger plugged or unplugged, and low-battery warnings.
    pub(super) fn on_battery(&mut self, event: power::Battery) {
        if self.mods.wants(crate::mods::Kind::Power) {
            self.mods.send(crate::mods::Event::Power { on_charger: event.on_charger, percent: event.percent, saver: power::saver_on() });
        }
        self.desk.power();
        self.awake_battery();
        // Battery saver makes everything solid, and gives the glass back after.
        if std::mem::replace(&mut self.see_through, nightsky_win::system::see_through()) != self.see_through {
            self.repaint();
        }
        if !Signals::on(&self.signals.battery) {
            self.battery_activities(None);
            return;
        }
        // With live activities on, being low is one of them (below), not a chip.
        let charge = power::charge();
        let as_activity = self.engine.config().island.activities && charge.is_some();
        if let Some(p) = event.percent {
            let before = self.battery.percent.replace(p);
            let on_battery = self.battery.on_charger == Some(false);
            if on_battery && !as_activity && before.is_some_and(|b| ran_low(b, p)) {
                self.island.show(Show::Chip { icon: "battery".into(), label: format!("Battery low · {p}%"), tone: Tone::Alert });
            }
        }
        if let Some(on) = event.on_charger {
            let before = self.battery.on_charger.replace(on);
            if before.is_some() && before != Some(on) {
                let percent = self.battery.percent.map(|p| format!(" · {p}%")).unwrap_or_default();
                let (icon, label, tone) = if on { ("charging", format!("Charging{percent}"), Tone::Good) } else { ("battery", format!("On battery{percent}"), Tone::Plain) };
                self.island.show(Show::Chip { icon: icon.into(), label, tone });
            }
        }
        self.battery_activities(charge.filter(|_| as_activity));
    }

    /// While it charges, a look now and then: it can stop at a limit, and
    /// the time to full move, without the percent changing.
    pub(super) fn battery_look(&mut self) {
        if self.activity_running(CHARGING) {
            self.on_battery(power::Battery::default());
        }
    }

    /// Charging while it charges, then "Charged" as it stops on the charger;
    /// low battery as something that needs you, until the charger goes in.
    /// `None`: nothing to show (switched off, or no battery).
    fn battery_activities(&mut self, charge: Option<power::Charge>) {
        match charge.filter(|c| c.charging) {
            Some(c) => self.activity(charging(&c, crate::island::time::ends_at)),
            // Full, or held at a limit, on the charger: it ends as charged.
            None if self.activity_running(CHARGING) && charge.is_some_and(|c| c.on_charger) => {
                let percent = charge.map(|c| c.percent).unwrap_or_default();
                self.activity_ends(CHARGING, false, Some(format!("Charged · {percent}%")));
            }
            None if self.activity_running(CHARGING) => self.activity_gone(CHARGING),
            None => {}
        }
        let mark = charge.as_ref().and_then(low_mark);
        for old in self.activities_from(LOW) {
            if Some(old.as_str()) != mark.map(|m| format!("{LOW}{m}")).as_deref() {
                self.activity_gone(&old);
            }
        }
        if let (Some(mark), Some(c)) = (mark, charge) {
            self.activity(running_low(mark, c.percent));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(percent: u8, on_charger: bool, charging: bool, to_full: Option<u64>) -> power::Charge {
        power::Charge { percent, on_charger, charging, to_full }
    }

    #[test]
    fn the_dots_follow_whats_in_use_whichever_changed_last() {
        use nightsky_win::privacy::State;
        let signals = Signals::default();
        let mut island = nightsky_engine::IslandSettings { enabled: true, privacy_dots: false, ..Default::default() };
        let shown = |s: &Signals| {
            let mut out = None;
            s.show_dots(|dots| out = Some(dots));
            out.unwrap()
        };
        let dots = |mic, camera| Show::Privacy { mic, camera };
        signals.set(&island);
        assert!(!signals.in_use(&State { mic: true, ..Default::default() }), "they aren't wanted");
        assert_eq!(shown(&signals), dots(false, false));
        // Switched on in the middle of a call: the dot is there at once.
        island.privacy_dots = true;
        signals.set(&island);
        assert_eq!(shown(&signals), dots(true, false));
        // The island off, its own switch keeps them away, not this: it has
        // what's in use now for when it's back.
        island.enabled = false;
        signals.set(&island);
        signals.in_use(&State { camera: true, ..Default::default() });
        assert_eq!(shown(&signals), dots(false, true));
    }

    #[test]
    fn charging_says_how_full_and_when_it_will_be() {
        let a = charging(&battery(45, true, true, Some(1800)), |secs| format!("+{secs}s"));
        assert_eq!((a.title.as_str(), a.detail.as_str(), a.progress), ("Charging", "Full at +1800s", Some(0.45)));
        assert!(!a.prominent, "in the dashboard and the ring; the plug-in chip already said it");
        assert_eq!(charging(&battery(45, true, true, None), |_| String::new()).detail, "Plugged in");
    }

    #[test]
    fn the_keys_change_shows_a_bar_and_an_echo_of_ours_does_not() {
        match brightness_banner(true, false, 64) {
            Some(Show::Level { label, level, .. }) => assert_eq!((label.as_str(), level), ("Brightness", 0.64)),
            _ => panic!("a bar"),
        }
        assert!(brightness_banner(true, true, 64).is_none(), "the dial's own change already showed");
        assert!(brightness_banner(false, false, 64).is_none(), "switched off");
    }

    #[test]
    fn num_lock_says_so_as_caps_lock_does() {
        match lock_chip("Num Lock", true) {
            Show::Chip { label, tone, .. } => assert_eq!((label.as_str(), tone), ("Num Lock on", Tone::Warm)),
            _ => panic!("a chip"),
        }
        match lock_chip("Caps Lock", false) {
            Show::Chip { icon, label, tone } => assert_eq!((icon.as_str(), label.as_str(), tone), ("caps", "Caps Lock off", Tone::Plain)),
            _ => panic!("a chip"),
        }
    }

    #[test]
    fn low_is_said_at_twenty_and_again_at_ten_and_never_on_the_charger() {
        assert_eq!(low_mark(&battery(35, false, false, None)), None);
        assert_eq!(low_mark(&battery(20, false, false, None)), Some(20));
        assert_eq!(low_mark(&battery(11, false, false, None)), Some(20));
        assert_eq!(low_mark(&battery(9, false, false, None)), Some(10), "a new mark: it needs you afresh");
        assert_eq!(low_mark(&battery(9, true, true, None)), None);
        // One without activities (a headset, say) is told of it once at each mark.
        assert!(ran_low(21, 20) && ran_low(40, 8) && ran_low(11, 10));
        assert!(!ran_low(20, 19) && !ran_low(9, 60) && !ran_low(50, 30));
        let a = running_low(10, 9);
        assert_eq!((a.phase, a.value.as_str(), a.id.as_str()), (Phase::NeedsYou, "9%", "power:low:10"));
    }
}
