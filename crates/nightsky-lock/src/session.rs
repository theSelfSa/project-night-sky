//! What Windows says of a session.

use windows::Win32::System::RemoteDesktop::{WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx};
use windows::core::PWSTR;

/// Whether `session` is locked; none when Windows won't say.
pub fn locked(session: u32) -> Option<bool> {
    // SAFETY: Windows allocates the answer, read only if it's as large as the
    // structure it should be, and freed here.
    unsafe {
        let (mut buffer, mut size) = (PWSTR::null(), 0u32);
        WTSQuerySessionInformationW(None, session, WTSSessionInfoEx, &mut buffer, &mut size).ok()?;
        let flags = (size as usize >= size_of::<WTSINFOEXW>())
            .then(|| &*buffer.0.cast::<WTSINFOEXW>())
            .filter(|info| info.Level == 1)
            .map(|info| info.Data.WTSInfoExLevel1.SessionFlags);
        WTSFreeMemory(buffer.0.cast());
        match flags? {
            0 => Some(true),
            1 => Some(false),
            _ => None,
        }
    }
}
