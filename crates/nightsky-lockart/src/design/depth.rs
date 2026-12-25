//! Depth: the hour and the minute stand behind the wallpaper's subject.

use windows::Win32::Graphics::Direct2D::ID2D1Brush;
use windows::core::Result;

use super::parts::*;
use super::{Art, Now};
use crate::fonts::{BAHN, GOTHIC};
use crate::kit::{Kit, Pen, Plate, Side, ty};
use crate::wall::{self, MID, NEAR, Wall};
use crate::{Facts, Layers, Next};

const INK: u32 = 0xFBE9E9;
const ROSE: u32 = 0xFF3B6B;
const GOLD: u32 = 0xF2C14E;

pub struct Depth {
    wall: Wall,
    foot: Foot,
    hour: Option<Plate>,
    minute: Option<Plate>,
    top: Option<Plate>,
    low: Option<Plate>,
    hint: Hint,
}

/// The shade text at the top and the bottom of a wallpaper stands on.
pub struct Foot {
    low: ID2D1Brush,
    top: ID2D1Brush,
    /// How strong the one at the top is.
    strong: f32,
    /// Only Project Night Sky's own picture keeps it once the text has gone.
    stays: bool,
}

impl Foot {
    /// `tall` is how far down the top's text goes.
    pub fn new(kit: &Kit, wall: &Wall, tall: f32) -> Result<Foot> {
        let v = kit.view;
        let dark = if wall.robot() { 0x0D0308 } else { 0x060507 };
        Ok(Foot {
            // A light wallpaper would show where a plain ramp begins.
            low: if wall.robot() { kit.linear((0.0, v.h - 170.0), (0.0, v.h), &[(0.0, dark, 0.0), (1.0, dark, 0.88)])? } else { kit.linear((0.0, v.h - 170.0), (0.0, v.h), &[(0.0, dark, 0.0), (0.15, dark, 0.04), (0.35, dark, 0.22), (0.6, dark, 0.58), (1.0, dark, 0.84)])? },
            top: kit.linear((0.0, 0.0), (0.0, tall * SOFT), &[(0.0, dark, 0.78), (0.3, dark, 0.72), (0.52, dark, 0.58), (0.7, dark, 0.3), (0.85, dark, 0.09), (1.0, dark, 0.0)])?,
            stays: wall.robot(),
            strong: wall.shade(kit, 0.0, 0.0, v.w, tall * 0.6),
        })
    }
    pub fn draw(&self, pen: &Pen, now: &Now, tall: f32) {
        let v = pen.kit.view;
        let pen = pen.faded(if self.stays { 1.0 } else { 1.0 - now.go(FADE) });
        pen.rect(0.0, v.h - 170.0, v.w, 170.0, &self.low);
        if self.strong > 0.0 {
            pen.faded(self.strong).rect(0.0, 0.0, v.w, tall * SOFT, &self.top);
        }
    }
}

/// How much further than the text the shade at the top goes to end unseen.
const SOFT: f32 = 1.25;
const TALL: f32 = 170.0;

impl Depth {
    pub fn new(kit: &Kit, layers: &Layers) -> Result<Depth> {
        let v = kit.view;
        let wall = Wall::new(kit, layers)?;
        Ok(Depth {
            foot: Foot::new(kit, &wall, TALL)?,
            wall,
            hour: None,
            minute: None,
            top: None,
            low: None,
            hint: Hint::new(kit, ty(BAHN, 20.0, 26.0), Side::Middle, v.cx(), v.h - 65.0, INK, |_, _, _| {})?,
        })
    }

    /// The clock's line, and how far its digits are from the middle.
    fn place(kit: &Kit) -> (f32, f32) {
        // Beside the robot's head, which stands on the screen's foot.
        (if kit.view.upright() { kit.view.h - 650.0 } else { (kit.view.h - 800.0) * 0.6 + 150.0 }, 206.0)
    }
}

impl Art for Depth {
    fn seconds(&self) -> (f32, f32) {
        (0.7, 0.7)
    }

    fn facts(&mut self, kit: &Kit, f: &Facts) -> Result<()> {
        let v = kit.view;
        let (y, off) = Self::place(kit);
        let big = ty(BAHN.at(700).narrow(), 412.0, 412.0).spaced(-8.0);
        let digits = |s: &str, side: Side, x: f32| -> Result<Plate> {
            let w = kit.words(s, big)?;
            let left = if side == Side::Right { x - w.w } else { x };
            // Behind the letters a soft shade of their own shape, as dark as
            // the wallpaper there is light.
            let shade = self.wall.shade(kit, left, y + 40.0, w.w, 330.0);
            let bounds = (left - 70.0, y - 20.0, w.w + 140.0, 460.0);
            let soft = if shade > 0.0 {
                let ink = kit.plate(bounds, |p| {
                    wall::loose(p).words(&w, side, x, y, 0x060507);
                    Ok(())
                })?;
                Some((kit.blurred(&ink, 70.0)?, kit.blurred(&ink, 14.0)?))
            } else {
                None
            };
            kit.plate((bounds.0 - 60.0, bounds.1 - 60.0, bounds.2 + 120.0, bounds.3 + 120.0), |p| {
                if let Some((wide, close)) = &soft {
                    p.faded(shade * 0.75).plate(wide);
                    p.faded(shade * 0.6).plate(close);
                }
                wall::loose(p).words(&w, side, x, y, INK);
                Ok(())
            })
        };
        self.hour = Some(digits(&f.two(), Side::Right, v.cx() - off)?);
        self.minute = Some(digits(&f.minute(), Side::Left, v.cx() + off)?);

        let t = ty(BAHN.at(500), 26.0, 32.0);
        let day = vec![Bit::Words(kit.words(&f.day_kanji(), ty(GOTHIC, 26.0, 32.0))?, GOLD), Bit::Gap(16.0), Bit::Words(kit.words(&f.day_date(), t)?, INK)];
        let outside = text(kit, f.outside(), t, INK, v.w - 112.0 - wide(&day) - 60.0)?;
        self.top = Some(kit.plate((0.0, 38.0, v.w, 46.0), |p| {
            row(p, &day, Side::Left, 56.0, 44.0, 32.0);
            if let Some(o) = &outside {
                row(p, o, Side::Right, v.w - 56.0, 44.0, 32.0);
            }
            Ok(())
        })?);

        let t = ty(BAHN, 22.0, 28.0);
        let y = v.h - 66.0;
        let playing = song(kit, f, t, ROSE, INK, v.cx() - 56.0 - 130.0)?;
        let rest = joined([text(kit, f.meeting().map(|m| format!("Next meeting {m}")), t, INK, v.cx() - 290.0)?, power(kit, f, t, INK, GOLD)?], 28.0);
        self.low = Some(kit.plate((0.0, y - 4.0, v.w, 40.0), |p| {
            if let Some(s) = &playing {
                row(p, s, Side::Left, 56.0, y, 28.0);
            }
            row(p, &rest, Side::Right, v.w - 56.0, y, 28.0);
            Ok(())
        })?);
        Ok(())
    }

    fn draw(&self, pen: &Pen, now: &Now) -> Next {
        let v = pen.kit.view;
        self.wall.draw_back(pen, now);
        let gone = now.go(MOVE);
        let away = (v.cx() - 640.0 + 470.0) * wall::LOOSE;
        let mid = wall::layer(pen, now, MID);
        if gone < 1.0 {
            for (plate, way) in [(&self.hour, -1.0), (&self.minute, 1.0)] {
                if let Some(p) = plate {
                    mid.shift(way * away * gone, 0.0).plate(p);
                }
            }
        }
        self.wall.draw_front(pen, now, NEAR);
        self.foot.draw(pen, now, TALL);
        if gone < 1.0 {
            for (plate, way) in [(&self.top, -110.0), (&self.low, 110.0)] {
                if let Some(p) = plate {
                    pen.shift(0.0, way * gone).plate(p);
                }
            }
        }
        self.hint.draw(pen, now);
        if self.wall.alive() { super::AMBIENT } else { super::REST }
    }
}
