//! Damped springs: every size, position and fade on the island moves on one,
//! so changes overshoot a little and settle instead of sliding linearly. What
//! each kind of part feels like is in the motion table.
//!
//! A spring can instead move as a class of the mass table ([`Spring::mass`],
//! [`Spring::heavy`]): each new target starts a timed move of that class from
//! where it stands, which lands exactly on its time with nothing after (a Heavy
//! open's impact aside, [`Spring::impact_px`]). A mass spring takes a jolt
//! ([`Spring::jolt`]) where a spring took a kick: once out and back, at rest by
//! its time.

use super::mass::{self, Class, DETENT_OVER, LIGHT_CUT_MS, Move};
use super::motion::{self, Preset};

/// A Detent's time in Snap: a jolt's, and a shake stroke's.
const JOLT_MS: f32 = 120.0;

/// At most this many moves under way at once on a mass spring: a retarget
/// past it folds the oldest into the newest.
const LAYERS: usize = 4;

/// One move under way on a mass spring: what's left of the way `d` (from
/// its target, which is the spring's now), going to nothing over the move.
#[derive(Clone, Copy, Debug)]
struct Layer {
    d: f32,
    /// How far in it is (real ms), and the move.
    t: f32,
    mv: Move,
}

/// The moves of the mass table under way, stacked: each retarget adds a move
/// from the old target to the new one and leaves the moves already under way
/// running, so it goes on at the speed it had instead of starting again from a
/// standstill. Where it stands is the target and what's left of each move,
/// added up; each lands exactly, so it lands on its target.
#[derive(Clone, Copy, Debug)]
struct Mass {
    /// The class on the way up (to a bigger value), and on the way down.
    up: Class,
    down: Class,
    /// Where the newest move started, and where it stands now (without a jolt).
    from: f32,
    now: f32,
    /// The side of the target it came from (+1 above, −1 below, 0 none): it
    /// never goes past the target from there, but a Detent's own 8%.
    side: f32,
    /// The moves under way, oldest first.
    layers: [Layer; LAYERS],
    count: usize,
    /// It follows as light fades instead ([`Spring::decaying`]).
    decays: bool,
}

impl Mass {
    fn newest(&self) -> Option<&Layer> {
        self.layers[..self.count].last()
    }

    /// What's left of a move's way now: exactly nothing from its time on.
    fn left(&self, l: &Layer) -> f32 {
        if self.decays { l.d * mass::light(l.t) } else { l.d * (1.0 - l.mv.at(l.t)) }
    }

    /// When a move stops changing: its time (a decay's cut), and for the
    /// newest an impact's return.
    fn done_at(&self, l: &Layer, newest: bool) -> f32 {
        match (self.decays, newest) {
            (true, _) => LIGHT_CUT_MS,
            (false, true) => l.mv.still_ms(),
            (false, false) => l.mv.ms,
        }
    }

    /// Lets go of the moves that are over (what's left of them is exactly
    /// nothing): the older ones, and the newest too unless `keep_newest`
    /// (its impact and light go on after its time).
    fn prune(&mut self, keep_newest: bool) {
        let n = self.count;
        let mut kept = 0;
        for k in 0..n {
            let l = self.layers[k];
            let over = l.t >= if self.decays { LIGHT_CUT_MS } else { l.mv.ms };
            if !over || (keep_newest && k + 1 == n) {
                self.layers[kept] = l;
                kept += 1;
            }
        }
        self.count = kept;
    }

    /// What's left of the way, all the moves added up, and the same kept
    /// from going past the target (a Detent's 8% of the newest move aside).
    fn left_all(&self) -> (f32, f32) {
        let raw: f32 = self.layers[..self.count].iter().map(|l| self.left(l)).sum();
        let allow = self.newest().filter(|l| l.mv.class == Class::Detent).map_or(0.0, |l| l.d.abs() * DETENT_OVER);
        let kept = if raw * self.side < -allow { -allow * self.side } else { raw };
        (raw, kept)
    }
}

/// A jolt: out by `by` and back to rest over `ms` (real), once; or a
/// shake's strokes, each half the last and the other way.
#[derive(Clone, Copy, Debug)]
struct Jolt {
    by: f32,
    t: f32,
    ms: f32,
    strokes: u8,
}

impl Jolt {
    /// Its offset now: each stroke out and back as a Detent's overtravel
    /// (`27/4 · q · (1 − q)²`, at its peak a third of the way, landing at rest).
    fn offset(&self) -> f32 {
        let stroke = (self.t / self.ms).floor();
        if stroke >= f32::from(self.strokes) || self.t < 0.0 {
            return 0.0;
        }
        let q = self.t / self.ms - stroke;
        let by = self.by * (-0.5f32).powf(stroke);
        by * 27.0 / 4.0 * q * (1.0 - q) * (1.0 - q)
    }

    fn done(&self) -> bool {
        self.t >= self.ms * f32::from(self.strokes)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    preset: Preset,
    /// Closer than this to the target (and slower) counts as there.
    precision: f32,
    /// It keeps its own time: the theme's feel doesn't slow or soften it.
    own: bool,
    /// It moves as a class of the mass table instead.
    mass: Option<Mass>,
    /// A jolt under way, on a mass spring.
    jolt: Option<Jolt>,
}

impl Spring {
    pub fn new(value: f32, preset: Preset) -> Self {
        Self { value, velocity: 0.0, target: value, preset, precision: 0.05, own: false, mass: None, jolt: None }
    }

    /// A value moving as `class` of the mass table, whichever way it goes.
    pub fn mass(value: f32, class: Class) -> Self {
        Self::mass_both(value, class, class)
    }

    /// A value moving as a heavy body: a Heavy open on the way up (to a
    /// bigger value), a Heavy close on the way down.
    pub fn heavy(value: f32) -> Self {
        Self::mass_both(value, Class::HeavyOpen, Class::HeavyClose)
    }

    /// A value moving as `up` on the way up and `down` on the way down.
    pub fn mass_both(value: f32, up: Class, down: Class) -> Self {
        let layer = Layer { d: 0.0, t: f32::INFINITY, mv: Move::new(up) };
        let mass = Mass { up, down, from: value, now: value, side: 0.0, layers: [layer; LAYERS], count: 0, decays: false };
        Self { precision: 0.001, mass: Some(mass), ..Self::new(value, (0.0, 0.0)) }
    }

    /// A value that follows its target as light fades: what's left of the way
    /// decays with a 40 ms time constant and is gone at 120 ms (a level's
    /// ghost). At once in Calm.
    pub fn decaying(value: f32) -> Self {
        let mut s = Self::mass(value, Class::Light);
        if let Some(m) = &mut s.mass {
            m.decays = true;
        }
        s
    }

    /// A spring for a 0 to 1 value (a fade, a bar, a scale): it must come much
    /// closer before it counts as there, or a small change (a 2% volume step)
    /// would count as done before it moved and never be drawn.
    pub fn unit(value: f32, preset: Preset) -> Self {
        Self { precision: 0.001, ..Self::new(value, preset) }
    }

    /// The same spring, keeping its own time (see [`motion::Feel::tuned_own`]).
    pub fn own_time(self) -> Self {
        Self { own: true, ..self }
    }

    pub fn to(&mut self, target: f32) {
        let class = self.mass.map(|m| if target >= m.now { m.up } else { m.down });
        self.move_as(target, class);
    }

    /// To `target` as a move of `class` this once (a mass spring), not its
    /// own up or down class.
    ///
    /// A new target mid-move keeps the speed it has: the moves under way
    /// run on and a new one takes it from the old target to the new, so a
    /// quick re-hover or a fast dial doesn't stall. It never goes past the
    /// new target from the side it came from (it brakes there instead); a
    /// Detent's own 8% aside.
    pub fn move_as(&mut self, target: f32, class: Option<Class>) {
        if let Some(m) = &mut self.mass {
            // The same target: the move under way goes on.
            if target == self.target {
                return;
            }
            let mv = Move::new(class.unwrap_or(if target >= m.now { m.up } else { m.down }));
            // No time (a Press, or Calm): there at once.
            if mv.ms <= 0.0 {
                m.count = 0;
                m.from = target;
                m.now = target;
                self.value = target + self.jolt.map_or(0.0, |j| j.offset());
                self.target = target;
                return;
            }
            m.prune(false);
            let (raw, kept) = m.left_all();
            if raw != kept {
                // Held at the old target (it would have gone past): it
                // stands there, so what's under way is spent.
                m.count = 0;
            }
            // What's left of the way from the new target: where it stands now.
            let d = m.now - target - if m.count > 0 { raw } else { 0.0 };
            if m.count == LAYERS {
                // Fold the oldest into the new move, where it stands now.
                let oldest = m.layers[0];
                m.layers.copy_within(1.., 0);
                m.count -= 1;
                m.layers[m.count] = Layer { d: d + m.left(&oldest), t: 0.0, mv };
            } else {
                m.layers[m.count] = Layer { d, t: 0.0, mv };
            }
            m.count += 1;
            m.from = m.now;
            // The side it comes from; standing on the target, the side it's moving away from.
            m.side = if m.now != target { (m.now - target).signum() } else if self.velocity != 0.0 { -self.velocity.signum() } else { 0.0 };
        }
        self.target = target;
    }

    /// Jumps straight to `value` (no animation).
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
        if let Some(m) = &mut self.mass {
            *m = Mass { from: value, now: value, side: 0.0, count: 0, ..*m };
            self.jolt = None;
        }
    }

    /// Moves the whole thing by `by`, where it is, where it's going and
    /// the move under way alike: the same motion, somewhere else (a page
    /// renumbered as panes come and go).
    pub fn rebase(&mut self, by: f32) {
        self.value += by;
        self.target += by;
        if let Some(m) = &mut self.mass {
            m.from += by;
            m.now += by;
        }
    }

    /// A jolt (a mass spring's kick): out by `by` and back to rest within a
    /// Detent's time, once; never with reduced motion.
    pub fn jolt(&mut self, by: f32) {
        self.jolted(by, 1);
    }

    /// A shake ("no"): `strokes` strokes, the first out by `by` and each
    /// after half as far the other way, each a Detent's time; at rest after
    /// the last. Never with reduced motion.
    pub fn shake(&mut self, by: f32, strokes: u8) {
        self.jolted(by, strokes);
    }

    fn jolted(&mut self, by: f32, strokes: u8) {
        debug_assert!(self.mass.is_some(), "a jolt is for a mass spring");
        let ms = Move::lasting(Class::Detent, JOLT_MS).ms;
        if motion::calm() || ms <= 0.0 {
            return;
        }
        self.jolt = Some(Jolt { by, t: 0.0, ms, strokes });
    }

    /// The impact's overtravel now (device pixels, along the move): a Heavy
    /// open's whole pixel past its end for 33 ms; 0 for anything else.
    pub fn impact_px(&self) -> f32 {
        let Some(m) = self.mass.filter(|m| m.count == 1) else { return 0.0 };
        m.newest().map_or(0.0, |l| l.mv.impact_px(l.t) * (self.target - m.from).signum())
    }

    /// The light of the move under way now: a Heavy open's flash as it
    /// lands, a Detent's tick, decaying (0 on the way down, and for anything else).
    pub fn light(&self) -> f32 {
        let Some(m) = self.mass.filter(|m| m.count == 1 && self.target > m.from) else { return 0.0 };
        m.newest().map_or(0.0, |l| l.mv.light(l.t))
    }

    /// Advances by `dt` seconds (sub-stepped so long frames stay stable).
    pub fn step(&mut self, dt: f32) {
        if let Some(m) = &mut self.mass {
            let was = self.value;
            let ms = dt * 1000.0; // real time: a mass move, the feel in its time
            for l in &mut m.layers[..m.count] {
                l.t += ms;
            }
            m.prune(true);
            m.now = self.target + m.left_all().1;
            let jolt = self.jolt.as_mut().map_or(0.0, |j| {
                j.t += ms;
                j.offset()
            });
            if self.jolt.is_some_and(|j| j.done()) {
                self.jolt = None;
            }
            self.value = m.now + jolt;
            self.velocity = if dt > 0.0 { (self.value - was) / dt } else { 0.0 };
            if self.settled() {
                self.velocity = 0.0;
            }
            return;
        }
        let feel = motion::feel();
        let (stiffness, damping) = if self.own { feel.tuned_own(self.preset) } else { feel.tuned(self.preset) };
        let steps = (dt / 0.004).ceil().max(1.0) as u32;
        let h = dt / steps as f32;
        for _ in 0..steps {
            let force = -stiffness * (self.value - self.target) - damping * self.velocity;
            self.velocity += force * h;
            self.value += self.velocity * h;
        }
        // Land exactly, so the last frame drawn is the target itself.
        if self.settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }

    pub fn settled(&self) -> bool {
        if let Some(m) = &self.mass {
            let n = m.count;
            return m.layers[..n].iter().enumerate().all(|(k, l)| l.t >= m.done_at(l, k + 1 == n)) && self.jolt.is_none();
        }
        (self.value - self.target).abs() < self.precision && self.velocity.abs() < self.precision
    }

    /// The farthest it can still swing from its target, from all it has
    /// left (where it is and how fast it goes, as one energy): damping only
    /// takes from that, so it never goes further out than this again.
    pub fn reach(&self) -> f32 {
        if let Some(m) = &self.mass {
            if self.settled() {
                return 0.0;
            }
            // Each move's way left only shrinks (a Detent's 8% past aside).
            let left: f32 = m.layers[..m.count].iter().map(|l| m.left(l).abs() + if l.mv.class == Class::Detent { l.d.abs() * DETENT_OVER } else { 0.0 }).sum();
            return left + self.jolt.map_or(0.0, |j| j.by.abs());
        }
        let feel = motion::feel();
        let (stiffness, _) = if self.own { feel.tuned_own(self.preset) } else { feel.tuned(self.preset) };
        let x = self.value - self.target;
        (x * x + self.velocity * self.velocity / stiffness.max(1.0)).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::super::motion::{CONTENT, SHAPE};
    use super::*;

    #[test]
    fn settles_on_target_with_a_small_overshoot() {
        let mut s = Spring::new(0.0, SHAPE);
        s.to(100.0);
        let mut peak: f32 = 0.0;
        for _ in 0..240 {
            s.step(1.0 / 120.0);
            peak = peak.max(s.value);
        }
        assert!(s.settled(), "{s:?}");
        assert!(peak > 100.5 && peak < 115.0, "overshoot {peak}");
    }

    #[test]
    fn a_small_step_on_a_bar_is_animated_and_lands_exactly() {
        // A 2% volume step: not "there" until it has moved.
        let mut s = Spring::unit(0.50, CONTENT);
        s.to(0.52);
        assert!(!s.settled());
        let mut frames = 0;
        while !s.settled() && frames < 120 {
            s.step(1.0 / 60.0);
            frames += 1;
        }
        assert!(frames > 3 && frames < 60, "{frames} frames");
        assert_eq!(s.value, 0.52);
    }

    /// Its reach bounds every swing still to come, a bounce's included.
    #[test]
    fn its_reach_bounds_every_swing_to_come() {
        let mut s = Spring::new(0.0, super::super::motion::DETENT);
        s.to(1.0);
        for k in 0..120 {
            s.step(1.0 / 120.0);
            let reach = s.reach();
            let mut ahead = s;
            for _ in 0..240 {
                ahead.step(1.0 / 120.0);
                assert!((ahead.value - ahead.target).abs() <= reach + 1e-4, "frame {k}: {} past a reach of {reach}", ahead.value - ahead.target);
            }
        }
    }

    /// A mass spring moves as its class: on its target exactly on its time and
    /// still after; a new target starts the class again from where it stands; a
    /// heavy one goes up as a Heavy open (its impact a pixel past, for 33 ms)
    /// and down as a Heavy close; in each feel's times; Calm is there at once.
    #[test]
    fn a_mass_spring_lands_on_its_time_with_nothing_after() {
        use super::super::mass::{Class, IMPACT_MS, Move};
        use nightsky_theme::Motion;
        for motion in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
            motion::set_feel(motion, false);
            for class in [Class::Medium, Class::Light, Class::Detent] {
                let mut s = Spring::mass(0.0, class);
                s.to(10.0);
                let ms = Move::new(class).ms;
                let mut seen = Vec::new();
                for _ in 0..(ms as usize + 50) {
                    s.step(0.001);
                    seen.push(s.value);
                }
                let at = ms.round() as usize - 1;
                assert!(seen[..at - 1].iter().all(|&v| v != 10.0 || class == Class::Detent), "{motion:?} {class:?}: not there before its time");
                assert!(seen[at + 1..].iter().all(|&v| v == 10.0), "{motion:?} {class:?}: there on its time ({ms} ms), and still: {:?}", &seen[at - 2..at + 3]);
                assert!(s.settled());
                let most = seen.iter().fold(0.0f32, |m, &v| m.max(v));
                if class == Class::Detent {
                    assert!((most - 10.8).abs() < 0.05, "{motion:?}: a Detent 8% past: {most}");
                } else {
                    assert!(most <= 10.0, "{motion:?} {class:?}: never past");
                }
            }
            // A new target: the class again from where it stands.
            let mut s = Spring::mass(0.0, Class::Medium);
            s.to(10.0);
            s.step(0.05);
            let was = s.value;
            s.to(0.0);
            s.step(0.0);
            assert_eq!(s.value, was, "{motion:?}: from where it stands, no jump");
            s.step((Move::new(Class::Medium).ms + 0.01) / 1000.0);
            assert_eq!(s.value, 0.0);
            // Heavy: up as a Heavy open with its impact, down as a Heavy close.
            let mut h = Spring::heavy(0.0);
            h.to(1.0);
            let open = Move::new(Class::HeavyOpen);
            h.step((open.ms + 0.01) / 1000.0);
            assert_eq!(h.value, 1.0);
            assert_eq!(h.impact_px(), if motion == Motion::Glide { 0.0 } else { 1.0 }, "{motion:?}: the impact");
            assert!(!h.settled() || motion == Motion::Glide, "{motion:?}: not still until the impact is back");
            h.step((IMPACT_MS + 0.01) / 1000.0);
            assert_eq!(h.impact_px(), 0.0);
            assert!(h.settled());
            h.to(0.0);
            let close = Move::new(Class::HeavyClose).ms;
            h.step(close * 0.5 / 1000.0);
            assert!((h.value - 0.75).abs() < 1e-3, "{motion:?}: eased in (p²): {}", h.value);
            h.step((close * 0.5 + 0.01) / 1000.0);
            assert_eq!(h.value, 0.0);
            assert_eq!(h.impact_px(), 0.0, "no impact on the way down");
        }
        motion::set_feel(Motion::Snap, true);
        let mut s = Spring::heavy(0.0);
        s.to(1.0);
        assert_eq!(s.value, 1.0, "Calm: there at once");
        assert!(s.settled());
        s.jolt(5.0);
        s.step(0.01);
        assert_eq!(s.value, 1.0, "Calm: no jolt");
        motion::set_feel(Motion::Snap, false);
    }

    /// A jolt goes out once and comes back to rest by a Detent's time, with no
    /// swing after; a shake's strokes go each way in turn, each half the last,
    /// and stand after the last.
    #[test]
    fn a_jolt_goes_out_once_and_a_shake_says_no() {
        use super::super::mass::{Class, Move};
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let detent = Move::new(Class::Detent).ms;
        let mut s = Spring::heavy(40.0);
        s.jolt(-6.0);
        let mut seen = Vec::new();
        for _ in 0..(detent as usize + 40) {
            s.step(0.001);
            seen.push(s.value - 40.0);
        }
        let low = seen.iter().fold(0.0f32, |m, &v| m.min(v));
        assert!((low + 6.0).abs() < 0.05, "out by its 6 DIPs: {low}");
        assert!(seen.iter().all(|&v| v <= 1e-6), "one way only: no swing back past rest");
        assert!(seen[detent as usize..].iter().all(|&v| v == 0.0), "at rest by {detent} ms");
        assert!(s.settled());
        // The shake: right, left, right, each half the last.
        let mut s = Spring::heavy(0.0);
        s.shake(12.0, 3);
        let mut seen = Vec::new();
        for _ in 0..(3 * detent as usize + 40) {
            s.step(0.001);
            seen.push(s.value);
        }
        let stroke = |k: usize| seen[k * detent as usize..(k + 1) * detent as usize].iter().fold(0.0f32, |m, &v| if v.abs() > m.abs() { v } else { m });
        let (a, b, c) = (stroke(0), stroke(1), stroke(2));
        assert!((a - 12.0).abs() < 0.1 && (b + 6.0).abs() < 0.1 && (c - 3.0).abs() < 0.1, "right, left, right, halving: {a} {b} {c}");
        assert!(seen[3 * detent as usize..].iter().all(|&v| v == 0.0) && s.settled(), "and it stands");
    }

    /// A decaying spring follows as light fades: what's left of the way is
    /// e^(−t/40) of it, nothing at 120 ms, settled then; up or down alike, and
    /// at once in Calm. A Heavy open's light is its flash as it lands,
    /// decaying; nothing on the way down.
    #[test]
    fn a_decaying_spring_follows_as_light_and_a_heavy_one_lights_as_it_lands() {
        use super::super::mass::{Class, LIGHT_CUT_MS, Move};
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let mut s = Spring::decaying(0.8);
        s.to(0.2);
        for _ in 0..40 {
            s.step(0.001);
        }
        assert!((s.value - (0.2 + 0.6 * (-1.0f32).exp())).abs() < 1e-3, "{}", s.value);
        assert!(!s.settled());
        for _ in 40..LIGHT_CUT_MS as u32 {
            s.step(0.001);
        }
        s.step(0.0001);
        assert!(s.value == 0.2 && s.settled(), "{}", s.value);
        motion::set_feel(nightsky_theme::Motion::Snap, true);
        let mut calm = Spring::decaying(0.8);
        calm.to(0.2);
        assert_eq!(calm.value, 0.2);
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let heavy = Move::new(Class::HeavyOpen);
        let mut h = Spring::heavy(0.0);
        h.to(1.0);
        for _ in 1..heavy.ms as u32 {
            h.step(0.001);
            assert_eq!(h.light(), 0.0, "no light on its way");
        }
        h.step(0.001);
        h.step(0.001);
        assert!(h.light() > 0.95, "its flash as it lands: {}", h.light());
        for _ in 0..LIGHT_CUT_MS as u32 {
            h.step(0.001);
        }
        assert_eq!(h.light(), 0.0, "gone by the cut");
        h.to(0.0);
        for _ in 0..200 {
            h.step(0.001);
            assert_eq!(h.light(), 0.0, "nothing on the way down");
        }
    }

    /// A mass spring is moved only through its own calls: a glide from where a
    /// thing was drawn is a snap there and a move home, and a renumbered page
    /// moves the move under way with it, not jumping.
    #[test]
    fn a_mass_spring_glides_from_a_snap_and_rebases_mid_move() {
        use super::super::mass::{Class, Move};
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let medium = Move::new(Class::Medium).ms;
        // A glide home: snapped to where it was, then on its way.
        let mut s = Spring::mass(0.0, Class::Medium);
        s.snap(-46.0);
        s.to(0.0);
        s.step(medium * 0.5 / 1000.0);
        assert!(s.value < 0.0 && s.value > -46.0, "on its way home: {}", s.value);
        s.step((medium * 0.5 + 0.01) / 1000.0);
        assert_eq!(s.value, 0.0);
        // Rebased halfway: the same move, 300 further on.
        let (mut a, mut b) = (Spring::mass(0.0, Class::Medium), Spring::mass(0.0, Class::Medium));
        a.to(300.0);
        b.to(300.0);
        a.step(medium * 0.4 / 1000.0);
        b.step(medium * 0.4 / 1000.0);
        b.rebase(300.0);
        assert_eq!(b.value, a.value + 300.0, "no jump");
        for _ in 0..4 {
            a.step(medium * 0.2 / 1000.0);
            b.step(medium * 0.2 / 1000.0);
            assert!((b.value - (a.value + 300.0)).abs() < 1e-3, "the same move: {} {}", a.value, b.value);
        }
        assert_eq!(b.value, 600.0);
    }

    /// Steps `s` by 1 ms `n` times, giving each value.
    fn run(s: &mut Spring, n: usize) -> Vec<f32> {
        (0..n)
            .map(|_| {
                s.step(0.001);
                s.value
            })
            .collect()
    }

    /// A new target mid-move keeps the speed it has: no stall (it restarted
    /// from a standstill before), no jump, and it still lands exactly on the
    /// new target on time, in every feel.
    #[test]
    fn a_retarget_keeps_its_speed_and_lands_exactly() {
        use super::super::mass::{Class, Move};
        use nightsky_theme::Motion;
        for motion in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
            motion::set_feel(motion, false);
            for class in [Class::Medium, Class::Light, Class::HeavyOpen] {
                let ms = Move::new(class).ms;
                let mut s = Spring::mass(0.0, class);
                s.to(100.0);
                run(&mut s, (ms * 0.4) as usize);
                let (was, v0) = (s.value, s.velocity);
                assert!(v0 > 100.0, "{motion:?} {class:?}: under way: {v0}");
                s.to(200.0);
                s.step(0.0);
                assert!((s.value - was).abs() < 1e-3, "{motion:?} {class:?}: no jump: {} from {was}", s.value);
                // Through the first half of the new move it never slows to a stall.
                let seen = run(&mut s, (ms * 0.5) as usize);
                let slowest = seen.windows(2).map(|w| (w[1] - w[0]) * 1000.0).fold(f32::INFINITY, f32::min);
                assert!(slowest > v0 * 0.3, "{motion:?} {class:?}: kept its speed: {slowest} of {v0}");
                let rest = run(&mut s, ms as usize + 50);
                assert!(rest.iter().chain(&seen).all(|&v| v <= 200.0), "{motion:?} {class:?}: never past");
                assert_eq!(s.value, 200.0, "{motion:?} {class:?}: there exactly");
                assert!(s.settled());
            }
        }
        motion::set_feel(Motion::Snap, false);
    }

    /// It never carries past a new target just ahead: it brakes there and
    /// stands. Turned back, it slows, comes back, and never goes past the new
    /// target either. A Detent still goes its own 8% past.
    #[test]
    fn a_retarget_never_carries_past_the_new_target() {
        use super::super::mass::{Class, Move};
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let medium = Move::new(Class::Medium).ms;
        // Just ahead, at full speed.
        let mut s = Spring::mass(0.0, Class::Medium);
        s.to(100.0);
        run(&mut s, (medium * 0.5) as usize);
        let ahead = s.value + 2.0;
        s.to(ahead);
        let seen = run(&mut s, medium as usize + 50);
        assert!(seen.iter().all(|&v| v <= ahead), "never past {ahead}: {:?}", seen.iter().fold(0.0f32, |m, &v| m.max(v)));
        assert_eq!(s.value, ahead);
        assert!(s.settled());
        // On the target itself, still moving: it stands there.
        let mut s = Spring::mass(0.0, Class::Medium);
        s.to(100.0);
        run(&mut s, (medium * 0.5) as usize);
        let here = s.value;
        s.to(here);
        assert!(run(&mut s, medium as usize + 50).iter().all(|&v| v <= here) && s.value == here);
        // Turned back: on a little the way it was going, then back, never below.
        let mut s = Spring::mass(0.0, Class::Medium);
        s.to(100.0);
        run(&mut s, (medium * 0.5) as usize);
        let was = s.value;
        let back = was - 20.0;
        s.to(back);
        let seen = run(&mut s, medium as usize + 50);
        assert!(seen[0] > was, "its speed carries on at first: {} from {was}", seen[0]);
        assert!(seen.iter().all(|&v| v >= back), "never below {back}");
        assert_eq!(s.value, back);
        // A Detent's own overshoot stays.
        let mut s = Spring::mass(0.0, Class::Detent);
        s.to(10.0);
        let most = run(&mut s, 200).iter().fold(0.0f32, |m, &v| m.max(v));
        assert!((most - 10.8).abs() < 0.05, "a Detent 8% past: {most}");
    }

    /// The same target leaves the move under way alone; a Press mid-move, or
    /// Calm, is there at once.
    #[test]
    fn the_same_target_is_nothing_and_a_press_is_at_once() {
        use super::super::mass::{Class, Move};
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let medium = Move::new(Class::Medium).ms;
        let (mut a, mut b) = (Spring::mass(0.0, Class::Medium), Spring::mass(0.0, Class::Medium));
        a.to(50.0);
        b.to(50.0);
        run(&mut a, 40);
        run(&mut b, 40);
        b.to(50.0);
        assert_eq!(run(&mut a, medium as usize), run(&mut b, medium as usize), "the same move");
        let mut s = Spring::mass(0.0, Class::Medium);
        s.to(50.0);
        run(&mut s, 40);
        s.move_as(80.0, Some(Class::Press));
        assert!(s.value == 80.0 && s.settled(), "a Press: there at once");
        s.to(0.0);
        run(&mut s, 40);
        motion::set_feel(nightsky_theme::Motion::Snap, true);
        s.to(30.0);
        assert!(s.value == 30.0, "Calm: there at once, mid-move: {}", s.value);
        s.step(0.016);
        assert!(s.value == 30.0 && s.settled());
        motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    /// The same moves, retargets and all, stand in the same place at the same
    /// moment at 60, 144 and 240 Hz.
    #[test]
    fn retargets_are_the_same_at_any_refresh_rate() {
        use super::super::mass::Class;
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        // Every 1/12 s is a whole frame at all three: retarget there, and look there.
        let at = |hz: usize| {
            let mut s = Spring::mass(0.0, Class::Medium);
            let per = hz / 12;
            let mut seen = Vec::new();
            for (k, target) in [100.0, 40.0, 160.0, 160.0, 160.0, 160.0].into_iter().enumerate() {
                s.to(target);
                for _ in 0..per {
                    s.step(1.0 / hz as f32);
                }
                seen.push((k, s.value));
            }
            seen
        };
        let (a, b, c) = (at(60), at(144), at(240));
        for k in 0..a.len() {
            let (x, y, z) = (a[k].1, b[k].1, c[k].1);
            assert!((x - y).abs() < 0.01 && (x - z).abs() < 0.01, "at {}/12 s: {x} {y} {z}", k + 1);
        }
        assert_eq!(a.last().unwrap().1, 160.0);
    }

    /// Quick retargets past the four moves it keeps fold the oldest in without
    /// a jump, and it still lands exactly; its reach bounds every swing to come
    /// throughout.
    #[test]
    fn quick_retargets_fold_without_a_jump() {
        use super::super::mass::Class;
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        for class in [Class::Medium, Class::Detent, Class::HeavyOpen] {
            let mut s = Spring::mass(0.0, class);
            for (k, target) in [30.0, 60.0, 90.0, 20.0, 120.0, 150.0, 140.0].into_iter().enumerate() {
                s.to(target);
                let was = s.value;
                s.step(0.0);
                assert!((s.value - was).abs() < 1e-3, "{class:?} retarget {k}: no jump: {} from {was}", s.value);
                for _ in 0..12 {
                    s.step(0.001);
                    let reach = s.reach();
                    let mut ahead = s;
                    for _ in 0..300 {
                        ahead.step(0.001);
                        assert!((ahead.value - ahead.target).abs() <= reach + 1e-3, "{class:?} retarget {k}: {} past a reach of {reach}", ahead.value - ahead.target);
                    }
                }
            }
            run(&mut s, 400);
            assert!(s.value == 140.0 && s.settled(), "{class:?}: {}", s.value);
        }
    }

    /// A plain spring keeps its speed through a retarget already; it differs a
    /// little between refresh rates (the 4 ms sub-steps): measured 0.89 DIP at
    /// most on a 100 DIP move turned back to 40, under a DIP.
    #[test]
    fn a_plain_spring_differs_little_between_refresh_rates() {
        let at = |hz: usize| {
            let mut s = Spring::new(0.0, SHAPE);
            s.to(100.0);
            let mut seen = Vec::new();
            for k in 0..12 {
                if k == 2 {
                    s.to(40.0);
                }
                for _ in 0..hz / 12 {
                    s.step(1.0 / hz as f32);
                }
                seen.push(s.value);
            }
            seen
        };
        let (a, b, c) = (at(60), at(144), at(240));
        let most = (0..a.len()).map(|k| (a[k] - b[k]).abs().max((a[k] - c[k]).abs())).fold(0.0f32, f32::max);
        eprintln!("a plain spring, 60/144/240 Hz: at most {most} apart");
        assert!(most < 1.0, "{most}");
    }

    #[test]
    fn content_springs_barely_overshoot() {
        let mut s = Spring::new(0.0, CONTENT);
        s.to(1.0);
        let mut peak: f32 = 0.0;
        for _ in 0..120 {
            s.step(1.0 / 60.0);
            peak = peak.max(s.value);
        }
        assert!(peak < 1.03, "{peak}");
    }
}
