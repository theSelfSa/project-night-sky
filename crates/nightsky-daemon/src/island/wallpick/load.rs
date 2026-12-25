//! The picker's pictures, loaded on threads of their own: Windows' cached
//! thumbnails, small for every card (with each one's key colour, for the
//! colour filters) and large for those drawn big, the focus first.
//!
//! The key colours of the whole library are kept in a file, so `#red` finds
//! pictures no card has shown yet: those not in it are worked out from small
//! thumbnails when nothing else waits.
//!
//! A video stands as its first frame; the focused one plays on its card, as
//! skwd-wall's does: a quarter second after the focus lands, at most 30
//! frames a second, looped (at 1280 pixels across, where skwd-wall's is 640:
//! the card is drawn near that size). A Wallpaper Engine item shows its
//! full-size still, and a video one plays its video; their own previews are
//! small, so they never play on a card. A Lively one's does (up to 120
//! frames, each as long as the file says, never under 33 ms).

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use super::super::{Art, Island, Show};
use super::WallShow;
use super::engine::atlas::{NEAR_H, NEAR_W, fit};

/// The small thumbnails' longest side, in pixels.
pub const THUMB_PX: u32 = 384;
/// The side of the thumbnail a key colour is worked out from.
const COLOUR_PX: u32 = 64;
/// Colours worked out between saves of the file.
const SAVE_EVERY: usize = 64;
/// A playing card's frames: at most 30 a second, at most this across.
const MOVING_EVERY: Duration = Duration::from_millis(33);
const MOVING_PX: u32 = 1280;
/// Threads reading the large ones: an open wants a dozen at once.
const SHARP_THREADS: usize = 3;
/// How long the focus rests on a card before it plays (skwd-wall's preview delay).
const MOVING_AFTER: Duration = Duration::from_millis(250);
/// The most frames of an animated preview played.
const ANIMATION_FRAMES: u32 = 120;

pub enum Load {
    Thumb(String),
    /// The same picture at the near tier's size.
    Sharp(String),
    /// The thumbnails still waiting are no longer wanted.
    Clear,
    SaveFavourites(Vec<String>),
    /// The pictures (and when each was written) whose key colours are wanted.
    Colours(Vec<(String, u64)>),
    /// Play this video or animated preview on the card shown by `card` (none: stop).
    Moving(Option<(String, String)>),
}

/// What plays on a card: a video, read as it plays, or an animation's
/// frames, read once.
enum Plays {
    Video {
        reader: nightsky_win::video::Reader,
        /// When the last frame shown shows in the video (100 ns units).
        last_at: Option<i64>,
    },
    Frames {
        frames: Vec<(Arc<Art>, Duration)>,
        at: usize,
    },
}

/// A video or an animated preview playing on a card.
struct Moving {
    video: String,
    card: String,
    plays: Option<Plays>,
    next: Instant,
}

/// Whether a card's file plays as an animation (Lively's previews).
pub fn animated(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"))
}

impl Moving {
    /// Asked for: it begins once the focus has rested on it (`MOVING_AFTER`),
    /// opened only then, so skimming past cards opens nothing.
    fn asked(video: String, card: String) -> Moving {
        Moving { video, card, plays: None, next: Instant::now() + MOVING_AFTER }
    }

    fn open(&mut self) -> bool {
        let path = Path::new(&self.video);
        self.plays = if animated(&self.video) {
            nightsky_win::wall_io::animation(path, MOVING_PX, ANIMATION_FRAMES)
                .filter(|f| f.len() > 1)
                .map(|f| Plays::Frames { frames: f.into_iter().map(|a| (Arc::new(Art { pixels: a.pixels, width: a.width, height: a.height }), Duration::from_millis(u64::from(a.delay_ms)))).collect(), at: 0 })
        } else {
            nightsky_win::video::Reader::open(path, MOVING_PX).ok().map(|reader| Plays::Video { reader, last_at: None })
        };
        self.plays.is_some()
    }

    /// The next frame to show and how long until the one after.
    /// A video's: one for each 33 ms of it, the ones between skipped
    /// (decoded, not shown), paced by the video's own time, so a video slow
    /// to decode plays slower rather than falling behind; round again at
    /// its end. None: it can't play.
    fn frame(&mut self) -> Option<(Arc<Art>, Duration)> {
        match self.plays.as_mut()? {
            Plays::Frames { frames, at } => {
                let f = frames.get(*at % frames.len().max(1))?.clone();
                *at = (*at + 1) % frames.len().max(1);
                Some(f)
            }
            Plays::Video { reader, last_at } => {
                let step = MOVING_EVERY.as_nanos() as i64 / 100;
                // A little early still counts: frames at 30 a second land 33.3 ms apart.
                let from = last_at.map_or(i64::MIN, |l| l + step - step / 8);
                match reader.frame_from(from).ok().flatten() {
                    Some(f) => {
                        *last_at = Some(f.at);
                        Some((art_of(f), MOVING_EVERY))
                    }
                    None => {
                        // The end: back to the start.
                        *reader = nightsky_win::video::Reader::open(Path::new(&self.video), MOVING_PX).ok()?;
                        *last_at = None;
                        let f = reader.frame_from(i64::MIN).ok()??;
                        *last_at = Some(f.at);
                        Some((art_of(f), MOVING_EVERY))
                    }
                }
            }
        }
    }
}

fn art_of(f: nightsky_win::video::Frame) -> Arc<Art> {
    Arc::new(Art { pixels: f.pixels, width: f.width, height: f.height })
}

/// A card's picture: Windows' thumbnail, or a video's first frame. A
/// Wallpaper Engine item's still is made first when it isn't there yet.
pub(super) fn thumb_of(path: &str, px: u32) -> Option<(Vec<u8>, u32, u32)> {
    if let Some(id) = crate::wallpaper::engine_still::id_of(path)
        && !Path::new(path).is_file()
    {
        let _ = crate::wallpaper::engine_still::for_id(&id);
    }
    nightsky_win::thumbs::load(path, px).or_else(|| {
        crate::everyday::library::is_video(Path::new(path)).then(|| nightsky_win::video::first_frame(Path::new(path), px).ok()).flatten().map(|f| (f.pixels, f.width, f.height))
    })
}

/// The library's key colours: a picture's path, when it was written, and its colour.
pub type Colours = HashMap<String, (u64, u32)>;

pub fn colours_file() -> std::path::PathBuf {
    crate::wall::bake::dir().join("colours.json")
}

pub fn read_colours() -> Colours {
    std::fs::read_to_string(colours_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_colours(c: &Colours) {
    let _ = std::fs::create_dir_all(crate::wall::bake::dir());
    if let Ok(text) = serde_json::to_string(c) {
        let _ = std::fs::write(colours_file(), text);
    }
}

/// Pictures with their colours, and pictures with when each was written.
pub type Known = Vec<(String, u32)>;
pub type Wanted = Vec<(String, u64)>;

/// Of the pictures asked for, those the file already knows (as they are now),
/// and those still to work out.
pub fn known_colours(known: &Colours, asked: &[(String, u64)]) -> (Known, Wanted) {
    let (mut have, mut want) = (Vec::new(), Vec::new());
    for (path, written) in asked {
        match known.get(&path.to_lowercase()) {
            Some(&(w, c)) if w == *written => have.push((path.clone(), c)),
            _ => want.push((path.clone(), *written)),
        }
    }
    (have, want)
}

/// The average colour of premultiplied BGRA pixels, as 0xRRGGBB.
pub fn key_colour(pixels: &[u8]) -> Option<u32> {
    let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
    // Every 7th pixel is plenty for an average.
    for px in pixels.chunks_exact(4).step_by(7) {
        if px[3] < 128 {
            continue;
        }
        b += u64::from(px[0]);
        g += u64::from(px[1]);
        r += u64::from(px[2]);
        n += 1;
    }
    (n > 0).then(|| (((r / n) as u32) << 16) | (((g / n) as u32) << 8) | (b / n) as u32)
}

pub fn favourites_file() -> std::path::PathBuf {
    crate::wall::bake::dir().join("favourites.json")
}

pub fn read_favourites() -> Vec<String> {
    std::fs::read_to_string(favourites_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// The pictures wanted large, the first asked for read first.
#[derive(Default)]
struct Large {
    /// The line, and whether the threads are to go.
    asked: Mutex<(VecDeque<String>, bool)>,
    came: Condvar,
}

/// The threads that load; they go with it.
pub struct Loader {
    tx: Sender<Load>,
    large: Arc<Large>,
}

impl Loader {
    pub fn send(&self, load: Load) {
        if let Ok(mut asked) = self.large.asked.lock() {
            match &load {
                Load::Sharp(p) => {
                    if !asked.0.contains(p) {
                        asked.0.push_back(p.clone());
                        self.large.came.notify_one();
                    }
                    return;
                }
                Load::Clear => asked.0.clear(),
                _ => {}
            }
        }
        let _ = self.tx.send(load);
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        if let Ok(mut asked) = self.large.asked.lock() {
            asked.1 = true;
        }
        self.large.came.notify_all();
    }
}

/// A picture at the near tier's size, and its own size.
pub(super) fn sharp_of(path: &str) -> Option<(Art, (u32, u32))> {
    let (pixels, w, h) = thumb_of(path, NEAR_W)?;
    Some((Art { pixels: fit(&pixels, w, h, NEAR_W, NEAR_H), width: NEAR_W, height: NEAR_H }, (w, h)))
}

fn read_large(large: &Large, island: &Island) {
    // SAFETY: COM for this thread, which only loads pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    loop {
        let path = {
            let Ok(mut asked) = large.asked.lock() else { return };
            loop {
                if asked.1 {
                    return;
                }
                if let Some(p) = asked.0.pop_front() {
                    break p;
                }
                asked = match large.came.wait(asked) {
                    Ok(a) => a,
                    Err(_) => return,
                };
            }
        };
        let (art, own) = sharp_of(&path).map_or((None, (0, 0)), |(a, own)| (Some(Arc::new(a)), own));
        island.show(Show::WallPick(WallShow::Sharp { path, art, own }));
    }
}

pub fn start(island: Island) -> Loader {
    let large = Arc::new(Large::default());
    for _ in 0..SHARP_THREADS {
        let (large, island) = (large.clone(), island.clone());
        let _ = std::thread::Builder::new().name("nightsky-wallpick-large".into()).spawn(move || read_large(&large, &island));
    }
    let (tx, rx) = channel::<Load>();
    let _ = std::thread::Builder::new().name("nightsky-wallpick".into()).spawn(move || {
        // SAFETY: COM for this thread, which only loads pictures.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let mut thumbs: VecDeque<String> = VecDeque::new();
        let mut known: Colours = read_colours();
        let mut backlog: VecDeque<(String, u64)> = VecDeque::new();
        let mut unsaved = 0usize;
        let mut moving: Option<Moving> = None;
        let stop = |m: Option<Moving>| {
            if let Some(m) = m.filter(|m| m.plays.is_some()) {
                island.show(Show::WallPick(WallShow::Playing { path: m.card, art: None }));
            }
        };
        let take = |load: Load, thumbs: &mut VecDeque<String>, backlog: &mut VecDeque<(String, u64)>, known: &Colours, moving: &mut Option<Moving>| match load {
            Load::Moving(want) => {
                if moving.as_ref().map(|m| (&m.video, &m.card)) != want.as_ref().map(|(v, c)| (v, c)) {
                    stop(moving.take());
                    *moving = want.map(|(v, c)| Moving::asked(v, c));
                }
            }
            Load::Thumb(p) => {
                if !thumbs.contains(&p) {
                    thumbs.push_back(p);
                }
            }
            // `Loader::send` hands these to their own threads.
            Load::Sharp(_) => {}
            Load::Clear => {
                thumbs.clear();
                backlog.clear();
                stop(moving.take());
            }
            Load::Colours(asked) => {
                let (have, want) = known_colours(known, &asked);
                if !have.is_empty() {
                    island.show(Show::WallPick(WallShow::Colours(have)));
                }
                backlog.clear();
                backlog.extend(want);
            }
            Load::SaveFavourites(list) => {
                let file = favourites_file();
                let _ = std::fs::create_dir_all(crate::wall::bake::dir());
                if let Ok(text) = serde_json::to_string_pretty(&list) {
                    let _ = std::fs::write(file, text);
                }
            }
        };
        loop {
            let moving_due = moving.as_ref().is_some_and(|m| m.next <= Instant::now());
            if thumbs.is_empty() && backlog.is_empty() && !moving_due {
                if unsaved > 0 {
                    save_colours(&known);
                    unsaved = 0;
                }
                let got = match moving.as_ref() {
                    Some(m) => rx.recv_timeout(m.next.saturating_duration_since(Instant::now())),
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match got {
                    Ok(load) => take(load, &mut thumbs, &mut backlog, &known, &mut moving),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            while let Ok(load) = rx.try_recv() {
                take(load, &mut thumbs, &mut backlog, &known, &mut moving);
            }
            if let Some(m) = moving.as_mut().filter(|m| m.next <= Instant::now()) {
                let can = m.plays.is_some() || m.open();
                match can.then(|| m.frame()).flatten() {
                    Some((art, after)) => {
                        island.show(Show::WallPick(WallShow::Playing { path: m.card.clone(), art: Some(art) }));
                        // Each due a step after the last was due (decoding takes
                        // some of the wait), never sooner than now.
                        m.next = (m.next + after).max(Instant::now());
                    }
                    None => stop(moving.take()),
                }
            } else if let Some(path) = thumbs.pop_front() {
                let art = thumb_of(&path, THUMB_PX).map(|(pixels, width, height)| Arc::new(Art { pixels, width, height }));
                let colour = art.as_ref().and_then(|a| key_colour(&a.pixels));
                island.show(Show::WallPick(WallShow::Thumb { path, art, colour }));
            } else if let Some((path, written)) = backlog.pop_front() {
                if let Some(c) = thumb_of(&path, COLOUR_PX).and_then(|(pixels, _, _)| key_colour(&pixels)) {
                    known.insert(path.to_lowercase(), (written, c));
                    unsaved += 1;
                    if unsaved >= SAVE_EVERY {
                        save_colours(&known);
                        unsaved = 0;
                    }
                    island.show(Show::WallPick(WallShow::Colours(vec![(path, c)])));
                }
            }
        }
    });
    Loader { tx, large }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_colour_is_the_average() {
        let mut px = Vec::new();
        for _ in 0..70 {
            px.extend_from_slice(&[0x20, 0x40, 0x80, 0xFF]);
        }
        assert_eq!(key_colour(&px), Some(0x804020));
        assert_eq!(key_colour(&[0, 0, 0, 0]), None, "nothing opaque");
    }

    #[test]
    fn the_colour_file_answers_only_for_pictures_unchanged() {
        let mut known = Colours::new();
        known.insert("d:\\pictures\\sea.jpg".into(), (100, 0x2050C0));
        known.insert("d:\\pictures\\old.jpg".into(), (5, 0x101010));
        let asked = vec![("D:\\Pictures\\Sea.jpg".to_string(), 100), ("D:\\Pictures\\Old.jpg".to_string(), 6), ("D:\\Pictures\\New.jpg".to_string(), 1)];
        let (have, want) = known_colours(&known, &asked);
        assert_eq!(have, vec![("D:\\Pictures\\Sea.jpg".to_string(), 0x2050C0)]);
        assert_eq!(want.iter().map(|w| w.0.as_str()).collect::<Vec<_>>(), vec!["D:\\Pictures\\Old.jpg", "D:\\Pictures\\New.jpg"], "rewritten or new: worked out again");
    }

    /// A focused video plays on its card a quarter second after it's asked,
    /// at up to 30 frames a second, round again at its end, and the card
    /// is told when it stops.
    #[test]
    fn a_moving_card_plays_its_video_and_says_when_it_stops() {
        let dir = std::env::temp_dir().join(format!("nightsky-moving-card-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mp4");
        nightsky_win::video::write_test_clip(&clip, 640, 400, 30, 30).unwrap();
        let (tx, rx) = channel();
        let island = Island { tx, hwnd: Arc::default(), enabled: Arc::new(std::sync::atomic::AtomicBool::new(true)), media: Arc::default(), dock: Arc::default(), start: Arc::default(), wall: Arc::default(), menu: Arc::default(), board: Arc::default(), lasting: Arc::default(), overview: Arc::default() };
        let load = start(island);
        let card = "card-key".to_string();
        load.send(Load::Moving(Some((clip.display().to_string(), card.clone()))));
        let t0 = Instant::now();
        let mut frames = Vec::new();
        let mut first_at = None;
        while t0.elapsed() < Duration::from_millis(1750) {
            if let Ok(Show::WallPick(WallShow::Playing { path, art: Some(art) })) = rx.recv_timeout(Duration::from_millis(100)) {
                assert_eq!(path, card);
                first_at.get_or_insert(t0.elapsed());
                frames.push(art);
            }
        }
        assert!(first_at.is_some_and(|t| t >= Duration::from_millis(200)), "not before the focus rested: {first_at:?}");
        // Up to 30 a second for 1.5 s (a 1 s clip, so round again), give or take the start.
        assert!((20..=48).contains(&frames.len()), "{} frames", frames.len());
        assert!(frames.iter().all(|f| f.width.max(f.height) <= MOVING_PX), "preview size");
        // It moves (round again, the last may be the first once more).
        assert!(frames.iter().any(|f| f.pixels != frames[0].pixels), "it moves");
        load.send(Load::Moving(None));
        // Frames sent before the stop came in may still wait: the last word counts.
        let mut last = None;
        while let Ok(m) = rx.recv_timeout(Duration::from_millis(600)) {
            if let Show::WallPick(WallShow::Playing { art, .. }) = m {
                last = Some(art.is_none());
            }
        }
        assert_eq!(last, Some(true), "told it stopped");
        drop(load);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
