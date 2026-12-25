//! The wallpaper's key: its colour, and whether it asks for a light or a dark
//! look. Worked out once for each picture and kept on
//! disk, so the first frame after a start already has it. A picture not seen
//! before is read on a thread of its own; until it's done the last key
//! stands, and then everything is drawn again. A change says its picture's
//! key as it starts, and that holds while Windows catches up.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// More pictures than anyone turns over in a while.
const MOST: usize = 300;

/// What a picture gives a look that follows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    /// `None` for a picture with no colour to speak of.
    pub colour: Option<u32>,
    pub dark: bool,
}

impl Key {
    /// From premultiplied BGRA pixels.
    pub fn of(pixels: &[u8], width: u32, height: u32) -> Option<Self> {
        Some(Self { colour: nightsky_theme::accent_of(pixels, width, height), dark: nightsky_theme::mode_of(pixels)? == nightsky_theme::Mode::Dark })
    }

    pub fn mode(self) -> nightsky_theme::Mode {
        if self.dark { nightsky_theme::Mode::Dark } else { nightsky_theme::Mode::Light }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    /// The key last in use.
    key: Option<Key>,
    /// The newest last.
    keys: Vec<Seen>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Seen {
    path: String,
    len: u64,
    changed: u64,
    key: Key,
}

impl Known {
    fn read(file: &Path) -> Self {
        std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn find(&self, path: &str, stamp: (u64, u64)) -> Option<Key> {
        self.keys.iter().find(|s| s.path.eq_ignore_ascii_case(path) && (s.len, s.changed) == stamp).map(|s| s.key)
    }

    /// Says whether that changed anything.
    fn learn(&mut self, path: &str, (len, changed): (u64, u64), key: Key) -> bool {
        if self.find(path, (len, changed)) == Some(key) {
            return false;
        }
        self.keys.retain(|s| !s.path.eq_ignore_ascii_case(path));
        self.keys.push(Seen { path: path.to_string(), len, changed, key });
        if self.keys.len() > MOST {
            self.keys.remove(0);
        }
        true
    }
}

/// A file's size and time: the same path with another picture is another picture.
fn stamp(path: &str) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok()?;
    let changed = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some((m.len(), changed))
}

fn file() -> PathBuf {
    crate::paths::local_dir().join("picture-colours.json")
}

struct Cache {
    known: Known,
    /// The picture being read now.
    reading: Option<String>,
    /// The picture a change is going to, its key, and how long that holds
    /// before Windows names it.
    turning: Option<(String, Key, Instant)>,
}

fn cache() -> std::sync::MutexGuard<'static, Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(Cache { known: Known::read(&file()), reading: None, turning: None })).lock().unwrap_or_else(PoisonError::into_inner)
}

fn save(known: &Known) {
    if cfg!(test) {
        return;
    }
    if let Ok(text) = serde_json::to_vec(known)
        && let Err(e) = super::write_whole(&file(), &text)
    {
        crate::log::warn(format!("picture colours: {e}"));
    }
}

/// How long Windows may take to name the picture after a change ended.
const CATCH_UP: Duration = Duration::from_secs(8);

/// A change into `path` started, `seconds` long: its key is the one to draw in.
pub fn turning_to(path: &str, key: Key, seconds: f64) {
    let until = Instant::now() + Duration::from_secs_f64(seconds.clamp(0.0, 60.0)) + CATCH_UP;
    let learnt = stamp(path);
    let mut c = cache();
    c.turning = Some((path.to_string(), key, until));
    if let Some(stamp) = learnt
        && c.known.learn(path, stamp, key)
    {
        save(&c.known);
    }
}

/// The change didn't happen: the picture before it stands.
pub fn turned_back() {
    cache().turning = None;
}

/// The picture on the desktop: the main screen's, when they differ.
fn on_the_desktop() -> Option<String> {
    crate::wall::current_file().or_else(|| {
        let main = nightsky_win::wallpaper::monitors().into_iter().find(|m| (m.rect.0, m.rect.1) == (0, 0))?;
        nightsky_win::wallpaper::current_on(&main.id).map(|p| crate::wall::bake::original(&p))
    })
}

/// The key of the desktop picture; `None` when there's no picture, or none
/// has been read yet.
pub fn wallpaper() -> Option<Key> {
    let path = on_the_desktop();
    {
        let mut c = cache();
        if let Some((to, key, until)) = c.turning.clone() {
            if path.as_deref().is_some_and(|p| crate::wall::ready::same(p, &to)) || Instant::now() > until {
                c.turning = None;
            } else {
                drop(c);
                return in_use(key);
            }
        }
    }
    let path = path?;
    let stamp = stamp(&path)?;
    let mut c = cache();
    if let Some(key) = c.known.find(&path, stamp) {
        drop(c);
        return in_use(key);
    }
    let last = c.known.key;
    if c.reading.as_ref() != Some(&path) {
        c.reading = Some(path.clone());
        drop(c);
        read_aside(path, stamp);
    }
    last
}

/// The key last in use, without a look at anything.
pub fn last() -> Option<Key> {
    cache().known.key
}

/// Remembers the key now on screen, to stand in while the next is read.
fn in_use(key: Key) -> Option<Key> {
    let mut c = cache();
    if c.known.key != Some(key) {
        c.known.key = Some(key);
        save(&c.known);
    }
    Some(key)
}

fn read_aside(path: String, stamp: (u64, u64)) {
    let started = std::thread::Builder::new().name("nightsky-picture-colour".into()).spawn(move || {
        // SAFETY: COM for WIC on this thread, for its life.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let key = key_of(Path::new(&path));
        {
            let mut c = cache();
            c.reading = None;
            if let Some(key) = key {
                c.known.learn(&path, stamp, key);
                save(&c.known);
            }
        }
        if key.is_some() {
            crate::app::look_again();
        }
    });
    if let Err(e) = started {
        crate::log::warn(format!("picture colours: {e}"));
    }
}

/// A picture's key, from its centred square at 160 px.
pub fn key_of(path: &Path) -> Option<Key> {
    let bytes = std::fs::read(path).ok()?;
    let (pixels, width, height) = nightsky_win::image::decode(&bytes, 160)?;
    Key::of(&pixels, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_known_until_its_file_changes() {
        let (blue, grey) = (Key { colour: Some(0x2050C0), dark: true }, Key { colour: None, dark: false });
        let mut k = Known::default();
        assert!(k.learn("D:\\A.jpg", (10, 1), blue));
        assert!(!k.learn("d:\\a.jpg", (10, 1), blue), "nothing new to save");
        assert_eq!((k.find("d:\\a.JPG", (10, 1)), k.find("D:\\A.jpg", (11, 1))), (Some(blue), None));
        assert!(k.learn("D:\\A.jpg", (11, 2), grey), "another picture under the same name");
        assert_eq!((k.keys.len(), k.find("D:\\A.jpg", (11, 2))), (1, Some(grey)), "grey is an answer too");
        for i in 0..MOST as u64 + 5 {
            k.learn(&format!("{i}.png"), (i, i), blue);
        }
        assert_eq!(k.keys.len(), MOST);
        let back: Known = serde_json::from_str(&serde_json::to_string(&k).unwrap()).unwrap();
        assert!(back.keys == k.keys);
        // A file from before light and dark were kept is simply read again.
        assert!(serde_json::from_str::<Known>(r#"{"now":123,"pictures":[{"path":"a","len":1,"changed":1,"colour":5}]}"#).unwrap().keys.is_empty());
    }

    #[test]
    fn a_key_is_its_colour_and_whether_it_is_dark() {
        let px = |c: [u8; 4]| c.repeat(6000);
        assert_eq!(Key::of(&px([160, 60, 20, 255]), 100, 60), Some(Key { colour: Some(0x143CA0), dark: true }));
        assert_eq!(Key::of(&px([240, 240, 240, 255]), 100, 60), Some(Key { colour: None, dark: false }));
        assert_eq!(Key::of(&[], 0, 0), None);
    }
}
