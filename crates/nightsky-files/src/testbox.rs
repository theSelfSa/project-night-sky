//! A test's own folder with made-up files, under the temp folder, gone after.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

pub const NAME: &str = "nightsky-files-test-";

pub struct Box {
    pub dir: PathBuf,
}

impl Box {
    pub fn new(what: &str) -> Box {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("{NAME}{}-{}-{what}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&dir).expect("a new folder");
        // As Windows writes it: the temp folder's name can be a short one.
        let dir = PathBuf::from(dir.canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\"));
        Box { dir }
    }
    pub fn file(&self, name: &str, what: &[u8]) -> PathBuf {
        let p = self.dir.join(name);
        std::fs::write(&p, what).unwrap();
        p
    }
    pub fn folder(&self, name: &str) -> PathBuf {
        let p = self.dir.join(name);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    pub fn hide(&self, name: &str) {
        use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, SetFileAttributesW};
        // SAFETY: a file of the test's own.
        unsafe { SetFileAttributesW(&windows::core::HSTRING::from(self.dir.join(name).as_path()), FILE_ATTRIBUTE_HIDDEN).unwrap() };
    }
    /// Every file and folder in it, with what's in each file.
    pub fn all(&self) -> Vec<(String, Option<String>)> {
        fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, Option<String>)>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                let name = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                if p.is_dir() {
                    out.push((name + "/", None));
                    walk(&p, base, out);
                } else {
                    out.push((name, Some(String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned())));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.dir, &self.dir, &mut out);
        out.sort();
        out
    }
    pub fn names(&self) -> Vec<String> {
        self.all().into_iter().map(|(n, _)| n).collect()
    }
}

/// `path` by its short name, where the disk keeps them (else as it is).
pub fn short(path: &Path) -> PathBuf {
    use windows::Win32::Storage::FileSystem::GetShortPathNameW;
    let mut name = [0u16; 1024];
    // SAFETY: fills a local, whose size goes with it.
    let n = unsafe { GetShortPathNameW(&windows::core::HSTRING::from(path), Some(&mut name)) } as usize;
    if n == 0 || n > name.len() { path.to_path_buf() } else { PathBuf::from(String::from_utf16_lossy(&name[..n])) }
}

impl Drop for Box {
    fn drop(&mut self) {
        assert!(self.dir.file_name().is_some_and(|n| n.to_string_lossy().starts_with(NAME)));
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
