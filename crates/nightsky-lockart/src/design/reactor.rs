//! Reactor: the minutes and the hour burn round a core behind six plates.

use windows::Win32::Graphics::Direct2D::{ID2D1GeometryRealization, ID2D1PathGeometry1};
use windows::core::Result;

use super::parts::*;
use super::{Art, Left, Now};
use crate::ease::{EASE, Move, OFF, OUT, Turn, mix, turn};
use crate::fonts::PETCH;
use crate::kit::{Kit, Pen, Plate, Side, ty};
use crate::path::Step;
use crate::{Facts, Next};

const BACK: u32 = 0x050C12;
const INK: u32 = 0xEAF6FF;
const SOFT: u32 = 0xA9CFE2;
const BLUE: u32 = 0x46D8FF;
const GOLD: u32 = 0xFFC24A;

const BLADES: Turn = off(0.6, 0.0, 0.6);
/// The plates close round a core that has gone out.
const LEFT: Turn = turn(Move(0.2, 0.4, EASE), Move(0.3, 0.0, EASE));
const CORE: Turn = turn(Move(0.45, 0.1, OFF), Move(0.5, 0.0, OUT));
const CORE_FADE: Turn = turn(Move(0.3, 0.2, EASE), Move(0.4, 0.0, EASE));
const SIDES: Turn = turn(Move(0.5, 0.0, OUT), Move(0.5, 0.0, OUT));
const SIDES_FADE: Turn = turn(Move(0.3, 0.0, EASE), Move(0.3, 0.0, EASE));

pub struct Reactor {
    back: Plate,
    /// One plate of the ring in each of its two reds, as a picture: to turn
    /// a picture costs far less than to cut its edges anew.
    blades: [Plate; 2],
    /// All six where they rest.
    ring: Plate,
    dots: ID2D1GeometryRealization,
    arcs: ID2D1GeometryRealization,
    core: Option<Plate>,
    left: Option<Plate>,
    right: Option<Plate>,
    hint: Hint,
}

fn arc(r: f32, a: f32, b: f32) -> [Step; 2] {
    let ((x, y), (p, q)) = (at(r, a), at(r, b));
    [Step::Move(x, y), Step::Arc(r, r, 0.0, b - a > 180.0, true, p, q)]
}

fn wedge(r0: f32, r1: f32, a: f32, b: f32) -> [Step; 5] {
    let ((x, y), (p, q), (u, v), (m, n)) = (at(r1, a), at(r1, b), at(r0, b), at(r0, a));
    [Step::Move(x, y), Step::Arc(r1, r1, 0.0, false, true, p, q), Step::Line(u, v), Step::Arc(r0, r0, 0.0, false, false, m, n), Step::Close]
}

impl Reactor {
    pub fn new(kit: &Kit) -> Result<Reactor> {
        let v = kit.view;
        let back = kit.plate((0.0, 0.0, v.w, v.h), |p| {
            let far = 640.0 * (v.w / 1280.0).max(v.h / 800.0).sqrt();
            let glow = kit.radial((v.cx(), v.cy()), (far, far), &[(0.0, 0x0F4A63, 1.0), (300.0 / 640.0, 0x0A2636, 1.0), (1.0, BACK, 1.0)])?;
            p.rect(0.0, 0.0, v.w, v.h, &glow);
            // The grid goes out from the middle, 80 a square.
            let (nx, ny) = ((v.cx() / 80.0) as i32, (v.cy() / 80.0) as i32);
            for i in -ny..=ny {
                p.rect(0.0, v.cy() + i as f32 * 80.0 - 0.5, v.w, 1.0, (BLUE, 0.06));
            }
            for i in -nx..=nx {
                p.rect(v.cx() + i as f32 * 80.0 - 0.5, 0.0, 1.0, v.h, (BLUE, 0.06));
            }
            Ok(())
        })?;
        let (body, light) = (kit.shape(&wedge(292.0, 352.0, 3.0, 57.0))?, kit.shape(&wedge(300.0, 312.0, 12.0, 48.0))?);
        let ring = kit.plate((v.cx() - 354.0, v.cy() - 354.0, 708.0, 708.0), |p| {
            (0..6).for_each(|i| blade(&p.shift(v.cx(), v.cy()), &body, &light, i));
            Ok(())
        })?;
        let one = |i: usize| {
            kit.plate((140.0, 8.0, 220.0, 304.0), |p| {
                blade(&p.turned(i as f32 * -60.0, 0.0, 0.0), &body, &light, i);
                Ok(())
            })
        };
        let blades = [one(0)?, one(1)?];
        let dots = kit.shape(&[Step::Move(206.0, 0.0), Step::Arc(206.0, 206.0, 0.0, false, true, -206.0, 0.0), Step::Arc(206.0, 206.0, 0.0, false, true, 206.0, 0.0), Step::Close])?;
        let arcs = kit.shape(&[arc(196.0, 0.0, 64.0), arc(196.0, 120.0, 184.0), arc(196.0, 240.0, 304.0)].concat())?;
        Ok(Reactor {
            back,
            ring,
            dots: kit.made(&dots, 2.0, Some(&kit.dashes(&[2.0, 7.0])?))?,
            arcs: kit.made(&arcs, 5.0, None)?,
            blades,
            core: None,
            left: None,
            right: None,
            hint: Hint::new(kit, ty(PETCH.at(500), 20.0, 26.0), Side::Middle, v.cx(), if v.upright() { v.h - 60.0 } else { v.h - 40.0 }, INK, |_, _, _| {})?,
        })
    }
}

fn blade(p: &Pen, body: &ID2D1PathGeometry1, light: &ID2D1PathGeometry1, i: usize) {
    let p = p.turned(i as f32 * 60.0, 0.0, 0.0);
    p.fill(body, if i % 2 == 1 { 0x7E1A20 } else { 0x8F2026 });
    p.stroke(body, 1.5, 0xE0605A);
    p.fill(light, GOLD);
    for d in [8.0, 52.0] {
        let (x, y) = at(334.0, d);
        p.circle(x, y, 5.0, 0x2A0A0E);
    }
}

/// `lit` of `count` pieces of a ring, each a part `on` of its place.
fn pieces(r: f32, count: usize, lit: std::ops::Range<usize>, on: f32) -> Vec<Step> {
    let step = 360.0 / count as f32;
    lit.flat_map(|i| arc(r, -90.0 + i as f32 * step, -90.0 + (i as f32 + on) * step)).collect()
}

impl Art for Reactor {
    fn seconds(&self) -> (f32, f32) {
        (0.6, 0.6)
    }

    fn facts(&mut self, kit: &Kit, f: &Facts) -> Result<()> {
        let v = kit.view;
        let (cx, cy) = (v.cx(), v.cy());
        let time = kit.words(&f.time(), ty(PETCH, 126.0, 128.0).spaced(-4.0))?;
        let glow = kit.blurred(
            &kit.plate((cx - 180.0, cy - 80.0, 360.0, 132.0), |p| {
                p.words(&time, Side::Middle, cx, cy - 78.0, BLUE);
                Ok(())
            })?,
            26.0,
        )?;
        let (minute, hour) = (f.now.minute as usize % 60, (f.now.hour as usize + 11) % 12 + 1);
        self.core = Some(kit.plate((cx - 286.0, cy - 286.0, 572.0, 572.0), |p| {
            let c = p.shift(cx, cy);
            c.circle(0.0, 0.0, 180.0, 0x06202E);
            c.ring(0.0, 0.0, 180.0, 3.0, None, 0xBDF1FF);
            c.stroke(&kit.shape(&pieces(270.0, 60, minute..60, 0.7))?, 26.0, 0x123A4E);
            c.stroke(&kit.shape(&pieces(270.0, 60, 0..minute, 0.7))?, 26.0, BLUE);
            c.stroke(&kit.shape(&pieces(232.0, 12, hour..12, 0.92))?, 16.0, 0x3A2C12);
            c.stroke(&kit.shape(&pieces(232.0, 12, 0..hour, 0.92))?, 16.0, GOLD);
            p.plate(&glow);
            p.words(&time, Side::Middle, cx, cy - 78.0, 0xFFFFFF);
            Ok(())
        })?);

        // At the ring's sides, or under it on an upright screen.
        let wide = 224.0 + (v.w - 1280.0).max(0.0) * 0.3;
        let edge = if v.upright() { 40.0 } else { (cx - 360.0 - wide).max(56.0) };
        let down = if v.upright() { 480.0 } else { 0.0 };
        let wide = if v.upright() { cx - 60.0 } else { wide };
        let big = ty(PETCH, 40.0, 48.0);
        let soft = if kit.over() { INK } else { SOFT };
        let day = kit.fitted(f.day(), big, wide)?;
        let date = kit.fitted(&f.date(), ty(PETCH.at(500), 28.0, 36.0), wide)?;
        let y = cy - 70.0 + down;
        let line = kit.path("M0 104H176L206 74")?;
        self.left = Some(kit.lettering(true, (edge - 4.0, y - 4.0, wide + 8.0, 120.0), |p| {
            p.words(&day, Side::Left, edge, y, INK);
            p.words(&date, Side::Left, edge, y + 48.0, soft);
            p.shift(edge, y).stroke(&line, 2.0, BLUE);
            Ok(())
        })?);
        let edge = v.w - edge;
        let y = cy - 96.0 + down;
        let outside = f.outside().map(|s| kit.fitted(&s, big, wide)).transpose()?;
        let meeting = f.meeting().map(|m| kit.fitted(&format!("Next meeting {m}"), ty(PETCH.at(500), 22.0, 38.0), wide)).transpose()?;
        let charge = power(kit, f, ty(PETCH.at(500), 26.0, 38.0), INK, GOLD)?;
        // The rows there are sit on the line together.
        let mut rows: Vec<f32> = [outside.is_some().then_some(48.0), meeting.is_some().then_some(38.0), charge.is_some().then_some(38.0)].into_iter().flatten().collect();
        let mut top = y + 124.0 - rows.iter().sum::<f32>();
        let line = kit.path("M220 142H44L14 112")?;
        self.right = Some(kit.lettering(true, (edge - wide - 4.0, y - 4.0, wide + 8.0, 152.0), |p| {
            if rows.is_empty() {
                return Ok(());
            }
            if let Some(w) = &outside {
                p.words(w, Side::Right, edge, top, INK);
                top += rows.remove(0);
            }
            if let Some(w) = &meeting {
                p.words(w, Side::Right, edge, top, soft);
                top += rows.remove(0);
            }
            if let Some(r) = &charge {
                row(p, r, Side::Right, edge, top, 38.0);
            }
            p.shift(edge - 220.0, y).stroke(&line, 2.0, BLUE);
            Ok(())
        })?);
        Ok(())
    }

    fn left(&self, kit: &Kit) -> Result<Option<Left>> {
        let v = kit.view;
        let plate = kit.plate((0.0, 0.0, v.w, v.h), |p| {
            p.plate(&self.back);
            p.plate(&self.ring);
            let c = p.shift(v.cx(), v.cy());
            c.circle(0.0, 0.0, 180.0, 0x06202E);
            c.ring(0.0, 0.0, 180.0, 3.0, None, 0xBDF1FF);
            c.stroke(&kit.shape(&pieces(270.0, 60, 0..60, 0.7))?, 26.0, 0x123A4E);
            c.stroke(&kit.shape(&pieces(232.0, 12, 0..12, 0.92))?, 16.0, 0x3A2C12);
            c.put(&self.dots, (BLUE, 0.5));
            c.put(&self.arcs, BLUE);
            p.rect(0.0, 0.0, v.w, v.h, (BACK, 0.55));
            Ok(())
        })?;
        Ok(Some(Left(plate, LEFT)))
    }

    fn draw(&self, pen: &Pen, now: &Now) -> Next {
        let v = pen.kit.view;
        if !pen.kit.over() {
            pen.plate(&self.back);
        }
        let mid = pen.shift(v.cx(), v.cy());
        let gone = now.go(BLADES);
        if gone == 0.0 {
            pen.plate(&self.ring);
        } else if gone < 1.0 {
            // Far enough for a corner of a wide or tall screen as well.
            let far = 560.0 * (v.w / 1280.0).max(v.h / 800.0);
            for i in 0..6 {
                let (x, y) = at(far, i as f32 * 60.0 + 30.0);
                mid.shift(x * gone, y * gone).turned(38.0 * gone + i as f32 * 60.0, 0.0, 0.0).plate(&self.blades[i % 2]);
            }
        }
        let left = 1.0 - now.go(CORE_FADE);
        if left > 0.0 {
            let k = mix(1.0, 0.2, now.go(CORE));
            let core = pen.scaled(k, v.cx(), v.cy()).faded(left);
            let spin = mid.scaled(k, 0.0, 0.0).turned(if now.still { 0.0 } else { (now.time / 48.0).rem_euclid(1.0) as f32 * 360.0 }, 0.0, 0.0).faded(left);
            if pen.kit.over() {
                core.circle(v.cx(), v.cy(), 291.0, (BACK, 0.9));
            }
            spin.put(&self.dots, (BLUE, 0.5));
            spin.put(&self.arcs, BLUE);
            if let Some(p) = &self.core {
                core.plate(p);
            }
        }
        let (away, left) = (200.0 * now.go(SIDES), 1.0 - now.go(SIDES_FADE));
        for (plate, way) in [(&self.left, -1.0), (&self.right, 1.0)] {
            if let Some(p) = plate {
                pen.shift(way * away, 0.0).faded(left).plate(p);
            }
        }
        self.hint.draw(pen, now);
        super::AMBIENT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_have_the_pieces_asked_for() {
        assert_eq!(pieces(270.0, 60, 0..24, 0.7).len(), 48);
        assert!(pieces(270.0, 60, 0..0, 0.7).is_empty());
        let Step::Move(x, y) = pieces(100.0, 60, 0..1, 0.7)[0] else { panic!() };
        assert!(x.abs() < 0.01 && (y + 100.0).abs() < 0.01);
    }
}
