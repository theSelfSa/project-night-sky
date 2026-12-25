//! Per-user registry values: start with Windows, browser native messaging.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::HSTRING;

/// Whether `HKCU\<key>` has a text value `name` (empty name: the default value).
pub fn has(key: &str, name: &str) -> bool {
    // SAFETY: reads one value without copying it.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}

/// Whether `HKLM\<key>` exists (Windows' own state, readable by anyone).
pub fn machine_has(key: &str) -> bool {
    use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW};
    let mut opened = HKEY::default();
    // SAFETY: opens and closes a key handle of our own.
    unsafe {
        let found = RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), None, KEY_READ, &mut opened) == ERROR_SUCCESS;
        if found {
            let _ = RegCloseKey(opened);
        }
        found
    }
}

/// The names of the keys under `HKLM\<key>`, only read.
pub fn machine_keys(key: &str) -> Vec<String> {
    use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW};
    let mut opened = HKEY::default();
    let mut names = Vec::new();
    // SAFETY: opens and closes a key handle of our own, and each name is
    // written into a buffer whose length is passed with it.
    unsafe {
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), None, KEY_READ, &mut opened) != ERROR_SUCCESS {
            return names;
        }
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            if RegEnumKeyExW(opened, i, Some(windows::core::PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            names.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        let _ = RegCloseKey(opened);
    }
    names
}

/// A number value under `HKLM\<key>`, only read.
pub fn machine_dword(key: &str, name: &str) -> Option<u32> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_DWORD};
    let mut data = 0u32;
    let mut size = 4u32;
    // SAFETY: reads at most 4 bytes into `data`.
    let r = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_DWORD, None, Some((&mut data as *mut u32).cast()), Some(&mut size))
    };
    (r == ERROR_SUCCESS).then_some(data)
}

/// Sets a number under `HKLM\<key>`, a key that's there and that Windows lets
/// this account write to.
pub fn set_machine_dword(key: &str, name: &str, value: u32) -> windows::core::Result<()> {
    use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, RegCloseKey, RegOpenKeyExW, RegSetValueExW};
    let mut opened = HKEY::default();
    // SAFETY: opens and closes a key handle of our own.
    unsafe {
        RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), None, KEY_SET_VALUE, &mut opened).ok()?;
        let set = RegSetValueExW(opened, &HSTRING::from(name), None, REG_DWORD, Some(&value.to_le_bytes())).ok();
        let _ = RegCloseKey(opened);
        set
    }
}

/// A number value under `HKCU\<key>`.
pub fn dword(key: &str, name: &str) -> Option<u32> {
    use windows::Win32::System::Registry::RRF_RT_DWORD;
    let mut data = 0u32;
    let mut size = 4u32;
    // SAFETY: reads at most 4 bytes into `data`.
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_DWORD, None, Some((&mut data as *mut u32).cast()), Some(&mut size))
    };
    (r == ERROR_SUCCESS).then_some(data)
}

/// A text value under `HKCU\<key>`.
pub fn text(key: &str, name: &str) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: reads at most `size` bytes into `buf`.
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// A binary value under `HKCU\<key>`.
pub fn binary(key: &str, name: &str) -> Option<Vec<u8>> {
    use windows::Win32::System::Registry::RRF_RT_REG_BINARY;
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut size = 0u32;
    // SAFETY: asks only for the size first, then reads at most that many bytes.
    unsafe {
        if RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_BINARY, None, None, Some(&mut size)) != ERROR_SUCCESS {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_BINARY, None, Some(data.as_mut_ptr().cast()), Some(&mut size)) != ERROR_SUCCESS {
            return None;
        }
        data.truncate(size as usize);
        Some(data)
    }
}

/// Writes a text value under `HKCU\<key>`, creating the key.
pub fn set(key: &str, name: &str, value: &str) -> windows::core::Result<()> {
    let value = HSTRING::from(value);
    let bytes = ((value.len() + 1) * 2) as u32;
    // SAFETY: the value buffer outlives the call; `bytes` includes the terminator.
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_SZ.0, Some(value.as_ptr().cast()), bytes)
            .ok()
    }
}

/// Sets a number under the current user.
pub fn set_dword(key: &str, name: &str, value: u32) -> windows::core::Result<()> {
    let bytes = value.to_le_bytes();
    // SAFETY: the value buffer outlives the call.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_DWORD.0, Some(bytes.as_ptr().cast()), 4).ok() }
}

/// Removes one value; a missing value is not an error.
pub fn delete(key: &str, name: &str) {
    // SAFETY: deletes at most one value under the user's hive.
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name));
    }
}

/// Removes a key and everything under it; a missing key is not an error.
pub fn delete_key(key: &str) {
    // SAFETY: deletes one subtree under the user's hive.
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key));
    }
}
