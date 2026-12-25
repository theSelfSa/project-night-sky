//! Staying out of the way while a drive is walked.

use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END};
use windows::Win32::UI::Shell::{QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};

/// This thread at background priority, for its work on the disk too.
pub struct Quiet;

impl Quiet {
    pub fn begin() -> Quiet {
        // SAFETY: this thread's own priority.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
        Quiet
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        // SAFETY: as above.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END) };
    }
}

/// Windows is saving the battery.
pub fn saving() -> bool {
    let mut p = SYSTEM_POWER_STATUS::default();
    // SAFETY: fills a local struct.
    unsafe { GetSystemPowerStatus(&mut p) }.is_ok() && p.SystemStatusFlag == 1
}

/// Not a time to walk: the battery is being saved, or a game, a film or a
/// presentation has the whole screen.
pub fn busy() -> bool {
    // SAFETY: a plain query.
    let full = matches!(unsafe { SHQueryUserNotificationState() }, Ok(s) if s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE);
    full || saving()
}
