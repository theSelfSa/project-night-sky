//! Windhawk's mods as its registry key keeps them, for Settings' import:
//! each mod, on or off, its version and its settings. Only read: every key
//! is opened with `KEY_READ` and nothing of Windhawk's is ever written,
//! renamed or deleted.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW};
use windows::core::{HSTRING, PWSTR};

use crate::window_motion::WINDHAWK_MODS;

/// A setting's value: Windhawk keeps numbers (its switches are 0 and 1) and text.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(u32),
    Text(String),
}

/// One mod under Windhawk's key.
#[derive(Clone, Debug, PartialEq)]
pub struct Mod {
    pub id: String,
    /// Switched off in Windhawk (`Disabled` is 1).
    pub disabled: bool,
    pub version: String,
    /// Its settings by name, in the order the key lists them.
    pub settings: Vec<(String, Value)>,
}

/// A key opened for reading, closed when dropped.
struct Key(HKEY);

impl Key {
    fn open(root: HKEY, path: &str) -> Option<Self> {
        let mut key = HKEY::default();
        // SAFETY: opens a key for reading into our own handle, closed on drop.
        (unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key) } == ERROR_SUCCESS).then_some(Self(key))
    }

    /// The names of its subkeys.
    fn subkeys(&self) -> Vec<String> {
        let mut out = Vec::new();
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            // SAFETY: writes at most `len` characters into `name`.
            if unsafe { RegEnumKeyExW(self.0, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) } != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        out
    }

    /// Its numbers and texts, by name (other kinds are left out).
    fn values(&self) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        for i in 0.. {
            let mut name = vec![0u16; 16_384];
            let mut name_len = name.len() as u32;
            let mut data = vec![0u8; 64 * 1024];
            let mut data_len = data.len() as u32;
            let mut kind = 0u32;
            // SAFETY: writes at most `name_len` characters and `data_len` bytes into our buffers.
            let r = unsafe { RegEnumValueW(self.0, i, Some(PWSTR(name.as_mut_ptr())), &mut name_len, None, Some(&mut kind), Some(data.as_mut_ptr()), Some(&mut data_len)) };
            if r != ERROR_SUCCESS {
                // ERROR_MORE_DATA (a value past 64 KB) is passed over; anything else is the end.
                if r == windows::Win32::Foundation::ERROR_MORE_DATA {
                    continue;
                }
                break;
            }
            let name = String::from_utf16_lossy(&name[..name_len as usize]);
            let data = &data[..data_len as usize];
            let Some(value) = decode(REG_VALUE_TYPE(kind), data) else { continue };
            out.push((name, value));
        }
        out
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: our own handle, opened in `open`.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// Whether Windhawk's mods key is there.
pub fn installed() -> bool {
    Key::open(HKEY_LOCAL_MACHINE, WINDHAWK_MODS).is_some()
}

/// Every mod under Windhawk's key, with its settings; None when Windhawk
/// isn't installed.
pub fn mods() -> Option<Vec<Mod>> {
    let root = Key::open(HKEY_LOCAL_MACHINE, WINDHAWK_MODS)?;
    let mut out = Vec::new();
    for id in root.subkeys() {
        let Some(key) = Key::open(root.0, &id) else { continue };
        let own = key.values();
        let number = |name: &str| own.iter().find_map(|(n, v)| (n == name).then_some(v)).and_then(|v| if let Value::Number(n) = v { Some(*n) } else { None });
        let version = own.iter().find_map(|(n, v)| (n == "Version").then_some(v)).and_then(|v| if let Value::Text(t) = v { Some(t.clone()) } else { None }).unwrap_or_default();
        let settings = Key::open(key.0, "Settings").map(|s| s.values()).unwrap_or_default();
        out.push(Mod { disabled: number("Disabled").unwrap_or(0) != 0, version, settings, id });
    }
    Some(out)
}

/// A value's bytes as Windhawk keeps them: a number or text; anything else is None.
fn decode(kind: REG_VALUE_TYPE, data: &[u8]) -> Option<Value> {
    match kind {
        REG_DWORD if data.len() >= 4 => Some(Value::Number(u32::from_le_bytes([data[0], data[1], data[2], data[3]]))),
        REG_SZ | REG_EXPAND_SZ => {
            let wide: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
            Some(Value::Text(String::from_utf16_lossy(&wide)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Vec<u8> {
        s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn numbers_and_texts_are_read_as_windhawk_keeps_them() {
        // A number below zero is kept as its 32-bit pattern.
        assert_eq!(decode(REG_DWORD, &4_294_967_276u32.to_le_bytes()), Some(Value::Number(4_294_967_276)));
        assert_eq!(decode(REG_SZ, &text("made-up.exe")), Some(Value::Text("made-up.exe".into())));
        assert_eq!(decode(REG_SZ, &text("")), Some(Value::Text(String::new())));
        assert_eq!(decode(REG_DWORD, &[1, 0]), None, "too short");
        assert_eq!(decode(windows::Win32::System::Registry::REG_BINARY, &[1, 2, 3, 4]), None);
    }

    #[test]
    fn windhawks_own_key_is_only_read() {
        // Read-only: Windhawk's key under HKLM, if it's installed here.
        let Some(mods) = mods() else { return };
        assert!(installed());
        assert!(mods.iter().all(|m| !m.id.is_empty()));
    }
}
