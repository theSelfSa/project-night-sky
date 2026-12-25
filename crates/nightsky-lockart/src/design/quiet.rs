//! Quiet: the wallpaper, a light clock in its corner, and little else.

use windows::core::Result;

use super::depth::Foot;
use super::parts::*;
use super::{Art, Now};
use crate::fonts::BAHN;
use crate::kit::{Kit, Pen, Plate, Side, ty};
use crate::wall::{NEAR, Wall};
use crate::{Facts, Layers, Next};

const INK: u32 = 0xFBE9E9;
const GOLD: u32 = 0xF2C14E;
const TALL: f32 = 330.0;

pub struct Quiet {
    wall: Wall,
    foot: Foot,
    clock: Option<Plate>,
    low: Option<Plate>,
    hint: Hint,
}

impl Quiet {
    pub fn new(kit: &Kit, layers: &Layers) -> Result<Quiet> {
        let wall = Wall::new(kit, layers)?;
        Ok(Quiet { foot: Foot::new(kit, &wall, TALL)?, wall, clock: None, low: None, hint: Hint::new(kit, ty(BAHN, 20.0, 26.0), Side::Left, 66.0, kit.view.h - 65.0, INK, |_, _, _| {})? })
    }
}

impl Art for Quiet {
    fn seconds(&self) -> (f32, f32) {
        (0.7, 0.7)
    }

    fn facts(&mut self, kit: &Kit, f: &Facts) -> Result<()> {
        let v = kit.view;
        let time = kit.words(&f.time(), ty(BAHN.at(300), 150.0, 136.0).spaced(-2.0))?;
        let date = kit.words(&f.day_date(), ty(BAHN, 28.0, 36.0))?;
        self.clock = Some(kit.plate((50.0, 30.0, time.w.max(date.w) + 30.0, 210.0), |p| {
            p.words(&time, Side::Left, 60.0, 44.0, INK);
            p.words(&date, Side::Left, 66.0, 186.0, INK);
            Ok(())
        })?);
        let (t, y) = (ty(BAHN, 22.0, 28.0), v.h - 66.0);
        let rest = joined([text(kit, f.outside(), t, INK, v.w - 500.0)?, power(kit, f, t, INK, GOLD)?], 28.0);
        self.low = Some(kit.plate((v.w - 60.0 - wide(&rest), y - 4.0, wide(&rest) + 8.0, 40.0), |p| {
            row(p, &rest, Side::Right, v.w - 56.0, y, 28.0);
            Ok(())
        })?);
        Ok(())
    }

    fn draw(&self, pen: &Pen, now: &Now) -> Next {
        self.wall.draw_back(pen, now);
        self.wall.draw_front(pen, now, NEAR);
        self.foot.draw(pen, now, TALL);
        let (gone, left) = (now.go(MOVE), 1.0 - now.go(FADE));
        for (plate, way) in [(&self.clock, -70.0), (&self.low, 40.0)] {
            if let Some(p) = plate {
                pen.shift(0.0, way * gone).faded(left).plate(p);
            }
        }
        self.hint.draw(pen, now);
        if self.wall.alive() { super::AMBIENT } else { super::REST }
    }
}
