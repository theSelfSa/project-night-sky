//! Where this program may change files. For you, wherever Windows lets you.
//! Under test, inside one made-up folder and nowhere else: everything that
//! changes a file asks here first.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The folder a test keeps this program in. It also makes it show made-up
/// places in the sidebar and keep a clipboard of its own.
pub const BOX: &str = "NIGHTSKY_FILES_BOX";

pub fn boxed() -> Option<&'static Path> {
    static ONE: OnceLock<Option<PathBuf>> = OnceLock::new();
    ONE.get_or_init(|| std::env::var_os(BOX).filter(|b| !b.is_empty()).map(PathBuf::from)).as_deref()
}

/// Whether `path` may be changed, moved, deleted or made.
#[cfg(not(test))]
pub fn may_change(path: &Path) -> bool {
    boxed().is_none_or(|b| inside(path, b))
}

/// This program's own tests never change anything outside their own folders.
#[cfg(test)]
pub fn may_change(path: &Path) -> bool {
    let temp = std::env::temp_dir();
    path.strip_prefix(&temp).ok().and_then(|p| p.components().next()).and_then(|c| c.as_os_str().to_str()).is_some_and(|first| first.starts_with(crate::testbox::NAME)) && inside(path, &temp)
}

/// Whether `path` is in `folder` (or the folder itself), links followed.
pub fn inside(path: &Path, folder: &Path) -> bool {
    if path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return false;
    }
    let Ok(folder) = folder.canonicalize() else { return false };
    // The thing itself may not be there yet, or be a link that's to be
    // deleted as one: what counts is the folder it's in.
    let mut at = path.parent();
    while let Some(p) = at {
        if let Ok(p) = p.canonicalize() {
            return p.starts_with(&folder) || path.canonicalize().is_ok_and(|p| p == folder);
        }
        at = p.parent();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_stay_in_their_own_folder() {
        let b = crate::testbox::Box::new("bounds");
        b.file("a.txt", b"a");
        assert!(may_change(&b.dir.join("a.txt")));
        assert!(may_change(&b.dir.join("not yet").join("there.txt")));
        assert!(!may_change(&b.dir.join("..").join("a.txt")));
        assert!(!may_change(&std::env::temp_dir()));
        assert!(!may_change(&std::env::temp_dir().join("someone-elses.txt")));
        assert!(!may_change(Path::new(r"C:\Windows\x.txt")));
        assert!(inside(&b.dir.join("a.txt"), &b.dir) && inside(&b.dir, &b.dir));
        assert!(!inside(&b.dir.join("a.txt"), &b.dir.join("other")));
    }
}
