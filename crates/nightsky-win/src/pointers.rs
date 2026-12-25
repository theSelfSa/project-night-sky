//! Themed mouse pointers for this session. They replace the pointers in memory
//! only: Windows' pointer settings are never written, so they are always there
//! to come back to, and a power cut, a sign-out or an uninstall leaves nothing
//! behind.
//!
//! A replaced pointer outlives the program that set it, so a guard process
//! calls [`restore`] if Project Night Sky stops without doing so.

use std::path::Path;

use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, RegNotifyChangeKeyValue, RegOpenKeyExW};
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyCursor, HCURSOR, IMAGE_CURSOR, LR_DEFAULTSIZE, LR_LOADFROMFILE, LoadImageW, SPI_SETCURSORS, SYSTEM_CURSOR_ID, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetSystemCursor,
    SystemParametersInfoW,
};
use windows::core::{HSTRING, w};

/// A pointer read from a file, not yet in use.
pub struct Cursor(HCURSOR);

// SAFETY: a cursor handle isn't tied to the thread that loaded it.
unsafe impl Send for Cursor {}

impl Cursor {
    /// Reads the file at `path`. Loading at the default size keeps Windows
    /// choosing the frame: it follows the display scale and the pointer size in
    /// Settings, where a size asked for here would be multiplied by them.
    pub fn load(path: &Path) -> windows::core::Result<Self> {
        // SAFETY: the name outlives the call, and the handle is kept by the result.
        let image = unsafe { LoadImageW(None, &HSTRING::from(path.as_os_str()), IMAGE_CURSOR, 0, 0, LR_LOADFROMFILE | LR_DEFAULTSIZE) }?;
        Ok(Self(HCURSOR(image.0)))
    }

    /// For setting by hand, for as long as this lasts.
    pub(crate) fn handle(&self) -> HCURSOR {
        self.0
    }

    /// Replaces the pointer Windows knows as `id` with this one.
    pub fn set(self, id: u32) -> windows::core::Result<()> {
        let cursor = self.0;
        std::mem::forget(self);
        // SAFETY: Windows takes the cursor over.
        unsafe { SetSystemCursor(cursor, SYSTEM_CURSOR_ID(id)) }
    }
}

impl Drop for Cursor {
    fn drop(&mut self) {
        // SAFETY: a cursor nothing else has been given.
        let _ = unsafe { DestroyCursor(self.0) };
    }
}

/// Windows' pointer settings, read only to hear them change. Windows announces
/// nothing when it loads its pointers again, but whatever changes them writes
/// here first.
pub struct Settings(HKEY);

// SAFETY: a registry key can be used from any thread.
unsafe impl Send for Settings {}

impl Settings {
    pub fn open() -> Option<Self> {
        let mut key = HKEY::default();
        // SAFETY: `key` is written by the call and kept for as long as this is.
        let opened = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w!("Control Panel\\Cursors"), None, KEY_NOTIFY, &mut key) };
        (opened == ERROR_SUCCESS).then_some(Self(key))
    }

    /// Waits for a change. False when it can't.
    pub fn wait(&self) -> bool {
        // SAFETY: the key is open; with no event the call simply blocks.
        unsafe { RegNotifyChangeKeyValue(self.0, false, REG_NOTIFY_CHANGE_LAST_SET, None, false) == ERROR_SUCCESS }
    }
}

/// Has `hwnd` told when this session is locked and unlocked, which can drop
/// replaced pointers.
pub fn watch_session(hwnd: HWND) {
    // SAFETY: registers a window this process owns.
    let _ = unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) };
}

/// Puts back the pointers set in Windows, whatever they are. It says nothing to
/// other programs, which have nothing to react to.
pub fn restore() {
    // SAFETY: this request takes no buffer.
    let _ = unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
}
