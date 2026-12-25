//! Widgets riding a wallpaper change: each moves to its new spot and takes
//! its new colours over the transition's own time, on the mass table's
//! Medium curve (the shared motion language), landing exactly as the new
//! picture does. A change of target mid-way starts from where it stands, so
//! nothing jumps. Calm (or Motion off) lands at once. Pure.

use nightsky_theme::Motion;

use nightsky_widgets::Rect;
use crate::island::mass::{Class, Move, Weight};

/// A move from where a widget was to where it goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    from: Rect,
    to: Rect,
    /// When it started (ms on the caller's clock).
    start: f64,
    mv: Move,
}

/// The move a change of `seconds` gets in a feel: its time is the
/// transition's exactly (none in Calm).
pub fn move_for(seconds: f64, motion: Motion, calm: bool) -> Move {
    let w = Weight::of(motion, calm);
    let ms = (seconds.max(0.0) * 1000.0) as f32;
    let snap_ms = if w.times > 0.0 { ms / w.times } else { 0.0 };
    Move::with(Class::Medium, snap_ms, w)
}

impl Glide {
    /// Standing at `at`.
    pub fn still(at: Rect) -> Self {
        Self { from: at, to: at, start: 0.0, mv: Move::with(Class::Medium, 0.0, Weight::of(Motion::Snap, true)) }
    }

    /// Where it stands at `now`.
    pub fn at(&self, now: f64) -> Rect {
        let p = self.progress(now);
        let l = |a: f32, b: f32| a + (b - a) * p;
        Rect::new(l(self.from.x, self.to.x), l(self.from.y, self.to.y), l(self.from.w, self.to.w), l(self.from.h, self.to.h))
    }

    /// How far along it is: 0 to 1.
    pub fn progress(&self, now: f64) -> f32 {
        self.mv.at((now - self.start) as f32)
    }

    pub fn target(&self) -> Rect {
        self.to
    }

    /// Off to `to` from where it stands at `now`, moving as `mv`.
    pub fn to(&mut self, to: Rect, now: f64, mv: Move) {
        if to == self.to && self.settled(now) {
            return;
        }
        self.from = self.at(now);
        self.to = to;
        self.start = now;
        self.mv = mv;
    }

    /// Lands at once.
    pub fn snap(&mut self, to: Rect) {
        *self = Self::still(to);
    }

    pub fn settled(&self, now: f64) -> bool {
        (now - self.start) as f32 >= self.mv.ms
    }

    /// When it lands (ms on the caller's clock).
    #[cfg(test)]
    pub fn lands_at(&self) -> f64 {
        self.start + f64::from(self.mv.ms)
    }
}

/// A colour (0xRRGGBB) to OKLab.
fn oklab(rgb: u32) -> [f32; 3] {
    let lin = |c: u32| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let (r, g, b) = (lin((rgb >> 16) & 255), lin((rgb >> 8) & 255), lin(rgb & 255));
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s, 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s]
}

fn from_oklab([l, a, b]: [f32; 3]) -> u32 {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let r = 4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_;
    let g = -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_;
    let bl = -0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_;
    let enc = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        let v = if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
        (v * 255.0).round().clamp(0.0, 255.0) as u32
    };
    (enc(r) << 16) | (enc(g) << 8) | enc(bl)
}

/// `a` to `b` by `t` (0 to 1), through OKLab: no muddy middle.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    if t <= 0.0 {
        return a & 0xFF_FFFF;
    }
    if t >= 1.0 {
        return b & 0xFF_FFFF;
    }
    let (x, y) = (oklab(a), oklab(b));
    from_oklab([x[0] + (y[0] - x[0]) * t, x[1] + (y[1] - x[1]) * t, x[2] + (y[2] - x[2]) * t])
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEELS: [(Motion, bool); 5] = [(Motion::Snap, false), (Motion::Heavy, false), (Motion::Glide, false), (Motion::Quick, false), (Motion::Snap, true)];

    #[test]
    fn it_lands_on_the_transitions_time_in_every_feel() {
        let a = Rect::new(0.0, 0.0, 100.0, 50.0);
        let b = Rect::new(400.0, 200.0, 100.0, 50.0);
        for (motion, calm) in FEELS {
            for seconds in [0.6, 1.2, 2.0] {
                let mut g = Glide::still(a);
                g.to(b, 1000.0, move_for(seconds, motion, calm));
                let end = 1000.0 + seconds * 1000.0;
                if calm {
                    assert_eq!(g.at(1000.0), b, "calm lands at once");
                    continue;
                }
                assert!(!g.settled(end - 0.1 * seconds * 1000.0), "{motion:?} {seconds}: still moving near the end");
                assert!(g.settled(end) && g.at(end) == b, "{motion:?} {seconds}: landed on time");
                let mid = g.at(end - seconds * 500.0);
                assert!(mid.x > 0.0 && mid.x < 400.0);
                assert!((g.lands_at() - end).abs() < 1.0);
            }
        }
    }

    #[test]
    fn a_new_target_mid_way_starts_from_where_it_stands() {
        let mut g = Glide::still(Rect::new(0.0, 0.0, 10.0, 10.0));
        let mv = move_for(1.0, Motion::Glide, false);
        g.to(Rect::new(1000.0, 0.0, 10.0, 10.0), 0.0, mv);
        let before = g.at(400.0);
        g.to(Rect::new(0.0, 500.0, 10.0, 10.0), 400.0, mv);
        assert_eq!(g.at(400.0), before, "no jump");
        assert_eq!(g.at(400.0 + f64::from(mv.ms)), Rect::new(0.0, 500.0, 10.0, 10.0), "and lands where it was sent");
    }

    #[test]
    fn colours_mix_through_oklab_and_land_exactly() {
        assert_eq!(mix(0x102030, 0xF0E0D0, 0.0), 0x102030);
        assert_eq!(mix(0x102030, 0xF0E0D0, 1.0), 0xF0E0D0);
        for c in [0x000000, 0xFFFFFF, 0xFF0000, 0x3A7BD5, 0x15120F] {
            assert_eq!(mix(c, c, 0.5), c, "{c:06X} round trips");
        }
        let mid = mix(0x000000, 0xFFFFFF, 0.5);
        assert!((0x60..=0x80).contains(&(mid & 0xFF)), "perceptual middle grey: {mid:06X}");
    }
}
