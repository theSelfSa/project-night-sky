//! A window's picture moving while the window itself waits hidden, then
//! the window shown again exactly under it: a maximize, an un-maximize or a
//! snap morphing to the new place, a window opening, one arriving in front,
//! and one coming out of its dock icon as its app starts.
//!
//! The picture is the window's own, taken before it changed, when Project Night Sky
//! saw the change coming; it's drawn by the graphics card, stretched to
//! where the move has got. Over it the window's live DWM thumbnail (a
//! cloaked window goes on painting, so it already shows the new place)
//! fades in over the last third. With no picture taken in time, the live
//! thumbnail moves alone. A UWP app's frame paints nothing while hidden:
//! its picture moves alone.

use std::time::Instant;

use nightsky_win::window_motion::{self as wm, Rect};
use windows::Win32::Foundation::RECT;

use super::super::mass::Move;
use super::flight::{CORNER, SHADOW, clipped, grown, shadows_on, union};
use super::genie;
use super::gpu::{Draw, Frame, Gpu, Overlay, Picture, Shade, edges_of};

/// What moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// From the old place to the new one (read again every frame, as the
    /// window gets there in its own time, or follows the pointer).
    Morph,
    /// Rising in place as it opens: from 94% and clear.
    Rise,
    /// Arriving in front: from 96% and clear.
    Arrive,
    /// Out of its dock icon, as its app starts.
    Out,
}

/// Where the picture is `p` of the way along (the move's own curve), from
/// `from` to `to`, as left, top, right, bottom.
pub fn place(kind: Kind, from: Rect, to: Rect, p: f32) -> [f32; 4] {
    let lerp = |a: i32, b: i32| a as f32 + (b - a) as f32 * p;
    match kind {
        Kind::Morph | Kind::Out => [lerp(from.left, to.left), lerp(from.top, to.top), lerp(from.right, to.right), lerp(from.bottom, to.bottom)],
        Kind::Rise | Kind::Arrive => {
            let least = if kind == Kind::Rise { RISE_FROM } else { ARRIVE_FROM };
            let s = least + (1.0 - least) * p;
            let (cx, cy) = ((to.left + to.right) as f32 / 2.0, (to.top + to.bottom) as f32 / 2.0);
            let (hw, hh) = (to.width() as f32 / 2.0 * s, to.height() as f32 / 2.0 * s);
            [cx - hw, cy - hh, cx + hw, cy + hh]
        }
    }
}

/// An opening window starts at this share of its size.
pub const RISE_FROM: f32 = 0.94;
/// A window arriving in front starts at this share of its size.
pub const ARRIVE_FROM: f32 = 0.96;

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// How much of the picture taken before, and of the live window, shows at
/// `time` (0 to 1 of the move's time) and `p` along: the picture whole
/// while the window cross-fades in over the last third; with no picture,
/// the live window alone; with no live window (a UWP frame), the picture
/// alone. A window opening or arriving fades up as it grows.
pub fn shows(kind: Kind, time: f32, p: f32, picture: bool, live: bool) -> (f32, f32) {
    match kind {
        Kind::Morph => match (picture, live) {
            (true, true) => (1.0, smooth((time - 2.0 / 3.0) * 3.0)),
            (true, false) => (1.0, 0.0),
            (false, _) => (0.0, 1.0),
        },
        Kind::Rise | Kind::Arrive => {
            let a = p.clamp(0.0, 1.0);
            if live { (0.0, a) } else { (a, 0.0) }
        }
        Kind::Out => {
            let a = smooth(time / 0.15);
            if live { (0.0, a) } else { (a, 0.0) }
        }
    }
}

pub struct Shift {
    pub hwnd: isize,
    pub kind: Kind,
    pub from: Rect,
    pub to: Rect,
    pub mv: Move,
    pub born: Instant,
    pub overlay: Overlay,
    picture: Option<Picture>,
    /// The picture was of a maximized window (square corners).
    picture_square: bool,
    /// The window's live thumbnail is on the overlay and shows it.
    live: bool,
    scale: f32,
    shadow: Option<(f32, f32, f32)>,
    pub landed: Option<Instant>,
    pub frames: u32,
    pub worst_ms: f32,
    /// Which frame was the longest (0: the first).
    pub worst_at: u32,
    /// The longest frame's drawing, putting up and thumbnail placing, ms.
    pub worst_parts: [f32; 3],
    /// The longest any frame took of its own work: its time less its waits
    /// on DWM (putting up, placing the thumbnail), which stop while DWM
    /// itself pauses as a window changes size or state.
    pub worst_own_ms: f32,
    /// Each frame: when (ms from the first), its whole time, and its parts.
    #[cfg(test)]
    pub trace: Vec<[f32; 7]>,
    /// How long its overlay took to make, its first frame to draw, and the
    /// overlay to show, in ms.
    pub stages: [f32; 3],
    /// Where the last frame put the picture, on screen.
    pub last: [f32; 4],
}

/// The room a shift needs on screen: both places and the shadow round
/// them, kept to `screens` (the screens of both).
pub fn room(from: Rect, to: Rect, scale: f32, shadow: bool, screens: Rect) -> Rect {
    let mut room = grown(union(from, to), (2, 2, 2, 2));
    if shadow {
        let reach = (SHADOW.0 * scale * 3.0).ceil() as i32;
        room = grown(room, (reach, reach, reach, reach + (SHADOW.2 * scale).ceil() as i32));
    }
    clipped(room, screens)
}

impl Shift {
    /// A shift of `hwnd` from `from` to `to` on a new overlay over `area`
    /// (screen pixels), taking `mv`. `picture`: the window's, taken before.
    /// `live`: its thumbnail shows it while it's hidden.
    #[allow(clippy::too_many_arguments)]
    pub fn new(gpu: &Gpu, hwnd: isize, kind: Kind, from: Rect, to: Rect, area: Rect, mv: Move, picture: Option<Picture>, picture_square: bool, live: bool) -> Option<Self> {
        if area.is_empty() {
            return None;
        }
        let made = Instant::now();
        let overlay = gpu.overlay((area.left, area.top, area.width(), area.height())).ok()?;
        let scale = wm::scale_of(hwnd);
        let shadow = shadows_on().then_some((SHADOW.0 * scale, SHADOW.1, SHADOW.2 * scale));
        let mut shift = Self { hwnd, kind, from, to, mv, born: Instant::now(), overlay, picture, picture_square, live: false, scale, shadow, landed: None, frames: 0, worst_ms: 0.0, worst_at: 0, #[cfg(test)]
            trace: Vec::new(),
            worst_parts: [0.0; 3], worst_own_ms: 0.0, stages: [0.0; 3], last: [0.0; 4] };
        if live {
            shift.live = shift.overlay.thumbnail(hwnd);
        }
        if !shift.live && shift.picture.is_none() {
            return None;
        }
        shift.stages[0] = made.elapsed().as_secs_f32() * 1000.0;
        Some(shift)
    }

    /// Starts it now: its first frame, shown at once.
    pub fn start(&mut self, gpu: &Gpu) {
        self.born = Instant::now();
        self.draw(gpu, self.born);
        self.stages[1] = self.born.elapsed().as_secs_f32() * 1000.0;
        let shown = Instant::now();
        self.overlay.show();
        self.stages[2] = shown.elapsed().as_secs_f32() * 1000.0;
    }

    /// How far it is through its time, 0 to 1.
    pub fn time(&self, now: Instant) -> f32 {
        if self.mv.ms <= 0.0 { 1.0 } else { (now.saturating_duration_since(self.born).as_secs_f32() * 1000.0 / self.mv.ms).min(1.0) }
    }

    /// Draws the frame for `now`; false once its last frame is up.
    pub fn draw(&mut self, gpu: &Gpu, now: Instant) -> bool {
        let started = Instant::now();
        self.overlay.took.set([0.0; 3]);
        // Asking DWM where the window is waits on it too.
        let mut asking = 0.0;
        if self.kind == Kind::Morph || self.kind == Kind::Out {
            // The window gets to its new place in its own time.
            let t = Instant::now();
            if let Some(seen) = wm::visible(self.hwnd) {
                self.to = seen;
            }
            asking += t.elapsed().as_secs_f32() * 1000.0;
        }
        let ms = now.saturating_duration_since(self.born).as_secs_f32() * 1000.0;
        let time = self.time(now);
        let p = self.mv.at(ms);
        let at = place(self.kind, self.from, self.to, p);
        self.last = at;
        let (ox, oy) = (self.overlay.at.0 as f32, self.overlay.at.1 as f32);
        let local = [at[0] - ox, at[1] - oy, at[2] - ox, at[3] - oy];
        let (picture_shows, live_shows) = shows(self.kind, time, p, self.picture.is_some(), self.live);
        let shade = self.shadow.map(|(blur, dark, down)| {
            let level = match self.kind {
                Kind::Morph => 1.0,
                _ => picture_shows.max(live_shows),
            };
            Shade { blur, dark: dark * level, down, edges: edges_of(local) }
        });
        match &self.picture {
            Some(picture) if picture_shows > 0.0 => {
                let rows = genie::rows(local, local, 0.0, true);
                let frame = self.frame(picture, picture_shows);
                self.overlay.draw(gpu, picture, &frame, Draw::Rows(&rows), shade.as_ref());
            }
            _ => {
                if let Some(shade) = &shade {
                    self.overlay.draw_shadow(gpu, shade);
                }
            }
        }
        if self.live {
            let rect = RECT { left: local[0].round() as i32, top: local[1].round() as i32, right: local[2].round() as i32, bottom: local[3].round() as i32 };
            let t = Instant::now();
            let part = part_now(self.hwnd);
            asking += t.elapsed().as_secs_f32() * 1000.0;
            self.overlay.place_thumbnail((live_shows > 0.0).then_some((rect, part, live_shows)));
        }
        let took = started.elapsed().as_secs_f32() * 1000.0;
        #[cfg(test)]
        {
            let p = self.overlay.took.get();
            let at = started.saturating_duration_since(*EPOCH.get_or_init(Instant::now)).as_secs_f32() * 1000.0;
            self.trace.push([ms, took, p[0], p[1], p[2], at, 0.0]);
        }
        let parts = self.overlay.took.get();
        self.worst_own_ms = self.worst_own_ms.max(took - parts[1] - parts[2] - asking);
        if took > self.worst_ms {
            self.worst_ms = took;
            self.worst_at = self.frames;
            self.worst_parts = parts;
        }
        self.frames += 1;
        let going = time < 1.0;
        if !going && self.landed.is_none() {
            self.landed = Some(now);
        }
        going
    }

    fn frame(&self, picture: &Picture, opacity: f32) -> Frame {
        let (pw, ph) = (picture.size.0 as f32, picture.size.1 as f32);
        let k = pw / (self.from.width().max(1) as f32);
        let size = self.overlay.size();
        Frame {
            target: [size.0 as f32, size.1 as f32],
            opacity,
            picture: [pw, ph],
            corner: if self.picture_square { 0.0 } else { CORNER * self.scale * k },
            dust: 1.0,
            cols: 1,
            rows: 1,
            ..Default::default()
        }
    }
}

/// When a check began, for lining up its frames with what else it watched.
#[cfg(test)]
pub(super) static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// What you see of a window now, from its top left (its picture's part).
pub fn part_now(hwnd: isize) -> RECT {
    match (wm::visible(hwnd), wm::outer(hwnd)) {
        (Some(seen), Some(outer)) => RECT { left: seen.left - outer.left, top: seen.top - outer.top, right: seen.right - outer.left, bottom: seen.bottom - outer.top },
        _ => RECT::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_morph_starts_on_the_old_place_and_ends_on_the_new() {
        let (from, to) = (Rect::new(100, 100, 900, 700), Rect::new(0, 0, 2560, 1552));
        assert_eq!(place(Kind::Morph, from, to, 0.0), [100.0, 100.0, 900.0, 700.0]);
        assert_eq!(place(Kind::Morph, from, to, 1.0), [0.0, 0.0, 2560.0, 1552.0]);
        let mid = place(Kind::Morph, from, to, 0.5);
        assert_eq!(mid, [50.0, 50.0, 1730.0, 1126.0]);
    }

    #[test]
    fn an_opening_window_rises_from_94_percent_about_its_middle() {
        let to = Rect::new(100, 100, 1100, 600);
        let first = place(Kind::Rise, to, to, 0.0);
        assert!((first[2] - first[0] - 940.0).abs() < 0.01 && (first[3] - first[1] - 470.0).abs() < 0.01, "94%: {first:?}");
        assert!(((first[0] + first[2]) / 2.0 - 600.0).abs() < 0.01 && ((first[1] + first[3]) / 2.0 - 350.0).abs() < 0.01, "about its middle");
        assert_eq!(place(Kind::Rise, to, to, 1.0), [100.0, 100.0, 1100.0, 600.0]);
        let arrive = place(Kind::Arrive, to, to, 0.0);
        assert!((arrive[2] - arrive[0] - 960.0).abs() < 0.01, "an arrival from 96%");
    }

    #[test]
    fn the_live_window_fades_in_over_the_last_third() {
        assert_eq!(shows(Kind::Morph, 0.0, 0.0, true, true), (1.0, 0.0));
        assert_eq!(shows(Kind::Morph, 0.6, 0.8, true, true), (1.0, 0.0), "not before two thirds");
        let (_, half) = shows(Kind::Morph, 5.0 / 6.0, 0.9, true, true);
        assert!((half - 0.5).abs() < 0.01, "half way through the last third: {half}");
        assert_eq!(shows(Kind::Morph, 1.0, 1.0, true, true), (1.0, 1.0), "all the window at the end");
        assert_eq!(shows(Kind::Morph, 0.2, 0.3, false, true), (0.0, 1.0), "no picture: the live window alone");
        assert_eq!(shows(Kind::Morph, 1.0, 1.0, true, false), (1.0, 0.0), "a UWP frame: its picture alone");
        assert_eq!(shows(Kind::Rise, 0.5, 0.7, false, true), (0.0, 0.7));
        assert_eq!(shows(Kind::Rise, 0.0, 0.0, false, true), (0.0, 0.0), "clear at first");
    }

    #[test]
    fn the_room_holds_both_places_on_their_screens() {
        let screens = Rect::new(0, 0, 2560, 1600);
        assert_eq!(room(Rect::new(100, 100, 900, 700), Rect::new(0, 0, 2560, 1552), 1.25, false, screens), Rect::new(0, 0, 2560, 1554));
        let r = room(Rect::new(100, 100, 900, 700), Rect::new(200, 200, 1000, 800), 1.0, true, screens);
        assert!(r.left < 100 && r.bottom > 800, "the shadow's reach: {r:?}");
    }
}
