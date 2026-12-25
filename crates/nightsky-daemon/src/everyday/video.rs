//! Video wallpapers from the background app's side: the first frame of each
//! video as a still (what the transition plays into, and what Windows shows
//! under the video), and which screens play which video.
//!
//! Into a video: the still is set with a transition, as any picture; once
//! it has landed, nightsky-live plays the video over it from that same frame.
//! Out of a video: the video stops first, then the change goes on from the
//! still Windows shows.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::wallpaper::engine_still::read_index;

use super::library::{norm, same};
use super::state::write_whole;

/// `%LOCALAPPDATA%\Project Night Sky\wallpaper\video`.
pub fn dir() -> PathBuf {
    crate::wallpaper::root().join("video")
}

fn index_file(dir: &Path) -> PathBuf {
    dir.join("index.json")
}

/// The still's file name for a video: from its path, size and write time, so
/// a changed video gets a new one.
pub fn still_name(video: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    norm(&video.display().to_string()).hash(&mut h);
    if let Ok(m) = std::fs::metadata(video) {
        m.len().hash(&mut h);
        m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).hash(&mut h);
    }
    format!("{:016x}.jpg", h.finish())
}

/// The first frame of `video` as a still, made once and kept. The longest
/// side is at most 3840 pixels: Windows scales it as it would the video.
pub fn first_frame_still(video: &Path) -> Result<PathBuf, String> {
    first_frame_still_in(&dir(), video)
}

pub fn first_frame_still_in(dir: &Path, video: &Path) -> Result<PathBuf, String> {
    if !video.is_file() {
        return Err("the video isn't there".into());
    }
    let file = dir.join(still_name(video));
    let mut index = read_index(dir);
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if file.is_file() && index.contains_key(&name) {
        return Ok(file);
    }
    let f = nightsky_win::video::first_frame(video, 3840)?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    nightsky_win::wall_io::save_jpg(&file, &f.pixels, f.width, f.height, 0.95).map_err(|e| format!("the still wasn't saved: {e}"))?;
    // Stills of videos no longer there go; the index names the rest.
    index.retain(|k, v| Path::new(v).is_file() && dir.join(k).is_file());
    index.insert(name, video.display().to_string());
    let _ = write_whole(&index_file(dir), &serde_json::to_vec_pretty(&index).unwrap_or_default());
    Ok(file)
}

/// The first frame still of `video`, when it's made already.
pub fn made_still(video: &Path) -> Option<PathBuf> {
    let dir = dir();
    let name = still_name(video);
    let file = dir.join(&name);
    (file.is_file() && read_index(&dir).contains_key(&name)).then_some(file)
}

/// The video a still was made from, when `path` is one of them.
pub fn original_of_still(path: &str) -> Option<String> {
    original_in(&dir(), path)
}

pub fn original_in(dir: &Path, path: &str) -> Option<String> {
    let p = Path::new(path.trim_end_matches('\0'));
    if !p.parent().is_some_and(|d| same(&d.display().to_string(), &dir.display().to_string())) {
        return None;
    }
    let name = p.file_name()?.to_string_lossy().into_owned();
    read_index(dir).into_iter().find(|(k, _)| k.eq_ignore_ascii_case(&name)).map(|(_, v)| v)
}

// ----------------------------------------------------- screens playing video

fn screens_file() -> PathBuf {
    crate::wallpaper::root().join("video-screens.json")
}

/// Which screens play which video now (screen id → video path), as kept.
pub fn playing() -> BTreeMap<String, String> {
    std::fs::read(screens_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_playing(m: &BTreeMap<String, String>) {
    if m.is_empty() {
        let _ = std::fs::remove_file(screens_file());
        return;
    }
    let _ = write_whole(&screens_file(), &serde_json::to_vec_pretty(m).unwrap_or_default());
}

/// Plays `video` on `screens` (all of `all` when none), keeping the others.
pub fn with_video(mut now: BTreeMap<String, String>, all: &[String], screens: Option<&[String]>, video: &str) -> BTreeMap<String, String> {
    let on: Vec<String> = match screens {
        Some(s) => s.to_vec(),
        None => all.to_vec(),
    };
    for s in on {
        now.retain(|k, _| !nightsky_win::wallpaper::same_screen(k, &s));
        now.insert(s, video.to_string());
    }
    now
}

/// Stops video on `screens` (every screen when none).
pub fn without_video(mut now: BTreeMap<String, String>, screens: Option<&[String]>) -> BTreeMap<String, String> {
    match screens {
        None => now.clear(),
        Some(s) => now.retain(|k, _| !s.iter().any(|x| nightsky_win::wallpaper::same_screen(k, x))),
    }
    now
}

/// Whether the picture Windows shows on a screen is still the video's: its
/// first frame, or a still nightsky-live froze from it. Anything else means
/// the wallpaper was changed elsewhere, and the video stops there.
pub fn still_shows(windows_has: &str, first_frame: &str, live_stills: &Path) -> bool {
    let w = windows_has.trim_end_matches('\0');
    same(w, first_frame) || Path::new(w).parent().is_some_and(|d| same(&d.display().to_string(), &live_stills.display().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_frame_is_made_once_and_names_its_video() {
        let root = std::env::temp_dir().join(format!("nightsky-vstill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let clip = root.join("clip.mp4");
        nightsky_win::video::write_test_clip(&clip, 256, 160, 12, 24).unwrap();
        let stills = root.join("video");
        let a = first_frame_still_in(&stills, &clip).unwrap();
        assert!(a.is_file());
        let made = std::fs::metadata(&a).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let b = first_frame_still_in(&stills, &clip).unwrap();
        assert_eq!(a, b);
        assert_eq!(std::fs::metadata(&b).unwrap().modified().unwrap(), made, "kept, not made again");
        assert_eq!(original_in(&stills, &a.display().to_string().to_uppercase()).as_deref(), Some(clip.display().to_string().as_str()));
        assert_eq!(original_in(&stills, &clip.display().to_string()), None, "not a still");
        assert!(first_frame_still_in(&stills, &root.join("gone.mp4")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn screens_take_and_drop_videos() {
        let all = vec!["A".to_string(), "B".to_string()];
        let m = with_video(BTreeMap::new(), &all, None, "v.mp4");
        assert_eq!(m.len(), 2);
        let m = with_video(m, &all, Some(&["B".to_string()]), "w.mp4");
        assert_eq!((m["A"].as_str(), m["B"].as_str()), ("v.mp4", "w.mp4"));
        let m = without_video(m, Some(&["a".to_string()]));
        assert_eq!(m.keys().collect::<Vec<_>>(), ["B"]);
        assert!(without_video(m, None).is_empty());
    }

    #[test]
    fn a_change_elsewhere_ends_the_video() {
        let live = Path::new("C:\\L\\Project Night Sky\\wallpaper\\still");
        assert!(still_shows("c:\\l\\project night sky\\wallpaper\\video\\ab.jpg\0", "C:\\L\\Project Night Sky\\wallpaper\\video\\AB.jpg", live));
        assert!(still_shows("C:\\L\\Project Night Sky\\wallpaper\\still\\00ff-1.jpg", "x", live), "frozen by nightsky-live");
        assert!(!still_shows("D:\\Pictures\\sea.jpg", "C:\\L\\Project Night Sky\\wallpaper\\video\\ab.jpg", live));
    }
}
