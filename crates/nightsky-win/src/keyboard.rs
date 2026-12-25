//! Caps Lock and Num Lock changes and media keys through raw input: Windows
//! hands our window the events directly. Unlike a keyboard hook nothing sits
//! in the input chain, so no app's typing waits on Project Night Sky. Only Caps Lock, Num
//! Lock and media key presses are looked at.

use std::mem::size_of;

use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL, VK_NUMLOCK};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIDI_DEVICENAME, RIM_TYPEHID, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
};

const RI_KEY_BREAK: u16 = 1;

/// What a WM_INPUT message carried, when it is something we look at.
pub enum Raw {
    /// Caps Lock was released; the new state.
    CapsLock(bool),
    /// Num Lock was released; the new state.
    NumLock(bool),
    /// A media key went down: its consumer usage (0xE2 mute, 0xCD play/pause…)
    /// and the name of the device that sent it.
    Media { usage: u16, device: String },
}

/// Starts WM_INPUT messages for keyboard and media key events to `hwnd`.
pub fn listen(hwnd: isize) -> bool {
    let target = HWND(hwnd as *mut _);
    let devices = [
        RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_INPUTSINK, hwndTarget: target },
        RAWINPUTDEVICE { usUsagePage: 0x0C, usUsage: 0x01, dwFlags: RIDEV_INPUTSINK, hwndTarget: target },
    ];
    // SAFETY: two device descriptions, sized correctly.
    unsafe { RegisterRawInputDevices(&devices, size_of::<RAWINPUTDEVICE>() as u32).is_ok() }
}

/// Reads a WM_INPUT message.
pub fn read(lparam: isize) -> Option<Raw> {
    // Big enough for a keyboard event and a short HID report.
    let mut buffer = [0u64; 16];
    let mut size = size_of::<[u64; 16]>() as u32;
    // SAFETY: reads at most `size` bytes into the aligned buffer.
    let read = unsafe {
        GetRawInputData(HRAWINPUT(lparam as *mut _), RID_INPUT, Some(buffer.as_mut_ptr().cast()), &mut size, size_of::<RAWINPUTHEADER>() as u32)
    };
    if read == u32::MAX || (read as usize) < size_of::<RAWINPUTHEADER>() {
        return None;
    }
    // SAFETY: the buffer holds at least a header, written by Windows.
    let input = unsafe { &*(buffer.as_ptr() as *const RAWINPUT) };
    if input.header.dwType == RIM_TYPEKEYBOARD.0 {
        // SAFETY: the union holds keyboard data for a keyboard event.
        let key = unsafe { input.data.keyboard };
        return lock_key(key.VKey, key.Flags, |vk| {
            // SAFETY: plain key state query.
            let state = unsafe { GetKeyState(i32::from(vk)) };
            state & 1 == 1
        });
    }
    if input.header.dwType != RIM_TYPEHID.0 {
        return None;
    }
    // SAFETY: the union holds HID data for a HID event; the report bytes
    // follow it, inside what Windows wrote.
    let report = unsafe {
        let hid = &input.data.hid;
        let len = (hid.dwSizeHid * hid.dwCount) as usize;
        let start = hid.bRawData.as_ptr();
        let end = (buffer.as_ptr() as *const u8).add(read as usize);
        if start.add(len) > end {
            return None;
        }
        std::slice::from_raw_parts(start, len)
    };
    // [report id] [usage lo] [usage hi]; all zero is the release.
    let usage = u16::from_le_bytes([*report.get(1)?, *report.get(2)?]);
    (usage != 0).then(|| Raw::Media { usage, device: device_name(input.header.hDevice) })
}

/// A lock key let go, with the state it left (`toggled` reads it); none for
/// any other key, and none while it's going down.
fn lock_key(vk: u16, flags: u16, toggled: impl Fn(u16) -> bool) -> Option<Raw> {
    if flags & RI_KEY_BREAK == 0 {
        return None;
    }
    match vk {
        v if v == VK_CAPITAL.0 => Some(Raw::CapsLock(toggled(v))),
        v if v == VK_NUMLOCK.0 => Some(Raw::NumLock(toggled(v))),
        _ => None,
    }
}

fn device_name(device: HANDLE) -> String {
    let mut name = [0u16; 512];
    let mut size = name.len() as u32;
    // SAFETY: writes at most `size` characters into `name`.
    let got = unsafe { GetRawInputDeviceInfoW(Some(device), RIDI_DEVICENAME, Some(name.as_mut_ptr().cast()), &mut size) };
    if got == u32::MAX {
        return String::new();
    }
    String::from_utf16_lossy(&name[..got as usize]).trim_end_matches('\0').to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_and_num_lock_are_told_as_they_are_let_go_with_their_state() {
        let on = |_: u16| true;
        assert!(matches!(lock_key(VK_CAPITAL.0, RI_KEY_BREAK, on), Some(Raw::CapsLock(true))));
        assert!(matches!(lock_key(VK_NUMLOCK.0, RI_KEY_BREAK, |_| false), Some(Raw::NumLock(false))));
        assert!(lock_key(VK_NUMLOCK.0, 0, on).is_none(), "going down says nothing");
        assert!(lock_key(0x41, RI_KEY_BREAK, on).is_none(), "any other key says nothing");
    }
}
