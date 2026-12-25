// Adapted from skwd-wall by liixini (MIT), src/frontend/animation/{animation,motion}.rs
// and src/frontend/nav/nav.rs at commit 79fdbd6bc43084b38d4388280468c8f4d6f052cc.
//! The picker's motion: easing curves, tweens and timed approaches, and
//! the three tiers (fast, standard, slow) the views move on.
//!
//! One spring system: skwd-wall's own `Spring` is not ported. Every spring
//! in the picker is the island's [`Spring`], made here from a tier's time
//! (critically damped at that time, as skwd-wall's `for_duration_ms` made
//! its own) and stepped in the theme's feel, so Calm takes the bounce out
//! and a quick or heavy theme reaches the picker too. Retargeting one keeps
//! its speed ([`Spring::to`] leaves the velocity alone), which is what the
//! camera needs when a held key or a fast dial turn skims.

use crate::island::spring::Spring;

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A first-order approach's share of the way covered in `dt` seconds.
pub fn approach_k(dt: f32, tau: f32) -> f32 {
    1.0 - (-dt.min(0.05) / tau.max(1e-6)).exp()
}

const SOLVE_STEPS: usize = 8;
const SOLVE_EPSILON: f32 = 1e-5;
const SOLVE_HALVES: usize = 24;
const CUBIC: f32 = 3.0;

/// A CSS-style cubic Bézier easing curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bezier(pub f32, pub f32, pub f32, pub f32);

impl Bezier {
    fn axis(t: f32, first: f32, second: f32) -> f32 {
        let rest = 1.0 - t;
        CUBIC * rest * rest * t * first + CUBIC * rest * t * t * second + t * t * t
    }

    fn slope(t: f32, first: f32, second: f32) -> f32 {
        let rest = 1.0 - t;
        CUBIC * (rest * rest * first + 2.0 * rest * t * (second - first) + t * t * (1.0 - second))
    }

    pub fn at(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        if x <= 0.0 || x >= 1.0 {
            return x;
        }
        let Self(x1, y1, x2, y2) = self;
        let mut t = x;
        for _ in 0..SOLVE_STEPS {
            let error = Self::axis(t, x1, x2) - x;
            if error.abs() < SOLVE_EPSILON {
                return Self::axis(t, y1, y2);
            }
            let slope = Self::slope(t, x1, x2);
            if slope.abs() < SOLVE_EPSILON {
                break;
            }
            t = (t - error / slope).clamp(0.0, 1.0);
        }
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..SOLVE_HALVES {
            t = f32::midpoint(low, high);
            if Self::axis(t, x1, x2) < x {
                low = t;
            } else {
                high = t;
            }
        }
        Self::axis(t, y1, y2)
    }
}

/// How quick a move is: skwd-wall's three motion tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Fast,
    Standard,
    Slow,
}

impl Tier {
    /// Its time (ms, the theme's feel applied by the spring itself).
    pub fn ms(self) -> f32 {
        match self {
            Tier::Fast => 180.0,
            Tier::Standard => 250.0,
            Tier::Slow => 450.0,
        }
    }

    /// The first-order approach's time constant for this tier (seconds).
    pub fn tau(self) -> f32 {
        self.ms() / 4000.0
    }
}

/// A spring's stiffness and damping that settles in about `ms` with
/// damping ratio `zeta` (1: critically damped, below 1 a wobble): ω is
/// skwd-wall's 6.64 / T, so 5 % is reached in about `ms`.
pub fn preset(ms: f32, zeta: f32) -> (f32, f32) {
    let omega = 6.64 / (ms.max(1.0) / 1000.0);
    (omega * omega, 2.0 * omega * zeta.max(0.05))
}

/// A spring at `x` that moves in `ms`.
pub fn spring_ms(x: f32, ms: f32) -> Spring {
    Spring::new(x, preset(ms, 1.0))
}

/// A spring at `x` that moves as `tier`.
pub fn spring(x: f32, tier: Tier) -> Spring {
    spring_ms(x, tier.ms())
}

/// A 0 to 1 spring (a fade, a selection) that moves as `tier`: it comes much
/// closer before it counts as there.
pub fn unit(x: f32, tier: Tier) -> Spring {
    Spring::unit(x, preset(tier.ms(), 1.0))
}

/// A 0 to 1 spring that moves in `ms`.
pub fn unit_ms(x: f32, ms: f32) -> Spring {
    Spring::unit(x, preset(ms, 1.0))
}

/// The same spring with damping ratio `zeta` at `ms`, keeping where it is,
/// where it goes and how fast (skwd-wall's `set_zeta`).
pub fn rezeta(s: &mut Spring, ms: f32, zeta: f32) {
    let mut next = Spring::new(s.value, preset(ms, zeta));
    next.velocity = s.velocity;
    next.target = s.target;
    *s = next;
}

/// Keeps a span (`item_top`, `item_h`) inside a view of `view_h` that a
/// spring scrolls: true when it had to move.
pub fn follow(spring: &mut Spring, item_top: f32, item_h: f32, view_h: f32, bounds: std::ops::RangeInclusive<f32>) -> bool {
    let (lo, hi) = bounds.into_inner();
    if item_top < spring.target {
        spring.to(item_top.clamp(lo, hi));
        true
    } else if item_top + item_h > spring.target + view_h {
        spring.to((item_top + item_h - view_h).clamp(lo, hi));
        true
    } else {
        false
    }
}

/// A long jump: start `reach` short of the target, so it glides in rather
/// than flying across everything.
pub fn land(spring: &mut Spring, target: f32, reach: f32) {
    let gap = target - spring.value;
    if gap.abs() > reach {
        spring.snap(target - reach.copysign(gap));
    }
    spring.to(target);
}

/// Laps of `period` from `pos` to the nearest copy of it around `around`.
pub fn lap(pos: f32, around: f32, period: f32) -> f32 {
    ((around - pos) / period).round()
}

/// Moves a spring on a loop back into its first lap.
pub fn rebase(spring: &mut Spring, period: f32) {
    let shift = (spring.value / period).floor() * period;
    if shift != 0.0 {
        spring.rebase(-shift);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Spring, ms: f32) {
        for _ in 0..(ms / 4.0) as usize {
            s.step(0.004);
        }
    }

    #[test]
    fn a_tier_spring_settles_in_about_its_time() {
        crate::island::motion::set_feel(nightsky_theme::Motion::Snap, false);
        for tier in [Tier::Fast, Tier::Standard, Tier::Slow] {
            let mut s = spring(0.0, tier);
            s.to(100.0);
            run(&mut s, tier.ms());
            assert!((s.value - 100.0).abs() < 6.0, "{tier:?}: {}", s.value);
            // Settled (within 0.05 and slower than 0.05 a second) by three times
            // its time: e^-u (1 + u) of the way left, u = 6.64 t / T.
            run(&mut s, 2.0 * tier.ms());
            assert!(s.settled(), "{tier:?}");
        }
    }

    /// A retarget mid-move keeps the speed it has: a fast dial skims.
    #[test]
    fn a_retarget_keeps_its_speed() {
        crate::island::motion::set_feel(nightsky_theme::Motion::Snap, false);
        let mut s = spring(0.0, Tier::Standard);
        s.to(100.0);
        run(&mut s, 60.0);
        let v = s.velocity;
        assert!(v > 100.0);
        s.to(200.0);
        assert_eq!(s.velocity, v);
        let mut z = s;
        rezeta(&mut z, 250.0, 0.5);
        assert_eq!((z.value, z.velocity, z.target), (s.value, s.velocity, s.target));
    }

    #[test]
    fn calm_never_wobbles() {
        crate::island::motion::set_feel(nightsky_theme::Motion::Snap, true);
        let mut s = spring(0.0, Tier::Standard);
        rezeta(&mut s, 250.0, 0.3);
        s.to(100.0);
        let mut most = 0.0f32;
        for _ in 0..300 {
            s.step(0.004);
            most = most.max(s.value);
        }
        crate::island::motion::set_feel(nightsky_theme::Motion::Snap, false);
        assert!(most <= 100.01, "{most}");
    }

    #[test]
    fn a_long_jump_lands_from_close_by() {
        let mut s = spring(0.0, Tier::Standard);
        land(&mut s, 1000.0, 100.0);
        assert_eq!((s.value, s.target), (900.0, 1000.0));
        let mut s = spring(980.0, Tier::Standard);
        land(&mut s, 1000.0, 100.0);
        assert_eq!(s.value, 980.0);
    }

    #[test]
    fn bezier_ends_and_linear() {
        let linear = Bezier(0.25, 0.25, 0.75, 0.75);
        for x in [0.0, 0.2, 0.5, 0.9, 1.0] {
            assert!((linear.at(x) - x).abs() < 1e-3);
        }
        assert_eq!(Bezier(0.2, 0.8, 0.2, 1.0).at(1.0), 1.0);
    }
}
