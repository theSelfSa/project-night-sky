//! What changes in the folder that's shown. A thread sleeps until Windows
//! says something did; the folder is then read again, so what it was doesn't
//! matter.
//!
//! Windows' own way for file windows (`SHChangeNotifyRegister`) goes through
//! Explorer, and hears nothing in a process Explorer doesn't serve; this one
//! asks the disk. What it costs is an open handle to the folder: while it's
//! shown, a folder above it can't be renamed. The handle is let go of for a
//! drive that's being taken out.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Storage::FileSystem::{FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{DBT_DEVTYP_HANDLE, DEV_BROADCAST_HANDLE, DEVICE_NOTIFY_WINDOW_HANDLE, PostMessageW, RegisterDeviceNotificationW, UnregisterDeviceNotification};
use windows::core::HSTRING;

/// Changes that come closer together than this are one.
const GATHER: u32 = 25;
/// A folder that changed this shortly before it was watched may have done so
/// after it was read.
const JUST_NOW: Duration = Duration::from_secs(3);

struct Event(HANDLE);

// SAFETY: an event can be set from any thread, and is closed once, with the
// last that holds it.
unsafe impl Send for Event {}
// SAFETY: as above.
unsafe impl Sync for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: ours.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Tells a window of changes for as long as it lives.
pub struct Watch {
    stop: Arc<Event>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watch {
    /// Sends `message`, with `number`, when something in `folder` changes.
    pub fn new(window: HWND, message: u32, number: usize, folder: &Path) -> Option<Watch> {
        // SAFETY: an event of our own.
        let stop = Arc::new(Event(unsafe { CreateEventW(None, true, false, None) }.ok()?));
        let (window, name, over, folder) = (window.0 as isize, HSTRING::from(crate::folder::long(folder)), stop.clone(), folder.to_path_buf());
        // Opening a folder on a network that's away takes its time.
        let thread = std::thread::Builder::new()
            .name("nightsky-files-watch".into())
            .spawn(move || {
                let window = HWND(window as *mut _);
                // SAFETY: a message with no pointers in it.
                let tell = || drop(unsafe { PostMessageW(Some(window), message, WPARAM(number), LPARAM(0)) });
                let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_ATTRIBUTES | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
                // SAFETY: the handles are this thread's own, and closed at its end.
                unsafe {
                    let Ok(change) = FindFirstChangeNotificationW(&name, false, what) else { return };
                    let about = DEV_BROADCAST_HANDLE { dbch_size: size_of::<DEV_BROADCAST_HANDLE>() as u32, dbch_devicetype: DBT_DEVTYP_HANDLE.0, dbch_handle: change, ..Default::default() };
                    let device = RegisterDeviceNotificationW(HANDLE(window.0), (&raw const about).cast(), DEVICE_NOTIFY_WINDOW_HANDLE).ok();
                    let lately = folder.metadata().and_then(|m| m.modified()).is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|d| d < JUST_NOW));
                    if lately {
                        tell();
                    }
                    while WaitForMultipleObjects(&[over.0, change], false, INFINITE).0 == WAIT_OBJECT_0.0 + 1 {
                        let goes_on = FindNextChangeNotification(change).is_ok();
                        if !goes_on {
                            // The folder itself has gone.
                            let _ = FindCloseChangeNotification(change);
                            tell();
                            if let Some(d) = device {
                                let _ = UnregisterDeviceNotification(d);
                            }
                            return;
                        }
                        tell();
                        if WaitForSingleObject(over.0, GATHER) == WAIT_OBJECT_0 {
                            break;
                        }
                    }
                    if let Some(d) = device {
                        let _ = UnregisterDeviceNotification(d);
                    }
                    let _ = FindCloseChangeNotification(change);
                }
            })
            .ok()?;
        Some(Watch { stop, thread: Some(thread) })
    }

    /// Lets go of the folder, and comes back once that's done: its drive is
    /// being taken out.
    pub fn end(mut self) {
        let thread = self.thread.take();
        drop(self);
        if let Some(t) = thread {
            let _ = t.join();
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: our own event.
        let _ = unsafe { SetEvent(self.stop.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE, MSG, PM_REMOVE, PeekMessageW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP};
    use windows::core::w;

    #[test]
    fn a_change_is_told_and_the_folder_stays_free() {
        let b = crate::testbox::Box::new("watch");
        let dir = b.folder("seen");
        // SAFETY: a window of the test's own that never shows.
        let window = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap() };
        let come = |wait: u64| {
            let began = Instant::now();
            let mut m = MSG::default();
            while began.elapsed() < Duration::from_millis(wait) {
                // SAFETY: this window's own messages.
                if unsafe { PeekMessageW(&mut m, Some(window), WM_APP + 1, WM_APP + 1, PM_REMOVE) }.as_bool() {
                    assert_eq!(m.wParam.0, 7);
                    return Some(began.elapsed());
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            None
        };
        let watch = Watch::new(window, WM_APP + 1, 7, &dir).unwrap();
        assert!(come(5000).is_some(), "the folder is new: it may have changed meanwhile");
        let told = |what: &str, change: &dyn Fn()| {
            while come(200).is_some() {}
            change();
            let took = come(5000).unwrap_or_else(|| panic!("never told of {what}"));
            println!("{what}: told after {took:?}");
        };
        told("a new file", &|| std::fs::write(dir.join("a.txt"), b"a").unwrap());
        told("more in it", &|| std::fs::write(dir.join("a.txt"), b"abcdef").unwrap());
        told("another name", &|| std::fs::rename(dir.join("a.txt"), dir.join("b.txt")).unwrap());
        told("a file gone", &|| std::fs::remove_file(dir.join("b.txt")).unwrap());
        let other = b.dir.join("other");
        std::fs::rename(&dir, &other).expect("the folder itself can have another name");
        told("the folder gone", &|| std::fs::remove_dir(&other).unwrap());
        assert!(!other.exists(), "nothing holds on to it");
        watch.end();
        let again = b.folder("again");
        let watch = Watch::new(window, WM_APP + 1, 7, &again).unwrap();
        assert!(come(5000).is_some());
        watch.end();
        std::fs::remove_dir(&again).unwrap();
        // SAFETY: as above.
        unsafe { DestroyWindow(window).unwrap() };
    }
}
