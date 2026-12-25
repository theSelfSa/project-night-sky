//! "Also switch Windows": Windows' own light and dark follow Project Night Sky's. Off
//! unless asked for. What Windows had is written down before the first change
//! and put back when it's turned off or Project Night Sky is removed, unless you changed
//! it yourself meanwhile; then it stays yours.

use std::path::Path;
use std::sync::{Mutex, PoisonError};

use nightsky_theme::Mode;
use nightsky_win::registry;
use serde::{Deserialize, Serialize};

pub const KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
/// For apps, and for the taskbar and Start.
const NAMES: [&str; 2] = ["AppsUseLightTheme", "SystemUsesLightTheme"];
/// These turn Windows light and dark themselves: two at once would fight.
const OTHERS: [(&str, &str); 2] = [("PowerToys.LightSwitchService.exe", "PowerToys Light Switch"), ("AutoDarkModeSvc.exe", "Auto Dark Mode")];

#[derive(Serialize, Deserialize)]
struct Saved {
    /// What Windows had, in `NAMES`' order.
    was: [Option<u32>; 2],
    /// What Project Night Sky last set: 1 is light.
    set: u32,
}

/// What was last asked of Windows, so a change of your own in Windows isn't
/// undone until the next turn of the day.
static LAST: Mutex<Option<Option<Mode>>> = Mutex::new(None);
/// Another program that does this now.
static OTHER: Mutex<Option<&str>> = Mutex::new(None);

pub fn status() -> Option<&'static str> {
    *OTHER.lock().unwrap_or_else(PoisonError::into_inner)
}

fn file() -> std::path::PathBuf {
    crate::paths::local_dir().join("windows-mode.json")
}

/// Windows follows `want`; `None` gives Windows back what it had.
pub fn follow(want: Option<Mode>) {
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if *last == Some(want) || (want.is_none() && !file().exists()) {
        return;
    }
    *last = Some(want);
    let _ = std::thread::Builder::new().name("nightsky-windows-mode".into()).spawn(move || {
        let other = want.and_then(|_| OTHERS.iter().find(|(exe, _)| nightsky_win::process::running(exe)).map(|(_, name)| *name));
        *OTHER.lock().unwrap_or_else(PoisonError::into_inner) = other;
        if let Some(other) = other {
            return crate::log::info(format!("Windows' light and dark are left to {other}"));
        }
        match set_in(KEY, &file(), want) {
            Ok(true) => tell_windows(),
            Ok(false) => {}
            Err(e) => crate::log::warn(format!("Windows' light and dark: {e}")),
        }
    });
}

/// Gives back what Windows had, now: Project Night Sky is being removed.
pub fn let_go() {
    if matches!(set_in(KEY, &file(), None), Ok(true)) {
        tell_windows();
    }
}

/// Says whether Windows' values changed. The key and the file are asked for,
/// so a test never goes near the real ones.
fn set_in(key: &str, file: &Path, want: Option<Mode>) -> Result<bool, String> {
    let saved: Option<Saved> = std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok());
    let now = NAMES.map(|n| registry::dword(key, n));
    match want {
        Some(mode) => {
            let light = u32::from(mode == Mode::Light);
            if saved.as_ref().is_some_and(|s| s.set == light) || (saved.is_none() && now == [Some(light); 2]) {
                return Ok(false);
            }
            let saved = Saved { was: saved.map_or(now, |s| s.was), set: light };
            // First the way back, then the change.
            super::write_whole(file, &serde_json::to_vec(&saved).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            for name in NAMES {
                registry::set_dword(key, name, light).map_err(|e| e.to_string())?;
            }
            Ok(true)
        }
        None => {
            let Some(saved) = saved else { return Ok(false) };
            let mut changed = false;
            for ((name, now), was) in NAMES.iter().zip(now).zip(saved.was) {
                if now != Some(saved.set) || now == was {
                    continue;
                }
                match was {
                    Some(v) => registry::set_dword(key, name, v).map_err(|e| e.to_string())?,
                    None => registry::delete(key, name),
                }
                changed = true;
            }
            std::fs::remove_file(file).map_err(|e| e.to_string())?;
            Ok(changed)
        }
    }
}

/// Apps and Explorer read the new values when told the colours changed.
fn tell_windows() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
    let what = windows::core::w!("ImmersiveColorSet");
    // SAFETY: a static string; a window that hangs is passed over.
    unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(what.as_ptr() as isize), SMTO_ABORTIFHUNG, 200, None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key and a file of the test's own.
    struct Scratch(String, std::path::PathBuf);
    impl Scratch {
        fn new(name: &str) -> Self {
            let id = format!("{name}-{}", std::process::id());
            Self(format!("Software\\NightSky-test\\{id}"), std::env::temp_dir().join(format!("nightsky-mode-{id}.json")))
        }
        fn values(&self) -> [Option<u32>; 2] {
            NAMES.map(|n| registry::dword(&self.0, n))
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            registry::delete_key(&self.0);
            let _ = std::fs::remove_file(&self.1);
        }
    }

    #[test]
    fn windows_follows_and_gets_back_exactly_what_it_had() {
        let s = Scratch::new("follow");
        // Dark apps, and nothing said about the taskbar.
        registry::set_dword(&s.0, NAMES[0], 0).unwrap();
        assert_eq!(set_in(&s.0, &s.1, Some(Mode::Light)), Ok(true));
        assert_eq!(s.values(), [Some(1), Some(1)]);
        assert_eq!(set_in(&s.0, &s.1, Some(Mode::Light)), Ok(false), "once is enough");
        assert_eq!(set_in(&s.0, &s.1, Some(Mode::Dark)), Ok(true));
        assert_eq!(s.values(), [Some(0), Some(0)]);
        assert_eq!(set_in(&s.0, &s.1, Some(Mode::Light)), Ok(true));
        assert_eq!(set_in(&s.0, &s.1, None), Ok(true));
        assert_eq!(s.values(), [Some(0), None]);
        assert!(!s.1.exists());
        assert_eq!(set_in(&s.0, &s.1, None), Ok(false));
    }

    #[test]
    fn your_own_change_stays_yours() {
        let s = Scratch::new("yours");
        for n in NAMES {
            registry::set_dword(&s.0, n, 0).unwrap();
        }
        set_in(&s.0, &s.1, Some(Mode::Light)).unwrap();
        // You turn the taskbar dark in Windows: no second write for this turn...
        registry::set_dword(&s.0, NAMES[1], 0).unwrap();
        assert_eq!(set_in(&s.0, &s.1, Some(Mode::Light)), Ok(false));
        assert_eq!(s.values(), [Some(1), Some(0)]);
        // ...and giving back changes only what Project Night Sky's value is still on.
        assert_eq!(set_in(&s.0, &s.1, None), Ok(true));
        assert_eq!(s.values(), [Some(0), Some(0)]);
    }
}
