//! Project Night Sky steps back for Windhawk: while a Windhawk mod that does what one of
//! Project Night Sky's features does is on, that feature holds off, so only one of them
//! does it. The table is `nightsky_engine::windhawk::KNOWN`, all fourteen mods.
//!
//! Window motion, snapping, Glass, Alt+Tab and the island watch Windhawk
//! where they run. The dock, Win+A and Win+N, the Win key and the dock's
//! Start are held here, in the settings the daemon runs on (the file is
//! never written): the dock off, so Windows' taskbar is back for the taskbar
//! mods; Win+A and Win+N left to Windows' panels; the Win key and Start to
//! Windows' Start. A mod switched on or off in Windhawk is seen at once, by
//! waiting on Windhawk's key (no timer), and the settings are read again.

use std::sync::Mutex;

use nightsky_engine::Config;
use nightsky_engine::windhawk::{self, HELD_IN_SETTINGS};
use serde_json::{Value, json};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};

use super::App;
use crate::log;

/// What's held in the settings now, as the log last said it.
static HELD: Mutex<Vec<(&'static str, Vec<String>)>> = Mutex::new(Vec::new());

/// The Windhawk mods Project Night Sky knows that are on now (read only).
pub(super) fn on_now() -> Vec<&'static str> {
    on_of(nightsky_win::window_motion::windhawk_on)
}

fn on_of(on: impl Fn(&str) -> bool) -> Vec<&'static str> {
    windhawk::ids().filter(|id| on(id)).collect()
}

/// Holds off in `config` what the Windhawk mods on now overlap, and says so
/// in the log when that changes.
pub(super) fn apply(config: &mut Config) {
    let held = windhawk::hold(config, &on_now());
    let Ok(mut said) = HELD.lock() else { return };
    if *said == held {
        return;
    }
    for (builtin, mods) in &held {
        if !said.iter().any(|(b, m)| b == builtin && m == mods) {
            log::info(format!("Windhawk's {} on: Project Night Sky's {} holds off while it is", mods.join(", "), name(builtin)));
        }
    }
    for (builtin, _) in said.iter().filter(|(b, _)| !held.iter().any(|(h, _)| h == b)) {
        log::info(format!("Windhawk's mods for Project Night Sky's {} are off: it's back", name(builtin)));
    }
    *said = held;
}

fn name(builtin: &str) -> &'static str {
    nightsky_engine::mods::Builtin::find(builtin).map_or("feature", |b| b.name)
}

/// Whether what the mods on now would hold differs from what's held.
fn moved() -> bool {
    let mut probe = Config::defaults();
    let now = windhawk::hold(&mut probe, &on_now());
    HELD.lock().map_or(true, |held| *held != now)
}

/// Waits on Windhawk's mods key and tells the app window of each change.
/// Nothing runs while nothing changes; with Windhawk not installed, nothing starts.
pub(super) fn watch(window: isize) {
    let Some(watch) = nightsky_win::window_motion::WindhawkWatch::new() else { return };
    let started = std::thread::Builder::new().name("nightsky-windhawk-hold".into()).spawn(move || {
        use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
        loop {
            // SAFETY: the watch's own event, kept open by it for this thread's life.
            unsafe { WaitForSingleObject(watch.event(), INFINITE) };
            if watch.changed() {
                // SAFETY: posts to the app's own window, which outlives this thread's use of it.
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(window as *mut _)), super::WM_APP_WINDHAWK, WPARAM(0), LPARAM(0)) };
            }
        }
    });
    if started.is_err() {
        log::warn("Windhawk's mods can't be watched");
    }
}

impl App {
    /// A Windhawk mod was switched on or off: the settings are read again when
    /// that changes what's held here.
    pub(super) fn on_windhawk(&mut self) {
        if moved() {
            self.reload();
        }
    }
}

/// For `nightsky status` and Settings' Mods page: the mods on, and each
/// built-in feature with the mods holding it off.
pub(super) fn status() -> Value {
    let on = on_now();
    let held: serde_json::Map<String, Value> = windhawk::held(&on).into_iter().map(|(b, mods)| (b.to_string(), json!(mods))).collect();
    json!({
        "installed": nightsky_win::windhawk::installed(),
        "on": on,
        "held": held,
        "in_settings": HELD_IN_SETTINGS,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mods_on_are_read_from_the_table_only() {
        let on = on_of(|id| matches!(id, "taskbar-icon-size" | "dynamic-island" | "some-made-up-mod"));
        assert_eq!(on, ["taskbar-icon-size", "dynamic-island"]);
        assert!(on_of(|_| false).is_empty());
        assert_eq!(on_of(|_| true).len(), 15, "fourteen mods and the island's older id");
    }

    #[test]
    fn the_components_holding_off_on_their_own_use_the_table_s_ids() {
        // Each of these is watched where it runs; the table says the same mod for the same feature.
        let own = [
            (nightsky_win::window_motion::WINDOWS_ANIMATIONS, "nightsky-window-motion"),
            (nightsky_win::window_motion::SLICK_ARRANGEMENT, "nightsky-arrangement"),
            (nightsky_glass::WINDHAWK_MOD, "nightsky-glass"),
            (super::super::switcher::WINDHAWK_ALT_TAB, "nightsky-switcher"),
        ];
        for (id, builtin) in own {
            assert_eq!(windhawk::known(id).map(|k| k.builtins), Some(&[builtin][..]), "{id}");
        }
        for id in super::super::island_windhawk::WINDHAWK_ISLAND {
            assert_eq!(windhawk::known(id).map(|k| k.builtins), Some(&["nightsky-island"][..]), "{id}");
        }
        let dock: Vec<&str> = windhawk::KNOWN.iter().filter(|k| k.builtins == ["nightsky-dock"]).map(|k| k.id).collect();
        let mut taskbar = super::super::dock_host::WINDHAWK_TASKBAR.to_vec();
        taskbar.sort_unstable();
        let mut dock = dock;
        dock.sort_unstable();
        assert_eq!(taskbar, dock, "the dock's six");
    }

    #[test]
    fn the_status_names_every_feature_a_mod_on_holds() {
        // Read-only: Windhawk's key under HKLM, if it's installed here.
        let s = status();
        let on: Vec<&str> = s["on"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        for id in &on {
            for b in windhawk::known(id).unwrap().builtins {
                assert!(s["held"][*b].as_array().unwrap().iter().any(|m| m == id), "{id} holds {b}");
            }
        }
        assert_eq!(s["in_settings"].as_array().unwrap().len(), 4);
    }
}
