//! The library as everyday use sees it: every wallpaper Project Night Sky can show, of
//! any kind, by one key. A picture or video is its path; Wallpaper Engine's
//! and Lively's items are `we:<id>` and `lively:<id>`.

use std::path::{Path, PathBuf};

/// What sort of wallpaper an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A picture in a folder.
    Still,
    /// A video file, played by nightsky-live.
    Video,
    /// A picture the online sources downloaded.
    Online,
    /// Wallpaper Engine's item.
    Engine,
    /// Lively's item.
    Lively,
}

impl Kind {
    /// The word a set's tag names it by.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Still => "still",
            Kind::Video => "video",
            Kind::Online => "online",
            Kind::Engine | Kind::Lively => "live",
        }
    }

    /// Where it came from, as the island's chip says it.
    pub fn source(self) -> &'static str {
        match self {
            Kind::Still => "Folders",
            Kind::Video => "Video",
            Kind::Online => "Online",
            Kind::Engine => "Wallpaper Engine",
            Kind::Lively => "Lively",
        }
    }

    /// Whether it's a file Project Night Sky shows itself (a picture or a video).
    pub fn is_file(self) -> bool {
        matches!(self, Kind::Still | Kind::Video | Kind::Online)
    }
}

/// One wallpaper in the library.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The path, or `we:<id>` / `lively:<id>`.
    pub key: String,
    pub name: String,
    /// The folder's own name (for the chip), or the app's.
    pub folder: String,
    pub kind: Kind,
    /// Its own tags (Wallpaper Engine's), as written.
    pub tags: Vec<String>,
    /// Its key colour, when known.
    pub colour: Option<u32>,
    /// Seconds since 1970 it was written (0: not known).
    pub modified: u64,
    /// A picture of it (Wallpaper Engine's or Lively's preview).
    pub thumb: Option<String>,
}

/// Video files Windows' Media Foundation plays (with the codecs installed).
pub const VIDEO_EXTENSIONS: [&str; 7] = ["mp4", "m4v", "mov", "webm", "mkv", "wmv", "avi"];

pub fn is_video(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| VIDEO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Whether `wallpaper:<this>` needs the everyday thread rather than the
/// picture path: a video, or a Wallpaper Engine or Lively item. The picture
/// path decodes stills only, so a video given to it failed as "a codec
/// Windows doesn't have".
pub fn not_a_picture(arg: &str) -> bool {
    arg.starts_with("we:") || arg.starts_with("lively:") || is_video(Path::new(arg))
}

/// A picture or a video Project Night Sky can set from a folder.
pub fn is_wallpaper_file(path: &Path) -> bool {
    nightsky_win::wallpaper::is_picture(path) || is_video(path)
}

/// A key as it compares: case and slashes don't matter.
pub fn norm(key: &str) -> String {
    key.trim().trim_end_matches('\0').replace('/', "\\").to_lowercase()
}

pub fn same(a: &str, b: &str) -> bool {
    norm(a) == norm(b)
}

/// Whether `key` is a file under `folder` (directly, or deeper when `deep`).
pub fn in_folder(key: &str, folder: &str, deep: bool) -> bool {
    let (k, f) = (norm(key), norm(folder));
    let f = f.trim_end_matches('\\');
    if f.is_empty() {
        return false;
    }
    let Some(rest) = k.strip_prefix(f).and_then(|r| r.strip_prefix('\\')) else { return false };
    !rest.is_empty() && (deep || !rest.contains('\\'))
}

impl Entry {
    /// An entry for a file, named by its file and folder.
    pub fn of_file(path: &Path, kind: Kind) -> Entry {
        Entry {
            key: path.display().to_string(),
            name: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            folder: path.parent().and_then(|f| f.file_name()).map(|f| f.to_string_lossy().into_owned()).unwrap_or_default(),
            kind,
            tags: Vec::new(),
            colour: None,
            modified: std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()),
            thumb: None,
        }
    }

    /// The kind a key names, for a key not in the library (a hand pick).
    pub fn kind_of_key(key: &str) -> Option<Kind> {
        if key.starts_with("we:") {
            return Some(Kind::Engine);
        }
        if key.starts_with("lively:") {
            return Some(Kind::Lively);
        }
        let p = Path::new(key);
        if is_video(p) {
            Some(Kind::Video)
        } else if nightsky_win::wallpaper::is_picture(p) {
            Some(Kind::Still)
        } else {
            None
        }
    }

    /// Whether a set's tag names this entry.
    pub fn has_tag(&self, tag: &str, favourite: bool) -> bool {
        let t = tag.trim().trim_start_matches('#').to_lowercase();
        if t.is_empty() {
            return false;
        }
        if t == "favourite" || t == "favorite" || t == "favourites" {
            return favourite;
        }
        if t == self.kind.word() || (t == "picture" && matches!(self.kind, Kind::Still | Kind::Online)) {
            return true;
        }
        if self.tags.iter().any(|own| own.trim().to_lowercase() == t) {
            return true;
        }
        self.colour.is_some_and(|c| crate::island::wallpick::pick::colour_matches(&t, c) == Some(true))
    }
}

/// Every picture and video in these folders, sorted by path.
pub fn files_in(folders: &[PathBuf], deep: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for f in folders {
        walk(f, deep, 0, &mut out, &mut seen);
    }
    out.sort_by_key(|p| norm(&p.display().to_string()));
    out
}

fn walk(dir: &Path, deep: bool, depth: u32, out: &mut Vec<PathBuf>, seen: &mut std::collections::HashSet<String>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for e in read.flatten() {
        let p = e.path();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            // Not too deep, and never through links (they can loop).
            if deep && depth < 8 && !t.is_symlink() {
                walk(&p, deep, depth + 1, out, seen);
            }
        } else if is_wallpaper_file(&p) && seen.insert(norm(&p.display().to_string())) {
            out.push(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(key: &str, kind: Kind) -> Entry {
        Entry { key: key.into(), name: String::new(), folder: String::new(), kind, tags: Vec::new(), colour: None, modified: 0, thumb: None }
    }

    #[test]
    fn videos_and_app_items_skip_the_picture_path() {
        assert!(not_a_picture("E:\\clips\\loop.MP4"));
        assert!(not_a_picture("D:/v/a.webm"));
        assert!(not_a_picture("we:2850239065"));
        assert!(not_a_picture("lively:abc"));
        assert!(!not_a_picture("D:\\Pics\\a.jpg"));
        assert!(!not_a_picture("D:\\Pics\\we.png"));
    }

    #[test]
    fn keys_compare_without_case_or_slashes() {
        assert!(same("D:/Pictures/A.JPG", "d:\\pictures\\a.jpg"));
        assert!(!same("we:12", "we:123"));
    }

    #[test]
    fn folders_hold_their_files_and_deeper_ones_when_asked() {
        assert!(in_folder("D:\\Pics\\a.jpg", "d:/pics/", false));
        assert!(!in_folder("D:\\Pics\\sub\\a.jpg", "D:\\Pics", false));
        assert!(in_folder("D:\\Pics\\sub\\a.jpg", "D:\\Pics", true));
        assert!(!in_folder("D:\\Pictures\\a.jpg", "D:\\Pics", true), "a folder whose name only starts the same");
        assert!(!in_folder("D:\\Pics", "D:\\Pics", true));
        assert!(!in_folder("we:1", "", true));
    }

    #[test]
    fn kinds_by_extension_and_prefix() {
        assert_eq!(Entry::kind_of_key("E:\\v\\Rain.MP4"), Some(Kind::Video));
        assert_eq!(Entry::kind_of_key("E:\\v\\rain.webm"), Some(Kind::Video));
        assert_eq!(Entry::kind_of_key("E:\\v\\rain.jpg"), Some(Kind::Still));
        assert_eq!(Entry::kind_of_key("we:42"), Some(Kind::Engine));
        assert_eq!(Entry::kind_of_key("lively:abc"), Some(Kind::Lively));
        assert_eq!(Entry::kind_of_key("E:\\v\\notes.txt"), None);
    }

    #[test]
    fn tags_name_own_tags_colours_kinds_and_favourites() {
        let mut we = e("we:1", Kind::Engine);
        we.tags = vec!["Nature".into()];
        assert!(we.has_tag("nature", false) && we.has_tag("#Nature", false));
        assert!(we.has_tag("live", false) && !we.has_tag("still", false));
        let mut red = e("D:\\r.jpg", Kind::Still);
        red.colour = Some(0xC02020);
        assert!(red.has_tag("red", false) && red.has_tag("warm", false) && !red.has_tag("blue", false));
        assert!(red.has_tag("still", false) && red.has_tag("picture", false));
        assert!(red.has_tag("favourite", true) && !red.has_tag("favourite", false));
        assert!(!red.has_tag("", true));
        assert!(e("D:\\v.mp4", Kind::Video).has_tag("video", false));
    }
}
