//! One look turning into another: colours go over in steps few enough that the
//! dock and panels redraw only when something has moved; what can't be halfway
//! (a font, a shape) is there from the first. A wallpaper change takes the
//! theme along over its own time, when the theme follows the wallpaper.

use std::time::{Duration, Instant};

use super::looks::Looks;

/// Steps from one look to the other: plenty for a tint that moves.
const STEPS: u32 = 24;
/// A change of theme, or of the song whose cover it follows.
pub const THEME_MS: u32 = 360;

pub struct Morph {
    from: Looks,
    to: Looks,
    start: Instant,
    over: Duration,
    /// The step last painted.
    painted: Option<u32>,
}

impl Morph {
    pub fn new(from: Looks, to: Looks, ms: u32, start: Instant) -> Self {
        Self { from, to, start, over: Duration::from_millis(u64::from(ms.max(1))), painted: None }
    }

    fn step_at(&self, now: Instant) -> u32 {
        let t = (now.saturating_duration_since(self.start).as_secs_f32() / self.over.as_secs_f32()).clamp(0.0, 1.0);
        // Eased in and out, as the transitions are.
        let e = t * t * (3.0 - 2.0 * t);
        (e * STEPS as f32).round() as u32
    }

    /// The look now, when it has moved a step since it was last painted.
    pub fn next(&mut self, now: Instant) -> Option<Looks> {
        if now < self.start {
            return None;
        }
        let step = self.step_at(now);
        if self.painted == Some(step) {
            return None;
        }
        self.painted = Some(step);
        Some(if step == STEPS { self.to.clone() } else { Looks::between(&self.from, &self.to, step as f32 / STEPS as f32) })
    }

    /// Where it's going.
    pub fn to(&self) -> &Looks {
        &self.to
    }

    /// It has reached the new look and painted it.
    pub fn done(&self) -> bool {
        self.painted == Some(STEPS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn looks() -> (Looks, Looks) {
        let look = |id: &str| Looks::alike(Arc::new(nightsky_theme::by_id(id)));
        (look("graphite"), look("washi"))
    }

    #[test]
    fn it_goes_from_the_old_look_to_the_new_in_steps() {
        let t0 = Instant::now();
        let (a, b) = looks();
        let mut m = Morph::new(a.clone(), b.clone(), 1000, t0);
        let first = m.next(t0).expect("the first step");
        assert_eq!((first.all().ink, first.all().font_ui.as_str()), (a.all().ink, b.all().font_ui.as_str()));
        assert_eq!(m.next(t0), None, "nothing moved");
        let half = m.next(t0 + Duration::from_millis(500)).expect("halfway");
        assert_eq!(half.all().ink, nightsky_theme::mix(b.all().ink, a.all().ink, 0.5));
        assert!(!m.done());
        assert_eq!(m.next(t0 + Duration::from_millis(1200)), Some(b));
        assert!(m.done());
        assert_eq!(m.next(t0 + Duration::from_millis(1300)), None);
    }

    #[test]
    fn one_for_later_waits_for_its_time() {
        let t0 = Instant::now();
        let (a, b) = looks();
        let mut m = Morph::new(a, b.clone(), 300, t0 + Duration::from_millis(500));
        assert_eq!(m.next(t0 + Duration::from_millis(499)), None);
        assert!(!m.done() && m.next(t0 + Duration::from_millis(500)).is_some());
        assert_eq!(m.next(t0 + Duration::from_millis(800)), Some(b));
    }

    #[test]
    fn steps_are_few() {
        let t0 = Instant::now();
        let (a, b) = looks();
        let mut m = Morph::new(a, b, 800, t0);
        let painted = (0..=200).filter(|k| m.next(t0 + Duration::from_millis(k * 5)).is_some()).count();
        assert!(painted <= STEPS as usize + 1, "{painted}");
    }
}
