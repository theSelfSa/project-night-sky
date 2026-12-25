//! One flight: a window's picture on an overlay of its own, from where the
//! window was to its dock icon, back, or into dust.
//!
//! It starts at once from a DWM thumbnail of the window (DWM draws it; no
//! picture has to be taken). The Genie and the Dissolve need the picture
//! itself: when it lands, ~16 ms in, the graphics card takes over on the same
//! frame the thumbnail goes. Scale is the thumbnail alone.

use std::time::Instant;

use nightsky_win::window_motion::Rect;
use windows::Win32::Foundation::RECT;

use super::super::mass::{LIGHT_CURVE, bezier};
use super::genie;
use super::gpu::{Draw, Frame, Gpu, Overlay, Picture, Shade, edges_of};

/// How a picture goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Genie,
    Scale,
    /// Swells a little, then shrinks into its icon (out of it, coming back).
    Swell,
    Dissolve,
    Fade,
    /// Breaks into shards that fall away.
    Shatter,
    /// Goes out as an old television does: to a white line, then a dot.
    Tv,
    /// One of the others, picked as each window goes ([`Effect::picked`]):
    /// never flown itself.
    Random,
}

/// What a minimize picks from at random.
pub const MINIMIZES: [Effect; 3] = [Effect::Genie, Effect::Scale, Effect::Swell];
/// What a close picks from at random.
pub const CLOSES: [Effect; 4] = [Effect::Dissolve, Effect::Fade, Effect::Shatter, Effect::Tv];

impl Effect {
    /// Itself; Random, one of `from`, a different one each time as often as not.
    pub fn picked(self, from: &[Effect]) -> Effect {
        use std::sync::atomic::{AtomicU32, Ordering};
        static TURN: AtomicU32 = AtomicU32::new(0);
        if self != Effect::Random || from.is_empty() {
            return self;
        }
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let n = (nanos ^ TURN.fetch_add(1, Ordering::Relaxed).wrapping_mul(2_654_435_761)).wrapping_mul(2_246_822_519) >> 7;
        from[n as usize % from.len()]
    }
}

/// Which way it goes: out of the window (into the icon, or away), or back in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Out,
    In,
}

/// Windows 11's window corner, in pixels at 100%.
pub(super) const CORNER: f32 = 8.0;

/// The shadow under a flying picture, in pixels at 100%: its blur, how
/// dark it is, and how far down it sits. Windows draws one under every
/// window when "Show shadows under windows" is on, so the picture carries
/// one too while it's still the window, and lets it go as it leaves (or
/// takes it on as it lands). With the setting off, windows have none, and
/// neither does the picture. UNPROVEN: how close this is to Windows' own;
/// it was never measured (the setting is off where this was made, and it
/// isn't ours to change).
pub(super) const SHADOW: (f32, f32, f32) = (10.0, 0.30, 4.0);

/// Whether windows have shadows ("Show shadows under windows").
pub(super) fn shadows_on() -> bool {
    #[cfg(test)]
    match SHADOWS.load(std::sync::atomic::Ordering::Relaxed) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    let mut on = windows::core::BOOL(0);
    // SAFETY: a plain query of the setting into a BOOL of our own.
    let asked = unsafe { windows::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(windows::Win32::UI::WindowsAndMessaging::SPI_GETDROPSHADOW, 0, Some((&mut on as *mut windows::core::BOOL).cast()), Default::default()) };
    asked.is_ok() && on.as_bool()
}

/// For checks: 0 as Windows has it, 1 never, 2 always.
#[cfg(test)]
pub static SHADOWS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub struct Flight {
    pub hwnd: isize,
    pub effect: Effect,
    pub way: Way,
    /// The window as you see it, on screen.
    pub from: Rect,
    /// Where it goes (its icon); a close's is where it was.
    pub to: Rect,
    /// What of the window's own picture is shown (from its top left).
    pub part: RECT,
    pub ms: f32,
    pub born: Instant,
    pub overlay: Overlay,
    picture: Option<Picture>,
    /// The thumbnail is on the overlay.
    thumb: bool,
    /// The last frame has been put up.
    pub landed: Option<Instant>,
    scale: f32,
    seed: u32,
    dust: f32,
    /// Its shadow (blur, dark, down, in pixels), when windows have them.
    shadow: Option<(f32, f32, f32)>,
    /// Frames drawn, and the longest one took (ms of this thread's time).
    pub frames: u32,
    pub worst_ms: f32,
    /// The longest frame's drawing, putting up and thumbnail placing, ms.
    pub worst_parts: [f32; 3],
    /// The longest any frame took of its own work, less its waits on DWM.
    pub worst_own_ms: f32,
    /// Where its last frame put the window's shape, on screen (the Genie,
    /// the Scale, the Swell).
    pub last: Option<[f32; 4]>,
}

/// The rectangle holding all the rows.
fn bounds(rows: &[genie::Row]) -> [f32; 4] {
    let xs = rows.iter().flat_map(|r| [r.left.0, r.right.0]);
    let ys = rows.iter().flat_map(|r| [r.left.1, r.right.1]);
    let (l, r) = xs.fold((f32::MAX, f32::MIN), |(l, r), x| (l.min(x), r.max(x)));
    let (t, b) = ys.fold((f32::MAX, f32::MIN), |(t, b), y| (t.min(y), b.max(y)));
    [l, t, r, b]
}

/// The smallest rectangle holding both.
pub(super) fn union(a: Rect, b: Rect) -> Rect {
    Rect::new(a.left.min(b.left), a.top.min(b.top), a.right.max(b.right), a.bottom.max(b.bottom))
}

pub(super) fn grown(r: Rect, by: (i32, i32, i32, i32)) -> Rect {
    Rect::new(r.left - by.0, r.top - by.1, r.right + by.2, r.bottom + by.3)
}

pub(super) fn clipped(r: Rect, to: Rect) -> Rect {
    Rect::new(r.left.max(to.left), r.top.max(to.top), r.right.min(to.right), r.bottom.min(to.bottom))
}

pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// A rectangle part of the way from `a` to `b`, as floats.
pub(super) fn between(a: Rect, b: Rect, t: f32) -> [f32; 4] {
    [lerp(a.left as f32, b.left as f32, t), lerp(a.top as f32, b.top as f32, t), lerp(a.right as f32, b.right as f32, t), lerp(a.bottom as f32, b.bottom as f32, t)]
}

/// A shard's size, in pixels at 100%.
const SHARD: f32 = 48.0;
/// How far a shard falls over the close, in pixels at 100%.
const FALL: f32 = 520.0;
/// How much bigger a swelling window gets on its way.
pub(super) const SWELL: f32 = 0.08;
/// How soon a swelling window is fullest, ms in.
pub(super) const SWELL_PEAK_MS: f32 = 80.0;

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A rectangle `s` times the size of `r`, about its middle.
fn about_middle(r: [f32; 4], sx: f32, sy: f32) -> [f32; 4] {
    let (cx, cy) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    let (hw, hh) = ((r[2] - r[0]) / 2.0 * sx, (r[3] - r[1]) / 2.0 * sy);
    [cx - hw, cy - hh, cx + hw, cy + hh]
}

/// Where a swelling window is `t` through (going `out` into its icon; back,
/// the same backwards): it heads for the icon at once, gathering speed, and
/// swells by [`SWELL`] on the way, fullest `peak` through (about 80 ms in),
/// easing back to its own size as it goes in.
pub(super) fn swell(from: Rect, to: Rect, t: f32, out: bool, peak: f32) -> [f32; 4] {
    let t = if out { t } else { 1.0 - t };
    let peak = peak.clamp(0.05, 0.5);
    let r = between(from, to, 0.5 * t + 0.5 * t * t);
    let s = 1.0 + SWELL * smooth(t / peak) * (1.0 - smooth((t - peak) / (1.0 - peak)));
    about_middle(r, s, s)
}

/// A television going off, `t` through, from the window at `r`: it squashes
/// to a bright line by 55%, the line shrinks to a dot by 90%, and the dot
/// fades out. Where it is, how white, and how much shows.
pub(super) fn tv_off(r: [f32; 4], t: f32, scale: f32) -> ([f32; 4], f32, f32) {
    let line = 2.0 * scale;
    let h = r[3] - r[1];
    let w = r[2] - r[0];
    let squash = smooth(t / 0.55);
    let sy = ((h - (h - line) * squash) / h.max(1.0)).max(0.0);
    let narrow = smooth((t - 0.55) / 0.35);
    let sx = ((w - (w - line) * narrow) / w.max(1.0)) * (1.0 + 0.04 * squash * (1.0 - narrow));
    let white = 0.9 * smooth(t / 0.45);
    let shows = 1.0 - smooth((t - 0.88) / 0.12);
    (about_middle(r, sx, sy), white, shows)
}

/// Where the specks of a window this `scale` drift to, at most (pixels).
fn drift(scale: f32) -> (f32, f32) {
    (70.0 * scale, -130.0 * scale)
}

impl Flight {
    /// A flight of `hwnd`'s picture (or of `picture`, for a window that's
    /// gone) on a new overlay on the screen `screen`. The overlay shows at
    /// once: with the window's thumbnail where it starts, when it has one.
    #[allow(clippy::too_many_arguments)]
    pub fn new(gpu: &Gpu, hwnd: isize, effect: Effect, way: Way, from: Rect, to: Rect, part: RECT, ms: f32, scale: f32, screen: Rect, dust: f32) -> Option<Self> {
        let room = match effect {
            Effect::Dissolve => {
                let (dx, dy) = drift(scale);
                grown(from, ((dx * 0.6) as i32, (-dy * 1.1) as i32, (dx * 1.6) as i32, (8.0 * scale) as i32))
            }
            Effect::Fade | Effect::Tv => grown(from, (2, 2, 2, 2)),
            // Thrown out about half the window's size, and falling.
            Effect::Shatter => grown(from, (from.width() / 2, from.height() / 3, from.width() / 2, from.height() * 2)),
            Effect::Swell => grown(union(grown(from, (from.width() / 20, from.height() / 20, from.width() / 20, from.height() / 20)), to), (2, 2, 2, 2)),
            _ => grown(union(from, to), (2, 2, 2, 2)),
        };
        let shadow = shadows_on().then_some((SHADOW.0 * scale, SHADOW.1, SHADOW.2 * scale));
        let room = match shadow {
            Some((blur, _, down)) => {
                let reach = (blur * 3.0).ceil() as i32;
                grown(room, (reach, reach, reach, reach + down.ceil() as i32))
            }
            None => room,
        };
        let room = clipped(room, screen);
        if room.is_empty() {
            return None;
        }
        let overlay = gpu.overlay((room.left, room.top, room.width(), room.height())).ok()?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let seed = now ^ (hwnd as u32).wrapping_mul(2_654_435_761);
        let mut flight = Self { hwnd, effect, way, from, to, part, ms, born: Instant::now(), overlay, picture: None, thumb: false, landed: None, scale, seed, dust, shadow, frames: 0, worst_ms: 0.0, worst_parts: [0.0; 3], worst_own_ms: 0.0, last: None };
        if matches!(effect, Effect::Genie | Effect::Scale | Effect::Swell) {
            flight.thumb = flight.overlay.thumbnail(hwnd);
        }
        Some(flight)
    }

    /// Whether it has anything to show yet.
    pub fn can_show(&self) -> bool {
        self.thumb || self.picture.is_some()
    }

    /// Its picture has come: the graphics card draws from the next frame.
    pub fn with_picture(&mut self, picture: Picture) {
        if !matches!(self.effect, Effect::Scale | Effect::Swell) {
            self.picture = Some(picture);
        }
    }

    pub fn has_picture(&self) -> bool {
        self.picture.is_some()
    }

    /// Starts it now: its first frame, shown at once.
    pub fn start(&mut self, gpu: &Gpu) {
        self.born = Instant::now();
        self.draw(gpu, self.born);
        self.overlay.show();
    }

    /// How far it is through its time, 0 to 1.
    pub fn time(&self, now: Instant) -> f32 {
        if self.ms <= 0.0 { 1.0 } else { (now.saturating_duration_since(self.born).as_secs_f32() * 1000.0 / self.ms).min(1.0) }
    }

    /// How far along its way it is: 0 at the window, 1 at the icon (or gone).
    pub fn along(&self, now: Instant) -> f32 {
        match (self.effect, self.way) {
            // Their own curves, on the time itself (genie.rs).
            (Effect::Genie | Effect::Scale | Effect::Swell, _) => self.time(now),
            (Effect::Fade, _) => bezier(LIGHT_CURVE, self.time(now)),
            (Effect::Dissolve | Effect::Shatter | Effect::Tv | Effect::Random, _) => self.time(now),
        }
    }

    /// How much of the picture shows by its icon at `now`: going in, it
    /// fades into the icon over the last fifth of its time, so the icon
    /// seems to take it; coming out, it comes out of it over the first
    /// sixth. Whole the rest of the way.
    fn in_icon(&self, now: Instant) -> f32 {
        let t = self.time(now);
        let smooth = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        match self.way {
            Way::Out => 1.0 - smooth((t - 0.8) / 0.2),
            Way::In => smooth(t / 0.15),
        }
    }

    /// The shadow over the shape `edges` at `now`: whole at the window,
    /// let go over the first quarter going out, taken on over the last
    /// quarter coming back.
    fn shade(&self, now: Instant, edges: Vec<[f32; 4]>) -> Option<Shade> {
        let (blur, dark, down) = self.shadow?;
        let t = self.time(now);
        let smooth = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let level = match self.way {
            Way::Out => 1.0 - smooth(t / 0.25),
            Way::In => smooth((t - 0.75) / 0.25),
        };
        Some(Shade { blur, dark: dark * level, down, edges })
    }

    /// Draws the frame for `now`; false once its last frame is up.
    pub fn draw(&mut self, gpu: &Gpu, now: Instant) -> bool {
        let started = Instant::now();
        self.overlay.took.set([0.0; 3]);
        let a = self.along(now);
        let (ox, oy) = (self.overlay.at.0, self.overlay.at.1);
        let screen = |r: [f32; 4]| [r[0] + ox as f32, r[1] + oy as f32, r[2] + ox as f32, r[3] + oy as f32];
        let local = |r: [f32; 4]| [r[0] - ox as f32, r[1] - oy as f32, r[2] - ox as f32, r[3] - oy as f32];
        let rect_of = |r: [f32; 4]| RECT { left: r[0].round() as i32, top: r[1].round() as i32, right: r[2].round() as i32, bottom: r[3].round() as i32 };
        let (from, to) = (local(between(self.from, self.from, 0.0)), local(between(self.to, self.to, 0.0)));
        match (&self.picture, self.effect) {
            (Some(picture), Effect::Genie) => {
                let rows = genie::rows(from, to, a, self.way == Way::Out);
                self.last = Some(screen(bounds(&rows)));
                let shade = self.shade(now, rows.iter().map(|r| [r.left.0, r.left.1, r.right.0, r.right.1]).collect());
                self.overlay.draw(gpu, picture, &self.frame(picture, self.in_icon(now), 0.0), Draw::Rows(&rows), shade.as_ref());
                if self.thumb {
                    self.overlay.place_thumbnail(None);
                    self.thumb = false;
                }
            }
            (Some(picture), Effect::Dissolve) => {
                let shade = self.shade(now, edges_of(from));
                self.overlay.draw(gpu, picture, &self.frame(picture, 1.0, a), Draw::Dust, shade.as_ref());
            }
            (Some(picture), Effect::Shatter) => {
                let shade = self.shade(now, edges_of(from));
                let mut frame = self.frame(picture, 1.0, a);
                // Shards of about 48 pixels at 100%, falling as they go.
                let k = picture.size.0 as f32 / (self.from.width().max(1) as f32);
                let shard = (SHARD * self.scale * k).max(8.0);
                frame.dust = shard;
                frame.cols = (frame.picture[0] / shard).ceil().max(1.0) as u32;
                frame.rows = (frame.picture[1] / shard).ceil().max(1.0) as u32;
                frame.drift = [0.0, FALL * self.scale];
                frame.look = [1.0, 0.0, 0.0, 0.0];
                self.overlay.draw(gpu, picture, &frame, Draw::Dust, shade.as_ref());
            }
            (Some(picture), Effect::Tv) => {
                let (r, white, opacity) = tv_off(between(self.from, self.from, 0.0), a, self.scale);
                let rows = genie::rows(local(r), local(r), 0.0, true);
                let shade = self.shade(now, edges_of(local(r)));
                let mut frame = self.frame(picture, opacity, 0.0);
                frame.look = [0.0, white, 0.0, 0.0];
                // Square while it's a line: rounded corners would eat it.
                frame.corner *= (1.0 - a * 4.0).clamp(0.0, 1.0);
                self.overlay.draw(gpu, picture, &frame, Draw::Rows(&rows), shade.as_ref());
            }
            (Some(picture), Effect::Fade) => {
                let r = between(self.from, self.from, 0.0);
                let shrink = 0.05 * a;
                let (cx, cy) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
                let r = [lerp(r[0], cx, shrink), lerp(r[1], cy, shrink), lerp(r[2], cx, shrink), lerp(r[3], cy, shrink)];
                let rows = genie::rows(local(r), local(r), 0.0, true);
                let shade = self.shade(now, edges_of(local(r)));
                self.overlay.draw(gpu, picture, &self.frame(picture, 1.0 - a, 0.0), Draw::Rows(&rows), shade.as_ref());
            }
            _ if self.thumb => {
                // Scale, or the Genie before its picture: the thumbnail, from
                // the window to the icon (in it for the last frames), fading
                // into it as the Genie does; the Genie's as far as its shape.
                let mut edges = None;
                let at = if self.effect == Effect::Genie {
                    let rows = genie::rows(from, to, a, self.way == Way::Out);
                    edges = Some(rows.iter().map(|r| [r.left.0, r.left.1, r.right.0, r.right.1]).collect());
                    bounds(&rows)
                } else if self.effect == Effect::Swell {
                    local(swell(self.from, self.to, a, self.way == Way::Out, SWELL_PEAK_MS / self.ms.max(1.0)))
                } else {
                    local(between(self.from, self.to, genie::scaled(a, self.way == Way::Out)))
                };
                let opacity = self.in_icon(now);
                self.last = Some(screen(at));
                if let Some(shade) = self.shade(now, edges.unwrap_or_else(|| edges_of(at))) {
                    self.overlay.draw_shadow(gpu, &shade);
                }
                self.overlay.place_thumbnail(Some((rect_of(at), self.part, opacity)));
            }
            _ => {}
        }
        self.frames += 1;
        let took = started.elapsed().as_secs_f32() * 1000.0;
        let parts = self.overlay.took.get();
        self.worst_own_ms = self.worst_own_ms.max(took - parts[1] - parts[2]);
        if took > self.worst_ms {
            self.worst_ms = took;
            self.worst_parts = parts;
        }
        let going = self.time(now) < 1.0;
        if !going && self.landed.is_none() {
            self.landed = Some(now);
        }
        going
    }

    /// What the shaders are told for `picture` at `opacity`, `progress` through.
    fn frame(&self, picture: &Picture, opacity: f32, progress: f32) -> Frame {
        let (pw, ph) = (picture.size.0 as f32, picture.size.1 as f32);
        // The picture may be smaller than the window: its pixels to the window's.
        let k = pw / (self.from.width().max(1) as f32);
        let dust = (self.dust * self.scale * k).max(1.0);
        let (dx, dy) = drift(self.scale);
        let size = self.overlay.size();
        Frame {
            target: [size.0 as f32, size.1 as f32],
            opacity,
            progress,
            picture: [pw, ph],
            corner: CORNER * self.scale * k,
            dust,
            place: [(self.from.left - self.overlay.at.0) as f32, (self.from.top - self.overlay.at.1) as f32, self.from.width() as f32, self.from.height() as f32],
            sweep: [1.0, 0.35],
            cols: (pw / dust).ceil().max(1.0) as u32,
            seed: self.seed,
            drift: [dx, dy],
            rows: (ph / dust).ceil().max(1.0) as u32,
            pad: 0.0,
            look: [0.0; 4],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swelling_window_moves_at_once_and_is_fullest_80_ms_in() {
        let (from, to) = (Rect::new(100, 100, 1100, 700), Rect::new(1200, 1500, 1248, 1548));
        let peak = SWELL_PEAK_MS / 400.0;
        assert_eq!(swell(from, to, 0.0, true, peak), [100.0, 100.0, 1100.0, 700.0]);
        assert_eq!(swell(from, to, 1.0, true, peak), [1200.0, 1500.0, 1248.0, 1548.0]);
        let middle = |r: [f32; 4]| ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
        let (x0, y0) = middle(swell(from, to, 0.0, true, peak));
        // A frame in (4 ms of 400) it is already on its way.
        let (x, y) = middle(swell(from, to, 0.01, true, peak));
        assert!(x > x0 && y > y0, "moving from the first frame: {x},{y}");
        // At the peak: 8% bigger than where it is.
        let at = swell(from, to, peak, true, peak);
        let plain = between(from, to, 0.5 * peak + 0.5 * peak * peak);
        let ratio = (at[2] - at[0]) / (plain[2] - plain[0]);
        assert!((ratio - 1.0 - SWELL).abs() < 0.001, "8% bigger at the peak: {ratio}");
        let (xp, yp) = middle(at);
        assert!(xp - x0 > 0.08 * (1224.0 - x0) && yp - y0 > 0.08 * (1524.0 - y0), "well on its way as it swells: {xp},{yp}");
        // The size never jumps: grows to the peak, then eases back.
        let width = |t: f32| { let r = swell(from, to, t, true, peak); (r[2] - r[0]) / (between(from, to, 0.5 * t + 0.5 * t * t)[2] - between(from, to, 0.5 * t + 0.5 * t * t)[0]) };
        assert!(width(peak / 2.0) > 1.0 && width(peak / 2.0) < width(peak) && width(0.6) < width(peak) && width(0.6) >= 1.0);
        assert_eq!(swell(from, to, 0.0, false, peak), swell(from, to, 1.0, true, peak), "coming back is going in backwards");
    }

    #[test]
    fn a_television_goes_to_a_white_line_then_a_dot() {
        let r = [0.0, 0.0, 800.0, 600.0];
        let (at, white, shows) = tv_off(r, 0.0, 1.0);
        assert_eq!((at, white, shows), (r, 0.0, 1.0));
        let (line, white, _) = tv_off(r, 0.55, 1.0);
        assert!((line[3] - line[1] - 2.0).abs() < 0.01 && line[2] - line[0] > 800.0, "a line a little wider: {line:?}");
        assert!(white > 0.85, "lit white: {white}");
        let (dot, _, shows) = tv_off(r, 0.9, 1.0);
        assert!((dot[2] - dot[0] - 2.0).abs() < 0.01 && (dot[3] - dot[1] - 2.0).abs() < 0.01, "a dot: {dot:?}");
        assert!(shows > 0.5);
        assert_eq!(tv_off(r, 1.0, 1.0).2, 0.0, "gone at the end");
    }

    #[test]
    fn random_picks_each_of_its_styles_and_never_itself() {
        let picks: Vec<Effect> = (0..400).map(|_| Effect::Random.picked(&CLOSES)).collect();
        for e in CLOSES {
            assert!(picks.contains(&e), "{e:?} picked");
        }
        assert!(!picks.contains(&Effect::Random));
        assert_eq!(Effect::Genie.picked(&MINIMIZES), Effect::Genie);
    }
}
