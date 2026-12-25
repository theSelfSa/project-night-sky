//! The exact hand-off: when Windows can't show a picture exactly as Project Night Sky
//! drew it (an EXIF turn, a colour profile, HEIC and the like, screens with
//! fits of their own, a span over mixed scales), Windows is given a lossless
//! PNG of Project Night Sky's own last frame instead, at each screen's own size.
//!
//! The copies live in `%LOCALAPPDATA%\Project Night Sky\wallpapers`, with an index from
//! each copy to the picture it was made from, so everything that asks which
//! picture is on the desktop hears the original (`original`). Only the last
//! few are kept.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// How many copies are kept.
pub const KEEP: usize = 8;

pub fn dir() -> PathBuf {
    crate::paths::local_dir().join("wallpapers")
}

/// One copy and what it was made from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub file: String,
    pub original: String,
}

/// Every copy kept, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    pub baked: Vec<Entry>,
    /// Windows' fit before a copy (shown with Fill) took its place, so the
    /// next picture that isn't a copy goes back to it.
    pub fit: Option<String>,
}

fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches('\0').eq_ignore_ascii_case(b.trim_end_matches('\0'))
}

impl Index {
    fn file(dir: &Path) -> PathBuf {
        dir.join("index.json")
    }

    /// The index in `dir`; a missing or broken one is empty.
    pub fn load(dir: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(Self::file(dir)) else { return Self::default() };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { return Self::default() };
        let baked = v["baked"]
            .as_array()
            .map(|a| a.iter().filter_map(|e| Some(Entry { file: e["file"].as_str()?.to_string(), original: e["original"].as_str()?.to_string() })).collect())
            .unwrap_or_default();
        Self { baked, fit: v["fit"].as_str().map(str::to_string) }
    }

    /// Written whole to a new file, then moved over the old.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let v = json!({ "baked": self.baked.iter().map(|e| json!({ "file": e.file, "original": e.original })).collect::<Vec<_>>(), "fit": self.fit });
        let tmp = dir.join("index.json.new");
        std::fs::write(&tmp, serde_json::to_string_pretty(&v).unwrap_or_default())?;
        std::fs::rename(tmp, Self::file(dir))
    }

    /// Adds a copy; returns the files to delete: the oldest past `KEEP`,
    /// never one still on a screen (`in_use`).
    pub fn add(&mut self, file: String, original: String, in_use: &[String]) -> Vec<String> {
        self.baked.retain(|e| !same(&e.file, &file));
        self.baked.push(Entry { file, original });
        let mut gone = Vec::new();
        while self.baked.len() > KEEP {
            let Some(i) = self.baked.iter().position(|e| !in_use.iter().any(|u| same(u, &e.file))) else { break };
            gone.push(self.baked.remove(i).file);
        }
        gone
    }

    /// The picture a copy was made from.
    pub fn original_of(&self, path: &str) -> Option<&str> {
        self.baked.iter().rev().find(|e| same(&e.file, path)).map(|e| e.original.as_str())
    }
}

/// The picture behind `path`: its original when it's one of Project Night Sky's copies.
pub fn original(path: &str) -> String {
    original_in(&dir(), path)
}

/// Whether `path` is in the copies' folder.
pub fn is_copy(path: &str) -> bool {
    is_copy_in(&dir(), path)
}

fn is_copy_in(dir: &Path, path: &str) -> bool {
    Path::new(path.trim_end_matches('\0')).parent().is_some_and(|p| same(&p.display().to_string(), &dir.display().to_string()))
}

fn original_in(dir: &Path, path: &str) -> String {
    let path = path.trim_end_matches('\0');
    // Only a file in the copies' folder can be one; nothing else reads the index.
    if !is_copy_in(dir, path) {
        return path.to_string();
    }
    Index::load(dir).original_of(path).map_or_else(|| path.to_string(), str::to_string)
}

/// The fit Windows had before copies took over, when one is on a screen now.
pub fn fit_before() -> Option<String> {
    let on_screen = nightsky_win::wallpaper::monitors().iter().filter_map(|m| nightsky_win::wallpaper::current_on(&m.id)).any(|p| is_copy(&p));
    if on_screen { Index::load(&dir()).fit } else { None }
}

/// A new copy's file name: unique each time, so Windows never takes it for
/// the picture it already shows.
pub fn file_name(original: &str, screen: usize, size: (u32, u32), id: u64) -> String {
    // FNV-1a: plenty for telling files apart.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in original.to_lowercase().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    format!("exact-{h:016x}-{now:x}-{id}-{screen}-{}x{}.png", size.0, size.1)
}

/// What the shell helper writes before it tells Windows.
pub struct Baked {
    pub original: String,
    /// Windows' fit now (the one to go back to later).
    pub fit_now: Option<String>,
    /// One frame per target screen (or one for the whole canvas): its
    /// opaque BGRA pixels and size.
    pub frames: Vec<(Vec<u8>, u32, u32)>,
    pub id: u64,
}

/// Writes each frame as a PNG in `dir` and records it; returns the files in
/// the frames' order. Runs on a COM thread.
pub fn write(dir: &Path, baked: &Baked) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut index = Index::load(dir);
    // Remember the fit only when no copy is showing yet: a copy is shown with Fill.
    let showing_copy = nightsky_win::wallpaper::monitors().iter().filter_map(|m| nightsky_win::wallpaper::current_on(&m.id)).any(|p| is_copy_in(dir, &p));
    if !showing_copy {
        index.fit = baked.fit_now.clone();
    }
    let mut files = Vec::new();
    for (i, (pixels, w, h)) in baked.frames.iter().enumerate() {
        let file = dir.join(file_name(&baked.original, i, (*w, *h), baked.id));
        let mut opaque = pixels.clone();
        for px in opaque.chunks_exact_mut(4) {
            px[3] = 255;
        }
        nightsky_win::image::save_png(&file, &opaque, *w, *h).map_err(|e| e.to_string())?;
        files.push(file.display().to_string());
    }
    let mut in_use: Vec<String> = nightsky_win::wallpaper::monitors().iter().filter_map(|m| nightsky_win::wallpaper::current_on(&m.id)).collect();
    in_use.extend(files.iter().cloned());
    let mut gone = Vec::new();
    for f in &files {
        gone.extend(index.add(f.clone(), baked.original.clone(), &in_use));
    }
    index.save(dir).map_err(|e| e.to_string())?;
    for g in gone {
        let _ = std::fs::remove_file(g);
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nightsky-bake-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn the_index_keeps_the_last_few_and_never_one_on_screen() {
        let mut ix = Index::default();
        let mut gone = Vec::new();
        for i in 0..KEEP + 3 {
            gone.extend(ix.add(format!("c{i}.png"), format!("o{i}.jpg"), &["c0.png".into()]));
        }
        assert_eq!(ix.baked.len(), KEEP);
        assert_eq!(ix.baked[0].file, "c0.png", "c0 stays while it's on a screen");
        assert_eq!(gone, vec!["c1.png", "c2.png", "c3.png"]);
        assert_eq!(ix.original_of("C0.PNG\0"), Some("o0.jpg"));
        assert_eq!(ix.original_of("c1.png"), None);
    }

    #[test]
    fn the_index_survives_a_restart_and_reports_the_original() {
        let d = scratch("index");
        let mut ix = Index::default();
        let file = d.join("exact-1.png").display().to_string();
        ix.add(file.clone(), "D:\\Pictures\\sea.heic".into(), &[]);
        ix.fit = Some("fit".into());
        ix.save(&d).expect("saved");
        assert_eq!(Index::load(&d), ix);
        assert_eq!(original_in(&d, &file), "D:\\Pictures\\sea.heic");
        assert_eq!(original_in(&d, "D:\\Pictures\\other.jpg"), "D:\\Pictures\\other.jpg", "not a copy");
        std::fs::write(d.join("index.json"), "not json").expect("written");
        assert_eq!(Index::load(&d), Index::default(), "a broken index is empty, not an error");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn names_are_new_each_time() {
        let a = file_name("x.jpg", 0, (2560, 1600), 1);
        let b = file_name("x.jpg", 0, (2560, 1600), 2);
        assert_ne!(a, b);
        assert!(a.ends_with("-0-2560x1600.png"));
    }

    /// The copy Windows is given is bit for bit the frame Project Night Sky drew.
    #[test]
    fn a_copy_round_trips_bit_for_bit() {
        // SAFETY: COM for WIC on this test thread.
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let d = scratch("png");
        let (w, h) = (37u32, 23u32);
        let pixels: Vec<u8> = (0..w * h).flat_map(|i| [(i * 7) as u8, (i * 13) as u8, (i * 29) as u8, 255]).collect();
        let files = write(&d, &Baked { original: "o.jpg".into(), fit_now: None, frames: vec![(pixels.clone(), w, h)], id: 9 }).expect("written");
        let back = nightsky_win::picture::decode(&files[0], |_, _| (w, h)).expect("decoded");
        assert_eq!((back.width, back.height), (w, h));
        assert_eq!(back.pixels, pixels);
        assert_eq!(original_in(&d, &files[0]), "o.jpg");
        let _ = std::fs::remove_dir_all(&d);
    }
}
