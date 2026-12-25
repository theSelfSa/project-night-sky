//! The system-changes ledger: what Project Night Sky changed outside itself, with what
//! was there before, so turning a feature off puts it back exactly.
//!
//! One entry so far, the lock-screen picture: each set makes Windows add or
//! rotate slots (`ImageId_X`, `OriginalFile_X`, `Details_X`) under the
//! lock-screen key, so a clean undo needs the original picture and those values
//! as they were. The ledger lives in
//! `%LOCALAPPDATA%\Project Night Sky\changes\ledger.json`; a copy of the original picture
//! sits beside it in case its file goes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The lock-screen key (under HKCU).
pub const LOCK_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Lock Screen";

/// Whether a value under the lock-screen key is one of the picture's slots.
pub fn is_slot(name: &str) -> bool {
    ["ImageId_", "OriginalFile_", "Details_"].iter().any(|p| name.strip_prefix(p).is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric())))
}

/// A registry value as kept: its type and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raw {
    pub kind: u32,
    pub data: Vec<u8>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// What the lock screen was before Project Night Sky first set it.
#[derive(Clone, Debug, PartialEq)]
pub struct LockEntry {
    pub taken: u64,
    /// `LockScreen.OriginalImageFile` as a path.
    pub original: String,
    /// Our copy of it (a file name in the ledger folder), if it could be read.
    pub copy: Option<String>,
    pub slots: BTreeMap<String, Raw>,
    /// Windows' own copy of the Spotlight switch, if Project Night Sky turned it off.
    pub spotlight: Option<u32>,
}

impl LockEntry {
    /// Whether that switch, `now` as read, must be turned off for the picture
    /// to show after a boot too. What it was is remembered the first time.
    pub fn spotlight_goes_off(&mut self, now: Option<u32>) -> bool {
        let on = now.filter(|v| *v != 0);
        self.spotlight = self.spotlight.or(on);
        on.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ledger {
    pub lock: Option<LockEntry>,
}

impl Ledger {
    pub fn parse(text: &str) -> Ledger {
        let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let lock = v.get("lock_image").and_then(|l| {
            let slots = l
                .get("slots")?
                .as_object()?
                .iter()
                .filter(|(k, _)| is_slot(k))
                .filter_map(|(k, r)| Some((k.clone(), Raw { kind: r.get("kind")?.as_u64()? as u32, data: unhex(r.get("data")?.as_str()?)? })))
                .collect();
            Some(LockEntry {
                taken: l.get("taken").and_then(Value::as_u64).unwrap_or(0),
                original: l.get("original")?.as_str()?.to_string(),
                copy: l.get("copy").and_then(Value::as_str).map(str::to_string),
                slots,
                spotlight: l.get("spotlight").and_then(Value::as_u64).and_then(|v| v.try_into().ok()),
            })
        });
        Ledger { lock }
    }

    pub fn to_json(&self) -> String {
        let lock = self.lock.as_ref().map(|l| {
            json!({
                "taken": l.taken,
                "original": l.original,
                "copy": l.copy,
                "spotlight": l.spotlight,
                "slots": l.slots.iter().map(|(k, r)| (k.clone(), json!({ "kind": r.kind, "data": hex(&r.data) }))).collect::<serde_json::Map<_, _>>(),
            })
        });
        serde_json::to_string_pretty(&json!({ "lock_image": lock })).unwrap_or_else(|_| "{}".into())
    }
}

/// What to do to the slot values to get back to `saved`: (write, delete).
pub fn slot_undo(saved: &BTreeMap<String, Raw>, now: &BTreeMap<String, Raw>) -> (Vec<(String, Raw)>, Vec<String>) {
    let write = saved.iter().filter(|(k, v)| now.get(*k) != Some(*v)).map(|(k, v)| (k.clone(), v.clone())).collect();
    let delete = now.keys().filter(|k| !saved.contains_key(*k)).cloned().collect();
    (write, delete)
}

pub fn folder() -> PathBuf {
    crate::paths::local_dir().join("changes")
}

pub fn load_from(dir: &Path) -> Ledger {
    Ledger::parse(&std::fs::read_to_string(dir.join("ledger.json")).unwrap_or_default())
}

pub fn save_to(dir: &Path, l: &Ledger) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join("ledger.json.part");
    std::fs::write(&tmp, l.to_json())?;
    std::fs::rename(&tmp, dir.join("ledger.json"))
}

// ---------------------------------------------------------------- registry

/// Every slot value under the lock-screen key (any HKCU key, for checks).
pub fn read_slots(key: &str) -> BTreeMap<String, Raw> {
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegEnumValueW, RegOpenKeyExW};
    use windows::core::{HSTRING, PWSTR};
    let mut out = BTreeMap::new();
    let mut k = HKEY::default();
    // SAFETY: a key of our own opening, closed below; buffers sized as passed.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(key), None, KEY_READ, &mut k).is_err() {
            return out;
        }
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut name_len = name.len() as u32;
            let mut kind = 0u32;
            let mut data = vec![0u8; 64 * 1024];
            let mut data_len = data.len() as u32;
            let r = RegEnumValueW(k, i, Some(PWSTR(name.as_mut_ptr())), &mut name_len, None, Some(&mut kind as *mut u32), Some(data.as_mut_ptr()), Some(&mut data_len));
            if r.is_err() {
                break;
            }
            let n = String::from_utf16_lossy(&name[..name_len as usize]);
            if is_slot(&n) {
                data.truncate(data_len as usize);
                out.insert(n, Raw { kind, data });
            }
        }
        let _ = RegCloseKey(k);
    }
    out
}

/// Writes and deletes slot values (only slot names are ever touched).
pub fn apply_slots(key: &str, write: &[(String, Raw)], delete: &[String]) -> bool {
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_VALUE_TYPE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW};
    use windows::core::HSTRING;
    let mut k = HKEY::default();
    let mut ok = true;
    // SAFETY: a key of our own opening, closed below.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(key), None, KEY_SET_VALUE, &mut k).is_err() {
            return false;
        }
        for (n, r) in write.iter().filter(|(n, _)| is_slot(n)) {
            ok &= RegSetValueExW(k, &HSTRING::from(n.as_str()), None, REG_VALUE_TYPE(r.kind), Some(&r.data)).is_ok();
        }
        for n in delete.iter().filter(|n| is_slot(n)) {
            ok &= RegDeleteValueW(k, &HSTRING::from(n.as_str())).is_ok();
        }
        let _ = RegCloseKey(k);
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(kind: u32, b: &[u8]) -> Raw {
        Raw { kind, data: b.to_vec() }
    }

    #[test]
    fn slot_names() {
        assert!(is_slot("ImageId_A") && is_slot("OriginalFile_C") && is_slot("Details_B"));
        assert!(!is_slot("ImageId_") && !is_slot("LockAppAumId") && !is_slot("Details_A\\x") && !is_slot("SlideshowEnabled"));
    }

    #[test]
    fn the_ledger_round_trips() {
        let mut slots = BTreeMap::new();
        slots.insert("ImageId_A".into(), raw(1, &[0x41, 0, 0, 0]));
        slots.insert("OriginalFile_A".into(), raw(3, &[0, 255, 7]));
        slots.insert("NotASlot".into(), raw(4, &[1, 0, 0, 0]));
        let l = Ledger { lock: Some(LockEntry { taken: 7, original: r"C:\pics\lake.jpg".into(), copy: Some("lock-original.jpg".into()), slots, spotlight: Some(1) }) };
        let back = Ledger::parse(&l.to_json());
        let mut want = l.clone();
        want.lock.as_mut().unwrap().slots.remove("NotASlot");
        assert_eq!(back, want);
        assert_eq!(Ledger::parse("garbage"), Ledger::default());
        assert_eq!(Ledger::parse(&Ledger::default().to_json()), Ledger::default());
    }

    #[test]
    fn windows_own_spotlight_switch_is_remembered_once() {
        // As kept by versions that didn't know of it.
        let old = r#"{"lock_image":{"taken":7,"original":"C:\\a.jpg","copy":null,"slots":{}}}"#;
        let mut l = Ledger::parse(old).lock.unwrap();
        assert_eq!(l.spotlight, None);
        assert!(!l.spotlight_goes_off(None), "not there: nothing to turn off");
        assert!(!l.spotlight_goes_off(Some(0)), "off already");
        assert_eq!(l.spotlight, None, "so there's nothing to put back");
        assert!(l.spotlight_goes_off(Some(1)));
        assert!(!l.spotlight_goes_off(Some(0)));
        assert_eq!(l.spotlight, Some(1), "off now, and it was on");
        assert!(l.spotlight_goes_off(Some(1)), "Windows turned it on again");
    }

    #[test]
    fn undo_puts_back_exactly_the_saved_slots() {
        let mut saved = BTreeMap::new();
        saved.insert("ImageId_A".into(), raw(1, b"a"));
        saved.insert("Details_A".into(), raw(1, b"da"));
        let mut now = saved.clone();
        now.insert("Details_A".into(), raw(1, b"changed"));
        now.insert("ImageId_C".into(), raw(1, b"c"));
        now.insert("OriginalFile_C".into(), raw(3, b"oc"));
        let (write, delete) = slot_undo(&saved, &now);
        assert_eq!(write, vec![("Details_A".to_string(), raw(1, b"da"))]);
        assert_eq!(delete, vec!["ImageId_C".to_string(), "OriginalFile_C".to_string()]);
        assert_eq!(slot_undo(&saved, &saved), (vec![], vec![]));
    }

    /// The registry part on a key of its own under HKCU, removed after.
    #[test]
    fn registry_slots_round_trip_on_a_test_key() {
        let key = format!(r"Software\NightSky-test-ledger-{}", std::process::id());
        nightsky_win::registry::set(&key, "ImageId_A", "first").unwrap();
        nightsky_win::registry::set(&key, "Keep", "not a slot").unwrap();
        let saved = read_slots(&key);
        assert_eq!(saved.len(), 1);
        nightsky_win::registry::set(&key, "ImageId_A", "second").unwrap();
        nightsky_win::registry::set(&key, "Details_C", "new").unwrap();
        let (w, d) = slot_undo(&saved, &read_slots(&key));
        assert!(apply_slots(&key, &w, &d));
        assert_eq!(read_slots(&key), saved);
        assert_eq!(nightsky_win::registry::text(&key, "Keep").as_deref(), Some("not a slot"));
        nightsky_win::registry::delete_key(&key);
    }
}
