//! A still of each Wallpaper Engine item: what a transition into it plays
//! towards, what Windows shows under it (so a gap while Wallpaper Engine
//! makes its window shows the right picture, and Task View does too), and
//! what the picker draws behind itself while the item plays.
//!
//! A video item's still is its video's own first frame (what Wallpaper
//! Engine shows first); any other item's is its preview's first frame, which
//! is small. A full-size one soon takes its place: the item posing in a
//! window of its own ([`super::pose`]), then, once it has played while you
//! were away, one full frame of the desktop itself (never of a window over
//! it, [`sharpen`]), which has your own settings for it. Made once, kept by
//! the source's size and time.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a still is made from.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub id: String,
    /// `project.json`'s type.
    pub kind: String,
    pub preview: Option<PathBuf>,
    /// The content file (a video item's video).
    pub file: Option<PathBuf>,
}

impl Source {
    pub fn of(item: &super::engine::Item) -> Self {
        Self { id: item.id.clone(), kind: item.kind.clone(), preview: item.preview.clone(), file: item.file.clone() }
    }

    /// From the facts' JSON for an item or a screen (`item` or `id`).
    pub fn from_json(v: &serde_json::Value) -> Option<Self> {
        let id = v["id"].as_str().or_else(|| v["item"].as_str()).filter(|s| !s.is_empty())?.to_string();
        let path = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(PathBuf::from);
        Some(Self { id, kind: v["kind"].as_str().unwrap_or_default().to_string(), preview: path("preview"), file: path("file") })
    }

    /// A video item's video.
    pub fn video(&self) -> Option<PathBuf> {
        self.input().filter(|i| i.1).map(|i| i.0)
    }

    /// Where its still is (made or not).
    pub fn path(&self) -> Option<PathBuf> {
        path(self)
    }

    /// The file the still comes from, and whether it's a video.
    pub fn input(&self) -> Option<(PathBuf, bool)> {
        let video = self.kind.eq_ignore_ascii_case("video") && self.file.as_ref().is_some_and(|f| crate::everyday::library::is_video(f));
        if video {
            return self.file.clone().map(|f| (f, true));
        }
        self.preview.clone().map(|p| (p, false))
    }
}

/// `%LOCALAPPDATA%\Project Night Sky\wallpaper\engine`.
pub fn dir() -> PathBuf {
    super::root().join("engine")
}

/// In the index before a still's name: it's a full frame of the item.
const SHARP: &str = "#sharp:";

/// What the index says of one taken from the desktop, and of one the item posed for.
const PLAYED: &str = "1";
const POSED: &str = "posed whole";
/// One it posed for before: cut from a larger window, so 3 % too large. It's
/// shown until the item has posed again.
const POSED_LARGE: &str = "posed";

/// One change to the index at a time: the picker, the idle clock and the
/// posing items each make stills on threads of their own.
static INDEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn index_file(dir: &Path) -> PathBuf {
    dir.join("index.json")
}

/// The stills kept in `dir`, by file name.
pub(crate) fn read_index(dir: &Path) -> BTreeMap<String, String> {
    std::fs::read(index_file(dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The still's file name: the item's id, then a hash of the source's path,
/// size and write time, so a changed preview or video gets a new one.
pub fn name(src: &Source) -> Option<String> {
    use std::hash::{Hash, Hasher};
    let (input, _) = src.input()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    input.display().to_string().to_ascii_lowercase().hash(&mut h);
    if let Ok(m) = std::fs::metadata(&input) {
        m.len().hash(&mut h);
        m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).hash(&mut h);
    }
    let id: String = src.id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(40).collect();
    Some(format!("{id}-{:012x}.jpg", h.finish() & 0xFFFF_FFFF_FFFF))
}

/// Where the still is (made or not).
pub fn path(src: &Source) -> Option<PathBuf> {
    name(src).map(|n| dir().join(n))
}

/// The still, made once and kept.
pub fn make(src: &Source) -> Result<PathBuf, String> {
    make_in(&dir(), src)
}

pub fn make_in(dir: &Path, src: &Source) -> Result<PathBuf, String> {
    let (input, video) = src.input().ok_or("this item has no preview")?;
    let name = name(src).ok_or("this item has no preview")?;
    let file = dir.join(&name);
    if file.is_file() && read_index(dir).contains_key(&name) {
        return Ok(file);
    }
    let (pixels, width, height) = if video {
        let f = nightsky_win::video::first_frame(&input, 3840)?;
        (f.pixels, f.width, f.height)
    } else if input.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif")) {
        nightsky_win::wall_io::decode_frame(&input, 0, 4096).ok_or("the preview won't open")?
    } else {
        let d = nightsky_win::picture::decode(&input.display().to_string(), |w, h| (w, h))?;
        (d.pixels, d.width, d.height)
    };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let _one = INDEX.lock();
    let mut index = read_index(dir);
    // A full-size one came meanwhile: kept.
    if file.is_file() && index.contains_key(&format!("{SHARP}{name}")) {
        return Ok(file);
    }
    nightsky_win::wall_io::save_jpg(&file, &pixels, width, height, 0.95).map_err(|e| format!("the still wasn't saved: {e}"))?;
    // Stills whose files went are forgotten; the index names the rest.
    index.retain(|k, _| dir.join(k.strip_prefix(SHARP).unwrap_or(k)).is_file());
    index.insert(name, format!("we:{}", src.id));
    let _ = crate::everyday::state::write_whole(&index_file(dir), &serde_json::to_vec_pretty(&index).unwrap_or_default());
    Ok(file)
}

/// A screen whose item has only its small preview for a still.
pub struct Blurred {
    pub monitor: String,
    /// x, y, w, h on the virtual screen.
    pub rect: (i32, i32, i32, i32),
    src: Source,
}

/// The screens where an item plays right now and its still is only its small
/// preview, or one it posed for (without your settings). None while the desktop shows its icons: they'd be in the frame.
pub fn blurred() -> Vec<Blurred> {
    if !super::engine::running() || crate::wall::capture::icons_shown() {
        return Vec::new();
    }
    let facts = super::engine::facts(install().as_ref(), None);
    let list = facts["screens"].as_array().cloned().unwrap_or_default();
    let dir = dir();
    let index = read_index(&dir);
    nightsky_win::wallpaper::monitors()
        .into_iter()
        .filter_map(|m| {
            let v = list.iter().find(|s| s["screen"].as_str().is_some_and(|x| super::engine::same_device(x, &m.id)))?;
            let src = Source::from_json(v)?;
            let n = name(&src)?;
            let video = src.input()?.1;
            // Wallpaper Engine takes its window away while it's told to stop.
            let plays = crate::wall::we::plays_at((m.rect.0 + m.rect.2 / 2, m.rect.1 + m.rect.3 / 2));
            (!video && plays && index.get(&format!("{SHARP}{n}")).is_none_or(|how| how != PLAYED)).then_some(Blurred { monitor: m.id, rect: m.rect, src })
        })
        .collect()
}

/// One frame of the desktop for each of `screens`, kept as its item's still.
/// The caller has the widgets out of the way.
pub fn sharpen(screens: &[Blurred]) {
    for b in screens {
        match full_frame(b.rect).and_then(|p| keep_sharp(&dir(), &b.src, &p, (b.rect.2 as u32, b.rect.3 as u32), PLAYED)) {
            Ok(file) => {
                let path = file.display().to_string();
                // Windows keeps its own copy: it reads the new one when told again.
                if nightsky_win::wallpaper::current_on(&b.monitor).is_some_and(|c| c.eq_ignore_ascii_case(&path)) {
                    let _ = nightsky_win::wallpaper::set_on(&b.monitor, &path);
                }
                crate::log::info("wallpaper: a Wallpaper Engine item has a full-size still now");
            }
            Err(e) => crate::log::info(format!("wallpaper: no full-size still ({e})")),
        }
    }
}

fn full_frame(rect: (i32, i32, i32, i32)) -> Result<Vec<u8>, String> {
    use crate::wall::{capture::Watch, gpu::Gpu};
    let gpu = Gpu::new().map_err(|e| e.to_string())?;
    let mut watch = Watch::start(&gpu).map_err(|e| e.to_string())?;
    if !watch.wait(500) {
        return Err("no frame came".into());
    }
    // A later one: the first may still have the widgets in it.
    std::thread::sleep(std::time::Duration::from_millis(80));
    watch.drain();
    let held = watch.hold(&gpu, rect).ok_or("the screen isn't in the frame")?;
    let mut pixels = gpu.read(&held).map_err(|e| e.to_string())?;
    pixels.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    Ok(pixels)
}

/// Whether item `src` has only its small preview for a still (or none yet).
/// A video's is its own frame; one without a preview has no still.
pub fn lacks(src: &Source) -> bool {
    let Some((_, false)) = src.input() else { return false };
    let dir = dir();
    name(src).is_some_and(|n| !dir.join(&n).is_file() || read_index(&dir).get(&format!("{SHARP}{n}")).is_none_or(|how| how == POSED_LARGE))
}

/// Whether item `src` has no full-size picture at all to show meanwhile.
pub fn small(src: &Source) -> bool {
    let Some((_, false)) = src.input() else { return false };
    let dir = dir();
    name(src).is_some_and(|n| !dir.join(&n).is_file() || !read_index(&dir).contains_key(&format!("{SHARP}{n}")))
}

/// Whether any still kept is one of those a little too large.
pub fn too_large() -> bool {
    read_index(&dir()).iter().any(|(k, how)| k.starts_with(SHARP) && how == POSED_LARGE)
}

/// The item poses for a full-size still, kept in its preview's place.
pub fn pose(install: &super::engine::Install, item: &super::engine::Item, size: (u32, u32)) -> Result<PathBuf, String> {
    let (pixels, w, h) = super::pose::of(install, &item.project, size)?;
    let file = keep_sharp(&dir(), &Source::of(item), &pixels, (w, h), POSED)?;
    // Pictures the wall made ready from the small one are made again.
    crate::wall::mask::changed();
    Ok(file)
}

/// The item a still of ours stands for, by the file's own name (made or not).
pub fn id_of(path: &str) -> Option<String> {
    let p = Path::new(path);
    if !p.parent()?.display().to_string().eq_ignore_ascii_case(&dir().display().to_string()) {
        return None;
    }
    let (id, hash) = p.file_stem()?.to_str()?.rsplit_once('-')?;
    (hash.len() == 12 && super::engine::id_ok(id)).then(|| id.to_string())
}

fn keep_sharp(dir: &Path, src: &Source, pixels: &[u8], size: (u32, u32), how: &str) -> Result<PathBuf, String> {
    if super::pose::empty(pixels) {
        return Err("the frame was empty".into());
    }
    let name = name(src).ok_or("this item has no preview")?;
    let file = dir.join(&name);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let _one = INDEX.lock();
    // Whole or not at all: Windows may read the old one meanwhile.
    let new = dir.join(format!("{name}.new.jpg"));
    nightsky_win::wall_io::save_jpg(&new, pixels, size.0, size.1, 0.95).map_err(|e| format!("the still wasn't saved: {e}"))?;
    std::fs::rename(&new, &file).map_err(|e| e.to_string())?;
    let mut index = read_index(dir);
    index.insert(format!("{SHARP}{name}"), how.into());
    index.insert(name, format!("we:{}", src.id));
    let _ = crate::everyday::state::write_whole(&index_file(dir), &serde_json::to_vec_pretty(&index).unwrap_or_default());
    Ok(file)
}

/// The item a still stands for (`we:<id>`), when `path` is one of them.
pub fn original_of_still(path: &str) -> Option<String> {
    original_in(&dir(), path)
}

pub fn original_in(dir: &Path, path: &str) -> Option<String> {
    let p = Path::new(path.trim_end_matches('\0'));
    let parent = p.parent()?.display().to_string();
    if !parent.eq_ignore_ascii_case(&dir.display().to_string()) {
        return None;
    }
    let name = p.file_name()?.to_string_lossy().into_owned();
    read_index(dir).into_iter().find(|(k, _)| k.eq_ignore_ascii_case(&name)).map(|(_, v)| v)
}

/// Wallpaper Engine's install, found once.
pub fn install() -> Option<super::engine::Install> {
    static FOUND: std::sync::OnceLock<Option<super::engine::Install>> = std::sync::OnceLock::new();
    FOUND.get_or_init(super::engine::Install::find).clone()
}

/// The item Wallpaper Engine plays on `screen` (IDesktopWallpaper's id; the
/// first screen when none), as `we:<id>`. Reads files and the process list.
pub fn playing_on(screen: Option<&str>) -> Option<String> {
    if !super::engine::running() {
        return None;
    }
    let facts = super::engine::facts(install().as_ref(), None);
    let list = facts["screens"].as_array()?;
    let s = match screen {
        Some(id) => list.iter().find(|s| s["screen"].as_str().is_some_and(|x| super::engine::same_device(x, id)))?,
        None => list.first()?,
    };
    s["item"].as_str().filter(|i| !i.is_empty()).map(|i| format!("we:{i}"))
}

/// Item `id`'s title, when it's in the library.
pub fn title_of(id: &str) -> Option<String> {
    super::engine::read_item(&install()?, id).map(|i| i.title).filter(|t| !t.is_empty())
}

/// Where item `id`'s still is (made or not).
pub fn named(id: &str) -> Option<PathBuf> {
    path(&Source::of(&super::engine::read_item(&install()?, id)?))
}

/// The still of item `id` (made if it isn't yet), for the picker.
pub fn for_id(id: &str) -> Result<PathBuf, String> {
    let install = install().ok_or("Wallpaper Engine isn't installed")?;
    let item = super::engine::read_item(&install, id).ok_or("not in Wallpaper Engine's library")?;
    make(&Source::of(&item))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(kind: &str) -> Source {
        Source { id: "123".into(), kind: kind.into(), preview: Some(PathBuf::from("C:\\we\\123\\preview.gif")), file: Some(PathBuf::from("C:\\we\\123\\rain.mp4")) }
    }

    #[test]
    fn a_video_item_uses_its_own_video_and_the_rest_their_preview() {
        assert_eq!(src("video").input(), Some((PathBuf::from("C:\\we\\123\\rain.mp4"), true)));
        assert_eq!(src("scene").input(), Some((PathBuf::from("C:\\we\\123\\preview.gif"), false)));
        let no_video = Source { file: Some(PathBuf::from("C:\\we\\123\\index.html")), ..src("video") };
        assert_eq!(no_video.input().map(|i| i.1), Some(false), "not a video file: the preview");
        assert_eq!(Source { preview: None, ..src("web") }.input(), None);
    }

    /// A full frame takes the preview's place under the same name, once, and
    /// still stands for its item.
    #[test]
    fn a_full_frame_takes_the_previews_place() {
        // SAFETY: COM for this thread, for Windows' picture codecs.
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let dir = std::env::temp_dir().join(format!("nightsky-sharp-{}", std::process::id()));
        let frame: Vec<u8> = (0..64u32 * 40).flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 6) as u8, 90, 255]).collect();
        let file = keep_sharp(&dir, &src("scene"), &frame, (64, 40), POSED).unwrap();
        let n = name(&src("scene")).unwrap();
        assert_eq!(file, dir.join(&n));
        assert_eq!(read_index(&dir).get(&format!("{SHARP}{n}")).map(String::as_str), Some(POSED));
        assert_eq!(original_in(&dir, &file.display().to_string()).as_deref(), Some("we:123"));
        // Asking for the still again keeps it.
        assert_eq!(make_in(&dir, &src("scene")), Ok(file.clone()));
        let d = nightsky_win::picture::decode(&file.display().to_string(), |w, h| (w, h)).unwrap();
        assert_eq!((d.width, d.height), (64, 40));
        // Black while it loads: not kept.
        assert!(keep_sharp(&dir, &src("scene"), &[0, 0, 0, 255].repeat(64 * 40), (64, 40), PLAYED).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The item on your desktop now, into a folder of the test's own; nothing
    /// of yours is written or set. The installed widgets are in it.
    #[test]
    #[ignore = "live: reads the desktop's own picture"]
    fn live_a_full_frame_of_your_item() {
        nightsky_win::window::real_pixels();
        // SAFETY: COM for the wallpaper object on this test thread, as the idle thread has it.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let found = blurred();
        println!("{} screens with only a preview", found.len());
        let dir = std::env::temp_dir().join(format!("nightsky-sharp-live-{}", std::process::id()));
        for b in &found {
            let t = std::time::Instant::now();
            let frame = full_frame(b.rect).unwrap();
            let file = keep_sharp(&dir, &b.src, &frame, (b.rect.2 as u32, b.rect.3 as u32), PLAYED).unwrap();
            println!("{:?}: {} KB in {} ms", (b.rect.2, b.rect.3), std::fs::metadata(&file).unwrap().len() / 1024, t.elapsed().as_millis());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stills_file_names_its_item() {
        let at = |n: &str| dir().join(n).display().to_string();
        assert_eq!(id_of(&at("3498325087-0123456789ab.jpg")).as_deref(), Some("3498325087"));
        assert_eq!(id_of(&at("my-own-0123456789ab.jpg")).as_deref(), Some("my-own"));
        assert_eq!(id_of(&at("index.json")), None);
        assert_eq!(id_of("C:\\Pictures\\3498325087-0123456789ab.jpg"), None, "not ours");
    }

    #[test]
    fn names_follow_the_source() {
        let a = name(&src("scene")).unwrap();
        assert!(a.starts_with("123-") && a.ends_with(".jpg"), "{a}");
        assert_eq!(name(&src("scene")), Some(a.clone()), "stable");
        assert_ne!(name(&src("video")), Some(a), "another source, another still");
        let odd = Source { id: "a/../b".into(), ..src("scene") };
        assert!(!name(&odd).unwrap().contains(['/', '\\']));
    }

    #[test]
    fn facts_name_their_items() {
        let v = serde_json::json!({ "item": "77", "kind": "web", "preview": "C:\\p.jpg", "file": null });
        let s = Source::from_json(&v).unwrap();
        assert_eq!((s.id.as_str(), s.kind.as_str(), s.preview, s.file), ("77", "web", Some(PathBuf::from("C:\\p.jpg")), None));
        assert!(Source::from_json(&serde_json::json!({ "item": null })).is_none());
    }

    #[test]
    fn a_still_made_names_its_item() {
        // SAFETY: COM for this test thread, for writing the pictures.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let dir = std::env::temp_dir().join(format!("nightsky-we-still-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let preview = dir.join("preview.jpg");
        let px: Vec<u8> = (0..16 * 16).flat_map(|i| [(i % 256) as u8, 40, 200, 255]).collect();
        nightsky_win::wall_io::save_jpg(&preview, &px, 16, 16, 0.9).unwrap();
        let s = Source { id: "555".into(), kind: "scene".into(), preview: Some(preview), file: None };
        let out = dir.join("stills");
        let made = make_in(&out, &s).unwrap();
        assert!(made.is_file());
        assert_eq!(make_in(&out, &s).unwrap(), made, "made once");
        assert_eq!(original_in(&out, &made.display().to_string()), Some("we:555".into()));
        assert_eq!(original_in(&out, "C:\\elsewhere\\x.jpg"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
