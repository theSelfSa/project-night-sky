//! Pictures made ready before they are asked for, so a change starts with
//! its first frame at once: the next and previous candidates (after each
//! change, and the picker's focused card), decoded on a thread of their own
//! at background priority and put on the graphics card by the wall's own
//! thread when it is at rest (an upload from another thread leaves staging
//! memory the driver won't give back), with a small copy kept in memory for
//! the desk's widgets and the accent. A
//! picture asked for before it is ready is made the same way at once, on
//! the decode helper (`work.rs`).
//!
//! Decoding is quick here: a JPEG is scaled in its DCT first, then the rest
//! of the way with a Fant filter (`picture::Quality::Fast`). Only the exact copy
//! Windows is given is scaled with HighQualityCubic (`bake.rs`).

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::fit::{self, Fit, Place, Rect};
use super::gpu::{Gpu, Picture};
use super::mask::Mask;
use crate::vibe::colours::Key;

/// The longest side of the copy kept in memory.
pub const SAMPLE_PX: u32 = 640;

/// A small copy of a picture: premultiplied BGRA.
#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub pixels: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
}

/// One picture to make for one screen.
#[derive(Clone, Debug)]
pub struct Job {
    /// The file decoded (a Wallpaper Engine item's still, a video's frame).
    pub path: String,
    pub fit: Fit,
    pub rect: Rect,
    pub all: Vec<Rect>,
    pub quality: nightsky_win::picture::Quality,
}

/// One picture made for one screen.
pub struct Made {
    pub path: String,
    pub rect: Rect,
    pub fit: Fit,
    pub place: Place,
    /// On the graphics card, its subject mask given.
    pub picture: Picture,
    pub sample: Sample,
    pub facts: nightsky_win::picture::Facts,
    pub key: Option<Key>,
    /// The round of cutouts its mask came from ([`super::mask::generation`]).
    pub masks: u64,
}

/// One picture decoded for one screen, not on the card yet.
pub struct Decoded {
    pub path: String,
    pub rect: Rect,
    pub fit: Fit,
    pub place: Place,
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    mask: Option<Mask>,
    pub sample: Sample,
    pub facts: nightsky_win::picture::Facts,
    pub key: Option<Key>,
    pub masks: u64,
}

impl Decoded {
    /// Put on the card, its subject mask given.
    pub fn on(self, gpu: &Gpu) -> Result<Made, String> {
        let mut picture = gpu.picture(&self.pixels, self.width, self.height).map_err(|e| format!("The graphics card took no picture ({e})"))?;
        if let Some(m) = &self.mask {
            gpu.give_mask(&mut picture, m);
        }
        Ok(Made { path: self.path, rect: self.rect, fit: self.fit, place: self.place, picture, sample: self.sample, facts: self.facts, key: self.key, masks: self.masks })
    }
}

impl Made {
    /// Made for this picture on this screen with this fit.
    pub fn is_for(&self, path: &str, rect: Rect, fit: Fit) -> bool {
        self.rect == rect && self.fit == fit && same(&self.path, path)
    }
}

/// The files to make ready ahead, and whether that's still to be done: asked
/// for with no graphics card there, or lost with one that went.
#[derive(Default)]
pub struct Ahead {
    pub paths: Vec<String>,
    owed: bool,
}

impl Ahead {
    /// Kept for when there's a card: none is made for what may never be asked for.
    pub fn later(&mut self, paths: Vec<String>) {
        *self = Self { owed: !paths.is_empty(), paths };
    }

    /// These are being made.
    pub fn made(&mut self, paths: Vec<String>) {
        *self = Self { paths, owed: false };
    }

    /// The card went, and what was made on it.
    pub fn lost(&mut self) {
        self.owed = !self.paths.is_empty();
    }

    /// What to make now, once, if a card is there and nothing's under way.
    pub fn due(&mut self, card: bool, quiet: bool) -> Option<Vec<String>> {
        (self.owed && card && quiet).then(|| {
            self.owed = false;
            self.paths.clone()
        })
    }
}

pub fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches('\0').eq_ignore_ascii_case(b.trim_end_matches('\0'))
}

/// Whole pixels, as Windows draws them.
pub(super) fn snapped(p: Place) -> Place {
    Place { dst: Rect::new(p.dst.x.round(), p.dst.y.round(), p.dst.w.round(), p.dst.h.round()), tile: p.tile }
}

/// Makes one picture: decodes it at the size its screen shows it, keeps a
/// small copy and works out its key.
pub fn make(job: &Job) -> Result<Decoded, String> {
    let mut place = None;
    let got = nightsky_win::picture::decode_as(&job.path, job.quality, |w, h| {
        let p = fit::place(job.fit, (w, h), job.rect, &job.all);
        place = Some(p);
        p.decode_size((w, h))
    })?;
    let place = snapped(place.ok_or("Couldn't open the picture")?);
    let sample = sample_of(&got.pixels, got.width, got.height);
    let key = key(&sample);
    // Taken before the lookup, so a cutout chosen meanwhile marks it stale.
    let masks = super::mask::generation();
    let mask = super::mask::lookup(&job.path);
    Ok(Decoded { path: job.path.clone(), rect: job.rect, fit: job.fit, place, pixels: got.pixels, width: got.width, height: got.height, mask, sample, facts: got.facts, key, masks })
}

/// The small copy kept of a picture decoded at `w` × `h`.
pub fn sample_of(pixels: &[u8], w: u32, h: u32) -> Sample {
    let (sp, sw, sh) = shrink(pixels, w, h, SAMPLE_PX);
    Sample { pixels: Arc::new(sp), width: sw, height: sh }
}

/// Premultiplied BGRA shrunk by whole steps (each pixel the average of a
/// block) to at most `most` on its longer side.
pub fn shrink(pixels: &[u8], w: u32, h: u32, most: u32) -> (Vec<u8>, u32, u32) {
    let step = w.max(h).div_ceil(most.max(1)).max(1);
    if step == 1 {
        return (pixels.to_vec(), w, h);
    }
    let (ow, oh) = ((w / step).max(1), (h / step).max(1));
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    let n = step * step;
    for oy in 0..oh {
        for ox in 0..ow {
            let mut sum = [0u32; 4];
            for y in oy * step..(oy * step + step).min(h) {
                let row = ((y * w + ox * step) * 4) as usize;
                for px in pixels[row..row + (step.min(w - ox * step) * 4) as usize].chunks_exact(4) {
                    sum[0] += u32::from(px[0]);
                    sum[1] += u32::from(px[1]);
                    sum[2] += u32::from(px[2]);
                    sum[3] += u32::from(px[3]);
                }
            }
            let at = ((oy * ow + ox) * 4) as usize;
            for c in 0..4 {
                out[at + c] = (sum[c] / n) as u8;
            }
        }
    }
    (out, ow, oh)
}

/// The key, worked out as the theme does when it follows the
/// wallpaper (`vibe::colours`: the picture's centred square at 160 px).
pub fn key(sample: &Sample) -> Option<Key> {
    let (sq, w, h) = nightsky_win::image::centre_square(&sample.pixels, sample.width, sample.height);
    let (small, sw, sh) = shrink(&sq, w, h, 160);
    Key::of(&small, sw, sh)
}

/// What the helper sends back: a picture decoded, or why one wasn't.
pub type Back = Result<Decoded, (Job, String)>;

/// The helper that makes pictures ahead, at background priority: the newest
/// list asked for wins; each one made goes back as it is done.
pub fn preparer(card: Arc<AtomicBool>, wake: super::work::Wake) -> (Sender<Vec<Job>>, Receiver<Back>) {
    let (tx, rx) = channel::<Vec<Job>>();
    let (back, heard) = channel();
    let _ = std::thread::Builder::new().name("nightsky-wall-ahead".into()).spawn(move || {
        // SAFETY: COM for WIC on this thread; then this thread's priority,
        // processor and disk alike, drops to background.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            let _ = windows::Win32::System::Threading::SetThreadPriority(windows::Win32::System::Threading::GetCurrentThread(), windows::Win32::System::Threading::THREAD_MODE_BACKGROUND_BEGIN);
        }
        let mut list: Vec<Job> = Vec::new();
        loop {
            if list.is_empty() {
                match rx.recv() {
                    Ok(l) => list = l,
                    Err(_) => return,
                }
            }
            while let Ok(newer) = rx.try_recv() {
                list = newer;
            }
            let Some(job) = (!list.is_empty()).then(|| list.remove(0)) else { continue };
            // Made ahead only for transitions: none play without a card.
            if !card.load(Ordering::Acquire) {
                list.clear();
                continue;
            }
            let made = make(&job).map_err(|e| (job, e));
            if back.send(made).is_err() {
                return;
            }
            wake();
        }
    });
    (tx, heard)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-23: Next and Previous, asked for at sign-in before there was a
    /// card, were made ready only once the picker opened.
    #[test]
    fn what_was_asked_for_with_no_card_is_made_with_the_next_one() {
        let paths = || vec!["next.jpg".to_string(), "previous.jpg".to_string()];
        let mut a = Ahead::default();
        assert_eq!(a.due(true, true), None, "nothing asked for");
        a.later(paths());
        assert_eq!(a.due(false, true), None, "no card is made for it");
        assert_eq!(a.due(true, false), None, "nor in the way of a change");
        assert_eq!(a.due(true, true), Some(paths()));
        assert_eq!(a.due(true, true), None, "once");
        a.made(paths());
        assert_eq!(a.due(true, true), None);
        // The card goes, after its rest or a reset, and another comes.
        a.lost();
        assert_eq!(a.due(false, true), None);
        assert_eq!(a.due(true, true), Some(paths()));
        // Asked for something else meanwhile, and that's made as asked.
        a.lost();
        a.made(vec!["another.jpg".into()]);
        assert_eq!(a.due(true, true), None);
    }

    /// How much later a change starts when the card was let go: the card, and
    /// both pictures read and put on it. With everything ready it's none of
    /// it. Pictures of its own at 3840 x 2400, shown at 2560 x 1600.
    #[test]
    #[ignore = "makes graphics devices; prints how long it takes"]
    fn how_much_later_a_change_starts_with_no_card() {
        // SAFETY: COM for WIC on this thread.
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let dir = std::env::temp_dir().join(format!("nightsky-cold-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (3840u32, 2400u32);
        let files: Vec<String> = (0..2u32)
            .map(|n| {
                let mut px = Vec::with_capacity((w * h * 4) as usize);
                for y in 0..h {
                    for x in 0..w {
                        let grain = ((x * 7919 + y * 104_729 + n) ^ (x * y)) % 23;
                        px.extend_from_slice(&[(x / 16 + grain) as u8, (y / 10 + grain) as u8, (x / 30 + y / 30 + grain) as u8, 255]);
                    }
                }
                let file = dir.join(format!("{n}.jpg"));
                nightsky_win::picture::save_jpg(&file, &px, w, h, 0.9).unwrap();
                file.display().to_string()
            })
            .collect();
        let rect = Rect::new(0.0, 0.0, 2560.0, 1600.0);
        let ms = |t: std::time::Instant| t.elapsed().as_secs_f32() * 1000.0;
        // Window motion's device is there besides, as in Project Night Sky.
        let _motion = Gpu::new().unwrap();
        for _ in 0..4 {
            let t = std::time::Instant::now();
            let gpu = Gpu::new().unwrap();
            let _fx = super::super::effects::Skwd::new(&gpu.device).unwrap();
            let card = ms(t);
            let t = std::time::Instant::now();
            let read: Vec<Decoded> = files.iter().map(|p| make(&Job { path: p.clone(), fit: Fit::Fill, rect, all: vec![rect], quality: nightsky_win::picture::Quality::Fast }).unwrap()).collect();
            let reading = ms(t);
            let t = std::time::Instant::now();
            let _made: Vec<Made> = read.into_iter().map(|d| d.on(&gpu).unwrap()).collect();
            println!("card {card:.0} ms, two pictures read {reading:.0} ms, put on it {:.0} ms", ms(t));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shrinking_averages_whole_blocks() {
        // 4 × 2: two 2 × 2 blocks, one dark and one light.
        let mut px = Vec::new();
        for y in 0..2 {
            for x in 0..4 {
                let v = if x < 2 { 10 + y * 2 } else { 200 };
                px.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let (out, w, h) = shrink(&px, 4, 2, 2);
        assert_eq!((w, h), (2, 1));
        assert_eq!(&out[..4], &[11, 11, 11, 255]);
        assert_eq!(&out[4..8], &[200, 200, 200, 255]);
        let (same, w, h) = shrink(&px, 4, 2, 640);
        assert_eq!((w, h, same.len()), (4, 2, px.len()), "small enough already");
        let (_, w, h) = shrink(&vec![0u8; 2560 * 1600 * 4], 2560, 1600, SAMPLE_PX);
        assert_eq!((w, h), (640, 400));
    }
}
