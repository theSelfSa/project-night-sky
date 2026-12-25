//! Launch: the time at the end of a launch tunnel, and off it goes.

use windows::Win32::Graphics::Direct2D::{ID2D1GeometryRealization, ID2D1PathGeometry1};
use windows::core::Result;

use super::parts::*;
use super::{Art, Left, Now};
use crate::ease::{Curve, EASE, Move, OFF, OUT, Turn, mix, turn};
use crate::fonts::{GOTHIC, PETCH};
use crate::kit::{Kit, Pen, Plate, Side, View, ty};
use crate::{Clock, Facts, Moment, Next};

const BACK: u32 = 0x0A0512;
const INK: u32 = 0xF4FFE8;
const GREEN: u32 = 0x8CFF3A;
const ORANGE: u32 = 0xFF7A1A;
const RIB: u32 = 0x5A3A80;
/// A rib's line where there is no dark wall behind it.
const LINE: u32 = 0x9A6FD0;

const TUNNEL: Turn = turn(Move(0.75, 0.0, Curve(0.8, 0.0, 0.6, 1.0)), Move(0.5, 0.0, OUT));
const CLOCK: Turn = off(0.45, 0.0, 0.5);
const CLOCK_FADE: Turn = turn(Move(0.35, 0.1, EASE), Move(0.3, 0.0, EASE));
/// Out of the tunnel's end comes the next, with its lamps low.
const LEFT: Turn = turn(Move(0.3, 0.45, EASE), Move(0.3, 0.0, EASE));
const EDGES: Turn = turn(Move(0.4, 0.0, OFF), Move(0.5, 0.0, OUT));

/// The tunnel's ribs, from the nearest, and what is seen through each.
const RIBS: [(f32, u32); 8] = [(3.3, 0x38266A), (2.3, 0x30205A), (1.62, 0x2A1846), (1.18, 0x241440), (0.86, 0x1E1036), (0.63, 0x170C2B), (0.46, 0x110820), (0.335, 0x0A0512)];
const CORNERS: [(f32, f32); 8] = [(-1.0, -0.42), (-0.62, -0.86), (0.62, -0.86), (1.0, -0.42), (1.0, 0.34), (0.72, 0.72), (-0.72, 0.72), (-1.0, 0.34)];

struct Rib {
    k: f32,
    shape: ID2D1PathGeometry1,
    fill: u32,
    chevron: ID2D1PathGeometry1,
}

/// The tunnel over a wallpaper: its lines and its track, in a dark casing that
/// keeps them apart from a picture of any colour. Made ready once, for large
/// lines that are seen through cost far more to cut anew than solid ones.
struct Lines {
    shapes: Vec<(ID2D1GeometryRealization, (u32, f32))>,
    chevrons: Vec<ID2D1GeometryRealization>,
}

impl Lines {
    fn new(kit: &Kit, ribs: &[Rib], beams: &str, [banks, rails, way]: [&ID2D1PathGeometry1; 3]) -> Result<Lines> {
        let all: String = ribs.iter().map(|r| outline(r.k)).chain([beams.to_string()]).collect();
        let all = kit.path(&all)?;
        Ok(Lines {
            shapes: vec![
                (kit.made(&all, 5.0, None)?, (BACK, 0.35)),
                (kit.made(&all, 2.0, None)?, (LINE, 1.0)),
                (kit.made_full(banks)?, (0x3A2260, 0.7)),
                (kit.made_full(way)?, (0x1A0E2C, 0.8)),
                (kit.made(rails, 11.0, None)?, (BACK, 0.4)),
                (kit.made(rails, 5.0, None)?, (ORANGE, 1.0)),
                (kit.made(way, 2.0, None)?, (LINE, 1.0)),
            ],
            chevrons: ribs.iter().map(|r| kit.made(&r.chevron, 13.0 * r.k, None)).collect::<Result<_>>()?,
        })
    }

    fn draw(&self, p: &Pen) {
        for (shape, ink) in &self.shapes {
            p.put(shape, *ink);
        }
    }
}

/// A rib's line round the tunnel's end.
pub fn outline(k: f32) -> String {
    let line: Vec<String> = CORNERS.iter().map(|(x, y)| format!("{} {}", x * 640.0 * k, y * 430.0 * k)).collect();
    format!("M{}z", line.join("L"))
}

/// The tunnel's end.
pub fn middle(v: View) -> (f32, f32) {
    (v.cx(), v.cy() - 28.0)
}

pub struct Launch {
    ribs: Vec<Rib>,
    beams: ID2D1PathGeometry1,
    /// The track: its two banks, their rails, and the way between.
    banks: ID2D1PathGeometry1,
    rails: ID2D1PathGeometry1,
    way: ID2D1PathGeometry1,
    /// Instead of all that, over a wallpaper.
    lines: Option<Lines>,
    /// The tunnel at rest.
    rest: Option<Plate>,
    clock: Option<Plate>,
    left: Option<Plate>,
    right: Option<Plate>,
    hint: Hint,
    /// The tunnel's end.
    at: (f32, f32),
}

impl Launch {
    pub fn new(kit: &Kit) -> Result<Launch> {
        let v = kit.view;
        let at = middle(v);
        // The nearest ribs only show on a screen the page's own don't fill.
        let ribs = RIBS[if v.h > 1230.0 { 0 } else if v.w > 1300.0 || v.h > 860.0 { 1 } else { 2 }..]
            .iter()
            .map(|&(k, fill)| {
                Ok(Rib { k, shape: kit.path(&outline(k))?, fill, chevron: kit.path(&format!("M{} {}L0 {}L{} {}", -46.0 * k, 310.0 * k, 280.0 * k, 46.0 * k, 310.0 * k))? })
            })
            .collect::<Result<Vec<_>>>()?;
        let near = ribs[0].k;
        let beams: String = [CORNERS[0], CORNERS[1], CORNERS[2], CORNERS[3], CORNERS[4], CORNERS[7]].iter().map(|(x, y)| format!("M{} {}L{} {}", x * 640.0 * near, y * 430.0 * near, x * 640.0 * 0.335, y * 430.0 * 0.335)).collect();
        // The track goes on towards the eye as far as the screen does.
        let foot = 501.0f32.max(v.h - at.1 + 4.0);
        let out = |near: f32, end: f32| end + (near - end) * (foot - 104.0) / 397.0;
        let (a, b, c, d) = (out(560.0, 120.0), out(430.0, 92.0), out(500.0, 108.0), out(150.0, 36.0));
        let banks = kit.path(&format!("M-{a} {foot}L-120 104H-92L-{b} {foot}zM{a} {foot}L120 104H92L{b} {foot}z"))?;
        let rails = kit.path(&format!("M-{c} {foot}L-108 104M{c} {foot}L108 104"))?;
        let way = kit.path(&format!("M-{d} {foot}L-36 104H36L{d} {foot}z"))?;
        Ok(Launch {
            lines: if kit.over() { Some(Lines::new(kit, &ribs, &beams, [&banks, &rails, &way])?) } else { None },
            beams: kit.path(&beams)?,
            banks,
            rails,
            way,
            ribs,
            rest: None,
            clock: None,
            left: None,
            right: None,
            hint: {
                let y = at.1 + 136.0;
                let t = ty(PETCH.at(500), 20.0, 26.0);
                let w = kit.words("Press any key or click", t)?;
                let shade = kit.blurred(
                    &kit.plate((v.cx() - w.w * 0.5 - 8.0, y - 4.0, w.w + 16.0, 34.0), |p| {
                        p.words(&w, Side::Middle, v.cx(), y, BACK);
                        Ok(())
                    })?,
                    8.0,
                )?;
                Hint::new(kit, t, Side::Middle, v.cx(), y, INK, |p, _, _| p.plate(&shade))?
            },
            at,
        })
    }

    /// The pen is at the tunnel's end.
    fn tunnel(&self, p: &Pen) {
        for r in &self.ribs {
            p.fill(&r.shape, r.fill);
            p.stroke(&r.shape, 2.0, RIB);
        }
        p.stroke(&self.beams, 2.0, RIB);
        p.fill(&self.banks, 0x3A2260);
        p.stroke(&self.rails, 5.0, ORANGE);
        p.fill(&self.way, 0x1A0E2C);
        p.stroke(&self.way, 2.0, RIB);
    }

    /// The lamps run towards the tunnel's end, over and over.
    fn lamps(&self, p: &Pen, now: &Now) {
        let first = self.ribs.len() - 6;
        for (i, r) in self.ribs.iter().enumerate() {
            let since = now.time as f32 - (i as f32 - first as f32) * 0.16;
            let a = if now.still {
                0.8
            } else if since < 0.0 {
                0.35
            } else {
                match (since / 1.8).rem_euclid(1.0) {
                    t if t < 0.12 => mix(0.25, 1.0, t / 0.12),
                    t if t < 0.4 => mix(1.0, 0.25, (t - 0.12) / 0.28),
                    _ => 0.25,
                }
            };
            let k = r.k;
            let line = 15.0 * k;
            if self.lines.is_some() {
                let edge = 5.0 * k;
                for x in [-640.0 * k, 640.0 * k] {
                    p.rect(x - line * 0.5 - edge, -60.0 * k - edge, line + 2.0 * edge, 120.0 * k + 2.0 * edge, (BACK, 0.5));
                }
                p.rect(-190.0 * k - edge, -370.0 * k - line * 0.5 - edge, 380.0 * k + 2.0 * edge, line + 2.0 * edge, (BACK, 0.5));
            }
            let p = p.faded(a);
            for x in [-640.0 * k, 640.0 * k] {
                p.rect(x - line * 0.5, -60.0 * k, line, 120.0 * k, GREEN);
            }
            p.rect(-190.0 * k, -370.0 * k - line * 0.5, 380.0 * k, line, GREEN);
            match &self.lines {
                Some(l) => p.put(&l.chevrons[i], ORANGE),
                None => p.stroke(&r.chevron, 13.0 * k, ORANGE),
            }
        }
    }
}

impl Art for Launch {
    fn seconds(&self) -> (f32, f32) {
        (0.75, 0.5)
    }

    fn facts(&mut self, kit: &Kit, f: &Facts) -> Result<()> {
        let v = kit.view;
        if self.rest.is_none() {
            self.rest = Some(kit.plate((0.0, 0.0, v.w, v.h), |p| {
                let end = p.shift(self.at.0, self.at.1);
                if let Some(l) = &self.lines {
                    l.draw(&end);
                } else {
                    p.rect(0.0, 0.0, v.w, v.h, BACK);
                    self.tunnel(&end);
                }
                Ok(())
            })?);
        }
        let time = kit.words(&f.time(), ty(PETCH.at(700), 238.0, 220.0).spaced(-8.0))?;
        let (x, y) = (v.cx(), self.at.1 - 110.0);
        let room = (x - time.w * 0.5 - 10.0, y - 6.0, time.w + 20.0, 232.0);
        let dark = kit.plate(room, |p| {
            p.words(&time, Side::Middle, x, y, BACK);
            Ok(())
        })?;
        let (far, close) = (kit.blurred(&dark, 40.0)?, kit.blurred(&dark, 12.0)?);
        self.clock = Some(kit.plate((room.0 - 60.0, room.1 - 60.0, room.2 + 120.0, room.3 + 120.0), |p| {
            p.plate(&close);
            p.plate(&far);
            p.words(&time, Side::Middle, x, y, INK);
            Ok(())
        })?);

        let t = ty(PETCH, 30.0, 38.0);
        let half = v.cx() - 52.0 - 160.0;
        let (day, date) = (kit.words(f.day(), t)?, kit.words(&f.date(), t)?);
        let playing = song(kit, f, ty(PETCH.at(500), 22.0, 38.0), GREEN, INK, half)?;
        let signs = ["発", "進"].iter().map(|s| kit.words(s, ty(GOTHIC, 80.0, 92.0))).collect::<Result<Vec<_>>>()?;
        // Beside the clock; on a narrow screen over it.
        let (sx, sy) = if v.upright() { (92.0, self.at.1 - 360.0) } else { (164.0 + (v.w - 1280.0) * 0.3, self.at.1 - 102.0) };
        let shade = kit.blurred(
            &kit.plate((sx - 50.0, sy, 100.0, 190.0), |p| {
                signs.iter().enumerate().for_each(|(i, w)| p.words(w, Side::Middle, sx, sy + 92.0 * i as f32, BACK));
                Ok(())
            })?,
            10.0,
        )?;
        self.left = Some(kit.lettering(true, (0.0, 0.0, half + 60.0, sy + 220.0), |p| {
            p.words(&day, Side::Left, 52.0, 44.0, INK);
            p.words(&date, Side::Left, 52.0, 82.0, INK);
            if let Some(s) = &playing {
                row(p, s, Side::Left, 52.0, 130.0, 38.0);
            }
            p.plate(&shade);
            signs.iter().enumerate().for_each(|(i, w)| p.words(w, Side::Middle, sx, sy + 92.0 * i as f32, ORANGE));
            Ok(())
        })?);
        let lines = [f.outside(), f.meeting().map(|m| format!("Next meeting {m}"))].into_iter().flatten().map(|s| kit.fitted(&s, t, half)).collect::<Result<Vec<_>>>()?;
        let charge = power(kit, f, ty(PETCH.at(500), 24.0, 32.0), INK, GREEN)?;
        self.right = Some(kit.lettering(true, (v.w - half - 60.0, 0.0, half + 60.0, v.h), |p| {
            for (i, w) in lines.iter().enumerate() {
                p.words(w, Side::Right, v.w - 52.0, 44.0 + 38.0 * i as f32, INK);
            }
            if let Some(r) = &charge {
                row(p, r, Side::Right, v.w - 52.0, v.h - 72.0, 32.0);
            }
            Ok(())
        })?);
        Ok(())
    }

    fn left(&self, kit: &Kit) -> Result<Option<Left>> {
        let v = kit.view;
        let now = Now::new(&Moment { still: true, ..Moment::default() }, Clock::default(), self.seconds());
        let plate = kit.plate((0.0, 0.0, v.w, v.h), |p| {
            let end = p.shift(self.at.0, self.at.1);
            p.rect(0.0, 0.0, v.w, v.h, BACK);
            self.tunnel(&end);
            self.lamps(&end, &now);
            p.rect(0.0, 0.0, v.w, v.h, (BACK, 0.4));
            Ok(())
        })?;
        Ok(Some(Left(plate, LEFT)))
    }

    fn draw(&self, pen: &Pen, now: &Now) -> Next {
        let v = pen.kit.view;
        let gone = now.go(TUNNEL);
        let end = pen.shift(self.at.0, self.at.1).scaled(mix(1.0, 7.0, gone), 0.0, 0.0);
        if let Some(lines) = &self.lines {
            // All gone by the end, however wide the screen.
            let end = end.faded(((1.0 - gone) * 4.0).min(1.0));
            match &self.rest {
                Some(p) if gone == 0.0 => pen.plate(p),
                _ => lines.draw(&end),
            }
            self.lamps(&end, now);
        } else if gone >= 1.0 {
            pen.rect(0.0, 0.0, v.w, v.h, BACK);
        } else {
            match &self.rest {
                Some(p) if gone == 0.0 => pen.plate(p),
                _ => {
                    pen.rect(0.0, 0.0, v.w, v.h, BACK);
                    self.tunnel(&end);
                }
            }
            self.lamps(&end, now);
        }
        let left = 1.0 - now.go(CLOCK_FADE);
        if let Some(p) = &self.clock {
            pen.scaled(mix(1.0, 0.25, now.go(CLOCK)), self.at.0, self.at.1).faded(left).plate(p);
        }
        let away = now.go(EDGES);
        if away < 1.0 {
            for (plate, way) in [(&self.left, -1.0), (&self.right, 1.0)] {
                if let Some(p) = plate {
                    pen.shift(way * (420.0 + (v.cx() - 640.0).max(0.0)) * away, 0.0).plate(p);
                }
            }
        }
        self.hint.draw(pen, now);
        super::AMBIENT
    }
}
