//! The pictures in your wallpaper folders, found on the worker and kept up
//! to date by the watcher. OneDrive pictures that aren't downloaded (and
//! offline files) are listed as placeholders and never opened unless you
//! allow it, so browsing never starts a download.

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Windows' "recall on data access" and "offline" attributes.
const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
const RECALL_ON_OPEN: u32 = 0x0004_0000;
const OFFLINE: u32 = 0x0000_1000;
const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;

/// At most this many pictures per index: a huge folder still answers.
pub const MOST: usize = 100_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub path: PathBuf,
    pub bytes: u64,
    /// Last written, Unix seconds.
    pub modified: u64,
    /// Not on this PC yet (OneDrive) or offline.
    pub placeholder: bool,
}

/// Whether attributes mean opening the file would download it.
pub fn is_placeholder(attributes: u32) -> bool {
    attributes & (RECALL_ON_DATA_ACCESS | RECALL_ON_OPEN | OFFLINE) != 0
}

/// Every picture under `folders` (into subfolders if `deep`), skipping hidden
/// and system files; placeholders included only when `placeholders`.
pub fn scan(folders: &[PathBuf], deep: bool, placeholders: bool) -> Vec<Picture> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for f in folders {
        walk(f, deep, placeholders, 0, &mut out, &mut seen);
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn walk(dir: &Path, deep: bool, placeholders: bool, depth: u32, out: &mut Vec<Picture>, seen: &mut std::collections::HashSet<PathBuf>) {
    if out.len() >= MOST || depth > 16 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        if out.len() >= MOST {
            return;
        }
        let Ok(meta) = e.metadata() else { continue };
        let attrs = meta.file_attributes();
        if attrs & (HIDDEN | SYSTEM) != 0 {
            continue;
        }
        let path = e.path();
        if meta.is_dir() {
            // Never follow links (a junction loop would never end).
            if deep && !meta.file_type().is_symlink() && attrs & 0x400 == 0 {
                walk(&path, deep, placeholders, depth + 1, out, seen);
            }
            continue;
        }
        if !nightsky_win::wallpaper::is_picture(&path) {
            continue;
        }
        let placeholder = is_placeholder(attrs);
        if placeholder && !placeholders {
            continue;
        }
        if !seen.insert(path.clone()) {
            continue;
        }
        let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
        out.push(Picture { path, bytes: meta.len(), modified, placeholder });
    }
}

/// Whether a folder is on a network drive (watched by polling instead).
pub fn on_network(folder: &Path) -> bool {
    let s = folder.to_string_lossy();
    if s.starts_with(r"\\") && !s.starts_with(r"\\?\") {
        return true;
    }
    let root: Vec<u16> = format!("{}\\", s.get(..2).unwrap_or("")).encode_utf16().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated root path that outlives the call.
    unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(windows::core::PCWSTR(root.as_ptr())) == 4 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_known_by_their_attributes() {
        assert!(is_placeholder(0x0040_0000 | 0x20));
        assert!(is_placeholder(0x1000));
        assert!(!is_placeholder(0x20));
    }

    #[test]
    fn scans_pictures_only_and_into_subfolders() {
        let root = std::env::temp_dir().join(format!("nightsky-index-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).unwrap();
        for f in ["a.jpg", "b.PNG", "notes.txt", "sub/c.heic"] {
            std::fs::write(root.join(f), b"x").unwrap();
        }
        let flat = scan(std::slice::from_ref(&root), false, false);
        assert_eq!(flat.iter().map(|p| p.path.file_name().unwrap().to_string_lossy().to_string()).collect::<Vec<_>>(), vec!["a.jpg", "b.PNG"]);
        let deep = scan(std::slice::from_ref(&root), true, false);
        assert_eq!(deep.len(), 3);
        // The same folder twice counts once.
        assert_eq!(scan(&[root.clone(), root.clone()], true, false).len(), 3);
        assert!(scan(&[root.join("missing")], true, false).is_empty());
        assert!(!on_network(&root));
        assert!(on_network(Path::new(r"\\server\share\pics")));
        let _ = std::fs::remove_dir_all(&root);
    }
}
