//! Mass: one motion language for all of Project Night Sky. This table is the one source
//! for these numbers, and Settings' CSS follows it.
//!
//! A move belongs to a class: a Press, a Heavy open or close, a Medium, a
//! Light or a Detent. Each runs a fixed time on one curve and ends exactly
//! on time, with nothing after: a Heavy open lands with one impact (a device
//! pixel of overtravel, back over two frames, and a flash of light); a
//! Detent overshoots by 8% and comes back; the rest land dead. The feel
//! scales the times and the inertia; Calm shows the end at once.
//!
//! Light has its own law: a lamp snaps on in one frame, and a glow or flash
//! decays with a 40 ms time constant, cut to nothing at 120 ms.
//!
//! The older curves (a cubic ease-out, ease-in and ease-in-out) live here too,
//! once, for the few surfaces that aren't on a class.

use nightsky_theme::Motion;

/// The classes of the mass table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Class {
    /// Down on the next frame: sunk 2 DIPs and darkened by 12%; it comes
    /// back up as a Detent.
    Press,
    /// Speeds up, holds speed, brakes, and lands with one impact.
    HeavyOpen,
    /// Falls shut, eased in, with a hard cut.
    HeavyClose,
    /// Eased both ends with a quick start; lands exactly.
    Medium,
    /// Quick, eased out; lands exactly.
    Light,
    /// Reaches the mark at 60% of its time, 8% past it, and back.
    Detent,
}

impl Class {
    /// Its time in the Snap feel (ms).
    pub(crate) const fn snap_ms(self) -> f32 {
        match self {
            Class::Press => 0.0,
            Class::HeavyOpen => 220.0,
            Class::HeavyClose => 120.0,
            Class::Medium => 160.0,
            Class::Light => 100.0,
            Class::Detent => 120.0,
        }
    }

    #[cfg(test)]
    pub(crate) const ALL: [Class; 6] = [Class::Press, Class::HeavyOpen, Class::HeavyClose, Class::Medium, Class::Light, Class::Detent];
}

/// A Press sinks this far (DIPs, on whole device pixels) and darkens this much.
pub(crate) const PRESS_SINK: f32 = 2.0;
pub(crate) const PRESS_DARKEN: f32 = 0.12;
/// A Heavy open brakes over this share of its time, in every feel.
pub(crate) const BRAKE: f32 = 0.2;
/// An impact: this many device pixels past the end, back after two 60 Hz frames.
pub(crate) const IMPACT_PX: f32 = 1.0;
pub(crate) const IMPACT_MS: f32 = 33.0;
/// A Detent: where it reaches the mark (share of its time), and how far past.
pub(crate) const DETENT_REACH: f32 = 0.6;
pub(crate) const DETENT_OVER: f32 = 0.08;
/// Light: a glow's time constant, and when it's cut to nothing (real ms).
pub(crate) const LIGHT_TAU_MS: f32 = 40.0;
pub(crate) const LIGHT_CUT_MS: f32 = 120.0;
/// A Detent's tick of light as it lands, against a Heavy open's flash.
pub(crate) const TICK: f32 = 0.5;
/// What Medium and Light are in CSS (and here, the same curve).
pub(crate) const MEDIUM_CURVE: (f32, f32, f32, f32) = (0.35, 0.0, 0.15, 1.0);
pub(crate) const LIGHT_CURVE: (f32, f32, f32, f32) = (0.25, 0.0, 0.0, 1.0);

/// What a feel does to the classes: their times, a Heavy open's inertia
/// (the share of its time it speeds up over), whether it lands with an
/// impact, and how bright its flash is. Calm: no motion at all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Weight {
    pub times: f32,
    pub inertia: f32,
    pub impact: bool,
    pub flash: f32,
    pub calm: bool,
}

impl Weight {
    pub(crate) fn of(motion: Motion, calm: bool) -> Self {
        if calm {
            return Self { times: 0.0, inertia: 0.0, impact: false, flash: 0.0, calm: true };
        }
        let (times, inertia, impact, flash) = match motion {
            Motion::Snap => (1.0, 0.30, true, 1.0),
            Motion::Heavy => (1.15, 0.40, true, 1.2),
            Motion::Glide => (1.1, 0.30, false, 1.0),
            Motion::Quick => (0.8, 0.25, true, 1.0),
        };
        Self { times, inertia, impact, flash, calm: false }
    }
}

/// The weight of the feel on this thread.
pub(crate) fn weight() -> Weight {
    let f = super::motion::feel();
    Weight::of(f.motion(), f.calm())
}

/// One move of a class, its time worked out for a feel: where it is `t` ms
/// (real) after it started.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Move {
    pub class: Class,
    /// Its time (real ms): 0 in Calm.
    pub ms: f32,
    inertia: f32,
    impact: bool,
    flash: f32,
}

impl Move {
    /// A move of `class` in the feel on this thread.
    pub(crate) fn new(class: Class) -> Self {
        Self::with(class, class.snap_ms(), weight())
    }

    /// A move of `class` taking `snap_ms` in Snap (a part given its own
    /// time, such as Start's cut), in the feel on this thread.
    pub(crate) fn lasting(class: Class, snap_ms: f32) -> Self {
        Self::with(class, snap_ms, weight())
    }

    /// A move of `class` taking `snap_ms` in Snap, in a feel of weight `w`.
    pub(crate) fn with(class: Class, snap_ms: f32, w: Weight) -> Self {
        Self { class, ms: snap_ms * w.times, inertia: w.inertia, impact: w.impact && class == Class::HeavyOpen, flash: w.flash }
    }

    /// When nothing about it changes any more (real ms): its time, and a
    /// Heavy open's impact coming back, and its light gone.
    pub(crate) fn end_ms(&self) -> f32 {
        let lit = if self.lights() { LIGHT_CUT_MS } else { 0.0 };
        let back = if self.impact { IMPACT_MS } else { 0.0 };
        self.ms + back.max(lit)
    }

    /// When it stands still (real ms): its time and an impact's return.
    pub(crate) fn still_ms(&self) -> f32 {
        self.ms + if self.impact { IMPACT_MS } else { 0.0 }
    }

    /// Whether it lights as it lands (a Heavy open's flash, a Detent's tick).
    fn lights(&self) -> bool {
        self.ms > 0.0 && matches!(self.class, Class::HeavyOpen | Class::Detent)
    }

    /// How far along it is `t` ms in: 0 to 1, a Detent past 1 on its way
    /// back; exactly 1 from its time on.
    pub(crate) fn at(&self, t: f32) -> f32 {
        if t >= self.ms || self.class == Class::Press {
            return 1.0;
        }
        if t <= 0.0 {
            return 0.0;
        }
        let p = t / self.ms;
        match self.class {
            Class::Press => 1.0,
            Class::HeavyOpen => drive(p, self.inertia, BRAKE),
            Class::HeavyClose => p * p,
            Class::Medium => bezier(MEDIUM_CURVE, p),
            Class::Light => bezier(LIGHT_CURVE, p),
            Class::Detent => detent(p),
        }
    }

    /// The impact's overtravel `t` ms in (device pixels, along the move):
    /// a whole pixel past the end through its two frames (at 60 Hz; four at
    /// 120), back at 33 ms. A half pixel can't show, so it never shows one.
    pub(crate) fn impact_px(&self, t: f32) -> f32 {
        let since = t - self.ms;
        if self.impact && (0.0..IMPACT_MS).contains(&since) { IMPACT_PX } else { 0.0 }
    }

    /// Its light `t` ms in: a Heavy open's flash at its impact, a Detent's
    /// tick as it lands, each decaying ([`light`]); nothing else lights.
    pub(crate) fn light(&self, t: f32) -> f32 {
        if !self.lights() {
            return 0.0;
        }
        let peak = if self.class == Class::Detent { TICK } else { self.flash };
        peak * light(t - self.ms)
    }

    /// Where it stands `t` ms in on its way from `from` to `to` (DIPs), on
    /// a whole device pixel at `scale`, an impact's overtravel with it.
    #[cfg(test)]
    pub(crate) fn travel(&self, from: f32, to: f32, t: f32, scale: f32) -> f32 {
        let at = from + (to - from) * self.at(t);
        let px = (at * scale).round() + self.impact_px(t) * (to - from).signum();
        px / scale
    }
}

/// A glow or flash `t` ms after it lit: on at once, decaying with a 40 ms
/// time constant, and cut to nothing at 120 ms (none before it lit).
pub(crate) fn light(t: f32) -> f32 {
    if !(0.0..LIGHT_CUT_MS).contains(&t) {
        return 0.0;
    }
    (-t / LIGHT_TAU_MS).exp()
}

/// A drive: speeding up (quadratic) over `up` of the way's time, at speed,
/// then braking (quadratic) over `down`; `p` of its time in.
pub(crate) fn drive(p: f32, up: f32, down: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    let v = 1.0 / (1.0 - (up + down) / 2.0);
    if p < up {
        v * p * p / (2.0 * up)
    } else if p <= 1.0 - down {
        v * (up / 2.0 + (p - up))
    } else {
        1.0 - v * (1.0 - p) * (1.0 - p) / (2.0 * down)
    }
}

/// A Detent `p` of its time in: to the mark by 60%, still moving, 8% past
/// it, and back to land at rest; its speed unbroken where the two meet.
pub(crate) fn detent(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    // Past the mark: 8% · (27/4)·q·(1−q)², at most 8% (at a third of the way back).
    let past = |q: f32| DETENT_OVER * 27.0 / 4.0 * q * (1.0 - q) * (1.0 - q);
    if p >= DETENT_REACH {
        return 1.0 + past((p - DETENT_REACH) / (1.0 - DETENT_REACH));
    }
    // Up to the mark: arriving at the speed the overshoot leaves with.
    let s = p / DETENT_REACH;
    let leave = DETENT_OVER * 27.0 / 4.0 / (1.0 - DETENT_REACH) * DETENT_REACH;
    let a = 2.0 - leave;
    a * s + (1.0 - a) * s * s
}

/// A CSS cubic-bezier (x1, y1, x2, y2) at `p` of its time: the same curve
/// Settings gives the class.
pub(crate) fn bezier((x1, y1, x2, y2): (f32, f32, f32, f32), p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    if p == 0.0 || p == 1.0 {
        return p;
    }
    let curve = |a: f32, b: f32, s: f32| 3.0 * a * s * (1.0 - s) * (1.0 - s) + 3.0 * b * s * s * (1.0 - s) + s * s * s;
    // The point whose x is `p`: halved, as x only grows along the curve.
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..32 {
        let mid = (lo + hi) / 2.0;
        if curve(x1, x2, mid) < p {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    curve(y1, y2, (lo + hi) / 2.0)
}

/// A move of `d` DIPs on whole device pixels at `scale`.
pub(crate) fn on_pixels(d: f32, scale: f32) -> f32 {
    (d * scale).round() / scale
}

// The older curves, each written once, for the few surfaces that aren't on a
// class.

fn clamp01(t: f32) -> f32 {
    t.clamp(0.0, 1.0)
}

/// Eased out, cubic: quick first, landing with no tail.
pub(crate) fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - clamp01(t)).powi(3)
}

/// Eased in, cubic.
pub(crate) fn ease_in(t: f32) -> f32 {
    clamp01(t).powi(3)
}

/// Eased in and out, cubic.
pub(crate) fn ease_in_out(t: f32) -> f32 {
    let t = clamp01(t);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEELS: [(Motion, bool); 5] = [(Motion::Snap, false), (Motion::Heavy, false), (Motion::Glide, false), (Motion::Quick, false), (Motion::Snap, true)];
    const SCALES: [f32; 3] = [1.0, 1.25, 1.5];
    /// Frame steps to look at: 120 and 60 frames a second, and finer.
    const STEPS: [f32; 3] = [1000.0 / 120.0, 1000.0 / 60.0, 1.0];

    /// Every class in every feel, at 100, 125 and 150%, at 120 and 60 frames a
    /// second and every millisecond: it ends exactly at its time and stands
    /// there, with nothing changing after; every frame is on a whole device
    /// pixel; at most one impact, of one pixel, and only a Heavy open has one;
    /// Calm is the end at once.
    #[test]
    fn every_class_lands_on_time_on_whole_pixels_with_at_most_one_impact() {
        for (motion, calm) in FEELS {
            let w = Weight::of(motion, calm);
            for class in Class::ALL {
                let m = Move::with(class, class.snap_ms(), w);
                let tag = format!("{motion:?}{} {class:?}", if calm { " calm" } else { "" });
                if calm {
                    assert_eq!(m.ms, 0.0, "{tag}");
                    assert_eq!(m.at(0.0), 1.0, "{tag}: the end at once");
                    assert_eq!(m.end_ms(), 0.0, "{tag}");
                    assert_eq!(m.light(0.0), 0.0, "{tag}: no flash in Calm");
                    continue;
                }
                assert_eq!(m.ms, class.snap_ms() * w.times, "{tag}: its time in this feel");
                assert_eq!(m.at(m.ms), 1.0, "{tag}: on the mark at its time");
                if class != Class::Press && class != Class::Detent {
                    assert!(m.at(m.ms - 1.0) < 1.0, "{tag}: not there before its time");
                }
                for scale in SCALES {
                    for (from, to) in [(0.0, 37.3), (12.6, -40.0), (0.0, 1.0)] {
                        for step in STEPS {
                            let (mut t, mut impacts, mut last) = (0.0f32, 0, 0.0f32);
                            let rest = on_pixels(to, scale);
                            while t <= m.end_ms() + 200.0 {
                                let x = m.travel(from, to, t, scale);
                                let px = x * scale;
                                assert!((px - px.round()).abs() < 1e-3, "{tag} @{scale}: {t} ms at {px} px");
                                let over = m.impact_px(t);
                                assert!(over <= IMPACT_PX, "{tag}: {over} px");
                                if over > 0.0 && last == 0.0 {
                                    impacts += 1;
                                }
                                last = over;
                                if t >= m.still_ms() {
                                    assert_eq!(x, rest, "{tag} @{scale}: {t} ms, still after its time");
                                }
                                if t >= m.end_ms() {
                                    assert_eq!(m.light(t), 0.0, "{tag}: its light gone by {}", m.end_ms());
                                }
                                t += step;
                            }
                            let want = usize::from(class == Class::HeavyOpen && w.impact);
                            assert_eq!(impacts, want, "{tag} @{scale} every {step} ms: its impacts");
                        }
                    }
                }
            }
        }
    }

    /// A Heavy open's impact: a pixel past the end on its time, gone two 60 Hz
    /// frames later, its flash on that frame (20% brighter in Heavy); Glide
    /// flashes without one.
    #[test]
    fn a_heavy_open_lands_with_one_impact_and_a_flash() {
        let snap = Move::with(Class::HeavyOpen, 220.0, Weight::of(Motion::Snap, false));
        assert!((snap.travel(0.0, 100.0, 220.0, 1.25) * 1.25 - 126.0).abs() < 1e-3, "a device pixel past at 125%");
        assert_eq!(snap.travel(0.0, 100.0, 220.0, 1.0), 101.0);
        assert_eq!(snap.travel(0.0, 100.0, 220.0 + 16.7, 1.0), 101.0, "held through its two 60 Hz frames");
        assert_eq!(snap.travel(0.0, 100.0, 220.0 + IMPACT_MS, 1.0), 100.0, "and back");
        assert_eq!(snap.travel(100.0, 0.0, 220.0, 1.0), -1.0, "along the move");
        assert_eq!(snap.light(220.0), 1.0);
        assert!((snap.light(260.0) - (-1.0f32).exp()).abs() < 1e-5);
        assert_eq!(snap.light(340.0), 0.0);
        let heavy = Move::with(Class::HeavyOpen, 220.0, Weight::of(Motion::Heavy, false));
        assert!((heavy.light(heavy.ms) - 1.2).abs() < 1e-6);
        let glide = Move::with(Class::HeavyOpen, 220.0, Weight::of(Motion::Glide, false));
        assert_eq!(glide.impact_px(glide.ms), 0.0);
        assert_eq!(glide.light(glide.ms), 1.0);
    }

    /// A Heavy open has inertia: it starts slower than its average speed, holds
    /// speed, and brakes; more of it in the Heavy feel.
    #[test]
    fn a_heavy_open_speeds_up_holds_and_brakes() {
        for (motion, up) in [(Motion::Snap, 0.30), (Motion::Heavy, 0.40), (Motion::Quick, 0.25)] {
            let m = Move::with(Class::HeavyOpen, 220.0, Weight::of(motion, false));
            let speed = |p: f32| (m.at((p + 0.001) * m.ms) - m.at(p * m.ms)) / 0.001;
            let top = 1.0 / (1.0 - (up + BRAKE) / 2.0);
            assert!(speed(0.02) < 0.2 * top, "{motion:?}: slow off the mark");
            assert!((speed(up + 0.05) - top).abs() < 0.01 && (speed(0.75) - top).abs() < 0.01, "{motion:?}: holds its speed");
            assert!(speed(0.99) < 0.1 * top, "{motion:?}: braked to the end");
            let mut last = 0.0;
            for k in 0..=1000 {
                let x = drive(k as f32 / 1000.0, up, BRAKE);
                assert!(x >= last && x <= 1.0 + 1e-6, "{motion:?}: never back, never past");
                last = x;
            }
        }
    }

    /// A Detent overshoots by 8% at most, comes back, and lands by 120 ms
    /// (Snap); its speed never jumps.
    #[test]
    fn a_detent_overtravels_eight_percent_and_lands_by_120_ms() {
        let m = Move::new_with_snap(Class::Detent);
        assert_eq!(m.ms, 120.0);
        let peak = (0..=1200).map(|k| m.at(k as f32 / 10.0)).fold(0.0, f32::max);
        assert!(peak > 1.07 && peak <= 1.0 + DETENT_OVER + 1e-6, "{peak}");
        assert!((m.at(0.6 * 120.0) - 1.0).abs() < 1e-6, "on the mark at 60%");
        assert_eq!(m.at(120.0), 1.0);
        let speed = |p: f32| (detent(p + 1e-4) - detent(p - 1e-4)) / 2e-4;
        assert!((speed(DETENT_REACH - 1e-3) - speed(DETENT_REACH + 1e-3)).abs() < 0.02, "no jump in speed at the mark");
        assert!(speed(0.9999).abs() < 0.01, "lands at rest");
        assert!((0..1000).all(|k| speed(k as f32 / 1000.0 + 5e-4).abs() < 3.0));
        assert_eq!(m.light(120.0), TICK, "its tick of light on landing");
    }

    /// The light law: on at once, a 40 ms time constant, nothing from 120 ms;
    /// and no class lights but a Heavy open and a Detent.
    #[test]
    fn light_snaps_on_and_decays_to_nothing_by_120_ms() {
        assert_eq!(light(-1.0), 0.0);
        assert_eq!(light(0.0), 1.0);
        assert!((light(40.0) - (-1.0f32).exp()).abs() < 1e-6);
        assert!(light(119.0) > 0.0 && light(119.0) < 0.06);
        assert_eq!(light(120.0), 0.0);
        for class in [Class::Press, Class::HeavyClose, Class::Medium, Class::Light] {
            let m = Move::new_with_snap(class);
            assert!((0..400).all(|t| m.light(t as f32) == 0.0), "{class:?}");
        }
    }

    /// Medium and Light are the CSS curves Settings uses, and land exactly with
    /// no overshoot; Heavy close is eased in.
    #[test]
    fn the_eased_classes_are_the_css_curves_and_never_overshoot() {
        for curve in [MEDIUM_CURVE, LIGHT_CURVE] {
            let mut last = 0.0;
            for k in 0..=200 {
                let y = bezier(curve, k as f32 / 200.0);
                assert!(y >= last - 1e-5 && y <= 1.0 + 1e-6, "{curve:?}: {y}");
                last = y;
            }
        }
        // A known point of each: halfway in time.
        assert!((bezier(MEDIUM_CURVE, 0.5) - 0.81).abs() < 0.01, "{}", bezier(MEDIUM_CURVE, 0.5));
        assert!((bezier(LIGHT_CURVE, 0.5) - 0.87).abs() < 0.02, "{}", bezier(LIGHT_CURVE, 0.5));
        let close = Move::new_with_snap(Class::HeavyClose);
        assert!((close.at(60.0) - 0.25).abs() < 1e-6);
    }

    /// A Press: down on the very next frame, 2 DIPs on whole pixels (3 at 125%,
    /// as 2.5 rounds), and back up as a Detent.
    #[test]
    fn a_press_is_down_at_once_on_whole_pixels() {
        let m = Move::new_with_snap(Class::Press);
        assert_eq!(m.at(0.0), 1.0);
        assert_eq!(m.end_ms(), 0.0);
        assert_eq!(on_pixels(PRESS_SINK, 1.0), 2.0);
        assert_eq!(on_pixels(PRESS_SINK, 1.25) * 1.25, 3.0);
        assert_eq!(on_pixels(PRESS_SINK, 1.5) * 1.5, 3.0);
    }

    impl Move {
        fn new_with_snap(class: Class) -> Self {
            Self::with(class, class.snap_ms(), Weight::of(Motion::Snap, false))
        }
    }

    /// A move takes its weight from the theme's feel on the thread, as every
    /// spring does; a part's own time scales with it.
    #[test]
    fn a_move_takes_the_feel_on_the_thread() {
        use super::super::motion::set_feel;
        set_feel(Motion::Heavy, false);
        assert_eq!(weight(), Weight::of(Motion::Heavy, false));
        assert!((Move::new(Class::Medium).ms - 184.0).abs() < 1e-3);
        assert!((Move::lasting(Class::HeavyOpen, 200.0).ms - 230.0).abs() < 1e-3);
        set_feel(Motion::Quick, true);
        assert_eq!(Move::new(Class::Detent).ms, 0.0, "Calm, whatever the theme");
        set_feel(Motion::Snap, false);
        assert_eq!(Move::new(Class::Light).ms, 100.0);
        const { assert!(PRESS_DARKEN > 0.0 && PRESS_DARKEN < 0.2) };
    }

    /// The old curves, written once: as they were.
    #[test]
    fn the_curves_from_before_are_as_they_were() {
        assert_eq!(ease_out(0.5), 0.875);
        assert_eq!(ease_in(0.5), 0.125);
        assert_eq!(ease_in_out(0.25), 0.0625);
    }

    /// Strips of every class: a block moving 80 DIPs at 125%, a frame every 8
    /// ms, ten a row, a block of rows per feel (Snap, Heavy, Glide, Quick,
    /// Calm, a gap between), the light under it as a bar, and the time as a bar
    /// under that (amber while it moves, green once it stands). Saved to
    /// R11_STRIP_DIR.
    #[test]
    #[ignore = "writes pictures to R11_STRIP_DIR"]
    fn strips_of_every_class() {
        let dir = std::path::PathBuf::from(std::env::var("R11_STRIP_DIR").expect("set R11_STRIP_DIR to a folder of your own"));
        // SAFETY: COM on this test's thread, for the picture encoder.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let scale = 1.25f32;
        let (cell_w, cell_h) = (((80.0 + 40.0) * scale) as u32, 40u32);
        for class in Class::ALL {
            let moves: Vec<(Motion, bool, Move)> = FEELS.iter().map(|&(m, c)| (m, c, Move::with(class, class.snap_ms(), Weight::of(m, c)))).collect();
            let last = moves.iter().map(|(_, _, m)| m.end_ms()).fold(0.0, f32::max) + 24.0;
            let frames = (last / 8.0).ceil() as u32 + 1;
            const COLS: u32 = 10;
            const GAP: u32 = 10;
            let rows = frames.div_ceil(COLS);
            let (w, h) = (COLS * cell_w, moves.len() as u32 * (rows * cell_h + GAP));
            let mut px = vec![0u8; (w * h * 4) as usize];
            let mut put = |x: u32, y: u32, c: [u8; 4]| {
                if x < w && y < h {
                    let at = ((y * w + x) * 4) as usize;
                    px[at..at + 4].copy_from_slice(&c);
                }
            };
            for (row, (_, _, m)) in moves.iter().enumerate() {
                for k in 0..frames {
                    let t = k as f32 * 8.0;
                    let (x0, y0) = ((k % COLS) * cell_w, row as u32 * (rows * cell_h + GAP) + (k / COLS) * cell_h);
                    // The cell's ground, a rule at the start and the end marks.
                    for y in 0..cell_h - 1 {
                        for x in 0..cell_w - 1 {
                            put(x0 + x, y0 + y, [0x22, 0x1C, 0x18, 0xFF]);
                        }
                    }
                    for y in 2..24 {
                        put(x0 + (20.0 * scale) as u32, y0 + y, [0x60, 0x60, 0x60, 0xFF]);
                        put(x0 + (100.0 * scale) as u32 + 12, y0 + y, [0x60, 0x60, 0x60, 0xFF]);
                    }
                    // The block: 12 DIPs, moving 80 from 20.
                    let at = (m.travel(20.0, 100.0, t, scale) * scale) as u32;
                    for y in 4..22 {
                        for x in 0..(12.0 * scale) as u32 {
                            put(x0 + at + x, y0 + y, [0xF0, 0xE8, 0xE0, 0xFF]);
                        }
                    }
                    // Its light, a bar as bright as it is.
                    let l = (m.light(t).min(1.2) / 1.2 * 255.0) as u8;
                    for y in 26..30 {
                        for x in 2..cell_w - 4 {
                            put(x0 + x, y0 + y, [l / 4, l, l, 0xFF]);
                        }
                    }
                    // The time: amber while it moves, green once it stands.
                    let still = t >= m.still_ms();
                    let len = ((t / last) * (cell_w - 4) as f32).round().max(2.0) as u32;
                    for y in 33..37 {
                        for x in 2..2 + len {
                            put(x0 + x, y0 + y, if still { [0x50, 0xD0, 0x40, 0xFF] } else { [0x40, 0xC0, 0xF0, 0xFF] });
                        }
                    }
                }
            }
            nightsky_win::image::save_png(&dir.join(format!("mass-{class:?}-every8ms.png")), &px, w, h).unwrap();
        }
    }
}
