//! The lock screen shows the live wallpaper's still (opt-in).
//!
//! `LockScreen.SetImageFileAsync` works from an unpackaged process (about 430
//! ms). It's offered only in Picture mode: Spotlight and slideshows are left
//! alone. Before the first set, the ledger keeps the original picture and the
//! lock-screen slots; undo sets the original again and puts the slots back as
//! they were.
//!
//! Windows keeps the Spotlight switch twice: the account's, and one of its own
//! that it reads before anyone has signed in. They can disagree (seen on 26300:
//! off and on), and then the first screen after a boot shows an old Spotlight
//! picture instead of the one set here. So its own is turned off too, which
//! the account may do, and put back by undo.

use std::path::Path;
use std::time::{Duration, Instant};

use windows::Storage::StorageFile;
use windows::System::UserProfile::LockScreen;
use windows::core::HSTRING;

use super::changes::{self, LOCK_KEY, Ledger, LockEntry};
use crate::log;

/// At most one set in this long: each set makes Windows copy the picture
/// and rotate its slots.
pub const MIN_GAP: Duration = Duration::from_secs(300);

/// Picture mode: no Spotlight, no slideshow.
pub fn picture_mode() -> bool {
    let spotlight = nightsky_win::registry::dword(r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager", "RotatingLockScreenEnabled") == Some(1);
    let slideshow = nightsky_win::registry::dword(LOCK_KEY, "SlideshowEnabled") == Some(1);
    !spotlight && !slideshow
}

/// Where Windows keeps its own copy of the Spotlight switch for this account.
fn boot_key() -> Option<String> {
    Some(format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\LogonUI\Creative\{}", nightsky_win::process::user_sid()?))
}

const SPOTLIGHT: &str = "RotatingLockScreenEnabled";

/// The picture shows on the first screen after a boot too.
fn show_at_boot(dir: &Path) -> Result<(), String> {
    let Some(key) = boot_key() else { return Ok(()) };
    let mut l = changes::load_from(dir);
    let Some(entry) = &mut l.lock else { return Ok(()) };
    if !entry.spotlight_goes_off(nightsky_win::registry::machine_dword(&key, SPOTLIGHT)) {
        return Ok(());
    }
    // What it was is on record before it changes.
    changes::save_to(dir, &l).map_err(|e| format!("the ledger wasn't saved: {e}"))?;
    nightsky_win::registry::set_machine_dword(&key, SPOTLIGHT, 0).map_err(|e| e.to_string())?;
    log::info("lock screen: Spotlight was still on for the first screen after a boot; off now");
    Ok(())
}

/// The original picture as a path: Windows gives either a plain path
/// (`E:\x.jpg`, seen on 26300) or a `file:///C:/a%20b.jpg` URI.
pub fn uri_to_path(raw: &str) -> Option<String> {
    let plain = raw.as_bytes().get(1) == Some(&b':') || raw.starts_with("\\\\");
    if plain {
        return Some(raw.to_string());
    }
    let rest = raw.strip_prefix("file:///")?;
    let mut out = Vec::new();
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    Some(String::from_utf8(out).ok()?.replace('/', "\\"))
}

fn original() -> Option<String> {
    let u = LockScreen::OriginalImageFile().ok()?;
    uri_to_path(&u.RawUri().ok()?.to_string())
}

fn set_file(path: &Path) -> windows::core::Result<()> {
    let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.join()?;
    LockScreen::SetImageFileAsync(&f)?.join()
}

/// Remembers the lock screen as it is, once.
fn record(dir: &Path) -> Result<(), String> {
    let mut l = changes::load_from(dir);
    if l.lock.is_some() {
        return Ok(());
    }
    let original = original().ok_or("the lock screen's picture can't be read")?;
    let copy = std::path::Path::new(&original).extension().map(|e| format!("lock-original.{}", e.to_string_lossy())).filter(|name| {
        std::fs::create_dir_all(dir).is_ok() && std::fs::copy(&original, dir.join(name)).is_ok()
    });
    l.lock = Some(LockEntry { taken: super::cache::now_unix(), original, copy, slots: changes::read_slots(LOCK_KEY), spotlight: None });
    changes::save_to(dir, &l).map_err(|e| format!("the ledger wasn't saved: {e}"))
}

/// Shows `still` on the lock screen (recording what was there first).
pub fn show(still: &Path) -> Result<(), String> {
    if !picture_mode() {
        return Err("the lock screen isn't in Picture mode".into());
    }
    record(&changes::folder())?;
    let t = Instant::now();
    set_file(still).map_err(|e| e.to_string())?;
    log::info(format!("lock screen picture set in {} ms", t.elapsed().as_millis()));
    // Without it the picture still shows on every lock.
    if let Err(e) = show_at_boot(&changes::folder()) {
        log::warn(format!("lock screen: after a boot Windows may show an old Spotlight picture: {e}"));
    }
    Ok(())
}

/// Puts the lock screen back as it was, if Project Night Sky changed it.
pub fn undo() -> Result<bool, String> {
    let dir = changes::folder();
    let mut l: Ledger = changes::load_from(&dir);
    let Some(entry) = l.lock.clone() else { return Ok(false) };
    let file = Some(std::path::PathBuf::from(&entry.original)).filter(|p| p.is_file()).or_else(|| entry.copy.as_ref().map(|c| dir.join(c)).filter(|p| p.is_file())).ok_or("the original lock-screen picture is gone")?;
    set_file(&file).map_err(|e| e.to_string())?;
    let (write, delete) = changes::slot_undo(&entry.slots, &changes::read_slots(LOCK_KEY));
    if !changes::apply_slots(LOCK_KEY, &write, &delete) {
        return Err("the lock screen's slots weren't all put back".into());
    }
    if let (Some(was), Some(key)) = (entry.spotlight, boot_key())
        && let Err(e) = nightsky_win::registry::set_machine_dword(&key, SPOTLIGHT, was)
    {
        log::warn(format!("lock screen: Windows' own Spotlight switch wasn't put back: {e}"));
    }
    if let Some(c) = &entry.copy {
        let _ = std::fs::remove_file(dir.join(c));
    }
    l.lock = None;
    changes::save_to(&dir, &l).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_become_paths() {
        assert_eq!(uri_to_path("file:///C:/Users/x/My%20Pictures/a.jpg").as_deref(), Some(r"C:\Users\x\My Pictures\a.jpg"));
        assert_eq!(uri_to_path("file:///C:/a%2"), Some(r"C:\a%2".into()));
        assert_eq!(uri_to_path("ms-appx:///x.jpg"), None);
        assert_eq!(uri_to_path(r"E:\Pics\a b.jpg").as_deref(), Some(r"E:\Pics\a b.jpg"));
        assert_eq!(uri_to_path(r"\\nas\p\a.jpg").as_deref(), Some(r"\\nas\p\a.jpg"));
    }

    /// Writes Windows' own switch as it is, so nothing changes: whether this
    /// account may.
    #[test]
    #[ignore = "live: writes a value of Windows' own, unchanged"]
    fn live_the_account_may_write_the_switch() {
        let key = boot_key().unwrap();
        let Some(now) = nightsky_win::registry::machine_dword(&key, SPOTLIGHT) else { return println!("not there") };
        nightsky_win::registry::set_machine_dword(&key, SPOTLIGHT, now).unwrap();
        assert_eq!(nightsky_win::registry::machine_dword(&key, SPOTLIGHT), Some(now));
        println!("written, and still {now}");
    }

    /// Read-only: the mode and whether the original can be read. Prints no path.
    #[test]
    #[ignore = "live: reads the real lock screen's settings"]
    fn live_read_only_look() {
        // SAFETY: COM for this test thread, as the sources' thread has it.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        if let Ok(u) = LockScreen::OriginalImageFile() {
            let raw = u.RawUri().map(|r| r.to_string()).unwrap_or_default();
            println!("scheme {:?} starts {:?} len {}", u.SchemeName().map(|s| s.to_string()), raw.chars().take(8).collect::<String>(), raw.len());
        }
        let o = original();
        println!("picture mode {} original readable {} file exists {} slots {}", picture_mode(), o.is_some(), o.as_ref().is_some_and(|p| Path::new(p).is_file()), changes::read_slots(LOCK_KEY).len());
    }
}
