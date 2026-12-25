//! Project Night Sky's desktop widgets without the drawing: what there is to choose
//! from ([`kinds`]), every option and its limits ([`options`]), how a widget
//! takes its colours from the wallpaper ([`tone`]), where widgets go and how
//! they are edited ([`board`], [`edit`]), and what is kept on disk ([`file`],
//! [`moving`]). No Windows calls: text is measured by whoever draws it.
//!
//! Everything is laid out in a *scene*: the screen, scaled so that the
//! smaller of its sides, as 1600 × 1000 sees them, is always the same length.
//! A desktop therefore looks the same on any size of screen and any scale.

pub mod board;
pub mod colour;
pub mod edit;
pub mod file;
pub mod kinds;
pub mod moving;
pub mod options;
pub mod picture;
pub mod place;
pub mod time;
pub mod tone;

use serde::{Deserialize, Serialize};

/// `v` between `a` and `b`; `a` where they cross or `v` is not a number.
pub fn clamp(v: f32, a: f32, b: f32) -> f32 {
    v.min(b).max(a)
}

/// A rectangle in the scene.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn centre(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// They are nearer than `gap`; a negative gap lets them overlap that far.
    pub fn hits(&self, o: &Rect, gap: f32) -> bool {
        self.x < o.right() + gap && o.x < self.right() + gap && self.y < o.bottom() + gap && o.y < self.bottom() + gap
    }

    pub fn holds(&self, (x, y): (f32, f32)) -> bool {
        x > self.x && x < self.right() && y > self.y && y < self.bottom()
    }

    /// The smallest holding both.
    pub fn with(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }

    pub fn grown(&self, by: f32) -> Rect {
        Rect::new(self.x - by, self.y - by, self.w + 2.0 * by, self.h + 2.0 * by)
    }
}

/// Scene units to one pixel-independent unit of a screen of `w` × `h`:
/// divide by this to come into the scene, multiply to go back.
pub fn unit(w: f32, h: f32) -> f32 {
    (w / 1600.0).min(h / 1000.0).max(0.1)
}

/// A widget's font size in the scene, before its own size.
pub const EM: f32 = 24.0;

/// How large a widget's content is, in ems, as whoever draws it measures it.
pub trait Measure {
    fn natural(&self, kind: &'static kinds::Kind, look: &options::Look) -> (f32, f32);
}
