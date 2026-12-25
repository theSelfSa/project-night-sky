//! What everyday use keeps between runs, in `%LOCALAPPDATA%\Project Night Sky\wallpaper`:
//! `everyday.json` (the set in use, Keep, each set's deck and rotation
//! memory), `history.json` and `hidden.json`. Every file is written whole
//! through a temporary file and a rename.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::deck::Deck;
use super::history::History;
use super::library::norm;
use super::schedule::Memory;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Everyday {
    /// The set in use, by name (empty: Everything).
    pub active: String,
    /// The wallpaper kept (rotation paused), by key.
    pub kept: Option<String>,
    /// Each set's deck, by its name in lower case.
    pub decks: BTreeMap<String, Deck>,
    /// Each set's rotation memory, by its name in lower case.
    pub memory: BTreeMap<String, Memory>,
}

/// One wallpaper never to show again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hidden {
    pub key: String,
    pub name: String,
    /// Seconds since 1970 it was hidden.
    pub at: i64,
}

/// Hidden wallpapers, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HiddenList {
    pub list: Vec<Hidden>,
}

impl HiddenList {
    pub fn keys(&self) -> HashSet<String> {
        self.list.iter().map(|h| norm(&h.key)).collect()
    }

    pub fn contains(&self, key: &str) -> bool {
        let k = norm(key);
        self.list.iter().any(|h| norm(&h.key) == k)
    }

    /// Hides it; false when it already was.
    pub fn hide(&mut self, h: Hidden) -> bool {
        if h.key.trim().is_empty() || self.contains(&h.key) {
            return false;
        }
        self.list.insert(0, h);
        true
    }

    /// Shows it again; false when it wasn't hidden.
    pub fn unhide(&mut self, key: &str) -> bool {
        let k = norm(key);
        let before = self.list.len();
        self.list.retain(|h| norm(&h.key) != k);
        self.list.len() != before
    }
}

/// The set's key in the maps.
pub fn set_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Where the files are.
#[derive(Clone, Debug)]
pub struct Files {
    pub dir: PathBuf,
}

impl Files {
    pub fn here() -> Files {
        Files { dir: crate::wallpaper::root() }
    }

    fn read<T: for<'a> Deserialize<'a> + Default>(&self, name: &str) -> T {
        std::fs::read(self.dir.join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn write<T: Serialize>(&self, name: &str, v: &T) {
        if write_whole(&self.dir.join(name), &serde_json::to_vec_pretty(v).unwrap_or_default()).is_err() {
            crate::log::warn(format!("wallpaper: {name} wasn't saved"));
        }
    }

    pub fn everyday(&self) -> Everyday {
        self.read("everyday.json")
    }
    pub fn save_everyday(&self, e: &Everyday) {
        self.write("everyday.json", e)
    }
    pub fn history(&self) -> History {
        self.read("history.json")
    }
    pub fn save_history(&self, h: &History) {
        self.write("history.json", h)
    }
    pub fn hidden(&self) -> HiddenList {
        self.read("hidden.json")
    }
    pub fn save_hidden(&self, h: &HiddenList) {
        self.write("hidden.json", h)
    }
}

/// Writes a file whole: a temporary file beside it, then a rename.
pub fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_once_and_shown_again() {
        let mut h = HiddenList::default();
        assert!(h.hide(Hidden { key: "D:\\A.jpg".into(), name: "A".into(), at: 1 }));
        assert!(!h.hide(Hidden { key: "d:/a.JPG".into(), ..Default::default() }), "already");
        assert!(!h.hide(Hidden::default()), "nothing to hide");
        assert!(h.contains("D:/a.jpg") && h.keys().contains("d:\\a.jpg"));
        assert!(h.unhide("d:\\a.jpg"));
        assert!(!h.unhide("d:\\a.jpg"));
        assert!(h.list.is_empty());
    }

    #[test]
    fn everything_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("nightsky-everyday-{}", std::process::id()));
        let f = Files { dir: dir.clone() };
        assert_eq!(f.everyday(), Everyday::default(), "nothing saved yet");
        let mut e = Everyday { active: "Calm".into(), kept: Some("we:1".into()), ..Default::default() };
        let mut d = Deck::new(9);
        d.next(&["a".into(), "b".into()], &[]);
        e.decks.insert(set_key("Calm"), d);
        e.memory.insert(set_key("Calm"), Memory { since: Some(10), dark: Some(true), signin: Some(3) });
        f.save_everyday(&e);
        assert_eq!(f.everyday(), e);
        let mut hid = HiddenList::default();
        hid.hide(Hidden { key: "x".into(), name: "X".into(), at: 2 });
        f.save_hidden(&hid);
        assert_eq!(f.hidden(), hid);
        assert!(!dir.join("hidden.part").exists(), "no temporary file left");
        std::fs::write(dir.join("history.json"), b"{ not json").unwrap();
        assert_eq!(f.history(), History::default(), "a broken file reads as empty");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
