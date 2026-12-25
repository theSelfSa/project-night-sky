//! Windhawk's own dynamic island: while one of its island mods is on, Project Night Sky's
//! island holds off, so only one island shows at the top of the screen. The
//! dock, Start and the wheel go on as they are. It's said in the log when it
//! changes and in `nightsky status`; a mod switched on or off in Windhawk is
//! seen at once, by waiting on Windhawk's key (no timer).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::island::Island;
use crate::log;

/// Windhawk's island mods, by their names under its mods key.
pub(crate) const WINDHAWK_ISLAND: [&str; 2] = ["dynamic-island-for-windows", "dynamic-island"];

/// The island is on in Project Night Sky's settings (whatever Windhawk does).
static WANTED: AtomicBool = AtomicBool::new(false);
/// What the log last said, so it says it again only when it changes.
static SAID: Mutex<Option<Vec<&'static str>>> = Mutex::new(None);

/// Windhawk's island mods that are on now.
pub(crate) fn windhawk_island() -> Vec<&'static str> {
    on_of(nightsky_win::window_motion::windhawk_on)
}

fn on_of(on: impl Fn(&str) -> bool) -> Vec<&'static str> {
    WINDHAWK_ISLAND.into_iter().filter(|m| on(m)).collect()
}

/// Whether Project Night Sky's island shows: on in its settings, and no Windhawk island on.
fn shows(wanted: bool, windhawk: &[&str]) -> bool {
    wanted && windhawk.is_empty()
}

/// Whether Project Night Sky's island is held off for Windhawk's now.
pub(crate) fn held() -> bool {
    WANTED.load(Ordering::Acquire) && !windhawk_island().is_empty()
}

/// Turns the island on or off as the settings say, holding it off while a
/// Windhawk island is on.
pub(crate) fn apply(island: &Island, wanted: bool) {
    WANTED.store(wanted, Ordering::Release);
    let windhawk = windhawk_island();
    island.set_enabled(shows(wanted, &windhawk));
    say(wanted, windhawk);
}

fn say(wanted: bool, windhawk: Vec<&'static str>) {
    let now = if wanted { windhawk } else { Vec::new() };
    let Ok(mut said) = SAID.lock() else { return };
    if said.as_ref() == Some(&now) {
        return;
    }
    if !now.is_empty() {
        log::info(format!("Windhawk island mod on: {}. Project Night Sky's island holds off while it is, so only one shows; switch it off in Windhawk to have Project Night Sky's back", now.join(", ")));
    } else if said.as_ref().is_some_and(|s| !s.is_empty()) {
        log::info("Windhawk's island is off: Project Night Sky's island is back");
    }
    *said = Some(now);
}

/// Waits on Windhawk's mods key and applies each change at once. Nothing
/// runs while nothing changes; with Windhawk not installed, nothing starts.
pub(crate) fn watch(island: Island) {
    let Some(watch) = nightsky_win::window_motion::WindhawkWatch::new() else { return };
    let started = std::thread::Builder::new().name("nightsky-windhawk-island".into()).spawn(move || {
        use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
        loop {
            // SAFETY: the watch's own event, kept open by it for this thread's life.
            unsafe { WaitForSingleObject(watch.event(), INFINITE) };
            if watch.changed() {
                apply(&island, WANTED.load(Ordering::Acquire));
            }
        }
    });
    if started.is_err() {
        log::warn("Windhawk's island can't be watched");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_island_holds_off_only_while_windhawks_is_on() {
        assert!(shows(true, &[]));
        assert!(!shows(true, &["dynamic-island-for-windows"]));
        assert!(!shows(false, &[]));
        // Only the island mods count: a taskbar mod on changes nothing here.
        assert_eq!(on_of(|m| m == "dynamic-island-for-windows" || m == "taskbar-icon-size"), ["dynamic-island-for-windows"]);
        assert!(on_of(|_| false).is_empty());
    }

    #[test]
    fn this_pc_is_read_without_writing() {
        // Read-only: the mods key under HKLM, if Windhawk is installed.
        let on = windhawk_island();
        assert!(on.iter().all(|m| WINDHAWK_ISLAND.contains(m)));
    }
}
