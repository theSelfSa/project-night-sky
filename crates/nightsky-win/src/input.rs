//! Keystrokes, text and mouse wheel through SendInput.
//!
//! Normal keys go out as scan codes, which games, remote desktops and VMs
//! honour; media and browser keys have no scan code and go out as virtual keys.
//! Windows drops injected input aimed at elevated windows (UIPI).

use std::mem::size_of;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC_EX, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    MapVirtualKeyW, SendInput, VIRTUAL_KEY,
};

fn key(vk: u16, up: bool) -> INPUT {
    let media = (0xA6..=0xB7).contains(&vk);
    // SAFETY: plain lookup, no pointers.
    let scan = if media { 0 } else { unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC_EX) } };
    let mut flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    if scan != 0 {
        flags |= KEYEVENTF_SCANCODE;
        if scan & 0xFF00 == 0xE000 {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: (scan & 0xFF) as u16, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    }
}

/// How long since the last key or pointer input anywhere in this session,
/// in ms: what "untouched" means for idle life.
pub fn idle_ms() -> u32 {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: fills a local struct of the size it's told.
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return 0;
    }
    // SAFETY: reads the tick count; both wrap together after 49 days.
    unsafe { GetTickCount() }.wrapping_sub(info.dwTime)
}

fn send(inputs: &[INPUT]) -> bool {
    // SAFETY: a slice of fully initialised INPUT structs.
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

/// Presses `keys` in order, then releases them in reverse: a shortcut.
pub fn combo(keys: &[u16]) -> bool {
    let mut inputs: Vec<INPUT> = keys.iter().map(|&k| key(k, false)).collect();
    inputs.extend(keys.iter().rev().map(|&k| key(k, true)));
    send(&inputs)
}

/// Presses a key and keeps it down (Alt for the switcher) until [`key_up`].
pub fn key_down(vk: u16) -> bool {
    send(&[key(vk, false)])
}

pub fn key_up(vk: u16) -> bool {
    send(&[key(vk, true)])
}

/// Types text as Unicode characters, whatever the keyboard layout.
pub fn text(text: &str) -> bool {
    let mut inputs = Vec::new();
    for unit in text.encode_utf16() {
        for up in [false, true] {
            let flags = if up { KEYEVENTF_UNICODE | KEYEVENTF_KEYUP } else { KEYEVENTF_UNICODE };
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: 0 },
                },
            });
        }
    }
    send(&inputs)
}

/// Moves the mouse pointer by this many pixels (exactly, whatever the mouse
/// speed setting).
pub fn pointer(dx: i32, dy: i32) -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};
    let mut p = POINT::default();
    // SAFETY: reads into a local point, then moves the cursor.
    unsafe { GetCursorPos(&mut p).is_ok() && SetCursorPos(p.x + dx, p.y + dy).is_ok() }
}

/// Whether a screen reader runs, as it tells Windows.
pub fn screen_reader() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETSCREENREADER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    let mut on = windows::core::BOOL(0);
    // SAFETY: this request writes one BOOL.
    unsafe { SystemParametersInfoW(SPI_GETSCREENREADER, 0, Some((&mut on as *mut windows::core::BOOL).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok() && on.as_bool()
}

/// Whether the mouse's buttons are swapped in Windows. What's sent is the
/// button itself, and what it does is the other one's then.
pub fn swapped() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
    // SAFETY: a plain query.
    unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 }
}

/// A mouse click where the pointer is: the right button's, or the left's, by
/// what they do.
pub fn click(right: bool) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP};
    let (down, up) = if right != swapped() { (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP) } else { (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP) };
    let button = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    };
    send(&[button(down), button(up)])
}

/// Mouse wheel for the window in front. Windows sends wheel input to the
/// window under the pointer, so a pointer resting on another window would
/// scroll that one: it first moves into the middle of the window in front
/// (and stays there, so the next notch goes straight through).
pub fn wheel_in_front(horizontal: bool, delta: i32) -> bool {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetCursorPos, GetForegroundWindow, GetWindowRect, SetCursorPos, WindowFromPoint};
    // SAFETY: reads the foreground window, the pointer and a window rectangle into locals.
    unsafe {
        let front = GetForegroundWindow();
        let mut p = POINT::default();
        if !front.is_invalid() && GetCursorPos(&mut p).is_ok() && GetAncestor(WindowFromPoint(p), GA_ROOT) != front {
            let mut r = RECT::default();
            if GetWindowRect(front, &mut r).is_ok() && r.right > r.left && r.bottom > r.top {
                let _ = SetCursorPos(r.left + (r.right - r.left) / 2, r.top + (r.bottom - r.top) / 2);
            }
        }
    }
    wheel(horizontal, delta)
}

/// Mouse wheel at the cursor. 120 is one classic notch; positive scrolls up or right.
pub fn wheel(horizontal: bool, delta: i32) -> bool {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: delta as _,
                dwFlags: if horizontal { MOUSEEVENTF_HWHEEL } else { MOUSEEVENTF_WHEEL },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    send(&[input])
}
