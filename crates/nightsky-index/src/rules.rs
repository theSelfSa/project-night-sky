//! What the index leaves out, and how likely each place is to hold what's
//! looked for. Hidden things are left out as Explorer leaves them out, and so
//! are Windows' own folder, links to other places (what they lead to is
//! found where it is) and folders you leave out in Settings.

use nightsky_search::names::Place;

// As winnt.h has them.
pub const HIDDEN: u32 = 0x2;
pub const FOLDER: u32 = 0x10;
pub const REPARSE: u32 = 0x400;
/// Opening it would fetch it from the cloud.
pub const RECALL_ON_OPEN: u32 = 0x4_0000;
/// A reparse tag that stands for another place: a link or a junction. A
/// cloud folder's tag doesn't have it, and that is a folder like any other.
const ELSEWHERE: u32 = 0x2000_0000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// Whole folders left out, lower case and with no slash at the end.
    off: Vec<String>,
    /// Folders with a place of their own, the same way.
    places: Vec<(String, u8)>,
}

fn plain(path: &str) -> String {
    path.trim().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

impl Rules {
    /// The rules on this PC: `off` are the folders left out in Settings.
    pub fn new(off: &[String], windows: &str, home: &str, programs: &[String]) -> Rules {
        let off = off.iter().map(String::as_str).chain([windows]).map(plain).filter(|p| p.len() > 1).collect();
        let places = programs.iter().map(|p| (plain(p), Place::Programs as u8)).chain([(plain(home), Place::Yours as u8)]).filter(|(p, _)| p.len() > 2).collect();
        Rules { off, places }
    }

    pub fn here(off: &[String]) -> Rules {
        let var = |v: &str| std::env::var(v).unwrap_or_default();
        Rules::new(off, &var("SystemRoot"), &var("USERPROFILE"), &[var("ProgramFiles"), var("ProgramFiles(x86)"), var("ProgramW6432")])
    }

    /// Whether the thing called `name` is left out, going by itself.
    pub fn leaves_out(&self, name: &str, attributes: u32, tag: u32) -> bool {
        if attributes & HIDDEN != 0 {
            return true;
        }
        if attributes & FOLDER == 0 {
            return false;
        }
        let elsewhere = attributes & REPARSE != 0 && tag & ELSEWHERE != 0;
        elsewhere || attributes & RECALL_ON_OPEN != 0 || name.starts_with('.') || ["node_modules", "__pycache__", "$recycle.bin", "system volume information"].iter().any(|n| name.eq_ignore_ascii_case(n))
    }

    /// Whether `path`, a folder, was left out by its path.
    pub fn off(&self, path: &str) -> bool {
        let p = plain(path);
        self.off.contains(&p)
    }

    /// Whether `path` is in a folder left out.
    pub fn inside_off(&self, path: &str) -> bool {
        let p = plain(path);
        self.off.iter().any(|o| p.strip_prefix(o.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\')))
    }

    /// The place of a folder, if it has one of its own.
    pub fn place(&self, path: &str) -> Option<Place> {
        let p = plain(path);
        self.places.iter().find(|(q, _)| *q == p).map(|(_, n)| if *n == Place::Yours as u8 { Place::Yours } else { Place::Programs })
    }

    /// A short mark of these rules: an index made by others is made again.
    pub fn mark(&self) -> String {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for b in self.off.iter().flat_map(|o| o.bytes().chain([0])).chain([1]).chain(self.places.iter().flat_map(|(p, n)| p.bytes().chain([*n]))) {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        format!("1-{h:016x}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Rules {
        Rules::new(&["E:\\Games\\".into(), String::new()], "C:\\Windows", "C:\\Users\\me", &["C:\\Program Files".into(), String::new()])
    }

    #[test]
    fn hidden_links_and_caches_are_left_out() {
        let r = rules();
        assert!(r.leaves_out("AppData", FOLDER | HIDDEN, 0));
        assert!(r.leaves_out("desktop.ini", HIDDEN, 0));
        assert!(r.leaves_out("node_modules", FOLDER, 0));
        assert!(r.leaves_out(".git", FOLDER, 0));
        assert!(!r.leaves_out(".gitignore", 0x20, 0), "a file with a dot isn't hidden");
        assert!(r.leaves_out("Link", FOLDER | REPARSE, 0xA000_000C), "a link");
        assert!(r.leaves_out("Junction", FOLDER | REPARSE, 0xA000_0003));
        assert!(!r.leaves_out("OneDrive", FOLDER | REPARSE, 0x9000_601A), "a cloud folder is a folder");
        assert!(r.leaves_out("Online only", FOLDER | REPARSE | RECALL_ON_OPEN, 0x9000_601A), "listing it would ask the cloud");
        assert!(!r.leaves_out("Documents", FOLDER, 0));
    }

    #[test]
    fn folders_left_out_by_path() {
        let r = rules();
        assert!(r.off("e:\\games") && r.off("C:\\Windows\\") && !r.off("E:\\Gamesaves"));
        assert!(r.inside_off("E:\\Games\\a\\b.txt") && r.inside_off("E:\\Games") && !r.inside_off("E:\\Gamesaves\\x"));
        assert!(!r.off("C:\\"), "a line left empty leaves nothing out");
        assert_eq!(r.place("c:\\users\\me"), Some(Place::Yours));
        assert_eq!(r.place("C:\\Program Files"), Some(Place::Programs));
        assert_eq!(r.place("C:\\Users"), None);
    }

    #[test]
    fn other_rules_have_another_mark() {
        assert_eq!(rules().mark(), rules().mark());
        assert_ne!(rules().mark(), Rules::new(&[], "C:\\Windows", "C:\\Users\\me", &[]).mark());
    }
}
