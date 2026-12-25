//! Windows' visual effects switches (Settings > Accessibility > Visual effects).

use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
use windows::core::BOOL;

/// Windows' "Animation effects" switch. On, unless Windows says it's off.
pub fn animates() -> bool {
    let mut on = BOOL(1);
    // SAFETY: reads one BOOL into a local.
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&mut on as *mut BOOL).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    on.as_bool()
}
