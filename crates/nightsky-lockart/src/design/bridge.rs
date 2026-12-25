//! Bridge: a starship's panel, its frame in blocks of colour.

use windows::Win32::Graphics::Direct2D::ID2D1PathGeometry1;
use windows::core::Result;

use super::parts::*;
use super::{Art, Left, Now};
use crate::ease::{EASE, Move, OFF, OUT, Turn, turn};
use crate::fonts::BAHN;
use crate::kit::{Kit, Pen, Plate, Side, ty};
use crate::{Facts, Next};

const BACK: u32 = 0x050508;
const INK: u32 = 0xFFE6C9;
const SAND: u32 = 0xF2A65A;
const BLUE: u32 = 0x7FB4E8;
const VIOLET: u32 = 0xB99CFF;
const GOLD: u32 = 0xFFCC66;
const ORANGE: u32 = 0xFF9C4A;
const DARK: u32 = 0x140C08;

/// The frame alone comes back, its lights low.
const LEFT_ON: Turn = turn(Move(0.17, 0.4, EASE), Move(0.3, 0.0, EASE));
const LEFT: Turn = off(0.45, 0.0, 0.55);
const ENDS: Turn = turn(Move(0.45, 0.08, OFF), Move(0.55, 0.0, OUT));
const BARS_SEED: u64 = 1987158758;

pub struct Bridge {
    top: Option<Plate>,
    low: Option<Plate>,
    left: Option<Plate>,
    clock: Option<Plate>,
    bars: Plate,
    /// On a wallpaper, dark glass within the frame and on to the screen's
    /// edge, as the words end where the frame does; and how dark.
    glass: Option<ID2D1PathGeometry1>,
    dim: f32,
    hint: Hint,
}

/// The graph's own corner.
fn graph(kit: &Kit) -> (f32, f32) {
    (264.0, kit.view.h - 234.0)
}

/// The frame's top.
fn top(p: &Pen) -> Result<()> {
    // Its first bar takes up what a wider screen has more.
    let e = p.kit.view.w - 1280.0;
    p.fill(&p.kit.path(&format!("M24 160V84A60 60 0 0 1 84 24H{}V60H264A44 44 0 0 0 220 104V160z", 700.0 + e))?, SAND);
    let r = p.shift(e, 0.0);
    r.rect(708.0, 24.0, 210.0, 36.0, VIOLET);
    r.rect(926.0, 24.0, 96.0, 36.0, ORANGE);
    r.fill(&p.kit.path("M1030 24H1238A18 18 0 0 1 1238 60H1030z")?, BLUE);
    Ok(())
}

/// Its foot, with the pen at the foot's own top.
fn low(p: &Pen) -> Result<()> {
    let e = p.kit.view.w - 1280.0;
    p.fill(&p.kit.path(&format!("M24 0V76A60 60 0 0 0 84 136H{}V100H264A44 44 0 0 1 220 56V0z", 560.0 + e))?, SAND);
    let r = p.shift(e, 0.0);
    r.rect(568.0, 100.0, 150.0, 36.0, GOLD);
    r.rect(726.0, 100.0, 330.0, 36.0, BLUE);
    r.fill(&p.kit.path("M1064 100H1238A18 18 0 0 1 1238 136H1064z")?, VIOLET);
    Ok(())
}

/// How tall the blocks between the elbows are, and their colours. They share
/// what a taller screen has more.
fn blocks(kit: &Kit) -> [(f32, u32); 4] {
    let more = kit.view.h - 800.0;
    [(118.0 + more * 0.3, BLUE), (74.0, GOLD), (168.0 + more * 0.5, VIOLET), (80.0 + more * 0.2, ORANGE)]
}

impl Bridge {
    pub fn new(kit: &Kit) -> Result<Bridge> {
        let v = kit.view;
        let wide = v.w - 304.0;
        let (x, y) = graph(kit);
        let bars = kit.plate((x, y, wide, 84.0), |p| {
            let p = p.shift(x, y);
            let mut r = Rnd(BARS_SEED);
            for i in 0..((wide + 5.5) / 13.5) as usize {
                let h = ((8.0 + r.next() * 46.0) * 10.0).round() / 10.0;
                p.rect(i as f32 * 13.5, 62.0 - h, 8.0, h, (if i % 9 < 3 { BLUE } else if i % 9 < 6 { VIOLET } else { SAND }, if i % 4 == 0 { 1.0 } else { 0.85 }));
            }
            p.rect(0.0, 68.0, wide, 4.0, GOLD);
            Ok(())
        })?;
        let glass = if kit.over() { Some(kit.path(&format!("M264 60H{}V{}H264A44 44 0 0 1 220 {}V104A44 44 0 0 1 264 60z", v.w, v.h - 60.0, v.h - 104.0))?) } else { None };
        Ok(Bridge { glass, dim: 0.5 + 0.36 * kit.shade(220.0, 60.0, v.w - 220.0, v.h - 120.0), top: None, low: None, left: None, clock: None, bars, hint: Hint::new(kit, ty(BAHN, 20.0, 26.0), Side::Right, v.w - 26.0, v.h - 108.0, INK, |_, _, _| {})? })
    }
}

impl Art for Bridge {
    fn seconds(&self) -> (f32, f32) {
        (0.57, 0.55)
    }

    fn facts(&mut self, kit: &Kit, f: &Facts) -> Result<()> {
        let v = kit.view;
        let e = v.w - 1280.0;
        let date = kit.words(&f.day_date(), ty(BAHN.at(600), 40.0, 48.0))?;
        self.top = Some(kit.plate((0.0, 0.0, v.w, 162.0), |p| {
            top(p)?;
            p.words(&date, Side::Right, v.w - 26.0, 78.0, INK);
            Ok(())
        })?);
        let playing = song(kit, f, ty(BAHN, 27.0, 34.0), ORANGE, INK, v.w - 264.0 - 26.0 - 240.0)?;
        self.low = Some(kit.plate((0.0, v.h - 160.0, v.w, 160.0), |p| {
            let p = p.shift(0.0, v.h - 160.0);
            low(&p)?;
            if let Some(s) = &playing {
                row(&p, s, Side::Left, 264.0, 40.0, 34.0);
            }
            Ok(())
        })?);

        let more = v.h - 800.0;
        let t = ty(BAHN.at(600), 25.0, 30.0);
        let labels = [f.outside(), f.charge(), f.meeting().map(|m| format!("Meeting {m}")), None];
        let mut all = Vec::new();
        for ((h, ink), label) in blocks(kit).into_iter().zip(labels) {
            // A sky that takes more than a line goes over the block's two.
            let lines = match label {
                Some(l) if kit.words(&l, t)?.w > 168.0 && h > 80.0 => match l.split_once(' ') {
                    Some((a, b)) => vec![kit.fitted(a, t, 168.0)?, kit.fitted(b, t, 168.0)?],
                    None => vec![kit.fitted(&l, t, 168.0)?],
                },
                Some(l) => vec![kit.fitted(&l, t, 168.0)?],
                None => vec![],
            };
            all.push((h, ink, lines));
        }
        self.left = Some(kit.plate((24.0, 160.0, 196.0, v.h - 320.0), |p| {
            let mut y = 168.0;
            for (h, ink, lines) in &all {
                p.rect(24.0, y, 196.0, *h, *ink);
                for (i, w) in lines.iter().rev().enumerate() {
                    p.words(w, Side::Right, 206.0, y + h - 38.0 - 30.0 * i as f32, DARK);
                }
                y += h + 8.0;
            }
            Ok(())
        })?);

        // As tall as the page's, or as wide as there is room for.
        let room = (v.w - 254.0 - 30.0, v.h - 234.0 - 148.0);
        let base = kit.words(&f.time(), ty(BAHN.at(700).narrow(), 470.0, 420.0).spaced(-6.0))?;
        let k = (room.0 / base.w).min((room.1 / 418.0).max(1.0)).min(1.45);
        let k = if k < 1.0 || e > 60.0 || more > 60.0 { k } else { 1.0 };
        let time = kit.words(&f.time(), ty(BAHN.at(700).narrow(), 470.0 * k, 420.0 * k).spaced(-6.0 * k))?;
        let y = 148.0 + (room.1 - 418.0 * k).max(0.0) * 0.5;
        self.clock = Some(kit.plate((244.0, y - 10.0, time.w + 20.0, 440.0 * k), |p| {
            p.words(&time, Side::Left, 254.0, y, GOLD);
            Ok(())
        })?);
        Ok(())
    }

    fn left(&self, kit: &Kit) -> Result<Option<Left>> {
        let v = kit.view;
        let plate = kit.plate((0.0, 0.0, v.w, v.h), |p| {
            p.rect(0.0, 0.0, v.w, v.h, BACK);
            top(p)?;
            low(&p.shift(0.0, v.h - 160.0))?;
            let mut y = 168.0;
            for (h, ink) in blocks(kit) {
                p.rect(24.0, y, 196.0, h, ink);
                y += h + 8.0;
            }
            p.rect(0.0, 0.0, v.w, v.h, (BACK, 0.62));
            Ok(())
        })?;
        Ok(Some(Left(plate, LEFT_ON)))
    }

    fn draw(&self, pen: &Pen, now: &Now) -> Next {
        let v = pen.kit.view;
        let ends = now.go(ENDS);
        if let Some(g) = &self.glass {
            pen.fill(g, (BACK, self.dim * (1.0 - ends)));
        } else {
            pen.rect(0.0, 0.0, v.w, v.h, BACK);
        }
        if ends < 1.0 {
            for (plate, way) in [(&self.top, -200.0), (&self.low, 200.0)] {
                if let Some(p) = plate {
                    pen.shift(0.0, way * ends).plate(p);
                }
            }
        }
        let gone = now.go(LEFT);
        if gone < 1.0 {
            if let Some(p) = &self.left {
                pen.shift(-300.0 * gone, 0.0).plate(p);
            }
            let right = pen.shift((v.w - 180.0) * gone, 0.0);
            if let Some(p) = &self.clock {
                right.plate(p);
            }
            right.plate(&self.bars);
            let (x, y) = graph(pen.kit);
            let way = v.w - 350.0;
            let along = if now.still { 410.0 / 930.0 } else { (now.time / 6.0).rem_euclid(1.0) as f32 };
            right.rect(x + way * along, y - 4.0, 6.0, 80.0, INK);
        }
        self.hint.draw(pen, now);
        super::AMBIENT
    }
}
