//! Wakes a waiting thread when a HID interface appears, so Project Night Sky never polls
//! while the dial sleeps.

use std::time::Duration;
use std::{ffi::c_void, io, mem, ptr};

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_NOTIFY_ACTION, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CM_Register_Notification,
    CM_Unregister_Notification, CR_SUCCESS, HCMNOTIFICATION,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::HidD_GetHidGuid;
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForSingleObject};

use crate::hid::OwnedHandle;

pub struct ArrivalWatcher {
    notify: HCMNOTIFICATION,
    event: OwnedHandle,
}

// SAFETY: the notification handle and event are usable from any thread.
unsafe impl Send for ArrivalWatcher {}
unsafe impl Sync for ArrivalWatcher {}

unsafe extern "system" fn on_arrival(
    _notify: HCMNOTIFICATION,
    context: *const c_void,
    _action: CM_NOTIFY_ACTION,
    _data: *const CM_NOTIFY_EVENT_DATA,
    _size: u32,
) -> u32 {
    // SAFETY: `context` is the watcher's event handle, alive until unregistered.
    unsafe { SetEvent(context as *mut c_void) };
    0
}

impl ArrivalWatcher {
    pub fn new() -> io::Result<Self> {
        // SAFETY: auto-reset event; the filter is fully initialised before use.
        unsafe {
            let event = OwnedHandle::from_raw(CreateEventW(ptr::null(), 0, 0, ptr::null()))?;
            let mut filter: CM_NOTIFY_FILTER = mem::zeroed();
            filter.cbSize = mem::size_of::<CM_NOTIFY_FILTER>() as u32;
            filter.FilterType = CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE;
            HidD_GetHidGuid(&mut filter.u.DeviceInterface.ClassGuid);
            let mut notify: HCMNOTIFICATION = ptr::null_mut();
            let result = CM_Register_Notification(&filter, event.raw() as *const c_void, Some(on_arrival), &mut notify);
            if result != CR_SUCCESS {
                return Err(io::Error::other(format!("CM_Register_Notification failed ({result})")));
            }
            Ok(Self { notify, event })
        }
    }

    /// Waits for a HID arrival (or [`ArrivalWatcher::wake`]), at most `timeout`.
    pub fn wait(&self, timeout: Option<Duration>) {
        let ms = timeout.map_or(INFINITE, |t| t.as_millis().min(u32::MAX as u128 - 1) as u32);
        // SAFETY: valid event handle.
        unsafe { WaitForSingleObject(self.event.raw(), ms) };
    }

    /// Releases a thread blocked in [`ArrivalWatcher::wait`].
    pub fn wake(&self) {
        // SAFETY: valid event handle.
        unsafe { SetEvent(self.event.raw()) };
    }

    /// Forgets arrivals that happened before now.
    pub fn clear(&self) {
        // SAFETY: valid event handle.
        unsafe { ResetEvent(self.event.raw()) };
    }
}

impl Drop for ArrivalWatcher {
    fn drop(&mut self) {
        // SAFETY: registered in `new`; unregistering waits for running callbacks.
        unsafe { CM_Unregister_Notification(self.notify) };
    }
}
