//! Downloaded wallpapers: `%LOCALAPPDATA%\Project Night Sky\wallpaper\cache\<source>\`,
//! each picture with a sidecar `.json` (source, title, credit, licence,
//! link, when last used). Writes go to a temporary file renamed into place.
//! Over the cap, the least recently used go first; kept pictures (moved to
//! `wallpaper\kept\`) never count and are never removed.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::online::{Candidate, Provider};

/// One cached picture as the cleaner sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    pub bytes: u64,
    pub used: u64,
}

/// Which items to remove to get `items` under `cap` bytes: the least
/// recently used first, never `keep` (the one on screen now).
pub fn victims(items: &[Item], cap: u64, keep: &[PathBuf]) -> Vec<PathBuf> {
    let mut total: u64 = items.iter().map(|i| i.bytes).sum();
    let mut order: Vec<&Item> = items.iter().collect();
    order.sort_by_key(|i| i.used);
    let mut out = Vec::new();
    for i in order {
        if total <= cap {
            break;
        }
        if keep.iter().any(|k| k == &i.path) {
            continue;
        }
        total = total.saturating_sub(i.bytes);
        out.push(i.path.clone());
    }
    out
}

/// A file name safe on Windows for a provider's id.
pub fn safe_name(id: &str) -> String {
    let s: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' }).collect();
    let s = s.trim_matches('.').to_string();
    if s.is_empty() { "picture".into() } else { s.chars().take(80).collect() }
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The cache, rooted at `root` (`…\wallpaper`).
pub struct Cache {
    pub root: PathBuf,
}

impl Cache {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn folder(&self, p: Provider) -> PathBuf {
        self.root.join("cache").join(p.name())
    }

    pub fn kept(&self) -> PathBuf {
        self.root.join("kept")
    }

    /// Where a candidate goes (its extension from its URL, JPEG if none).
    pub fn path_of(&self, p: Provider, c: &Candidate) -> PathBuf {
        let ext = c.path.split('?').next().and_then(|u| u.rsplit('.').next()).map(|e| e.to_ascii_lowercase()).filter(|e| ["jpg", "jpeg", "png", "webp"].contains(&e.as_str())).unwrap_or_else(|| "jpg".into());
        self.folder(p).join(format!("{}.{ext}", safe_name(&c.id)))
    }

    /// Stores downloaded bytes and the sidecar; returns the picture's path.
    pub fn store(&self, p: Provider, c: &Candidate, bytes: &[u8]) -> std::io::Result<PathBuf> {
        let path = self.path_of(p, c);
        std::fs::create_dir_all(path.parent().unwrap_or(&self.root))?;
        let tmp = path.with_extension("part");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, &path)?;
        write_sidecar(&path, &sidecar(p, c))?;
        Ok(path)
    }

    /// Marks a picture as just used.
    pub fn touch(&self, path: &Path) {
        if let Some(mut v) = read_sidecar(path) {
            v["used"] = json!(now_unix());
            let _ = write_sidecar(path, &v);
        }
    }

    /// Moves a picture (and its sidecar) to `kept`, where it's never removed.
    pub fn keep(&self, path: &Path) -> std::io::Result<PathBuf> {
        let to = self.kept().join(path.file_name().unwrap_or_default());
        std::fs::create_dir_all(self.kept())?;
        std::fs::rename(path, &to)?;
        let _ = std::fs::rename(side(path), side(&to));
        Ok(to)
    }

    /// Everything cached (not kept).
    pub fn items(&self) -> Vec<Item> {
        let mut out = Vec::new();
        let Ok(dirs) = std::fs::read_dir(self.root.join("cache")) else { return out };
        for d in dirs.flatten() {
            let Ok(files) = std::fs::read_dir(d.path()) else { continue };
            for f in files.flatten() {
                let p = f.path();
                if p.extension().is_some_and(|e| e == "json" || e == "part") {
                    continue;
                }
                let bytes = f.metadata().map(|m| m.len()).unwrap_or(0);
                let used = read_sidecar(&p).and_then(|v| v["used"].as_u64()).unwrap_or(0);
                out.push(Item { path: p, bytes, used });
            }
        }
        out
    }

    /// Removes the least recently used until under `cap_mb`; returns how many went.
    pub fn trim(&self, cap_mb: u32, keep: &[PathBuf]) -> usize {
        let gone = victims(&self.items(), cap_mb as u64 * 1024 * 1024, keep);
        for p in &gone {
            let _ = std::fs::remove_file(p);
            let _ = std::fs::remove_file(side(p));
        }
        gone.len()
    }
}

fn side(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".json");
    PathBuf::from(s)
}

pub fn sidecar(p: Provider, c: &Candidate) -> Value {
    json!({ "source": p.name(), "id": c.id, "title": c.title, "credit": c.credit, "licence": c.licence, "link": c.link, "used": now_unix() })
}

pub fn read_sidecar(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(side(path)).ok()?).ok()
}

fn write_sidecar(path: &Path, v: &Value) -> std::io::Result<()> {
    let s = side(path);
    let tmp = s.with_extension("json.part");
    std::fs::write(&tmp, serde_json::to_vec(v).unwrap_or_default())?;
    std::fs::rename(tmp, s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, mb: u64, used: u64) -> Item {
        Item { path: PathBuf::from(name), bytes: mb << 20, used }
    }

    #[test]
    fn oldest_go_first_until_under_the_cap() {
        let items = vec![item("a", 10, 5), item("b", 10, 1), item("c", 10, 9), item("d", 10, 3)];
        assert_eq!(victims(&items, 25 << 20, &[]), vec![PathBuf::from("b"), PathBuf::from("d")]);
        assert!(victims(&items, 40 << 20, &[]).is_empty());
        // The picture on screen stays even if it's the oldest.
        assert_eq!(victims(&items, 25 << 20, &[PathBuf::from("b")]), vec![PathBuf::from("d"), PathBuf::from("a")]);
    }

    #[test]
    fn names_are_safe() {
        assert_eq!(safe_name("a/b:c*?"), "a_b_c__");
        assert_eq!(safe_name(".."), "picture");
        assert_eq!(safe_name("2026-12-11"), "2026-12-11");
    }

    #[test]
    fn store_keep_and_trim_on_disk() {
        let root = std::env::temp_dir().join(format!("nightsky-cache-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cache = Cache::new(root.clone());
        let c = |id: &str| Candidate { id: id.into(), path: format!("/x/{id}.png?w=1"), ..Default::default() };
        let a = cache.store(Provider::Bing, &c("one"), &vec![1u8; 700 << 10]).unwrap();
        assert_eq!(a.extension().unwrap(), "png");
        let b = cache.store(Provider::Apod, &c("two"), &vec![2u8; 700 << 10]).unwrap();
        assert_eq!(read_sidecar(&a).unwrap()["source"], "bing");
        assert_eq!(cache.items().len(), 2);
        // Kept pictures leave the cache.
        let kept = cache.keep(&b).unwrap();
        assert!(kept.exists() && read_sidecar(&kept).is_some());
        assert_eq!(cache.items().len(), 1);
        // A 0 MB cap empties the cache but never touches kept.
        assert_eq!(cache.trim(0, &[]), 1);
        assert!(!a.exists() && kept.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
