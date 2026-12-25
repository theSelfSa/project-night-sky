//! The designs' movement: CSS's curves, and a piece of the picture that goes
//! one way when the screen opens and another when it comes back.

/// `cubic-bezier(x1, y1, x2, y2)`.
#[derive(Clone, Copy, Debug)]
pub struct Curve(pub f32, pub f32, pub f32, pub f32);

pub const LINEAR: Curve = Curve(0.0, 0.0, 1.0, 1.0);
pub const EASE: Curve = Curve(0.25, 0.1, 0.25, 1.0);
pub const EASE_IN_OUT: Curve = Curve(0.42, 0.0, 0.58, 1.0);
/// The three curves most of the designs move by.
pub const HEAVY: Curve = Curve(0.7, 0.0, 0.25, 1.0);
pub const OUT: Curve = Curve(0.16, 0.9, 0.2, 1.0);
pub const OFF: Curve = Curve(0.6, 0.0, 0.9, 0.4);

impl Curve {
    pub fn at(self, x: f32) -> f32 {
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        let bez = |a: f32, b: f32, t: f32| {
            let u = 1.0 - t;
            3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
        };
        // x grows with t, so halving finds it; 20 steps are past f32's need here.
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..20 {
            let mid = (lo + hi) * 0.5;
            if bez(self.0, self.2, mid) < x { lo = mid } else { hi = mid }
        }
        bez(self.1, self.3, (lo + hi) * 0.5)
    }
}

/// One transition: how long, after how long, by which curve.
#[derive(Clone, Copy, Debug)]
pub struct Move(pub f32, pub f32, pub Curve);

impl Move {
    pub fn at(self, seconds: f32) -> f32 {
        if self.0 <= 0.0 { if seconds >= self.1 { 1.0 } else { 0.0 } } else { self.2.at((seconds - self.1) / self.0) }
    }
}

/// A piece's way out when the screen opens, and its way back.
#[derive(Clone, Copy, Debug)]
pub struct Turn {
    pub out: Move,
    pub back: Move,
}

pub const fn turn(out: Move, back: Move) -> Turn {
    Turn { out, back }
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_and_end_where_they_should() {
        for c in [LINEAR, EASE, EASE_IN_OUT, HEAVY, OUT, OFF] {
            assert_eq!((c.at(-1.0), c.at(0.0), c.at(1.0), c.at(2.0)), (0.0, 0.0, 1.0, 1.0));
            let mut last = 0.0;
            for i in 1..100 {
                let y = c.at(i as f32 / 100.0);
                assert!(y >= last - 1e-4, "{c:?} goes back at {i}");
                last = y;
            }
        }
    }

    #[test]
    fn curves_match_a_browser() {
        // Chrome's `ease` at a half, and its ease-in-out there.
        assert!((EASE.at(0.5) - 0.8024).abs() < 0.001);
        assert!((EASE_IN_OUT.at(0.5) - 0.5).abs() < 0.001);
        assert!((LINEAR.at(0.3) - 0.3).abs() < 0.001);
    }

    #[test]
    fn moves_wait_and_end() {
        let m = Move(0.5, 0.2, LINEAR);
        assert_eq!((m.at(0.1), m.at(0.7)), (0.0, 1.0));
        assert!((m.at(0.45) - 0.5).abs() < 0.001);
        assert_eq!((Move(0.0, 0.2, LINEAR).at(0.1), Move(0.0, 0.2, LINEAR).at(0.2)), (0.0, 1.0));
    }
}
