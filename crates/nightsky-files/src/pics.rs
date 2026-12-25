//! Icons and thumbnails, got on threads of their own: the ones in sight
//! first, the ones Windows has ready before the ones it has to make. What
//! was scrolled past before its turn came is never asked for.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use nightsky_win::thumbs::{self, Only};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, ID2D1DeviceContext};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, SHGetImageList, SHIL_EXTRALARGE, SHIL_JUMBO, SHIL_LARGE, SHIL_SMALL};
use windows::core::HSTRING;

use crate::folder::Entry;
use crate::shell::Com;

/// Pictures kept at most, in bytes.
const MOST: usize = 64 << 20;
const THREADS: usize = 3;

/// Files whose icon is their own, not their kind's.
const OWN: [&str; 10] = ["exe", "lnk", "ico", "url", "cur", "ani", "scr", "msc", "appref-ms", "website"];

/// What a picture is of.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Of {
    /// The icon of every file with this ending, or of a folder.
    Kind { ext: String, folder: bool },
    /// This one's own icon, as it was at `time`.
    Own { path: PathBuf, time: u64 },
    /// What's in it.
    Inside { path: PathBuf, time: u64 },
}

#[derive(Clone, Debug)]
pub struct Want {
    id: u64,
    of: Of,
    px: u32,
}

fn id(of: &Of, px: u32) -> u64 {
    let mut h = DefaultHasher::new();
    (of, px).hash(&mut h);
    h.finish()
}

pub type Pixels = (Vec<u8>, u32, u32);

#[derive(Default)]
struct Shared {
    /// What each window shows and hasn't a picture of yet, from the top.
    wants: HashMap<isize, Vec<Want>>,
    /// Being got, or on its way to the window.
    busy: HashSet<u64>,
    /// Thumbnails Windows hasn't got ready: these are made after the rest.
    missed: HashSet<u64>,
    over: bool,
}

struct Pool {
    shared: Mutex<Shared>,
    bell: Condvar,
}

impl Pool {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|p| p.into_inner())
    }
}

struct Kept {
    /// None: there is none, and it isn't asked for again.
    picture: Option<ID2D1Bitmap1>,
    bytes: usize,
    used: u64,
}

/// The pictures of every window, on the window's thread.
pub struct Pics {
    pool: Arc<Pool>,
    kept: HashMap<u64, Kept>,
    bytes: usize,
    clock: u64,
}

impl Pics {
    /// `send` hands a picture over to the window's thread.
    pub fn new(send: impl Fn(u64, Option<Pixels>) + Send + Clone + 'static) -> Pics {
        let pool = Arc::new(Pool { shared: Mutex::default(), bell: Condvar::new() });
        for _ in 0..THREADS {
            let (pool, send) = (pool.clone(), send.clone());
            let _ = std::thread::Builder::new().name("nightsky-files-pics".into()).spawn(move || work(&pool, &send));
        }
        Pics { pool, kept: HashMap::new(), bytes: 0, clock: 0 }
    }

    /// A new frame begins.
    pub fn frame(&mut self) {
        self.clock += 1;
    }

    fn find(&mut self, of: Of, px: u32, wants: &mut Vec<Want>) -> Option<ID2D1Bitmap1> {
        let id = id(&of, px);
        match self.kept.get_mut(&id) {
            Some(k) => {
                k.used = self.clock;
                k.picture.clone()
            }
            None => {
                wants.push(Want { id, of, px });
                None
            }
        }
    }

    /// The icon of a file or folder in `dir`: its own if it can have one,
    /// and its kind's until that's come. What's missing goes into `wants`.
    pub fn icon(&mut self, dir: &Path, e: &Entry, px: u32, wants: &mut Vec<Want>) -> Option<ID2D1Bitmap1> {
        let ext = e.ext();
        if e.dressed() || (OWN.contains(&ext.as_str()) && !e.online_only()) {
            let own = self.find(Of::Own { path: dir.join(&*e.name), time: e.time }, px, wants);
            if own.is_some() {
                return own;
            }
        }
        self.kind(ext, e.folder(), px, wants)
    }

    pub fn kind(&mut self, ext: String, folder: bool, px: u32, wants: &mut Vec<Want>) -> Option<ID2D1Bitmap1> {
        self.find(Of::Kind { ext, folder }, px, wants)
    }

    /// The icon of a place in the sidebar.
    pub fn place(&mut self, path: &Path, px: u32, wants: &mut Vec<Want>) -> Option<ID2D1Bitmap1> {
        self.find(Of::Own { path: path.to_path_buf(), time: 0 }, px, wants).or_else(|| self.kind(String::new(), true, px, wants))
    }

    /// A thumbnail, for a file that can have one: never a file that's only
    /// online, as making one would fetch it.
    pub fn inside(&mut self, dir: &Path, e: &Entry, px: u32, wants: &mut Vec<Want>) -> Option<ID2D1Bitmap1> {
        if e.folder() || e.online_only() || e.size == 0 || OWN.contains(&e.ext().as_str()) {
            return None;
        }
        self.find(Of::Inside { path: dir.join(&*e.name), time: e.time }, px, wants)
    }

    /// The window's frame is drawn: this is all it still lacks.
    pub fn want(&self, window: isize, wants: Vec<Want>) {
        let mut s = self.pool.lock();
        if wants.is_empty() {
            s.wants.remove(&window);
            return;
        }
        s.wants.insert(window, wants);
        self.pool.bell.notify_all();
    }

    /// One has come.
    pub fn take(&mut self, gpu: &nightsky_paint::Gpu, dc: &ID2D1DeviceContext, id: u64, pixels: Option<Pixels>) {
        self.pool.lock().busy.remove(&id);
        let picture = pixels.and_then(|(p, w, h)| gpu.bitmap(dc, &p, w, h).ok().map(|b| (b, p.len())));
        let bytes = picture.as_ref().map_or(0, |p| p.1);
        if let Some(old) = self.kept.insert(id, Kept { picture: picture.map(|p| p.0), bytes, used: self.clock }) {
            self.bytes -= old.bytes;
        }
        self.bytes += bytes;
        if self.bytes > MOST {
            // The least lately seen go, down to three quarters.
            let mut by_age: Vec<(u64, u64)> = self.kept.iter().map(|(id, k)| (k.used, *id)).collect();
            by_age.sort_unstable();
            for (_, id) in by_age {
                if self.bytes <= MOST / 4 * 3 {
                    break;
                }
                if let Some(k) = self.kept.remove(&id) {
                    self.bytes -= k.bytes;
                }
            }
        }
    }

    /// Everything is drawn anew on another graphics device, or isn't needed
    /// for now.
    pub fn forget(&mut self) {
        self.kept.clear();
        self.bytes = 0;
    }

    /// Nothing more is on its way for what's shown.
    pub fn all_here(&self) -> bool {
        let s = self.pool.lock();
        s.wants.values().all(Vec::is_empty) && s.busy.is_empty()
    }
}

impl Drop for Pics {
    fn drop(&mut self) {
        self.pool.lock().over = true;
        self.pool.bell.notify_all();
    }
}

impl Shared {
    /// The next to get, for which window, and whether Windows has to make
    /// it. Icons and what's ready come before what has to be made.
    fn next(&mut self) -> Option<(isize, Want, bool)> {
        for make in [false, true] {
            for (window, list) in &mut self.wants {
                if let Some(i) = list.iter().position(|w| !self.busy.contains(&w.id) && self.missed.contains(&w.id) == make) {
                    let w = list.remove(i);
                    self.busy.insert(w.id);
                    return Some((*window, w, make));
                }
            }
        }
        None
    }
}

fn work(pool: &Pool, send: &impl Fn(u64, Option<Pixels>)) {
    let _com = Com::new();
    loop {
        let (window, want, make) = {
            let mut s = pool.lock();
            loop {
                if s.over {
                    return;
                }
                if let Some(w) = s.next() {
                    break w;
                }
                s = pool.bell.wait(s).unwrap_or_else(|p| p.into_inner());
            }
        };
        let pixels = match &want.of {
            Of::Kind { ext, folder } => kind_icon(ext, *folder, want.px),
            Of::Own { path, .. } => thumbs::load_only(&path.to_string_lossy(), want.px, Only::Icon),
            Of::Inside { path, .. } => {
                let got = thumbs::load_only(&path.to_string_lossy(), want.px, if make { Only::Thumbnail } else { Only::Cached });
                if got.is_none() && !make {
                    // Not now: after everything that's quick, if still in sight.
                    let mut s = pool.lock();
                    s.busy.remove(&want.id);
                    s.missed.insert(want.id);
                    if let Some(list) = s.wants.get_mut(&window) {
                        list.push(want);
                    }
                    pool.bell.notify_one();
                    continue;
                }
                pool.lock().missed.remove(&want.id);
                got
            }
        };
        send(want.id, pixels);
    }
}

/// The icon Windows has for a kind of file, whether or not there is one.
fn kind_icon(ext: &str, folder: bool, px: u32) -> Option<Pixels> {
    let (name, attributes) = made_up(ext, folder);
    // Windows makes its list of icons when it's first asked, and whoever asks
    // meanwhile gets none.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
    let mut info = SHFILEINFOW::default();
    // SAFETY: fills our own struct; the icon is destroyed after it's drawn.
    unsafe {
        let found = SHGetFileInfoW(&name, attributes, Some(&mut info), size_of::<SHFILEINFOW>() as u32, SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES);
        if found == 0 {
            return None;
        }
        // The smallest list that's large enough, drawn down to size.
        let size = match px {
            0..=16 => SHIL_SMALL,
            17..=32 => SHIL_LARGE,
            33..=48 => SHIL_EXTRALARGE,
            _ => SHIL_JUMBO,
        };
        let list: IImageList = SHGetImageList(size as i32).ok()?;
        let icon = list.GetIcon(info.iIcon, ILD_TRANSPARENT.0).ok()?;
        let out = pixels_of(icon, px);
        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(icon);
        out
    }
}

/// An icon drawn `px` wide and tall.
fn pixels_of(icon: windows::Win32::UI::WindowsAndMessaging::HICON, px: u32) -> Option<Pixels> {
    use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HGDIOBJ, SelectObject};
    use windows::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DrawIconEx};
    // SAFETY: draws into a bitmap of our own, read before it's deleted.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: px as i32, biHeight: -(px as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let old = SelectObject(dc, HGDIOBJ(bitmap.0));
        let drawn = DrawIconEx(dc, 0, 0, icon, px as i32, px as i32, 0, None, DI_NORMAL).is_ok();
        let mut out = std::slice::from_raw_parts(bits.cast::<u8>(), (px * px * 4) as usize).to_vec();
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(dc);
        // Straight alpha, as icons have it, made ready to be laid over.
        for p in out.chunks_exact_mut(4) {
            if p[0].max(p[1]).max(p[2]) > p[3] {
                let a = u32::from(p[3]);
                (0..3).for_each(|c| p[c] = (u32::from(p[c]) * a / 255) as u8);
            }
        }
        drawn.then_some((out, px, px))
    }
}

fn made_up(ext: &str, folder: bool) -> (HSTRING, FILE_FLAGS_AND_ATTRIBUTES) {
    if folder {
        (HSTRING::from("folder"), FILE_ATTRIBUTE_DIRECTORY)
    } else if ext.is_empty() {
        (HSTRING::from("file"), FILE_ATTRIBUTE_NORMAL)
    } else {
        (HSTRING::from(format!("file.{ext}")), FILE_ATTRIBUTE_NORMAL)
    }
}

/// What Windows calls this kind of file.
pub fn kind_name(ext: &str) -> String {
    let (name, attributes) = made_up(ext, false);
    let mut info = SHFILEINFOW::default();
    // SAFETY: fills our own struct.
    let found = unsafe { SHGetFileInfoW(&name, attributes, Some(&mut info), size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES) };
    let len = info.szTypeName.iter().position(|c| *c == 0).unwrap_or(0);
    let said = String::from_utf16_lossy(&info.szTypeName[..len]);
    if found == 0 || said.is_empty() { format!("{} file", ext.to_uppercase()).trim().to_string() } else { said }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(n: u64) -> Want {
        Want { id: n, of: Of::Kind { ext: n.to_string(), folder: false }, px: 16 }
    }

    #[test]
    fn whats_ready_comes_first_and_nothing_twice() {
        let mut s = Shared::default();
        s.wants.insert(1, vec![want(1), want(2), want(3)]);
        s.missed.insert(1);
        assert_eq!(s.next().map(|(_, w, make)| (w.id, make)), Some((2, false)));
        // The window is drawn again before it's come.
        s.wants.insert(1, vec![want(1), want(2), want(3)]);
        assert_eq!(s.next().map(|(_, w, make)| (w.id, make)), Some((3, false)));
        assert_eq!(s.next().map(|(_, w, make)| (w.id, make)), Some((1, true)));
        assert!(s.next().is_none());
    }

    #[test]
    fn windows_has_an_icon_and_a_name_for_kinds() {
        let _com = Com::new();
        for px in [16, 20, 48, 96, 256] {
            let (p, w, h) = kind_icon("txt", false, px).unwrap();
            assert_eq!((p.len(), w, h), ((px * px * 4) as usize, px, px));
            assert!(p.chunks(4).any(|c| c[3] > 200), "{px}");
        }
        assert!(kind_icon("", true, 16).is_some());
        assert!(!kind_name("txt").is_empty());
        assert!(!kind_name("nosuchkindofile").is_empty() && !kind_name("").is_empty());
    }

    #[test]
    fn icons_come_whichever_thread_asks_first() {
        let kinds = ["", "txt", "html", "csv", "png", "zip", "ini", "pdf", "log"];
        let threads: Vec<_> = (0..9).map(|i| std::thread::spawn(move || {
            let _com = Com::new();
            (i, kind_icon(kinds[i], i == 0, 20).is_some())
        })).collect();
        let missing: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).filter(|r| !r.1).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn a_pictures_thumbnail_is_made_and_a_texts_isnt_invented() {
        let _com = Com::new();
        let b = crate::testbox::Box::new("thumb");
        let pixels: Vec<u8> = (0..400u32 * 200).flat_map(|i| [(i % 255) as u8, 80, 160, 255]).collect();
        let p = b.dir.join("made up.png");
        nightsky_win::image::save_png(&p, &pixels, 400, 200).unwrap();
        let (_, w, h) = thumbs::load_only(&p.to_string_lossy(), 96, Only::Thumbnail).expect("a thumbnail");
        assert_eq!((w, h), (96, 48));
        let blob = b.file("made up.zzz", &[1, 2, 3]);
        assert!(thumbs::load_only(&blob.to_string_lossy(), 96, Only::Thumbnail).is_none());
    }
}
