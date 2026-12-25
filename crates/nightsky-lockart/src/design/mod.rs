//! The twelve designs, and what each of them has to be able to do.

use std::time::Duration;

use windows::Win32::Graphics::Direct2D::ID2D1PathGeometry1;
use windows::core::Result;

use crate::ease::{Curve, Turn};
use crate::kit::{Kit, Pen, Plate, View};
use crate::{Clock, Design, Facts, Layers, Moment, Next};

mod bridge;
mod depth;
mod dial;
mod dive;
mod flip;
mod hatch;
mod horizon;
mod launch;
mod neon;
mod paper;
pub mod parts;
mod quiet;
mod reactor;

/// What moves by itself does so thirty times a second.
const AMBIENT: Next = Next::In(Duration::from_millis(33));
/// Nothing moves until the minute does.
const REST: Next = Next::In(Duration::from_secs(60));

/// What stays on the screen once it's open, for a design whose pieces all
/// leave: its scene, as dark as it's to be, with no words and nothing that tells
/// the time. And how it comes.
pub struct Left(pub Plate, pub Turn);

pub trait Art {
    /// How long the opening lasts, and coming back.
    fn seconds(&self) -> (f32, f32);
    /// Draws anew whatever says something: once a minute at most.
    fn facts(&mut self, kit: &Kit, facts: &Facts) -> Result<()>;
    fn draw(&self, pen: &Pen, now: &Now) -> Next;
    /// None for a design whose scene never leaves. Not asked on a wallpaper,
    /// which stays itself.
    fn left(&self, _: &Kit) -> Result<Option<Left>> {
        Ok(None)
    }
}

/// How few units across the design can do with on an upright screen.
pub fn narrowest(design: Design) -> f32 {
    match design {
        Design::Depth | Design::Dive => 1240.0,
        Design::Hatch => 1040.0,
        Design::Quiet | Design::Paper => 900.0,
        Design::Reactor => 800.0,
        Design::Launch | Design::Horizon => 960.0,
        Design::Bridge => 1130.0,
        Design::Dial | Design::Neon | Design::Flip => 1280.0,
    }
}

/// Places the way in begins at: the middle of Dial's rings, Paper's sun, and
/// the end of Launch's tunnel with the shape of that round it.
pub fn dial_at(v: View) -> (f32, f32) {
    dial::middle(v)
}
pub fn paper_sun(v: View) -> (f32, f32) {
    paper::sun(v)
}
pub fn launch_end(kit: &Kit) -> Result<((f32, f32), ID2D1PathGeometry1)> {
    Ok((launch::middle(kit.view), kit.path(&launch::outline(0.335))?))
}

pub fn make(design: Design, kit: &Kit, layers: &Layers) -> Result<Box<dyn Art>> {
    Ok(match design {
        Design::Depth => Box::new(depth::Depth::new(kit, layers)?),
        Design::Hatch => Box::new(hatch::Hatch::new(kit, layers)?),
        Design::Dial => Box::new(dial::Dial::new(kit)?),
        Design::Paper => Box::new(paper::Paper::new(kit)?),
        Design::Neon => Box::new(neon::Neon::new(kit)?),
        Design::Reactor => Box::new(reactor::Reactor::new(kit)?),
        Design::Dive => Box::new(dive::Dive::new(kit)?),
        Design::Quiet => Box::new(quiet::Quiet::new(kit, layers)?),
        Design::Launch => Box::new(launch::Launch::new(kit)?),
        Design::Bridge => Box::new(bridge::Bridge::new(kit)?),
        Design::Flip => Box::new(flip::Flip::new(kit)?),
        Design::Horizon => Box::new(horizon::Horizon::new(kit)?),
    })
}

/// A moment as a design needs it.
pub struct Now {
    pub clock: Clock,
    pub time: f64,
    pub nudge: (f32, f32),
    pub hint: f32,
    /// Nothing moves by itself.
    pub still: bool,
    /// Seconds into the opening.
    open: Option<f32>,
    /// Seconds into coming on.
    shown: f32,
    lasts: f32,
}

impl Now {
    pub fn new(at: &Moment, clock: Clock, seconds: (f32, f32)) -> Now {
        let shown = if at.shown >= 1.0 { f32::MAX } else { at.shown.max(0.0) * seconds.1 };
        let mut now = Now { clock, time: at.time, nudge: at.nudge, hint: at.hint.clamp(0.0, 1.0), still: at.still, open: at.opening.map(|t| t.max(0.0)), shown, lasts: seconds.0 };
        now.hint *= 1.0 - now.go(crate::HINT_TURN);
        now
    }

    /// How far a piece has gone: 0 at rest, 1 when the screen is open. One cut
    /// short on its way back sets off from where it was.
    pub fn go(&self, t: Turn) -> f32 {
        let left = 1.0 - t.back.at(self.shown);
        left + (1.0 - left) * self.open.map_or(0.0, |s| t.out.at(s))
    }

    /// The time, standing still once the screen opens.
    pub fn held(&self) -> f64 {
        self.time - self.open.unwrap_or(0.0) as f64
    }

    /// Where a movement that repeats every `secs` is, 0 to 1. While the screen
    /// opens it runs on to its start, so that the last frame is always the same.
    pub fn cycle(&self, secs: f64) -> f32 {
        let part = |t: f64| (t / secs).rem_euclid(1.0) as f32;
        match self.open {
            None => part(self.time),
            Some(o) => {
                let from = part(self.time - o as f64);
                let p = Curve(0.3, 0.3, 0.6, 1.0).at(o / self.lasts);
                if p >= 1.0 { 0.0 } else { from + (1.0 - from) * p }
            }
        }
    }

    /// The same, there and back with `secs` each way: 0 to 1 to 0.
    pub fn sway(&self, secs: f64) -> f32 {
        1.0 - (self.cycle(secs * 2.0) * 2.0 - 1.0).abs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ease::{LINEAR, Move, turn};

    fn now(at: Moment) -> Now {
        Now::new(&at, Clock::default(), (1.0, 0.5))
    }

    #[test]
    fn a_piece_goes_and_comes_back() {
        let t = turn(Move(1.0, 0.0, LINEAR), Move(0.5, 0.0, LINEAR));
        let at = Moment::default();
        assert_eq!(now(at).go(t), 0.0);
        assert!((now(Moment { opening: Some(0.25), ..at }).go(t) - 0.25).abs() < 0.001);
        assert_eq!(now(Moment { opening: Some(9.0), ..at }).go(t), 1.0);
        assert_eq!(now(Moment { shown: 0.0, ..at }).go(t), 1.0);
        assert!((now(Moment { shown: 0.6, ..at }).go(t) - 0.4).abs() < 0.001);
        // Opened before it was all there: it sets off from where it is.
        assert!((now(Moment { shown: 0.6, opening: Some(0.0), ..at }).go(t) - 0.4).abs() < 0.001);
    }

    #[test]
    fn what_repeats_ends_where_it_began() {
        let at = Moment { time: 7.25, ..Moment::default() };
        assert!((now(at).cycle(2.0) - 0.625).abs() < 0.001);
        for time in [0.3, 7.25, 1000.9] {
            let end = now(Moment { time: time + 1.0, opening: Some(1.0), ..at });
            assert_eq!((end.cycle(2.0), end.sway(3.0)), (0.0, 0.0));
            // And it doesn't jump as the opening starts.
            let (before, after) = (now(Moment { time, ..at }), now(Moment { time, opening: Some(0.0), ..at }));
            assert!((before.cycle(2.0) - after.cycle(2.0)).abs() < 0.001);
        }
    }
}
