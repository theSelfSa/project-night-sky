//! What the Apps, Games and Sound rings hold, found each time one
//! opens (so a game installed a minute ago, or a headset just connected, is
//! there).

use std::path::{Path, PathBuf};

use nightsky_engine::{Action, AudioTarget, LaunchSettings, Launcher, ListEntry, Target};
use nightsky_win::audio::Audio;

fn entry(label: &str, detail: String, icon: &str, art: Option<String>, active: bool, target: Target) -> ListEntry {
    ListEntry { label: label.to_string(), detail, icon: icon.to_string(), art, active, target }
}

/// Your apps, in your order; open ones are marked (choosing one brings it
/// forward). Until you make a list of your own, the apps on your dock, as it
/// orders them, and with the dock off Windows' taskbar pins.
pub fn apps(launch: &LaunchSettings, dock: &[Launcher]) -> Vec<ListEntry> {
    let pins;
    let list: &[Launcher] = if !launch.apps.is_empty() {
        &launch.apps
    } else if !dock.is_empty() {
        dock
    } else {
        pins = taskbar_pins();
        &pins
    };
    list.iter()
        .map(|a| {
            let open = nightsky_win::focus::app_window(&a.path).is_some();
            let art = a.art.clone().unwrap_or_else(|| a.path.clone());
            entry(&a.name, if open { "Open".into() } else { String::new() }, "apps", Some(art), open, Target::Action(Action::Launch(a.path.clone())))
        })
        .collect()
}

/// Windows' taskbar pins, as the ring opens them.
fn taskbar_pins() -> Vec<Launcher> {
    nightsky_win::dock::pinned().into_iter().map(|p| Launcher { name: p.name, art: Some(p.link.clone()), path: p.link }).collect()
}

/// Steam games (most recently played first), then the games you added.
pub fn games(launch: &LaunchSettings) -> Vec<ListEntry> {
    let hidden = |name: &str| launch.hide.iter().any(|h| name.to_lowercase().contains(&h.to_lowercase()));
    let mut list = Vec::new();
    if launch.steam {
        let mut steam = nightsky_win::steam::installed();
        steam.retain(|g| !hidden(&g.name));
        steam.sort_by(|a, b| b.last_played.cmp(&a.last_played).then_with(|| a.name.cmp(&b.name)));
        for g in steam {
            list.push(entry(&g.name, "Steam".into(), "game", g.cover, false, Target::Action(Action::Run(format!("steam://rungameid/{}", g.id)))));
        }
    }
    for g in &launch.games {
        let art = g.art.clone().unwrap_or_else(|| g.path.clone());
        let open = nightsky_win::focus::app_window(&g.path).is_some();
        list.push(entry(&g.name, if open { "Running".into() } else { String::new() }, "game", Some(art), open, Target::Action(Action::Launch(g.path.clone()))));
    }
    list
}

/// The folders you chose, or the one the current wallpaper is in.
fn folders(launch: &LaunchSettings) -> Vec<PathBuf> {
    if !launch.wallpapers.is_empty() {
        return launch.wallpapers.iter().map(PathBuf::from).collect();
    }
    crate::wall::current()
        .and_then(|c| Path::new(&c).parent().map(Path::to_path_buf))
        // A Wallpaper Engine item (`we:<id>`) is in no folder.
        .filter(|f| !f.as_os_str().is_empty())
        // One picture chosen from Downloads doesn't make all that's there, private
        // ones too, wallpapers.
        .filter(|f| !nightsky_win::shell::is_catch_all(f))
        // Nor is Windows' own wallpapers' folder one of yours.
        .filter(|f| !crate::everyday::folder::is_windows_own(f))
        // Windows' own cached copy lives in its theme folder; that is no folder of yours.
        .filter(|f| !f.to_string_lossy().to_lowercase().contains("\\microsoft\\windows\\themes"))
        .into_iter()
        .collect()
}

/// The wallpaper folders: yours, or the one the current wallpaper is in
/// (never one of Project Night Sky's own folders of copies and stills).
pub fn wallpaper_folders(launch: &LaunchSettings) -> Vec<PathBuf> {
    let own = crate::paths::local_dir().to_string_lossy().to_lowercase();
    folders(launch).into_iter().filter(|f| !f.to_string_lossy().to_lowercase().starts_with(&own)).collect()
}

/// Whether any wallpaper folder was chosen.
pub fn wallpapers_chosen(launch: &LaunchSettings, sources: &nightsky_engine::wall_config::WallpaperSources) -> bool {
    !launch.wallpapers.is_empty() || !sources.folders.is_empty()
}

/// Every wallpaper folder, in the order rotation reads them, with whether
/// to look into its subfolders: `[launch]`'s (or the current wallpaper's),
/// then Settings › Wallpaper sources'. The picker and rotation both read
/// this, so they show the same folders.
pub fn every_wallpaper_folder(launch: &LaunchSettings, sources: &nightsky_engine::wall_config::WallpaperSources) -> Vec<(PathBuf, bool)> {
    let own = crate::paths::local_dir();
    // The current wallpaper's folder stands in only while none is chosen.
    let first = if launch.wallpapers.is_empty() && !sources.folders.is_empty() { Vec::new() } else { wallpaper_folders(launch) };
    merged_folders(&first, &sources.folders, sources.subfolders, &own)
}

/// `first` (never deeper), then `sources` (deeper when `deep`): each folder
/// once, where it first comes (case, slashes and a closing slash don't
/// matter; deeper if either asks), and none in Project Night Sky's own folder `own`.
fn merged_folders(first: &[PathBuf], sources: &[String], deep: bool, own: &Path) -> Vec<(PathBuf, bool)> {
    let key = |p: &Path| crate::everyday::library::norm(&p.display().to_string()).trim_end_matches('\\').to_string();
    let own = key(own);
    let mut out: Vec<(PathBuf, bool, String)> = Vec::new();
    let candidates = first.iter().map(|f| (f.clone(), false)).chain(sources.iter().filter(|f| !f.trim().is_empty()).map(|f| (PathBuf::from(f.trim()), deep)));
    for (folder, deeper) in candidates {
        let k = key(&folder);
        if k.is_empty() || k == own || k.starts_with(&format!("{own}\\")) {
            continue;
        }
        match out.iter_mut().find(|(_, _, seen)| *seen == k) {
            Some(had) => had.1 |= deeper,
            None => out.push((folder, deeper, k)),
        }
    }
    out.into_iter().map(|(f, d, _)| (f, d)).collect()
}

/// The pictures and videos in `folders`, for the picker: folder by folder,
/// each sorted by path, as rotation reads them, every file once. A folder
/// that's gone or empty adds nothing.
pub fn wallpaper_files(folders: &[(PathBuf, bool)]) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    let mut all = Vec::new();
    for (folder, deep) in folders {
        for p in crate::everyday::library::files_in(std::slice::from_ref(folder), *deep) {
            if seen.insert(crate::everyday::library::norm(&p.display().to_string())) {
                all.push(p);
            }
        }
    }
    all
}

/// Output devices (choosing one moves all sound to it), then each app with
/// sound (choosing one makes the knob its volume). Also each app's level as
/// text, for the island while the knob adjusts it.
pub fn sound(audio: &Audio, name_of: impl Fn(&str) -> String) -> (Vec<ListEntry>, Vec<(String, String)>) {
    let mut list = Vec::new();
    let mut levels = Vec::new();
    for o in audio.outputs().unwrap_or_default() {
        // "Speakers (Realtek(R) Audio)": the name, and the hardware below it.
        let (name, hardware) = match o.name.split_once(" (") {
            Some((n, rest)) => (n.to_string(), rest.trim_end_matches(')').to_string()),
            None => (o.name.clone(), String::new()),
        };
        let detail = if o.default { "In use".to_string() } else { hardware };
        list.push(entry(&name, detail, if o.headphones { "headphones" } else { "speaker" }, None, o.default, Target::Action(Action::Output(o.id))));
    }
    for a in audio.app_sounds().unwrap_or_default() {
        let name = name_of(&a.exe);
        let value = if a.muted { "Muted".to_string() } else { format!("{:.0}%", a.level * 100.0) };
        let target = AudioTarget::App(a.exe.clone());
        let turn = Target::Turn(Action::Volume { target: target.clone(), delta: -2 }, Action::Volume { target, delta: 2 });
        list.push(entry(&name, format!("Volume {value}"), "volume", Some(a.path.clone()), a.playing, turn));
        levels.push((name, value));
    }
    (list, levels)
}

/// The ready-made window layouts; each one's icon draws it on a little screen.
pub fn layouts() -> Vec<ListEntry> {
    nightsky_win::window::LAYOUTS
        .iter()
        .enumerate()
        .map(|(i, (name, x, y, w, h))| {
            let icon = format!("layout:{x:.3},{y:.3},{w:.3},{h:.3}");
            entry(name, String::new(), &icon, None, false, Target::Action(Action::Window(nightsky_engine::WindowOp::Layout(i as u8))))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The live bug: a folder only in Settings › Wallpaper sources never
    /// reached the picker. Both lists are read, `[launch]`'s first, each
    /// folder once; gone and empty ones add nothing.
    #[test]
    fn the_picker_reads_launch_and_wallpaper_sources_folders_once_each() {
        let root = std::env::temp_dir().join(format!("nightsky-launch-folders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (x, y, empty, own) = (root.join("X"), root.join("Y"), root.join("Empty"), root.join("Own"));
        for d in [&x.join("sub"), &y, &empty, &own] {
            std::fs::create_dir_all(d).unwrap();
        }
        for f in [x.join("b.jpg"), x.join("a.png"), x.join("notes.txt"), x.join("sub").join("c.jpg"), y.join("d.jpg"), own.join("copy.png")] {
            std::fs::write(f, b"x").unwrap();
        }
        let s = |p: &Path| p.display().to_string();
        let gone = root.join("Gone");
        // X again in other spelling, asked deeper: once, where it first came, deeper.
        let sources = vec![s(&y), s(&x).to_uppercase().replace('\\', "/") + "/", s(&gone), s(&empty), "  ".into(), s(&own)];
        let folders = merged_folders(std::slice::from_ref(&x), &sources, true, &own);
        assert_eq!(folders, vec![(x.clone(), true), (y.clone(), true), (gone, true), (empty, true)]);
        // Only `[launch]`'s, as before: X alone, not deeper.
        assert_eq!(merged_folders(std::slice::from_ref(&x), &[], true, &own), vec![(x.clone(), false)]);
        // Only Settings' folders: the case that showed nothing.
        assert_eq!(merged_folders(&[], &[s(&y)], false, &own), vec![(y.clone(), false)]);
        let files = wallpaper_files(&folders);
        assert_eq!(files, vec![x.join("a.png"), x.join("b.jpg"), x.join("sub").join("c.jpg"), y.join("d.jpg")], "folder by folder, sorted, no text files");
        // A file reached twice (X shallow, then X deeper) is listed once.
        let twice = wallpaper_files(&[(x.clone(), false), (x.clone(), true)]);
        assert_eq!(twice, vec![x.join("a.png"), x.join("b.jpg"), x.join("sub").join("c.jpg")]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
