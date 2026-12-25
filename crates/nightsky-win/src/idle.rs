//! What says whether you're away: how soon Windows would put the display out,
//! whether something wants it kept on (a video, a call, a presentation), and
//! the key that wakes the idle screen, which goes no further.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows::Win32::System::Power::{CallNtPowerInformation, GetSystemPowerStatus, PowerGetActiveScheme, PowerReadACValueIndex, PowerReadDCValueIndex, SYSTEM_POWER_STATUS, SystemExecutionState};
use windows::Win32::System::SystemServices::{GUID_VIDEO_POWERDOWN_TIMEOUT, GUID_VIDEO_SUBGROUP};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_REMOTESESSION, SPI_GETSCREENSAVEACTIVE, SPI_GETSCREENSAVETIMEOUT, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};

/// Some program asks for the display to stay on, as players do while a video
/// plays, and calls and presentations do.
pub fn display_wanted() -> bool {
    const DISPLAY_REQUIRED: u32 = 2;
    let mut state = 0u32;
    // SAFETY: fills a local of the size it's told.
    let said = unsafe { CallNtPowerInformation(SystemExecutionState, None, 0, Some((&raw mut state).cast()), 4) };
    said.0 == 0 && state & DISPLAY_REQUIRED != 0
}

/// After how many seconds untouched Windows puts the display out or starts a
/// screen saver, whichever is sooner; none: neither.
pub fn display_out_after() -> Option<u32> {
    let mut soonest: Option<u32> = None;
    let mut add = |secs: u32| {
        if secs > 0 {
            soonest = Some(soonest.map_or(secs, |s| s.min(secs)));
        }
    };
    // SAFETY: plain queries into locals; the scheme is freed here.
    unsafe {
        let mut scheme = std::ptr::null_mut();
        if PowerGetActiveScheme(None, &mut scheme).is_ok() {
            let mut power = SYSTEM_POWER_STATUS::default();
            let on_battery = GetSystemPowerStatus(&mut power).is_ok() && power.ACLineStatus == 0;
            let mut secs = 0u32;
            let read = if on_battery {
                PowerReadDCValueIndex(None, Some(scheme), Some(&GUID_VIDEO_SUBGROUP), Some(&GUID_VIDEO_POWERDOWN_TIMEOUT), &mut secs) == 0
            } else {
                PowerReadACValueIndex(None, Some(scheme), Some(&GUID_VIDEO_SUBGROUP), Some(&GUID_VIDEO_POWERDOWN_TIMEOUT), &mut secs).is_ok()
            };
            if read {
                add(secs);
            }
            let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(scheme.cast())));
        }
        let mut saver = windows::core::BOOL(0);
        let none = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
        if SystemParametersInfoW(SPI_GETSCREENSAVEACTIVE, 0, Some((&raw mut saver).cast()), none).is_ok() && saver.as_bool() {
            let mut secs = 0u32;
            if SystemParametersInfoW(SPI_GETSCREENSAVETIMEOUT, 0, Some((&raw mut secs).cast()), none).is_ok() {
                add(secs);
            }
        }
    }
    soonest
}

/// This session is seen from another computer.
pub fn remote() -> bool {
    // SAFETY: no arguments that matter.
    unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 }
}

/// The idle screen is up: the next key wakes it and goes no further.
static UP: AtomicBool = AtomicBool::new(false);
/// The key that woke it, kept from the app until it's let up (plus one; 0: none).
static WOKE: AtomicU32 = AtomicU32::new(0);
static HEARD: AtomicBool = AtomicBool::new(false);

/// Takes the next key, or no longer.
pub fn guard(on: bool) {
    HEARD.store(false, Ordering::Relaxed);
    UP.store(on, Ordering::Relaxed);
}

/// A key was pressed since [`guard`].
pub fn key_heard() -> bool {
    HEARD.load(Ordering::Relaxed)
}

/// From the keyboard hook: a key went down or up. True: it goes no further.
pub(crate) fn key(vk: u16, down: bool) -> bool {
    let woke = WOKE.load(Ordering::Relaxed);
    if !down {
        return woke == u32::from(vk) + 1 && {
            WOKE.store(0, Ordering::Relaxed);
            true
        };
    }
    if UP.load(Ordering::Relaxed) {
        HEARD.store(true, Ordering::Relaxed);
        // The volume and player keys do their work from here too.
        if (0xAD..=0xB3).contains(&vk) {
            return false;
        }
        WOKE.store(u32::from(vk) + 1, Ordering::Relaxed);
        return true;
    }
    // Held down after the screen went: still the key that woke it.
    woke == u32::from(vk) + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_that_wakes_it_goes_no_further_and_the_next_one_does() {
        assert!(!key(0x41, true) && !key(0x41, false), "nothing is taken while it's away");
        guard(true);
        assert!(!key_heard());
        assert!(key(0x41, true) && key_heard());
        guard(false);
        assert!(key(0x41, true), "it repeats while it's held");
        assert!(key(0x41, false), "and its letting go is kept too");
        assert!(!key(0x41, true) && !key(0x41, false), "then it types");
        guard(true);
        assert!(!key(0xAF, true) && key_heard(), "volume up works, and wakes it");
        guard(false);
        assert!(!key(0xAF, false));
    }

    #[test]
    fn windows_says_when_the_display_goes_out() {
        // Only that it answers sanely on this machine.
        assert!(display_out_after().is_none_or(|s| s >= 1));
        let _ = (display_wanted(), remote());
    }
}
