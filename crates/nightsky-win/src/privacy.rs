//! Whether an app is using the microphone or camera right now, and whether
//! Do Not Disturb is on. Both are registry values Windows keeps up to date;
//! a thread waits on change notifications for them (no polling).

use std::time::Duration;

use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME, RRF_RT_DWORD,
    RRF_RT_QWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForMultipleObjects};
use windows::core::{HSTRING, PWSTR, w};

const CONSENT: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore";
const NOTIFICATIONS: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub mic: bool,
    pub camera: bool,
    pub dnd: bool,
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key opened by `open`.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn open(parent: HKEY, path: &str, access: windows::Win32::System::Registry::REG_SAM_FLAGS) -> Option<Key> {
    let mut key = HKEY::default();
    // SAFETY: opens a key into a local handle.
    (unsafe { RegOpenKeyExW(parent, &HSTRING::from(path), None, access, &mut key) } == ERROR_SUCCESS).then_some(Key(key))
}

fn subkeys(key: &Key) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0.. {
        let mut name = [0u16; 512];
        let mut len = name.len() as u32;
        // SAFETY: the name buffer and its length are passed together.
        let r = unsafe { RegEnumKeyExW(key.0, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) };
        if r != ERROR_SUCCESS {
            break;
        }
        out.push(String::from_utf16_lossy(&name[..len as usize]));
    }
    out
}

fn qword(key: &Key, value: &str) -> Option<u64> {
    let mut data = 0u64;
    let mut size = 8u32;
    // SAFETY: reads at most 8 bytes into `data`.
    let r = unsafe { RegGetValueW(key.0, None, &HSTRING::from(value), RRF_RT_QWORD, None, Some((&mut data as *mut u64).cast()), Some(&mut size)) };
    (r == ERROR_SUCCESS).then_some(data)
}

/// An app holds the device when it started using it and has not stopped.
fn in_use(key: &Key) -> bool {
    let started = qword(key, "LastUsedTimeStart").unwrap_or(0);
    started != 0 && qword(key, "LastUsedTimeStop") == Some(0)
}

fn dnd_on() -> bool {
    let Some(key) = open(HKEY_CURRENT_USER, NOTIFICATIONS, KEY_READ) else { return false };
    let mut data = 1u32;
    let mut size = 4u32;
    // SAFETY: reads at most 4 bytes into `data`.
    let r = unsafe { RegGetValueW(key.0, None, w!("NOC_GLOBAL_SETTING_TOASTS_ENABLED"), RRF_RT_DWORD, None, Some((&mut data as *mut u32).cast()), Some(&mut size)) };
    r == ERROR_SUCCESS && data == 0
}

/// The apps using a device right now ("microphone" or "webcam"): a program's
/// file name, or a Store app's package name.
pub fn users(device: &str) -> Vec<String> {
    let Some(root) = open(HKEY_CURRENT_USER, &format!("{CONSENT}\\{device}"), KEY_READ) else { return Vec::new() };
    let mut out = Vec::new();
    for name in subkeys(&root) {
        let Some(app) = open(root.0, &name, KEY_READ) else { continue };
        if name == "NonPackaged" {
            for program in subkeys(&app) {
                // Its path, with # for each \.
                if open(app.0, &program, KEY_READ).is_some_and(|k| in_use(&k)) {
                    out.push(program.rsplit('#').next().unwrap_or(&program).to_string());
                }
            }
        } else if in_use(&app) {
            out.push(name);
        }
    }
    out
}

/// Do not disturb is on: notifications are held back, and their sounds.
pub fn dnd() -> bool {
    dnd_on()
}

pub fn read() -> State {
    all().0
}

/// The state, and who's using the microphone and the camera.
fn all() -> (State, Vec<String>, Vec<String>) {
    let (mics, cameras) = (users("microphone"), users("webcam"));
    (State { mic: !mics.is_empty(), camera: !cameras.is_empty(), dnd: dnd_on() }, mics, cameras)
}

/// Calls `on_change` (on its own thread) whenever the state changes, or who's
/// using the microphone or the camera (a second app joining a call).
pub fn watch(on_change: impl Fn(State) + Send + 'static) {
    let _ = std::thread::Builder::new().name("nightsky-privacy".into()).spawn(move || {
        let (Some(consent), Some(notes)) = (open(HKEY_CURRENT_USER, CONSENT, KEY_NOTIFY), open(HKEY_CURRENT_USER, NOTIFICATIONS, KEY_NOTIFY)) else {
            return;
        };
        // SAFETY: two auto-reset events owned by this thread.
        let events: [HANDLE; 2] = unsafe {
            match (CreateEventW(None, false, false, None), CreateEventW(None, false, false, None)) {
                (Ok(a), Ok(b)) => [a, b],
                _ => return,
            }
        };
        let mut last = all();
        loop {
            // SAFETY: arms one-shot notifications on keys this thread owns.
            unsafe {
                let filter = REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME;
                if RegNotifyChangeKeyValue(consent.0, true, filter, Some(events[0]), true) != ERROR_SUCCESS
                    || RegNotifyChangeKeyValue(notes.0, false, filter, Some(events[1]), true) != ERROR_SUCCESS
                {
                    return;
                }
                if WaitForMultipleObjects(&events, false, INFINITE).0 > WAIT_OBJECT_0.0 + 1 {
                    return;
                }
            }
            // Windows writes start and stop times in quick succession.
            std::thread::sleep(Duration::from_millis(150));
            let now = all();
            if now != last {
                let state = now.0;
                last = now;
                on_change(state);
            }
        }
    });
}
