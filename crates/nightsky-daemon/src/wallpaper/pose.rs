//! A Wallpaper Engine item's full-size picture, without it ever being the
//! wallpaper: Wallpaper Engine opens it in a window past every screen's edge,
//! one frame of that window is taken, and the window goes.
//!
//! An item's own preview is small (often 192 or 256 pixels), and nothing but
//! Wallpaper Engine can draw a scene or a page, so this is the only way to a
//! sharp one. Nothing shows, nothing takes the focus, the items playing on
//! your screens aren't touched, and nothing is heard.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::engine::{self, Control, Install};

/// How long its window may take to come, and its first frame.
const COMES: Duration = Duration::from_secs(6);
/// From its first frame to the one kept: scenes fade in, pages load.
const SETTLES: Duration = Duration::from_millis(1800);

/// The window the item poses in, once there.
fn window() -> Option<isize> {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    let name = windows::core::HSTRING::from(engine::POSING);
    // SAFETY: a lookup by name; nothing is sent.
    unsafe { FindWindowW(windows::core::w!("WPEOverlappedWallpaper"), &name) }.ok().map(|h| h.0 as isize)
}

/// Windows' own taskbar shows no button for it (Project Night Sky's dock never does).
fn off_the_taskbar(hwnd: isize) {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{ITaskbarList, TaskbarList};
    // SAFETY: COM calls on an interface of our own; the window may have gone.
    unsafe {
        if let Ok(list) = CoCreateInstance::<_, ITaskbarList>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
            && list.HrInit().is_ok()
        {
            let _ = list.DeleteTab(windows::Win32::Foundation::HWND(hwnd as *mut _));
        }
    }
}

/// Its window goes, however this ends.
struct Away<'a>(&'a Install);

impl Drop for Away<'_> {
    fn drop(&mut self) {
        let _ = engine::send(self.0, &Control::Unpose);
        let by = Instant::now() + Duration::from_secs(3);
        while window().is_some() && Instant::now() < by {
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

/// Wallpaper Engine's own programs (its pages play in one of their own).
fn speaks(exe: &str) -> bool {
    let e = exe.to_ascii_lowercase();
    e.starts_with("wallpaper") || e.starts_with("webwallpaper")
}

/// One frame of `project` at `size` pixels (BGRA, opaque).
pub fn of(install: &Install, project: &Path, size: (u32, u32)) -> Result<(Vec<u8>, u32, u32), String> {
    let extra = *EXTRA.lock().map_err(|e| e.to_string())?;
    let (pixels, has) = once(install, project, size, extra)?;
    let off = (has.0 as i32 - size.0 as i32, has.1 as i32 - size.1 as i32);
    if off == (0, 0) {
        return Ok((pixels, has.0, has.1));
    }
    // Another scale than the last one: asked again for what it takes, and
    // remembered.
    let extra = (extra.0 + off.0, extra.1 + off.1);
    let (pixels, has) = once(install, project, size, extra)?;
    if has != size {
        return Err(format!("its window came {}x{} for {}x{}", has.0, has.1, size.0, size.1));
    }
    *EXTRA.lock().map_err(|e| e.to_string())? = extra;
    Ok((pixels, has.0, has.1))
}

/// What Wallpaper Engine adds to the size asked for: its borderless window
/// still comes larger by a title bar and borders (18 x 47 at 125 %), and the
/// item fills all of it. A still cut from that was 3 % too large, and the
/// wallpaper seemed to shrink as the item itself came up.
static EXTRA: Mutex<(i32, i32)> = Mutex::new((18, 47));

/// One frame of `project` in a window asked to be `size` less `extra`, whole.
fn once(install: &Install, project: &Path, size: (u32, u32), extra: (i32, i32)) -> Result<(Vec<u8>, (u32, u32)), String> {
    use crate::wall::{capture::Watch, gpu::Gpu};
    let audio = nightsky_win::audio::Audio::new().ok();
    let mut hushed = nightsky_win::audio::Hushed::default();
    let mut hush = || {
        if let Some(a) = &audio {
            a.hush(&speaks, &mut hushed);
        }
    };
    hush();
    let gpu = Gpu::new().map_err(|e| e.to_string())?;
    let ask = (size.0.saturating_add_signed(-extra.0).max(1), size.1.saturating_add_signed(-extra.1).max(1));
    engine::send(install, &Control::Pose { project: project.to_path_buf(), size: ask }).map_err(|e| format!("{e:?}"))?;
    let away = Away(install);
    let by = Instant::now() + COMES;
    let hwnd = loop {
        match window() {
            Some(h) => break h,
            None if Instant::now() >= by => return Err("its window never came".into()),
            None => std::thread::sleep(Duration::from_millis(15)),
        }
    };
    off_the_taskbar(hwnd);
    let mut watch = Watch::of_window(&gpu, hwnd).map_err(|e| e.to_string())?;
    let mut since: Option<Instant> = None;
    let mut last = None;
    loop {
        // A page's sound starts when it likes.
        hush();
        std::thread::sleep(Duration::from_millis(60));
        if watch.drain()
            && let Some((p, s)) = watch.whole(&gpu)
        {
            if since.is_none() && !empty(&gpu.read(&p).map_err(|e| e.to_string())?) {
                since = Some(Instant::now());
            }
            last = Some((p, s));
        }
        if since.is_some_and(|t| t.elapsed() >= SETTLES) {
            break;
        }
        if since.is_none() && Instant::now() >= by {
            return Err("it drew nothing".into());
        }
    }
    let (picture, has) = last.ok_or("no frame came")?;
    let mut pixels = gpu.read(&picture).map_err(|e| e.to_string())?;
    if empty(&pixels) {
        return Err("the frame was empty".into());
    }
    pixels.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    drop(away);
    Ok((pixels, has))
}

/// Told each time an item has its full-size still (the still's path).
pub type Tell = Arc<dyn Fn(String) + Send + Sync>;
/// Whether the items asked for are still worth posing for.
pub type Going = Arc<dyn Fn() -> bool + Send + Sync>;

struct Asked {
    id: String,
    tell: Option<Tell>,
    going: Option<Going>,
}

#[derive(Default)]
struct Line {
    asked: VecDeque<Asked>,
    /// A thread works through them: only while there are any.
    working: bool,
    /// Those that couldn't: tried again only when the picker shows them.
    failed: Vec<String>,
}

static LINE: Mutex<Option<Line>> = Mutex::new(None);

/// The items `ids` pose, in this order and before any asked for earlier,
/// those that have a full-size still already passed over. One at a time, on
/// a thread that goes when it's done.
pub fn ask(ids: Vec<String>, tell: Option<Tell>, going: Option<Going>) {
    let Ok(mut held) = LINE.lock() else { return };
    let line = held.get_or_insert_default();
    line.asked.retain(|a| !ids.contains(&a.id));
    for id in ids.into_iter().rev() {
        line.asked.push_front(Asked { id, tell: tell.clone(), going: going.clone() });
    }
    if line.asked.is_empty() || line.working {
        return;
    }
    line.working = std::thread::Builder::new().name("nightsky-pose".into()).spawn(work).is_ok();
}

/// The first `most` of the library without one, while `going` says so.
pub fn ask_library(most: usize, going: Option<Going>) {
    let Some(install) = super::engine_still::install().filter(|_| engine::running()) else { return };
    let ids: Vec<String> = engine::Library::default().refresh(&install).into_iter().filter(|i| super::engine_still::lacks(&super::engine_still::Source::of(i))).map(|i| i.id).take(most).collect();
    if !ids.is_empty() {
        ask(ids, None, going);
    }
}

/// How long after the start the first ones pose: the sign-in's rush is over.
const FIRST: Duration = Duration::from_secs(25);
const FIRST_FEW: usize = 12;
/// Stills from before that are a little too large are all made again at once.
const ALL: usize = 500;

/// Once Project Night Sky is up: the first items have their pictures before the picker
/// is ever opened.
pub fn begin() {
    let _ = std::thread::Builder::new().name("nightsky-pose-first".into()).spawn(|| {
        std::thread::sleep(FIRST);
        ask_library(if super::engine_still::too_large() { ALL } else { FIRST_FEW }, None);
    });
}

/// Never over a game or a film, with power saved, or locked.
fn may() -> bool {
    engine::running() && !nightsky_win::power::saver_on() && !nightsky_win::power::session_locked() && !nightsky_win::window::front().is_some_and(nightsky_win::window::full_screen)
}

/// The next in line; none, and the thread is done.
fn next() -> Option<Asked> {
    let mut held = LINE.lock().ok()?;
    let line = held.as_mut()?;
    let got = line.asked.pop_front();
    line.working = got.is_some();
    got
}

fn work() {
    use super::engine_still::{self, Source};
    nightsky_win::window::real_pixels();
    // SAFETY: COM for this thread, which only talks to the shell and the sound's sessions.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    // Two in a row that couldn't: Wallpaper Engine draws nothing now (told
    // to stop, or busy), so the rest wait for another time.
    let mut missed = 0;
    while let Some(a) = next() {
        if missed >= 2 {
            continue;
        }
        let failed = LINE.lock().is_ok_and(|l| l.as_ref().is_some_and(|l| l.failed.contains(&a.id)));
        if (failed && a.tell.is_none()) || !may() || a.going.as_ref().is_some_and(|g| !g()) {
            continue;
        }
        let Some(install) = engine_still::install() else { continue };
        let Some(item) = engine::read_item(&install, &a.id).filter(|i| engine_still::lacks(&Source::of(i))) else { continue };
        // The size of the first screen, where it would play.
        let Some(size) = nightsky_win::wallpaper::monitors().first().map(|m| (m.rect.2.max(1) as u32, m.rect.3.max(1) as u32)) else { continue };
        match engine_still::pose(&install, &item, size) {
            Ok(file) => {
                missed = 0;
                crate::log::info("wallpaper: a Wallpaper Engine item posed for its full-size still");
                if let Some(tell) = &a.tell {
                    tell(file.display().to_string());
                }
            }
            Err(e) => {
                missed += 1;
                crate::log::info(format!("wallpaper: an item didn't pose ({e})"));
                if let Ok(mut l) = LINE.lock()
                    && let Some(l) = l.as_mut()
                    && !l.failed.contains(&a.id)
                {
                    l.failed.push(a.id);
                }
            }
        }
    }
}

/// Whether a frame shows nothing: one colour all over, as while an item loads.
pub(super) fn empty(pixels: &[u8]) -> bool {
    let first = pixels.first_chunk::<3>();
    pixels.chunks_exact(4).step_by(97).all(|p| first.is_some_and(|f| f.iter().zip(p).all(|(a, b)| a.abs_diff(*b) < 6)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each item of your library, posed and saved into a folder of the test's
    /// own (NIGHTSKY_POSE_DIR): nothing of yours is written or set.
    #[test]
    #[ignore = "live: Wallpaper Engine opens each item past the screen's edge"]
    fn live_every_item_poses() {
        nightsky_win::window::real_pixels();
        let install = Install::find().expect("Wallpaper Engine");
        let dir = std::path::PathBuf::from(std::env::var("NIGHTSKY_POSE_DIR").expect("NIGHTSKY_POSE_DIR"));
        for e in std::fs::read_dir(&install.workshop).unwrap().flatten() {
            let Some(item) = engine::item_in(&e.path()) else { continue };
            let t = Instant::now();
            // While it poses: is it in the dock's list, or in front?
            let look = std::thread::spawn(|| {
                let (mut there, mut listed, mut front) = (0, 0, 0);
                for _ in 0..40 {
                    if let Some(w) = window() {
                        there += 1;
                        listed += usize::from(nightsky_win::focus::taskbar_windows().iter().any(|x| x.hwnd == w));
                        front += usize::from(nightsky_win::window::front() == Some(w));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                (there, listed, front)
            });
            match of(&install, &e.path().join("project.json"), (2560, 1600)) {
                Ok((px, w, h)) => {
                    assert_eq!((w, h), (2560, 1600), "the screen's own size");
                    nightsky_win::wall_io::save_jpg(&dir.join(format!("{}.jpg", item.id)), &px, w, h, 0.95).unwrap();
                    println!("{} {}: {w}x{h} in {} ms", item.id, item.kind, t.elapsed().as_millis());
                }
                Err(e) => println!("{} {}: {e} after {} ms", item.id, item.kind, t.elapsed().as_millis()),
            }
            let (there, listed, front) = look.join().unwrap();
            println!("  seen {there} times, in the dock's list {listed}, in front {front}");
            assert!(there > 0 && listed == 0 && front == 0);
            assert!(window().is_none(), "its window went");
        }
    }
}
