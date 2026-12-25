//! The lock screen's keeper's hands: Windows, the wallpaper and the feed.

use std::time::Instant;

use nightsky_lock::{behind, fit};

use super::*;
use crate::desk::{Aside, cutout, feed, idle, sky};

pub struct Windows {
    pub pictures: Sender<crate::wallpaper::Ask>,
    pub me: Sender<Tell>,
}

fn stamp(path: &Path) -> String {
    let about = std::fs::metadata(path).ok();
    let at = about.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    format!("{} {at}", about.map_or(0, |m| m.len()))
}

/// The main screen: the one at the desktop's origin.
fn main_screen() -> Option<nightsky_win::wallpaper::Monitor> {
    nightsky_win::wallpaper::monitors().into_iter().find(|m| (m.rect.0, m.rect.1) == (0, 0))
}

fn decoded(d: nightsky_win::picture::Decoded) -> Pixels {
    Pixels { w: d.width, h: d.height, bgra: d.pixels }
}

impl World for Windows {
    fn installed(&self) -> bool {
        place::installed().is_some()
    }

    fn screen(&self) -> Option<(u32, u32)> {
        main_screen().map(|m| (m.width() as u32, m.height() as u32))
    }

    fn wallpaper(&self) -> Option<Wallpaper> {
        let main = main_screen()?;
        let (file, original) = cutout::shown_on(&main.id)?;
        let moves = original.starts_with("we:") || behind::moves_at((main.width() / 2, main.height() / 2));
        let key = cutout::key_of(&original).filter(|k| cutout::has(k));
        let file = PathBuf::from(file);
        let mark = format!("{} {} {}", file.display(), stamp(&file), key.as_deref().and_then(cutout::stamp).unwrap_or(0));
        Some(Wallpaper { mark, cutout: key.map(|k| cutout::cutout_file(&cutout::dir(), &k)), moves, file })
    }

    fn layers(&self, from: &Wallpaper, px: (u32, u32)) -> Result<Layers, String> {
        let px = fit::size_for(px, pack::MOST_SIDE);
        let file = from.file.to_str().ok_or("the wallpaper's name can't be read")?;
        let whole = decoded(nightsky_win::picture::decode(file, |w, h| fit::filling((w, h), px))?);
        let size = (whole.w, whole.h);
        // The cutout is the picture's shape: laid on it exactly, then cut alike.
        let front = from.cutout.as_ref().and_then(|c| {
            let read = nightsky_win::picture::decode(c.to_str()?, |_, _| size).map_err(|e| log::warn(format!("lock screen: the cutout: {e}"))).ok()?;
            fit::middle(&fit::stretched(&decoded(read), size)?, px)
        });
        let back = fit::middle(&whole, px).ok_or("the wallpaper is no picture")?;
        Ok(Layers { back: Some(back), front, ..Default::default() })
    }

    fn still(&self, design: Design, px: (u32, u32), layers: &Layers, to: &Path) -> Result<(), String> {
        let p = nightsky_lockart::still(design, px, layers).map_err(|e| format!("the picture for the PIN page wasn't drawn: {e}"))?;
        nightsky_win::picture::save_jpg(to, &p.bgra, p.w, p.h, 0.95).map_err(|e| format!("the picture for the PIN page wasn't saved: {e}"))
    }

    fn set_picture(&self, file: Option<PathBuf>) {
        let me = self.me.clone();
        let done = Box::new(move |how| {
            let _ = me.send(Tell::PictureSet(how));
        });
        if let Err(mpsc::SendError(crate::wallpaper::Ask::LockScreen { done, .. })) = self.pictures.send(crate::wallpaper::Ask::LockScreen { picture: file, done }) {
            done(Err("wallpapers aren't running".into()));
        }
    }

    fn told(&self, s: &Settings) -> pack::Told {
        let now = facts::Now { at: Instant::now(), unix: self.unix() };
        facts::told(&s.lock, &feed::now(), now, s.hour24, s.calm, |start| {
            let t = nightsky_win::locale::from_unix(start)?;
            let hour = nightsky_win::locale::shown_hour(t.hour, s.hour24);
            Some(if s.hour24 { format!("{hour:02}:{:02}", t.minute) } else { format!("{hour}:{:02} {}", t.minute, nightsky_win::locale::am_pm(&t)) })
        })
    }

    fn weather(&self, city: &str) {
        sky::follow(city);
    }

    fn window_up(&self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, IsWindowVisible};
        let mut last = None;
        // SAFETY: lookups. Its hidden window, which only listens, has the same class.
        unsafe {
            while let Ok(h) = FindWindowExW(None, last, windows::core::w!("NightSky-lock"), None) {
                if IsWindowVisible(h).as_bool() {
                    return true;
                }
                last = Some(h);
            }
        }
        false
    }

    fn lit(&self) -> bool {
        !idle::is_dark() && !nightsky_win::power::saver_on()
    }

    fn play(&self, on: bool) {
        PLAYS.store(on, Ordering::Relaxed);
        crate::app::lock_plays();
    }

    fn widgets_aside(&self, on: bool) {
        if let Some(desk) = DESK.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
            desk.step_aside(Aside::Lock, on);
        }
    }

    fn moving(&self) -> Result<(), String> {
        use crate::wall::{capture::Watch, gpu::Gpu};
        let soon = Instant::now() + Duration::from_millis(500);
        while behind::only_wallpaper().is_none() {
            if Instant::now() > soon {
                return Err("something else is on the desktop".into());
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let rect = main_screen().map(|m| (0, 0, m.width(), m.height())).ok_or("no screen was found")?;
        let gpu = Gpu::new().map_err(|e| e.to_string())?;
        let mut watch = Watch::start(&gpu).map_err(|e| format!("it can't be looked at ({e})"))?;
        if !watch.wait(400) {
            return Err("no picture of it came".into());
        }
        // The first may be an old one: only one that comes after it says that
        // Windows still draws it.
        let soon = Instant::now() + Duration::from_millis(500);
        while !watch.drain() {
            if Instant::now() > soon {
                return Err("it doesn't move".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if watch.black(&gpu, rect) != Some(false) {
            return Err("it's black".into());
        }
        behind::only_wallpaper().map(|_| ()).ok_or_else(|| "something else is on the desktop".into())
    }

    fn unix(&self) -> u64 {
        crate::now::unix()
    }

    fn day(&self) -> String {
        let t = nightsky_win::locale::now();
        format!("{:04}-{:02}-{:02}", t.year, t.month, t.day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prepares a design over the wallpaper here, in a folder of its own, for
    /// `nightsky-lock.exe full <folder>`: `NIGHTSKY_LOCK_FOLDER` and
    /// `NIGHTSKY_LOCK_DESIGN`. Changes nothing of Windows' or Project Night Sky's.
    #[test]
    #[ignore = "live: reads the wallpaper and draws"]
    fn live_prepares_what_is_on_this_screen() {
        let Some(folder) = std::env::var_os("NIGHTSKY_LOCK_FOLDER").map(PathBuf::from) else { return println!("no folder given") };
        // SAFETY: COM for this test thread, as the keeper's has it.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let world = Windows { pictures: mpsc::channel().0, me: mpsc::channel().0 };
        let t = Instant::now();
        let (px, wallpaper) = (world.screen().unwrap(), world.wallpaper().unwrap());
        let looked = t.elapsed();
        let design = std::env::var("NIGHTSKY_LOCK_DESIGN").ok().and_then(|d| Design::of_id(&d)).unwrap_or(Design::Depth);
        let t = Instant::now();
        let ground = match std::env::var("NIGHTSKY_LOCK_BEHIND").as_deref() {
            Ok("wallpaper") if wallpaper.moves => Ground::Clear,
            Ok("wallpaper") => Ground::Wallpaper,
            _ => Ground::Own,
        };
        let layers = if design.shows_wallpaper() || ground != Ground::Own { Layers { ground, ..world.layers(&wallpaper, px).unwrap() } } else { Layers::default() };
        let read = t.elapsed();
        std::fs::create_dir_all(&folder).unwrap();
        let t = Instant::now();
        world.still(design, px, &layers, &folder.join(PICTURES[0])).unwrap();
        let drawn = t.elapsed();
        pack::write_scene(&folder, design, &layers).unwrap();
        pack::write_facts(&folder, &pack::Told { hour24: true, battery: true, moves: (ground == Ground::Clear).then(|| pack::Until { what: (), until: world.unix() + HOLDS }), ..Default::default() }).unwrap();
        println!("moves {}, seen to: {:?}", wallpaper.moves, world.moving());
        println!("{px:?}, cutout {}, looked {looked:?}, read {read:?}, drawn {drawn:?}", wallpaper.cutout.is_some());
        assert_eq!(pack::read_scene(&folder).unwrap().design, design);
    }
}
