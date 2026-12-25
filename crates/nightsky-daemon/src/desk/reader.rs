//! Reading what each screen's wallpaper shows, on a worker of its own
//! (`nightsky-desk-read`): the picture small, as the screen shows it, for the
//! widgets' places, colours and glass; and its subject from your own cutout,
//! for a widget behind it.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use nightsky_widgets::Rect;
use nightsky_widgets::picture::{COLS, Picture, ROWS};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

use super::{cutout, read};
use crate::island::gfx::{self, Gfx};
use crate::wall::fit::{self, Fit, Place};

/// What the worker is asked.
pub enum Task {
    Read(Job),
    /// A picture someone filled a panel with, by path.
    Fill(String),
}

/// What it found.
pub enum Found {
    Read(Done),
    Fill(Fill),
}

/// A picture to fill panels with; no pixels where it can't be read.
pub struct Fill {
    pub path: String,
    /// Premultiplied BGRA, its size, and its darkest and lightest.
    pub got: Option<(Vec<u8>, u32, u32, nightsky_widgets::tone::Own)>,
}

/// What reading a screen's picture takes.
pub struct Job {
    pub screen: String,
    /// The screen's, in pixels.
    pub size: (f32, f32),
    pub source: Source,
}

#[derive(Clone)]
pub enum Source {
    /// A picture the wall decoded for a change.
    Pixels { pixels: Arc<Vec<u8>>, width: u32, height: u32, place: Place, original: String },
    /// Whatever the screen shows now.
    Now { rect: fit::Rect, all: Vec<fit::Rect> },
}

/// A picture read for one screen.
#[derive(Clone)]
pub struct Reading {
    pub key: String,
    /// What the widgets take their places and colours from.
    pub picture: Arc<Picture>,
    /// Your own cutout says where its subject is.
    pub scenery: bool,
    /// The picture holds still: not a Wallpaper Engine item, not a video.
    pub still: bool,
    /// Small, as the screen shows it: BGRA, `cw` × `ch`.
    pub canvas: Vec<u8>,
    pub cw: u32,
    pub ch: u32,
    pub ms: u64,
    /// The subject's own pixels, from its cutout, for a widget behind it:
    /// only for a picture that holds still.
    pub subject: Option<Arc<Subject>>,
}

/// A picture's subject: its pixels at the cutout's size, the rest clear
/// (premultiplied BGRA), and where the picture lands on the screen.
pub struct Subject {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub place: Place,
}

pub struct Done {
    pub screen: String,
    pub reading: Option<Arc<Reading>>,
    /// Why there's none.
    pub why: Option<String>,
}

/// The reading worker: decodes and reads pictures, the last few kept.
pub fn reader(wake_desk: impl Fn() + Send + 'static) -> (Sender<Task>, Receiver<Found>) {
    let (jobs, inbox) = channel::<Task>();
    let (done, results) = channel();
    let _ = std::thread::Builder::new().name("nightsky-desk-read".into()).spawn(move || {
        // SAFETY: COM for the shell's wallpaper object and WIC on this thread.
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let mut kept: Vec<(String, Arc<Reading>)> = Vec::new();
        while let Ok(first) = inbox.recv() {
            // Only the latest reading of a screen matters.
            let mut tasks: Vec<Task> = Vec::new();
            for next in std::iter::once(first).chain(inbox.try_iter()) {
                if let Task::Read(n) = &next {
                    tasks.retain(|t| !matches!(t, Task::Read(j) if j.screen == n.screen));
                }
                tasks.push(next);
            }
            for t in tasks {
                let found = match t {
                    Task::Read(job) => Found::Read(read_one(job, &mut kept)),
                    Task::Fill(path) => Found::Fill(Fill { got: fill(&path), path }),
                };
                let _ = done.send(found);
                wake_desk();
            }
        }
    });
    (jobs, results)
}

/// A panel's picture is read at most this long on the long side.
const FILL_LONG: u32 = 1600;

fn fill(path: &str) -> Option<(Vec<u8>, u32, u32, nightsky_widgets::tone::Own)> {
    let d = nightsky_win::picture::decode(path, |w, h| {
        let k = f64::from(FILL_LONG) / f64::from(w.max(h).max(1));
        if k < 1.0 { ((f64::from(w) * k).round().max(1.0) as u32, (f64::from(h) * k).round().max(1.0) as u32) } else { (w, h) }
    })
    .ok()?;
    let own = Picture::from_pixels(path, &d.pixels, d.width, d.height).range();
    Some((d.pixels, d.width, d.height, own))
}

/// How many readings the worker keeps (a rotation coming back is instant).
const KEPT: usize = 8;

fn read_one(job: Job, kept: &mut Vec<(String, Arc<Reading>)>) -> Done {
    let started = Instant::now();
    let (cw, ch) = read::canvas_size(job.size.0, job.size.1);
    let fill = nightsky_win::wallpaper::background().unwrap_or(0);
    let screen = job.screen.clone();
    let fail = |why: String| Done { screen: screen.clone(), reading: None, why: Some(why) };
    let cached = |kept: &Vec<(String, Arc<Reading>)>, key: &str, place: &Place| {
        let cache = cache_of(key, job.size, place);
        kept.iter().find(|(k, _)| *k == cache).map(|(_, r)| r.clone())
    };
    let (key, place, original, got) = match job.source {
        Source::Pixels { pixels, width, height, place, original } => {
            let key = cutout::key_of(&original).unwrap_or_else(|| format!("unnamed:{original}"));
            let got = match cached(kept, &key, &place) {
                Some(r) => Got::Kept(r),
                None => Got::Canvas(read::canvas(&pixels, width, height, &place, job.size, (cw, ch), fill)),
            };
            (key, place, original, got)
        }
        Source::Now { rect, all } => {
            let Some((file, original, fit)) = what_shows(&job.screen) else { return fail("nothing readable shows".into()) };
            let Some(key) = cutout::key_of(&original) else { return fail("the picture can't be read".into()) };
            let Ok(facts) = nightsky_win::picture::facts(&file) else { return fail("the picture can't be read".into()) };
            let place = fit::place(fit, (facts.width, facts.height), rect, &all);
            let got = match cached(kept, &key, &place) {
                Some(r) => Got::Kept(r),
                None => {
                    let want = read::decode_size(&place, (facts.width, facts.height), job.size, (cw, ch));
                    match nightsky_win::picture::decode(&file, |_, _| want) {
                        Ok(d) => Got::Canvas(read::canvas(&d.pixels, d.width, d.height, &place, job.size, (cw, ch), fill)),
                        Err(e) => return fail(e),
                    }
                }
            };
            (key, place, original, got)
        }
    };
    let reading = match got {
        Got::Kept(r) => r,
        Got::Canvas(canvas) => {
            let mut picture = Picture::from_pixels(&key, &canvas, cw, ch);
            // Your cutout, where you chose one, is what widgets go behind.
            let mask = cutout::mask(&key);
            if let Some(mask) = &mask {
                let cells = read::mask_cells(&mask.alpha, mask.width, mask.height, &place, job.size, COLS, ROWS);
                picture = picture.with_front(&cells, COLS, ROWS);
            }
            let still = holds_still(&original);
            picture.live = !still;
            let r = Arc::new(Reading { key: key.clone(), scenery: picture.front.is_some(), picture: Arc::new(picture), still, canvas, cw, ch, ms: started.elapsed().as_millis() as u64, subject: None });
            let cache = cache_of(&key, job.size, &place);
            kept.retain(|(k, _)| *k != cache);
            kept.push((cache, r.clone()));
            if kept.len() > KEPT {
                kept.remove(0);
            }
            r
        }
    };
    // The subject's own pixels, for a widget behind it: only for the reading
    // in use (kept ones don't hold them), from a cutout, of a picture that
    // holds still.
    let reading = match reading.scenery && reading.still {
        true => match subject_of(&key, place) {
            Some(sub) => Arc::new(Reading { subject: Some(Arc::new(sub)), ..(*reading).clone() }),
            None => reading,
        },
        false => reading,
    };
    Done { screen: job.screen, reading: Some(reading), why: None }
}

/// A reading kept, or a canvas to read.
enum Got {
    Kept(Arc<Reading>),
    Canvas(Vec<u8>),
}

/// What a reading is kept under: the picture, the screen's size, how the
/// picture lands, and when its cutout was chosen (none without one), so a
/// reading from before a cutout was chosen or forgotten isn't used.
fn cache_of(key: &str, size: (f32, f32), place: &Place) -> String {
    format!("{key}|{}x{}|{:?}|{:?}", size.0, size.1, place, cutout::stamp(key))
}

/// Whether the picture holds still (not a Wallpaper Engine item, not a
/// video): only then is a widget drawn behind its
/// subject.
pub fn holds_still(original: &str) -> bool {
    !original.starts_with("we:") && !crate::everyday::library::is_video(Path::new(original))
}

/// The subject's pixels are kept at most this long on the long side.
const SUBJECT_LONG: u32 = 1600;

/// The subject's own pixels from its cutout, no larger than the picture
/// shows on the screen.
fn subject_of(key: &str, place: Place) -> Option<Subject> {
    let long = (place.dst.w.max(place.dst.h).round() as u32).clamp(1, SUBJECT_LONG);
    let d = cutout::pixels(key, long)?;
    let mut pixels = d.pixels;
    clear_edges(&mut pixels, d.width, d.height);
    Some(Subject { pixels, width: d.width, height: d.height, place })
}

/// Clears a picture's outermost pixels, so a subject drawn with its edges
/// held (a bitmap brush clamps) never smears past the picture.
fn clear_edges(pixels: &mut [u8], w: u32, h: u32) {
    let (w, h) = (w as usize, h as usize);
    for y in 0..h {
        for x in 0..w {
            if (x == 0 || y == 0 || x + 1 == w || y + 1 == h)
                && let Some(px) = pixels.get_mut((y * w + x) * 4..(y * w + x) * 4 + 4)
            {
                px.fill(0);
            }
        }
    }
}

/// What `screen` shows now: the file to read, the picture as chosen (its
/// content key's source), and how it lands. A Wallpaper Engine item is read
/// from its still; one of Project Night Sky's exact copies is already the screen's size.
pub fn what_shows(screen: &str) -> Option<(String, String, Fit)> {
    if let Some(item) = crate::wallpaper::engine_still::playing_on(Some(screen)) {
        let id = item.strip_prefix("we:")?;
        let still = crate::wallpaper::engine_still::for_id(id).ok()?;
        return Some((still.display().to_string(), item, Fit::Fill));
    }
    let file = nightsky_win::wallpaper::current_on(screen)?;
    let original = cutout::original_of(&file);
    let fit = if crate::wall::bake::is_copy(&file) { Fit::Fill } else { nightsky_win::wallpaper::position().map_or(Fit::Fill, crate::wall::fit_of) };
    Some((file, original, fit))
}

/// A canvas softened for glass, `steps` twentieths of the way to the softest,
/// and a little stronger in colour, as looking through frosted glass is.
pub fn glass_of(g: &Gfx, canvas: &[u8], (w, h): (u32, u32), steps: u8) -> Option<ID2D1Bitmap1> {
    let strong: Vec<u8> = canvas
        .chunks_exact(4)
        .flat_map(|p| {
            let [b, gr, r] = [p[0], p[1], p[2]].map(f32::from);
            let grey = 0.0722 * b + 0.7152 * gr + 0.2126 * r;
            let c = |v: f32| (grey + (v - grey) * 1.18).round().clamp(0.0, 255.0) as u8;
            [c(b), c(gr), c(r), 255]
        })
        .collect();
    let sharp = g.bitmap(&strong, w, h)?;
    let (fw, fh) = (w as f32, h as f32);
    // Of a scene 1600 across, up to 26 of it.
    let sigma = f32::from(steps) / 20.0 * 26.0 * fw.max(fh) / 1600.0 / g.scale;
    // In the picture's own pixels, whatever the screen's scale.
    g.offscreen_at(1.0, fw, fh, |g| g.picture(&sharp, gfx::rect(0.0, 0.0, fw, fh), 1.0)).and_then(|p| if sigma > 0.05 { g.blurred(fw, fh, sigma * g.scale, |g| g.picture(&p, gfx::rect(0.0, 0.0, fw, fh), 1.0)) } else { Some(p) })
}

/// The picture `screen` shows, decoded at the size it's shown (never past
/// the screen's or its own), and where it lands: the editor's backdrop.
pub fn backdrop_of(screen: &str, rect: (i32, i32, i32, i32), all: &[(i32, i32, i32, i32)]) -> Option<(Arc<Vec<u8>>, u32, u32, Rect)> {
    let (file, _, fit) = what_shows(screen)?;
    let facts = nightsky_win::picture::facts(&file).ok()?;
    let r = |s: &(i32, i32, i32, i32)| fit::Rect::new(f64::from(s.0), f64::from(s.1), f64::from(s.2), f64::from(s.3));
    let all: Vec<fit::Rect> = all.iter().map(r).collect();
    let place = fit::place(fit, (facts.width, facts.height), r(&rect), &all);
    let (w, h) = ((place.dst.w.min(f64::from(rect.2) * 1.5)) as u32, (place.dst.h.min(f64::from(rect.3) * 1.5)) as u32);
    let d = nightsky_win::picture::decode(&file, |_, _| (w.max(1), h.max(1))).ok()?;
    let at = Rect::new(place.dst.x as f32, place.dst.y as f32, place.dst.w as f32, place.dst.h as f32);
    Some((Arc::new(d.pixels), d.width, d.height, at))
}
