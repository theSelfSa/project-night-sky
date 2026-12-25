//! The island's shelf: files dropped on it are held there, to be dragged out
//! again somewhere else. Only their paths are kept, newest first; nothing is
//! copied or moved, and a file that's gone by the next start drops off.

use std::path::{Path, PathBuf};

/// The most files held: the oldest go when more are dropped.
pub const MOST: usize = 50;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileShelf {
    /// The files held, newest first.
    pub files: Vec<String>,
    /// Where they're kept between runs (none in tests that keep nothing).
    at: Option<PathBuf>,
}

impl FileShelf {
    /// The shelf as it was left, without what's no longer there.
    pub fn load(at: &Path) -> Self {
        let kept: Vec<String> = std::fs::read_to_string(at).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let files: Vec<String> = kept.iter().filter(|f| Path::new(f).exists()).cloned().collect();
        let shelf = Self { files, at: Some(at.to_path_buf()) };
        if shelf.files.len() != kept.len() {
            shelf.save();
        }
        shelf
    }

    /// Holds `paths`, newest first; ones already held move to the front.
    /// True when anything changed.
    pub fn add(&mut self, paths: &[String]) -> bool {
        let before = self.files.clone();
        for path in paths.iter().rev().filter(|p| !p.trim().is_empty()) {
            self.files.retain(|f| !f.eq_ignore_ascii_case(path));
            self.files.insert(0, path.clone());
        }
        self.files.truncate(MOST);
        let changed = self.files != before;
        if changed {
            self.save();
        }
        changed
    }

    /// Lets go of one file (it stays where it is on disk).
    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.files.len() {
            return false;
        }
        self.files.remove(index);
        self.save();
        true
    }

    /// Lets go of them all (they stay where they are on disk).
    pub fn clear(&mut self) -> bool {
        if self.files.is_empty() {
            return false;
        }
        self.files.clear();
        self.save();
        true
    }

    fn save(&self) {
        let Some(at) = &self.at else { return };
        let Ok(text) = serde_json::to_string_pretty(&self.files) else { return };
        if let Some(dir) = at.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let new = at.with_extension("json.new");
        if std::fs::write(&new, text).is_err() || std::fs::rename(&new, at).is_err() {
            crate::log::warn(format!("the shelf couldn't be kept in {}", at.display()));
        }
    }
}

/// A file's name, and the folder it's in, for a line on the shelf.
pub fn name_and_folder(path: &str) -> (String, String) {
    let p = Path::new(path);
    let name = p.file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
    let folder = p.parent().and_then(|d| d.file_name()).map_or_else(String::new, |d| d.to_string_lossy().into_owned());
    (name, folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nightsky-shelf-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn dropped_files_are_held_newest_first_and_once() {
        let mut shelf = FileShelf::default();
        assert!(shelf.add(&["C:/made/up/a.txt".into(), "C:/made/up/b.txt".into()]));
        assert_eq!(shelf.files, ["C:/made/up/a.txt", "C:/made/up/b.txt"]);
        assert!(shelf.add(&["C:/made/up/c.txt".into(), "c:/MADE/up/b.txt".into()]));
        assert_eq!(shelf.files, ["C:/made/up/c.txt", "c:/MADE/up/b.txt", "C:/made/up/a.txt"]);
        assert!(!shelf.add(&["C:/made/up/c.txt".into()]), "the newest dropped again changes nothing");
        assert!(!shelf.add(&["  ".into()]));
        let many: Vec<String> = (0..80).map(|i| format!("C:/made/up/{i}.txt")).collect();
        shelf.add(&many);
        assert_eq!(shelf.files.len(), MOST);
        assert_eq!(shelf.files[0], "C:/made/up/0.txt");
    }

    #[test]
    fn the_shelf_survives_a_restart_without_what_is_gone() {
        let dir = place("keep");
        let (here, gone) = (dir.join("made-up here.txt"), dir.join("made-up gone.txt"));
        std::fs::write(&here, "x").unwrap();
        std::fs::write(&gone, "x").unwrap();
        let at = dir.join("shelf.json");
        let mut shelf = FileShelf::load(&at);
        assert!(shelf.files.is_empty());
        shelf.add(&[here.to_string_lossy().into_owned(), gone.to_string_lossy().into_owned()]);
        std::fs::remove_file(&gone).unwrap();
        let again = FileShelf::load(&at);
        assert_eq!(again.files, [here.to_string_lossy().into_owned()]);
        // Nothing was copied: the shelf holds the path, and the file is where it was.
        assert!(here.exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "the file and the shelf's list, nothing more");
        let mut again = again;
        assert!(again.clear());
        assert!(FileShelf::load(&at).files.is_empty());
        assert!(here.exists(), "clearing lets go of the path, never the file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_line_says_the_name_and_its_folder() {
        assert_eq!(name_and_folder(r"C:\Made\Up\Notes\plan.txt"), ("plan.txt".into(), "Notes".into()));
        assert_eq!(name_and_folder(r"D:\"), (r"D:\".into(), String::new()));
    }
}
