//! Names and places the window, the background app and `nightsky lock` agree on.

use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::GUID;

pub const EXE: &str = "nightsky-lock.exe";
/// The scheduled task that starts it when Windows locks.
pub const TASK: &str = "Night Sky Lock";

fn known(id: &GUID) -> Option<PathBuf> {
    // SAFETY: Windows gives a string to free, also when it fails.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text.filter(|t| !t.is_empty()).map(PathBuf::from)
    }
}

/// Where it's set up. A folder of its own: `nightsky keys remove` deletes all of
/// `Project Night Sky` in Program Files.
pub fn installed_folder() -> Option<PathBuf> {
    Some(known(&FOLDERID_ProgramFiles)?.join("Night Sky Lock"))
}

/// The program that's set up, if one is.
pub fn installed() -> Option<PathBuf> {
    installed_folder().map(|f| f.join(EXE)).filter(|f| f.is_file())
}

/// `%LOCALAPPDATA%\Project Night Sky\lock`: what the background app prepares. Asked of
/// Windows, not of the environment, which any program can change.
pub fn prepared_folder() -> Option<PathBuf> {
    Some(known(&FOLDERID_LocalAppData)?.join("Project Night Sky").join("lock"))
}

/// Inside it, the design being tried from Settings.
pub const TRY: &str = "try";
/// Inside it, what the window writes: when things happened, never what.
pub const SEEN: &str = "seen.log";
