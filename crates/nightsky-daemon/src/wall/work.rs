//! The wall thread's two helpers, so it never waits on a disk or on
//! Explorer while it draws:
//!
//! - **decode**: opens pictures at the size each screen shows them;
//! - **shell**: tells Windows (`IDesktopWallpaper::SetWallpaper`), then watches for
//!   it to show the picture: `GetWallpaper` names it and its `TranscodedWallpaper`
//!   file changed since before the call (a picture shown before comes back from
//!   Windows' cache with an older time). Windows sends no settings change for this,
//!   so nothing waits for one.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use super::fit::{self, Fit, Place, Rect};

/// Wakes the wall thread.
pub type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

/// One picture to open for one screen.
#[derive(Clone, Debug)]
pub struct Job {
    pub screen: usize,
    /// The new picture (or else the old).
    pub new: bool,
    pub path: String,
    pub fit: Fit,
    pub rect: Rect,
    pub all: Vec<Rect>,
    /// A Wallpaper Engine item's still, made first when it isn't yet.
    pub make: Option<crate::wallpaper::engine_still::Source>,
    /// Fast for a transition; exact for the copy Windows is given.
    pub quality: nightsky_win::picture::Quality,
}

pub struct Opened {
    pub screen: usize,
    pub new: bool,
    pub place: Place,
    pub picture: nightsky_win::picture::Decoded,
    /// A small copy of a new picture, for the desk's widgets and the accent.
    pub sample: Option<super::ready::Sample>,
    /// Its subject, when the cutout cache has one.
    pub mask: Option<super::mask::Mask>,
}

pub enum Heard {
    Decoded { id: u64, opened: Vec<Opened>, failed: Option<String>, key: Option<crate::vibe::colours::Key> },
    Set { id: u64, ok: bool },
    Named { id: u64 },
    Transcoded { id: u64 },
}

/// Opens every job; a new picture that won't open fails the request (an
/// old one that won't is left out: the transition then reveals over it).
pub fn decode(jobs: &[Job]) -> (Vec<Opened>, Option<String>) {
    let mut opened = Vec::new();
    for j in jobs {
        if let Some(src) = &j.make
            && !std::path::Path::new(&j.path).is_file()
            && let Err(e) = crate::wallpaper::engine_still::make(src)
        {
            if j.new {
                return (opened, Some(e));
            }
            continue;
        }
        let mut place = None;
        let got = nightsky_win::picture::decode_as(&j.path, j.quality, |w, h| {
            let p = fit::place(j.fit, (w, h), j.rect, &j.all);
            place = Some(p);
            p.decode_size((w, h))
        });
        match (got, place) {
            (Ok(picture), Some(place)) => {
                let sample = j.new.then(|| super::ready::sample_of(&picture.pixels, picture.width, picture.height));
                opened.push(Opened { screen: j.screen, new: j.new, place: super::ready::snapped(place), picture, sample, mask: super::mask::lookup(&j.path) });
            }
            (Err(e), _) if j.new => return (opened, Some(e)),
            (Ok(_), None) if j.new => return (opened, Some("Couldn't open the picture".into())),
            _ => {}
        }
    }
    (opened, None)
}

/// A decode helper: one request at a time, newest first.
pub fn decoder(name: &str, wake: Wake) -> (Sender<(u64, Vec<Job>)>, Receiver<Heard>) {
    let (tx, rx) = channel::<(u64, Vec<Job>)>();
    let (back, heard) = channel();
    let _ = std::thread::Builder::new().name(name.to_string()).spawn(move || {
        // SAFETY: COM for WIC on this thread.
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        while let Ok(mut job) = rx.recv() {
            // Only the newest waiting request matters.
            while let Ok(newer) = rx.try_recv() {
                job = newer;
            }
            let (id, jobs) = job;
            let (opened, failed) = decode(&jobs);
            // The key from the new picture just decoded: no third read.
            let key = opened.iter().find(|o| o.new).and_then(|o| o.sample.as_ref()).and_then(super::ready::key);
            if back.send(Heard::Decoded { id, opened, failed, key }).is_err() {
                break;
            }
            wake();
        }
    });
    (tx, heard)
}

/// What the shell helper is asked.
pub struct SetJob {
    pub id: u64,
    /// Monitor ids, or none for all of them.
    pub monitors: Vec<String>,
    pub path: String,
    pub position: Option<nightsky_win::wallpaper::Position>,
    pub background: Option<u32>,
    /// An exact copy to write first and give Windows instead: one frame
    /// per monitor in `monitors`, each at its screen's size.
    pub bake: Option<super::bake::Baked>,
}

/// How long it watches for Windows at most.
const WATCH: Duration = Duration::from_secs(6);

fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches('\0').eq_ignore_ascii_case(b.trim_end_matches('\0'))
}

/// The shell helper: sets, then watches, then reports.
pub fn shell(wake: Wake) -> (Sender<SetJob>, Receiver<Heard>) {
    let (tx, rx) = channel::<SetJob>();
    let (back, heard) = channel();
    let _ = std::thread::Builder::new().name("nightsky-wall-shell".into()).spawn(move || {
        // SAFETY: COM for the shell's wallpaper object on this thread.
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let mut next: Option<SetJob> = None;
        while let Some(mut job) = next.take().or_else(|| rx.recv().ok()) {
            // Each copy is exactly its screen's size: Fill shows it pixel for pixel.
            let mut files: Vec<String> = Vec::new();
            if let Some(baked) = job.bake.take() {
                match super::bake::write(&super::bake::dir(), &baked) {
                    Ok(f) if f.len() == job.monitors.len() => {
                        files = f;
                        job.position = Some(nightsky_win::wallpaper::Position::Fill);
                    }
                    Ok(_) => {}
                    Err(e) => crate::log::info(format!("wallpaper copy: {e}")),
                }
            }
            let before = nightsky_win::wallpaper::transcoded();
            if let Some(p) = job.position
                && nightsky_win::wallpaper::position() != Some(p)
            {
                nightsky_win::wallpaper::set_position(p);
            }
            if let Some(c) = job.background
                && nightsky_win::wallpaper::background() != Some(c)
            {
                nightsky_win::wallpaper::set_background(c);
            }
            let ok = if !files.is_empty() {
                job.monitors.iter().zip(&files).all(|(m, f)| nightsky_win::wallpaper::set_on(m, f).is_ok())
            } else if job.monitors.is_empty() {
                nightsky_win::wallpaper::set(&job.path)
            } else {
                job.monitors.iter().all(|m| nightsky_win::wallpaper::set_on(m, &job.path).is_ok())
            };
            // What Windows shows each monitor, once it has.
            let shows: Vec<(Option<&str>, &str)> = if files.is_empty() {
                if job.monitors.is_empty() { vec![(None, job.path.as_str())] } else { job.monitors.iter().map(|m| (Some(m.as_str()), job.path.as_str())).collect() }
            } else {
                job.monitors.iter().zip(&files).map(|(m, f)| (Some(m.as_str()), f.as_str())).collect()
            };
            if back.send(Heard::Set { id: job.id, ok }).is_err() {
                break;
            }
            wake();
            if !ok {
                continue;
            }
            let start = Instant::now();
            let (mut named, mut transcoded) = (false, false);
            while start.elapsed() < WATCH && !(named && transcoded) {
                if let Ok(newer) = rx.try_recv() {
                    next = Some(newer);
                    break;
                }
                if !named {
                    let shown = shows.iter().all(|(m, p)| match m {
                        Some(m) => nightsky_win::wallpaper::current_on(m).is_some_and(|c| same(&c, p)),
                        None => nightsky_win::wallpaper::current().is_some_and(|c| same(&c, p)),
                    });
                    if shown {
                        named = true;
                        let _ = back.send(Heard::Named { id: job.id });
                        wake();
                    }
                }
                if !transcoded && nightsky_win::wallpaper::transcoded().changed_since(&before) {
                    transcoded = true;
                    let _ = back.send(Heard::Transcoded { id: job.id });
                    wake();
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            // Windows' recent pictures name the original, never a copy: last,
            // once Windows has written its own entry.
            if !files.is_empty() {
                let h = nightsky_win::wallpaper::history();
                let fixed = nightsky_win::wallpaper::history_with_originals(&h, super::bake::original);
                if fixed != h {
                    nightsky_win::wallpaper::set_history(&fixed);
                }
            }
        }
    });
    (tx, heard)
}
