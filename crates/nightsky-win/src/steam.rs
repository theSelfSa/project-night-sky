//! Installed Steam games, read from Steam's own files (no Steam running needed).

use std::path::{Path, PathBuf};

pub struct SteamGame {
    pub id: String,
    pub name: String,
    /// Seconds since 1970 (0 when Steam has not noted it).
    pub last_played: u64,
    /// The wide picture Steam keeps for it (the tall cover when there is no other).
    pub cover: Option<String>,
}

fn root() -> Option<PathBuf> {
    crate::registry::text("Software\\Valve\\Steam", "SteamPath")
        .map(|p| PathBuf::from(p.replace('/', "\\")))
        .filter(|p| p.join("steamapps").is_dir())
        .or_else(|| Some(PathBuf::from("C:\\Program Files (x86)\\Steam")).filter(|p| p.join("steamapps").is_dir()))
}

/// The game Steam says is running now, by its app id (0 or nothing: none).
pub fn running_game() -> Option<String> {
    crate::registry::dword("Software\\Valve\\Steam", "RunningAppID").filter(|id| *id != 0).map(|id| id.to_string())
}

/// An installed game's name and the folder it's installed in, by its app id.
pub fn game(id: &str) -> Option<(String, String)> {
    let root = root()?;
    for library in libraries(&root) {
        let apps = library.join("steamapps");
        let Ok(text) = std::fs::read_to_string(apps.join(format!("appmanifest_{id}.acf"))) else { continue };
        let name = values(&text, "name").into_iter().next()?;
        let dir = values(&text, "installdir").into_iter().next()?;
        return Some((name, apps.join("common").join(dir).display().to_string()));
    }
    None
}

/// Every installed game in every Steam library.
pub fn installed() -> Vec<SteamGame> {
    let Some(root) = root() else { return Vec::new() };
    let cache = root.join("appcache").join("librarycache");
    let mut games = Vec::new();
    for library in libraries(&root) {
        let Ok(dir) = std::fs::read_dir(library.join("steamapps")) else { continue };
        for file in dir.flatten() {
            let name = file.file_name().to_string_lossy().to_string();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(file.path()) else { continue };
            let (Some(id), Some(title)) = (values(&text, "appid").into_iter().next(), values(&text, "name").into_iter().next()) else { continue };
            let last_played = values(&text, "LastPlayed").into_iter().next().and_then(|v| v.parse().ok()).unwrap_or(0);
            let cover = cover(&cache.join(&id));
            games.push(SteamGame { id, name: title, last_played, cover });
        }
    }
    games
}

/// Steam's app states that mean bytes are moving: an update running or
/// started, downloading, staging, committing. And paused.
const MOVING: u64 = 256 | 1024 | 1_048_576 | 2_097_152 | 4_194_304;
const PAUSED: u64 = 512;

/// A game Steam is downloading or updating right now, or has paused:
/// (app id, name, bytes done, bytes in all, paused). An update only queued
/// or waiting for its schedule isn't one, nor is anything while Steam is shut.
pub fn downloading() -> Vec<(String, String, u64, u64, bool)> {
    if !crate::process::running("steam.exe") {
        return Vec::new();
    }
    let Some(root) = root() else { return Vec::new() };
    let mut out = Vec::new();
    for library in libraries(&root) {
        let Ok(dir) = std::fs::read_dir(library.join("steamapps")) else { continue };
        for file in dir.flatten() {
            let name = file.file_name().to_string_lossy().to_string();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            if let Some(found) = std::fs::read_to_string(file.path()).ok().and_then(|text| in_flight(&text)) {
                out.push(found);
            }
        }
    }
    out
}

/// Every Steam library, the main one first, each once.
fn libraries(root: &Path) -> Vec<PathBuf> {
    let mut libraries = vec![root.to_path_buf()];
    if let Ok(text) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
        for path in values(&text, "path") {
            let path = PathBuf::from(path);
            if !libraries.iter().any(|l| l.to_string_lossy().eq_ignore_ascii_case(&path.to_string_lossy())) {
                libraries.push(path);
            }
        }
    }
    libraries
}

/// One manifest's download, if it has one going.
fn in_flight(text: &str) -> Option<(String, String, u64, u64, bool)> {
    let number = |key: &str| values(text, key).into_iter().next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let flags = number("StateFlags");
    let (done, all) = (number("BytesDownloaded"), number("BytesToDownload"));
    if flags & (MOVING | PAUSED) == 0 || all == 0 || done >= all {
        return None;
    }
    let id = values(text, "appid").into_iter().next()?;
    let title = values(text, "name").into_iter().next()?;
    Some((id, title, done, all, flags & MOVING == 0))
}

/// The widest picture with the game's name, wherever this Steam version keeps it.
fn cover(dir: &Path) -> Option<String> {
    for name in ["header.jpg", "library_header.jpg", "capsule_616x353.jpg", "library_600x900.jpg", "library_capsule.jpg"] {
        let direct = dir.join(name);
        if direct.is_file() {
            return Some(direct.display().to_string());
        }
        let nested = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path().join(name)).find(|p| p.is_file());
        if let Some(p) = nested {
            return Some(p.display().to_string());
        }
    }
    None
}

/// Every value of `"key" "value"` lines in a Steam text file.
fn values(text: &str, key: &str) -> Vec<String> {
    let quoted = format!("\"{key}\"");
    text.lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix(&quoted)?.trim();
            let value = rest.strip_prefix('"')?.strip_suffix('"')?;
            Some(value.replace("\\\\", "\\"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_steam_text_files() {
        let manifest = "\"AppState\"\n{\n\t\"appid\"\t\t\"2358720\"\n\t\"name\"\t\t\"Black Myth: Wukong\"\n\t\"LastPlayed\"\t\t\"1777580758\"\n}";
        assert_eq!(values(manifest, "appid"), ["2358720"]);
        assert_eq!(values(manifest, "name"), ["Black Myth: Wukong"]);
        let folders = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"E:\\\\Games\\\\steamgames\"\n\t}\n}";
        assert_eq!(values(folders, "path"), ["E:\\Games\\steamgames"]);
    }

    #[test]
    fn only_a_download_under_way_is_one() {
        let manifest = |flags: u64, done: u64, all: u64| format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"291550\"\n\t\"name\"\t\t\"Brawlhalla\"\n\t\"StateFlags\"\t\t\"{flags}\"\n\t\"BytesToDownload\"\t\t\"{all}\"\n\t\"BytesDownloaded\"\t\t\"{done}\"\n}}");
        // Installed, or an update only queued (as seen here on 2026-11-17).
        assert_eq!(in_flight(&manifest(4, 0, 25_108_240)), None);
        assert_eq!(in_flight(&manifest(6, 0, 7_526_112)), None);
        // Running, and paused.
        assert_eq!(in_flight(&manifest(1026 | 4, 100, 7_526_112)), Some(("291550".into(), "Brawlhalla".into(), 100, 7_526_112, false)));
        assert_eq!(in_flight(&manifest(512 | 6, 100, 7_526_112)).map(|f| f.4), Some(true));
        // Done is done.
        assert_eq!(in_flight(&manifest(1024, 50, 50)), None);
    }
}
