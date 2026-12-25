//! Watches the settings folder, themes included, and tells the UI thread when
//! something that changes Project Night Sky's settings does. Other files live there too,
//! such as dock.json and the copy of the last good settings.

use std::path::Path;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    ReadDirectoryChangesW,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::HSTRING;

use crate::app::WM_APP_RELOAD;

/// Room for one read's worth of changes, in the units Windows needs them aligned to.
const BUFFER_WORDS: usize = 8 * 1024;

/// Whether a change to this file, by its path in the settings folder, is one
/// to reload all the settings for. Scripts aren't: each call looks at the file's time.
fn matters(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower == "nightsky.toml" || lower.starts_with("themes\\")
}

/// A mod's files: its manifest or Luau changed, so the mods are read again
/// on their own (that mod restarts), without reloading the settings.
fn a_mods(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.starts_with("mods\\") && (lower.ends_with(".toml") || lower.ends_with(".luau"))
}

/// What `WM_APP_RELOAD`'s wparam says: everything, or the mods alone.
pub const MODS_ONLY: usize = 1;

/// The files named in what ReadDirectoryChangesW wrote: records of a u32 offset
/// to the next one, a u32 action, a u32 name length in bytes, and the name.
fn names_in(bytes: &[u8]) -> Vec<String> {
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let (mut names, mut at) = (Vec::new(), 0);
    while let (Some(next), Some(length)) = (word(at), word(at + 8)) {
        let Some(name) = bytes.get(at + 12..at + 12 + length) else { break };
        let wide: Vec<u16> = name.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        names.push(String::from_utf16_lossy(&wide));
        if next == 0 {
            break;
        }
        at += next;
    }
    names
}

/// Blocks on change notifications for the life of the process.
pub fn spawn(dir: &Path, hwnd: isize) -> std::io::Result<JoinHandle<()>> {
    let dir = HSTRING::from(dir.as_os_str());
    std::thread::Builder::new().name("nightsky-watch".into()).stack_size(128 * 1024).spawn(move || {
        // SAFETY: the folder handle stays open for this thread's life, and the
        // buffer is aligned and long enough for the size passed.
        unsafe {
            let Ok(folder) = CreateFileW(&dir, FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) else {
                return;
            };
            let mut buffer = vec![0u32; BUFFER_WORDS];
            let size = (BUFFER_WORDS * 4) as u32;
            loop {
                let mut got = 0;
                let filter = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME;
                if ReadDirectoryChangesW(folder, buffer.as_mut_ptr().cast(), size, true, filter, Some(&mut got), None, None).is_err() {
                    return;
                }
                let bytes = std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), got as usize);
                // Nothing written means more changed than fit, so anything might have.
                let names = names_in(bytes);
                if got == 0 || names.iter().any(|name| matters(name)) {
                    let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_APP_RELOAD, WPARAM(0), LPARAM(0));
                } else if names.iter().any(|name| a_mods(name)) {
                    let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_APP_RELOAD, WPARAM(MODS_ONLY), LPARAM(0));
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_settings_and_themes_count() {
        assert!(matters("nightsky.toml"));
        assert!(matters("NIGHTSKY.TOML"));
        assert!(matters(r"themes\sumi\theme.json"));
        assert!(!matters("dock.json"));
        assert!(!matters("nightsky.toml.good"));
        assert!(!matters(r"scripts\date.luau"));
        assert!(!matters(r"backups\nightsky.toml"));
        // A mod's files are read again on their own, not with the settings.
        assert!(!matters(r"mods\focus-chime\main.luau"));
        assert!(a_mods(r"mods\focus-chime\main.luau"));
        assert!(a_mods(r"MODS\focus-chime\mod.toml"));
        assert!(!a_mods(r"mods\focus-chime\README.md"));
        assert!(!a_mods("nightsky.toml"));
    }

    fn record(next: u32, name: &str) -> Vec<u8> {
        let wide: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut out = next.to_le_bytes().to_vec();
        out.extend(1u32.to_le_bytes());
        out.extend((wide.len() as u32).to_le_bytes());
        out.extend(wide);
        out
    }

    #[test]
    fn every_name_comes_out_of_a_read() {
        let mut bytes = record(32, "dock.json");
        bytes.resize(32, 0);
        bytes.extend(record(0, "nightsky.toml"));
        assert_eq!(names_in(&bytes), ["dock.json", "nightsky.toml"]);
        assert!(names_in(&[]).is_empty());
        // Cut short, it stops rather than reading past the end.
        assert!(names_in(&bytes[..20]).is_empty());
    }
}
