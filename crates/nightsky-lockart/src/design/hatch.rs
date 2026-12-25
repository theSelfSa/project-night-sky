//! Hatch: two armoured doors, the wallpaper showing between them.

use windows::Win32::Graphics::Direct2D::ID2D1PathGeometry1;
use windows::core::Result;

use super::parts::*;
use super::{Art, Now};
use crate::ease::{Curve, LINEAR, Move, Turn, turn};
use crate::fonts::{BAHN, GOTHIC};
use crate::kit::{Kit, Pen, Plate, Side, ty};
use crate::wall::{MID, Wall};
use crate::{Facts, Layers, Next};

const INK: u32 = 0xFBE9E9;
const ROSE: u32 = 0xFF3B6B;
const GOLD: u32 = 0xF2C14E;
const DOOR: Turn = turn(Move(0.7, 0.16, Curve(0.7, 0.0, 0.2, 1.0)), Move(0.46, 0.0, Curve(0.7, 0.0, 1.0, 0.62)));
const PIN: Turn = turn(Move(0.16, 0.0, Curve(0.7, 0.0, 0.2, 1.0)), Move(0.2, 0.4, Curve(0.7, 0.0, 0.2, 1.0)));
const LAMP: Turn = turn(Move(0.1, 0.0, LINEAR), Move(0.1, 0.5, LINEAR));
/// How tall the doors are, and how far each goes.
const TOP: (f32, f32) = (270.0, -300.0);
const LOW: (f32, f32) = (330.0, 340.0);

pub struct Hatch {
    wall: Wall,
    top: Option<Plate>,
    low: Option<Plate>,
    teeth: ID2D1PathGeometry1,
    hint: Hint,
}

impl Hatch {
    pub fn new(kit: &Kit, layers: &Layers) -> Result<Hatch> {
        let v = kit.view;
        Ok(Hatch {
            wall: Wall::new(kit, layers)?,
            top: None,
            low: None,
            teeth: kit.path("M1078 42v22M1090 42v22M1102 42v22")?,
            hint: Hint::new(kit, ty(BAHN, 20.0, 26.0), Side::Right, v.w - 62.0, v.h - 58.0, INK, |_, _, _| {})?,
        })
    }
}

fn bolt(p: &Pen, x: f32, y: f32) {
    p.circle(x, y, 11.0, 0x140608);
    p.circle(x, y, 7.0, 0x6E2732);
    p.line((x - 4.0, y + 3.0), (x + 4.0, y - 3.0), 2.5, 0x140608);
}

impl Art for Hatch {
    fn seconds(&self) -> (f32, f32) {
        (0.86, 0.7)
    }

    fn facts(&mut self, kit: &Kit, f: &Facts) -> Result<()> {
        let v = kit.view;
        // The step stays in the middle; what is at the right stays there.
        let (w, o, r) = (v.w, v.cx() - 640.0, v.w - 1280.0);
        let shape = |d: String| kit.path(&d);
        let t = ty(BAHN.at(500), 28.0, 34.0);
        let kanji = kit.words(&f.day_kanji(), ty(GOTHIC, 46.0, 54.0))?;
        let date = kit.words(&f.day_date(), t)?;
        let outside = f.outside().map(|s| kit.fitted(&s, t, w - 62.0 - (820.0 + o))).transpose()?;
        let red = kit.linear((0.0, 0.0), (0.0, 248.0), &[(0.0, 0x3A0C12, 1.0), (1.0, 0x8E1E2C, 1.0)])?;
        self.top = Some(kit.plate((0.0, 0.0, w, TOP.0), |p| {
            p.fill(&shape(format!("M0 0H{w}V182H{}L{} 260H0z", 806.0 + o, 728.0 + o))?, 0x0C0405);
            p.fill(&shape(format!("M0 0H{w}V170H{}L{} 248H0z", 800.0 + o, 722.0 + o))?, &red);
            p.stroke(&shape(format!("M0 247H{}L{} 169H{w}", 722.0 + o, 800.0 + o))?, 2.0, 0xFF9D8A);
            p.stroke(&shape(format!("M0 206H{}L{} 128H{w}", 704.0 + o, 782.0 + o))?, 3.0, 0x1A0709);
            p.stroke(&shape(format!("M0 209H{}L{} 131H{w}", 705.0 + o, 783.0 + o))?, 1.0, 0xB8475A);
            let seam = (420.0 + o * 0.5, 1010.0 + r);
            p.stroke(&shape(format!("M{} 0V206M{} 0V128", seam.0, seam.1))?, 3.0, 0x1A0709);
            p.rect(480.0 + o, 221.5, 200.0, 9.0, GOLD);
            for (x, y) in [(seam.0 - 28.0, 30.0), (seam.0 + 28.0, 30.0), (seam.1 - 28.0, 30.0), (seam.1 + 28.0, 30.0), (30.0, 176.0), (w - 30.0, 98.0)] {
                bolt(p, x, y);
            }
            p.words(&kanji, Side::Left, 60.0, 52.0, GOLD);
            p.words(&date, Side::Left, 60.0, 112.0, INK);
            if let Some(o) = &outside {
                p.words(o, Side::Right, w - 62.0, 54.0, INK);
            }
            Ok(())
        })?);

        let time = kit.words(&f.time(), ty(BAHN.at(700).narrow(), 232.0, 212.0).spaced(-2.0))?;
        let t = ty(BAHN, 26.0, 34.0);
        let room = w - 62.0 - (700.0 + o);
        let rows: Vec<_> = [song(kit, f, t, ROSE, INK, room)?, text(kit, f.meeting().map(|m| format!("Next meeting {m}")), t, INK, room)?, power(kit, f, t, INK, GOLD)?].into_iter().flatten().collect();
        let red = kit.linear((0.0, 12.0), (0.0, 330.0), &[(0.0, 0x8E1E2C, 1.0), (0.5, 0x4A1218, 1.0), (1.0, 0x1A0709, 1.0)])?;
        self.low = Some(kit.plate((0.0, v.h - LOW.0, w, LOW.0), |p| {
            let p = p.shift(0.0, v.h - LOW.0);
            p.fill(&shape(format!("M0 78H{}L{} 0H{w}V330H0z", 556.0 + o, 634.0 + o))?, 0x0C0405);
            p.fill(&shape(format!("M0 90H{}L{} 12H{w}V330H0z", 562.0 + o, 640.0 + o))?, &red);
            p.stroke(&shape(format!("M0 91H{}L{} 13H{w}", 562.0 + o, 640.0 + o))?, 2.0, 0xFF9D8A);
            p.stroke(&shape(format!("M{} 330V134L{} 94H{w}", 642.0 + o, 682.0 + o))?, 3.0, 0x1A0709);
            p.stroke(&shape(format!("M{} 330V136L{} 97H{w}", 645.0 + o, 684.0 + o))?, 1.0, 0xB8475A);
            p.rect(700.0 + o, 47.5, 200.0, 9.0, GOLD);
            for (x, y) in [(30.0, 120.0), (w - 30.0, 44.0), (w - 30.0, 300.0)] {
                bolt(&p, x, y);
            }
            p.words(&time, Side::Left, 58.0, 104.0, INK);
            for (i, r) in rows.iter().enumerate() {
                row(&p, r, Side::Left, 700.0 + o, 136.0 + 48.0 * i as f32, 34.0);
            }
            Ok(())
        })?);
        Ok(())
    }

    fn draw(&self, pen: &Pen, now: &Now) -> Next {
        let v = pen.kit.view;
        self.wall.draw_back(pen, now);
        self.wall.draw_front(pen, now, MID);
        let gone = now.go(DOOR);
        if gone < 1.0 {
            if let Some(p) = &self.top {
                pen.shift(0.0, TOP.1 * gone).plate(p);
            }
            let low = pen.shift(0.0, LOW.1 * gone);
            if let Some(p) = &self.low {
                low.plate(p);
            }
            // The bolt draws back first, and its lamp turns from red to gold.
            let low = low.shift(v.w - 1280.0, v.h - LOW.0);
            let pin = low.shift(-46.0 * now.go(PIN), 0.0);
            pin.rect(1060.0, 36.0, 120.0, 34.0, 0x140608);
            pin.rect(1066.0, 42.0, 66.0, 22.0, 0xC9A9AB);
            pin.stroke(&self.teeth, 3.0, 0x6E2732);
            low.circle(1204.0, 53.0, 7.0, blend(ROSE, GOLD, now.go(LAMP)));
        }
        self.hint.draw(pen, now);
        if self.wall.alive() { super::AMBIENT } else { super::REST }
    }
}
