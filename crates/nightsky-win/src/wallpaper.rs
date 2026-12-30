//! The desktop picture, through the shell's own wallpaper object (the same
//! as choosing it in Settings): on every monitor at once, or on each.
//!
//! Needs COM on the calling thread.

use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::{DESKTOP_WALLPAPER_POSITION, DWPOS_CENTER, DWPOS_FILL, DWPOS_FIT, DWPOS_SPAN, DWPOS_STRETCH, DWPOS_TILE, DSS_DISABLED_BY_REMOTE_SESSION, DSS_SLIDESHOW, DesktopWallpaper, IDesktopWallpaper};
use windows::core::{HSTRING, PCWSTR, PWSTR};

thread_local! {
    /// The shell's wallpaper object, made once per thread: making it costs
    /// more than most calls on it. Never released at the thread's end (COM
    /// may be gone by then); a thread's one reference goes with it.
    static SHELL: std::cell::RefCell<Option<std::mem::ManuallyDrop<IDesktopWallpaper>>> = const { std::cell::RefCell::new(None) };
}

fn made() -> windows::core::Result<IDesktopWallpaper> {
    // SAFETY: creates the shell's wallpaper object on this thread.
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

/// Explorer went (restarted, say): the object this thread kept is dead.
fn gone(e: &windows::core::Error) -> bool {
    use windows::Win32::Foundation::{CO_E_OBJNOTCONNECTED, RPC_E_DISCONNECTED, RPC_E_SERVER_DIED, RPC_E_SERVER_DIED_DNE};
    let code = e.code();
    [CO_E_OBJNOTCONNECTED, RPC_E_DISCONNECTED, RPC_E_SERVER_DIED, RPC_E_SERVER_DIED_DNE].contains(&code) || code == windows::core::HRESULT(0x800706BA_u32 as i32)
}

/// Calls the shell's wallpaper object: the one this thread kept, or a new
/// one when there is none or it went.
fn with<T>(call: impl Fn(&IDesktopWallpaper) -> windows::core::Result<T>) -> windows::core::Result<T> {
    let kept = SHELL.with(|s| s.borrow().as_ref().map(|w| (**w).clone()));
    if let Some(w) = kept {
        match call(&w) {
            Err(e) if gone(&e) => forget(),
            other => return other,
        }
    }
    let w = made()?;
    SHELL.with(|s| *s.borrow_mut() = Some(std::mem::ManuallyDrop::new(w.clone())));
    call(&w)
}

/// Lets go of the object this thread kept.
pub fn forget() {
    if let Some(w) = SHELL.with(|s| s.borrow_mut().take()) {
        drop(std::mem::ManuallyDrop::into_inner(w));
    }
}

/// Copies a string the shell gave, then frees it.
fn taken(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: a string the shell allocated with the COM allocator; copied, then freed.
    unsafe {
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// Shows `path` on every monitor.
pub fn set(path: &str) -> bool {
    let path = HSTRING::from(path);
    // SAFETY: the string outlives the call; a null monitor id means all of them.
    with(|w| unsafe { w.SetWallpaper(PCWSTR::null(), &path) }).is_ok()
}

/// No picture: Windows' plain colour, on every monitor. The picture is taken
/// away, as Windows' own Settings does; the shell object's `Enable(false)` would
/// switch the background itself off, for the next picture too.
pub fn clear() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_SETDESKWALLPAPER, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SystemParametersInfoW};
    let mut none = [0u16];
    // SAFETY: an empty string that outlives the call.
    unsafe { SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(none.as_mut_ptr().cast()), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) }.is_ok()
}

/// The picture shown now (when every monitor shows the same one).
pub fn current() -> Option<String> {
    // SAFETY: the returned string is copied, then freed with the COM allocator.
    taken(with(|w| unsafe { w.GetWallpaper(PCWSTR::null()) }).ok()?).filter(|p| !p.is_empty())
}

/// Pictures Windows can show as a wallpaper.
pub fn is_picture(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["jpg", "jpeg", "png", "bmp", "webp", "jfif", "gif", "tif", "tiff", "heic", "avif"].contains(&e.to_ascii_lowercase().as_str()))
}

/// A monitor as the shell's wallpaper knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    /// The shell's id for it (a device path).
    pub id: String,
    /// Where it is, in physical pixels: x, y, width, height.
    pub rect: (i32, i32, i32, i32),
}

impl Monitor {
    pub fn width(&self) -> i32 {
        self.rect.2
    }

    pub fn height(&self) -> i32 {
        self.rect.3
    }
}

/// Whether two device paths name the same screen: the wallpaper object's
/// form (`\\?\DISPLAY#…`) and Wallpaper Engine's (`//?/DISPLAY#…`) compare
/// alike, in any case.
pub fn same_screen(a: &str, b: &str) -> bool {
    let n = |s: &str| s.replace('/', "\\").to_ascii_lowercase();
    n(a) == n(b)
}

/// Every monitor showing a wallpaper, in the wallpaper object's order.
/// Monitors it remembers but that aren't attached (no rectangle) are left out.
pub fn monitors() -> Vec<Monitor> {
    // SAFETY: shell calls on this thread; strings copied and freed.
    with(|w| unsafe {
        let mut out = Vec::new();
        let n = w.GetMonitorDevicePathCount()?;
        for i in 0..n {
            let Some(id) = w.GetMonitorDevicePathAt(i).ok().and_then(taken) else { continue };
            let Ok(r): windows::core::Result<RECT> = w.GetMonitorRECT(&HSTRING::from(id.as_str())) else { continue };
            // A monitor that is attached but off has an empty rectangle.
            if r.right > r.left && r.bottom > r.top {
                out.push(Monitor { id, rect: (r.left, r.top, r.right - r.left, r.bottom - r.top) });
            }
        }
        Ok(out)
    })
    .unwrap_or_default()
}

/// Shows `path` on one monitor (by its id from [`monitors`]).
pub fn set_on(monitor: &str, path: &str) -> windows::core::Result<()> {
    let (monitor, path) = (HSTRING::from(monitor), HSTRING::from(path));
    // SAFETY: the strings outlive the call.
    with(|w| unsafe { w.SetWallpaper(&monitor, &path) })
}

/// The picture on one monitor.
pub fn current_on(monitor: &str) -> Option<String> {
    let monitor = HSTRING::from(monitor);
    // SAFETY: the string outlives the call; the answer is copied and freed.
    taken(with(|w| unsafe { w.GetWallpaper(&monitor) }).ok()?).filter(|p| !p.is_empty())
}

/// Windows says this monitor has no picture (not that it couldn't be asked).
pub fn plain_on(monitor: &str) -> bool {
    let monitor = HSTRING::from(monitor);
    // SAFETY: the string outlives the call; the answer is copied and freed.
    with(|w| unsafe { w.GetWallpaper(&monitor) }).is_ok_and(|p| taken(p).is_none_or(|p| p.is_empty()))
}

/// How Windows fits the picture (one setting for every monitor).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    Center,
    Tile,
    Stretch,
    Fit,
    Fill,
    Span,
}

impl Position {
    fn to_shell(self) -> DESKTOP_WALLPAPER_POSITION {
        match self {
            Self::Center => DWPOS_CENTER,
            Self::Tile => DWPOS_TILE,
            Self::Stretch => DWPOS_STRETCH,
            Self::Fit => DWPOS_FIT,
            Self::Fill => DWPOS_FILL,
            Self::Span => DWPOS_SPAN,
        }
    }

    fn from_shell(p: DESKTOP_WALLPAPER_POSITION) -> Self {
        match p {
            DWPOS_CENTER => Self::Center,
            DWPOS_TILE => Self::Tile,
            DWPOS_STRETCH => Self::Stretch,
            DWPOS_FIT => Self::Fit,
            DWPOS_SPAN => Self::Span,
            _ => Self::Fill,
        }
    }
}

pub fn position() -> Option<Position> {
    // SAFETY: a plain shell call.
    with(|w| unsafe { w.GetPosition() }).ok().map(Position::from_shell)
}

pub fn set_position(p: Position) -> bool {
    // SAFETY: a plain shell call.
    with(|w| unsafe { w.SetPosition(p.to_shell()) }).is_ok()
}

/// The colour round a picture that doesn't fill the screen, as 0xRRGGBB.
pub fn background() -> Option<u32> {
    // SAFETY: a plain shell call.
    let c = with(|w| unsafe { w.GetBackgroundColor() }).ok()?;
    let (r, g, b) = (c.0 & 0xFF, (c.0 >> 8) & 0xFF, (c.0 >> 16) & 0xFF);
    Some((r << 16) | (g << 8) | b)
}

pub fn set_background(rgb: u32) -> bool {
    let (r, g, b) = ((rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF);
    // SAFETY: a plain shell call.
    with(|w| unsafe { w.SetBackgroundColor(COLORREF(r | (g << 8) | (b << 16))) }).is_ok()
}

/// Whether Windows' own slideshow runs, and whether a remote session has
/// turned the wallpaper off.
pub fn status() -> (bool, bool) {
    // SAFETY: a plain shell call.
    let s = with(|w| unsafe { w.GetStatus() }).map(|s| s.0).unwrap_or(0);
    (s & DSS_SLIDESHOW.0 != 0, s & DSS_DISABLED_BY_REMOTE_SESSION.0 != 0)
}

/// Windows' own copies of the wallpaper (the `TranscodedWallpaper` files in its
/// theme folder) as they stand: each one's name, size and write time. Windows
/// writes them some 0.3–1 s after `SetWallpaper` returns, as it shows the
/// picture; the shell sends no settings change for it.
///
/// A picture Windows has shown before comes back from its cache with that
/// copy's *old* write time (seen 2026-12-15: re-setting a picture brought
/// back a copy dated four days earlier), so "newer" can't tell that it
/// arrived; "different" can.
pub fn transcoded() -> Transcoded {
    let Some(folder) = std::env::var_os("APPDATA").map(|a| std::path::PathBuf::from(a).join("Microsoft\\Windows\\Themes")) else { return Transcoded::default() };
    let mut files: Vec<(String, u64, Option<std::time::SystemTime>)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !name.starts_with("transcoded") {
                return None;
            }
            // Not `TranscodedWallpaperCache`, the folder Windows keeps its
            // copies in: it changes as they are made, before one is shown.
            let m = e.metadata().ok().filter(std::fs::Metadata::is_file)?;
            Some((name, m.len(), m.modified().ok()))
        })
        .collect();
    files.sort();
    Transcoded(files)
}

/// What [`transcoded`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transcoded(pub Vec<(String, u64, Option<std::time::SystemTime>)>);

impl Transcoded {
    /// Whether Windows rewrote any of its copies since `before`: one is
    /// new, or its size or write time moved, either way.
    pub fn changed_since(&self, before: &Transcoded) -> bool {
        self.0.iter().any(|f| !before.0.contains(f))
    }
}

const HISTORY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers";

/// Windows' recent pictures (Settings › Personalisation › Background),
/// newest first.
pub fn history() -> Vec<String> {
    (0..5).filter_map(|i| crate::registry::text(HISTORY, &format!("BackgroundHistoryPath{i}"))).filter(|p| !p.is_empty()).collect()
}

/// Rewrites Windows' recent pictures, newest first (five at most; slots
/// past the list are emptied).
pub fn set_history(paths: &[String]) {
    for i in 0..5 {
        let name = format!("BackgroundHistoryPath{i}");
        match paths.get(i) {
            Some(p) => {
                let _ = crate::registry::set(HISTORY, &name, p);
            }
            None => crate::registry::delete(HISTORY, &name),
        }
    }
}

/// Windows' recent pictures with each of Project Night Sky's copies named by the
/// picture it was made from (`original`), each picture once.
pub fn history_with_originals(history: &[String], original: impl Fn(&str) -> String) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in history {
        let o = original(p);
        if !out.iter().any(|q| q.eq_ignore_ascii_case(&o)) {
            out.push(o);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_from_windows_cache_counts_though_it_is_older() {
        use std::time::{Duration, UNIX_EPOCH};
        let at = |s: u64| Some(UNIX_EPOCH + Duration::from_secs(s));
        let before = Transcoded(vec![("transcodedwallpaper".into(), 21_013, at(2_000))]);
        assert!(!before.changed_since(&before), "nothing written");
        assert!(Transcoded(vec![("transcodedwallpaper".into(), 1_344_790, at(1_000))]).changed_since(&before), "an older copy from the cache");
        assert!(Transcoded(vec![("transcodedwallpaper".into(), 21_013, at(2_001))]).changed_since(&before), "rewritten, the same size");
        assert!(Transcoded(vec![("transcodedwallpaper".into(), 21_013, at(2_000)), ("transcoded_001".into(), 9, at(5))]).changed_since(&before), "a second screen's copy");
        assert!(Transcoded(vec![("transcodedwallpaper".into(), 5, at(1))]).changed_since(&Transcoded::default()), "the first ever");
        assert!(!Transcoded::default().changed_since(&before), "gone is not shown");
    }

    #[test]
    fn device_paths_match_across_slash_styles() {
        assert!(same_screen(r"\\?\DISPLAY#AUS32F6#5&1&UID4353#{e6f07b5f}", "//?/DISPLAY#AUS32F6#5&1&UID4353#{E6F07B5F}"));
        assert!(!same_screen(r"\\?\DISPLAY#AUS32F6#1", r"\\?\DISPLAY#AUS32F6#2"));
    }

    #[test]
    fn positions_round_trip() {
        for p in [Position::Center, Position::Tile, Position::Stretch, Position::Fit, Position::Fill, Position::Span] {
            assert_eq!(Position::from_shell(p.to_shell()), p);
        }
    }

    #[test]
    fn history_names_originals_once_each() {
        let h = vec!["C:\\cache\\exact-1.png".to_string(), "D:\\a.jpg".to_string(), "C:\\cache\\exact-2.png".to_string(), "D:\\b.jpg".to_string()];
        let o = history_with_originals(&h, |p| if p.contains("exact") { "D:\\A.JPG".to_string() } else { p.to_string() });
        assert_eq!(o, vec!["D:\\A.JPG", "D:\\b.jpg"]);
    }
}
