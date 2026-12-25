//! Horizon: hills, slow clouds and someone with a kite. The sun goes down.

use windows::Win32::Graphics::Direct2D::{ID2D1Brush, ID2D1PathGeometry1};
use windows::core::Result;

use super::parts::*;
use super::{Art, Now};
use crate::ease::{EASE, EASE_IN_OUT, Move, OUT, Turn, mix, turn};
use crate::fonts::SEGOE;
use crate::kit::{Kit, Pen, Plate, Side, ty};
use crate::path::Step;
use crate::{Facts, Next};

const INK: u32 = 0xFFFFFF;
const LAND: Turn = turn(Move(0.8, 0.0, OUT), Move(0.8, 0.0, OUT));
const DUSK: Turn = turn(Move(0.6, 0.0, EASE), Move(0.6, 0.0, EASE));
const GRASS_SEED: u64 = 1628229447;

/// A line of hills: how low, how high, where it starts and how close.
#[derive(Clone, Copy)]
struct Hill(f32, f32, f32, f32);
const FAR: Hill = Hill(590.0, 44.0, 1.2, 1.0);
const MID: [(Hill, u32); 2] = [(Hill(650.0, 50.0, 3.4, 1.2), 0x3D8F68), (Hill(690.0, 40.0, 0.4, 1.1), 0x2F7A50)];
const NEAR: Hill = Hill(716.0, 46.0, 5.2, 0.8);

impl Hill {
    fn y(self, x: f32) -> f32 {
        let Hill(base, amp, start, k) = self;
        base - (x / 260.0 * k + start).sin() * amp - (x / 110.0 * k + start * 2.0).sin() * amp * 0.24
    }
    fn shape(self, kit: &Kit, wide: f32) -> Result<ID2D1PathGeometry1> {
        let mut d = vec![Step::Move(-60.0, 1000.0)];
        let mut x = -60.0;
        while x <= wide + 60.0 {
            d.push(Step::Line(x, self.y(x)));
            x += 40.0;
        }
        d.extend([Step::Line(x, 1000.0), Step::Close]);
        kit.shape(&d)
    }
}

pub struct Horizon {
    sky: Plate,
    clouds: Plate,
    far: Plate,
    mid: Plate,
    near: Plate,
    kite: [ID2D1PathGeometry1; 4],
    dusk: ID2D1Brush,
    clock: Option<Plate>,
    low: Option<Plate>,
    hint: Hint,
    /// Where the one with the kite stands.
    child: (f32, f32),
}

fn cloud(p: &Pen, x: f32, y: f32, s: f32, light: u32, shade: u32) {
    let puffs = [(0.0, 0.0, 60.0), (62.0, -34.0, 70.0), (134.0, -52.0, 86.0), (214.0, -30.0, 74.0), (284.0, -4.0, 58.0), (100.0, 14.0, 60.0), (190.0, 18.0, 64.0)];
    let p = p.shift(x, y).scaled(s, 0.0, 0.0);
    p.clip(-90.0, -180.0, 470.0, 222.0, || {
        puffs.iter().for_each(|(a, b, r)| p.circle(*a, b + 12.0, *r, shade));
        puffs.iter().for_each(|(a, b, r)| p.circle(a - 6.0, b - 8.0, r - 8.0, light));
    });
}

impl Horizon {
    pub fn new(kit: &Kit) -> Result<Horizon> {
        let v = kit.view;
        let (down, e) = (v.h - 800.0, v.w - 1280.0);
        let sky = kit.plate((0.0, -130.0, v.w, v.h + 130.0), |p| {
            let blue = kit.linear((0.0, -130.0), (0.0, v.h), &[(0.0, 0x12617C, 1.0), (0.5, 0x2B8F9E, 1.0), (0.86, 0xA7DCCB, 1.0), (1.0, 0xA7DCCB, 1.0)])?;
            p.rect(0.0, -130.0, v.w, v.h + 130.0, &blue);
            let (x, y) = (1010.0 + e * 0.8, 170.0 + down * 0.4);
            p.circle(x, y, 62.0, 0xFFF6D8);
            p.circle(x, y, 112.0, (0xFFF6D8, 0.22));
            Ok(())
        })?;
        let clouds = kit.plate((-140.0, 180.0 + down, v.w + 160.0, 460.0), |p| {
            let p = p.shift(0.0, down);
            cloud(&p, 760.0 + e * 0.7, 470.0, 1.35, 0xFFFDF4, 0xCFE6DC);
            cloud(&p, 120.0, 520.0, 1.0, 0xFFFDF4, 0xCFE6DC);
            cloud(&p, 430.0 + e * 0.2, 560.0, 0.7, 0xFFFDF4, 0xD8EBE0);
            Ok(())
        })?;
        // Each line of hills only as far down as the next leaves it seen.
        let far = kit.plate((0.0, 520.0 + down, v.w, 280.0), |p| {
            p.shift(0.0, down).fill(&FAR.shape(kit, v.w)?, 0x5FAE9E);
            Ok(())
        })?;
        let mid = kit.plate((0.0, 570.0 + down, v.w, 230.0), |p| {
            for (hill, ink) in MID {
                p.shift(0.0, down).fill(&hill.shape(kit, v.w)?, ink);
            }
            Ok(())
        })?;
        let x = 752.0 + e * 0.7;
        let child = (x, NEAR.y(x) - NEAR.y(752.0) + 612.0 + down);
        let near = kit.plate((0.0, 570.0 + down, v.w, 254.0), |p| {
            let land = p.shift(0.0, down);
            land.fill(&NEAR.shape(kit, v.w)?, 0x1F5F3C);
            let mut r = Rnd(GRASS_SEED);
            for (ink, count) in [(0x2F7A4A, 260), (0x8FC46A, 70)] {
                let more = (count as f32 * e.max(0.0) / 1320.0) as usize;
                // The page's own first, for its numbers to stay its own.
                let mut later = Rnd(r.0 + 1);
                for i in 0..count + more {
                    let r = if i < count { &mut r } else { &mut later };
                    let x = if i < count { r.next() * 1320.0 - 20.0 } else { 1300.0 + r.next() * e };
                    let y = NEAR.y(x) + r.next() * 110.0 + 2.0;
                    let h = 10.0 + r.next() * 20.0;
                    let blade = [Step::Move(x, y), Step::Quad(x + r.next() * 6.0, y - h * 0.6, x + 4.0 + r.next() * 9.0, y - h)];
                    land.stroke(&kit.shape(&blade)?, 2.0, ink);
                }
            }
            let (p, dark) = (p.shift(child.0, child.1), 0x12303A);
            p.fill(&kit.path("M-8 60L-3 28L-12 6Q-10 -8 4 -8Q16 -8 14 8L10 28L16 60H8L4 34L-1 60z")?, dark);
            p.circle(3.0, -20.0, 11.0, dark);
            p.brushed(&kit.path("M6 0L20 -8")?, 6.0, dark);
            Ok(())
        })?;
        Ok(Horizon {
            sky,
            clouds,
            far,
            mid,
            near,
            kite: [kit.path("M764 610Q850 430 1090 214")?, kit.path("M1090 214L1062 168L1108 128L1128 184z")?, kit.path("M1062 168L1128 184M1108 128L1090 214")?, kit.path("M1090 214q-16 18 -4 34q14 14 0 34")?],
            dusk: kit.linear((0.0, 0.0), (0.0, v.h), &[(0.0, 0x08102C, 0.6), (1.0, 0x46183C, 0.5)])?,
            clock: None,
            low: None,
            hint: Hint::new(kit, ty(SEGOE.at(600), 20.0, 26.0), Side::Middle, v.cx(), v.h - 61.0, INK, |_, _, _| {})?,
            child,
        })
    }
}

impl Horizon {
    /// Sky, hills, clouds and the kite.
    fn land(&self, pen: &Pen, now: &Now) {
        let v = pen.kit.view;
        let gone = now.go(LAND);
        // Above the sky as it sinks there is more of its first colour.
        pen.rect(0.0, 0.0, v.w, 1.0, 0x12617C);
        pen.shift(0.0, 120.0 * gone).plate(&self.sky);
        let far = pen.shift(0.0, 70.0 * gone);
        far.shift(if now.still { 0.0 } else { 120.0 * now.sway(90.0) }, 0.0).plate(&self.clouds);
        far.plate(&self.far);
        pen.shift(0.0, 30.0 * gone).plate(&self.mid);
        let near = pen.shift(0.0, -20.0 * gone);
        let lean = if now.still { 0.0 } else { mix(-1.5, 2.5, EASE_IN_OUT.at(now.sway(5.0))) };
        let kite = near.shift(self.child.0 - 752.0, self.child.1 - 612.0).turned(lean, 760.0, 600.0);
        kite.stroke(&self.kite[0], 1.5, (INK, 0.85));
        kite.fill(&self.kite[1], 0xE8483A);
        kite.stroke(&self.kite[2], 2.0, 0xFFF6D8);
        kite.stroke(&self.kite[3], 3.0, 0xE8483A);
        near.plate(&self.near);
    }
}

impl Art for Horizon {
    fn seconds(&self) -> (f32, f32) {
        (0.8, 0.8)
    }

    fn facts(&mut self, kit: &Kit, f: &Facts) -> Result<()> {
        let v = kit.view;
        let time = kit.words(&f.time(), ty(SEGOE.at(600), 218.0, 212.0).spaced(-10.0))?;
        let date = kit.words(&f.day_date(), ty(SEGOE.at(600), 38.0, 46.0))?;
        self.clock = Some(kit.lettering(false, (40.0, 30.0, time.w.max(date.w) + 60.0, 274.0), |p| {
            p.words(&time, Side::Left, 56.0, 36.0, INK);
            p.words(&date, Side::Left, 68.0, 252.0, INK);
            Ok(())
        })?);
        let t = ty(SEGOE.at(600), 22.0, 30.0);
        let y = v.h - 64.0;
        // The hint stands between them.
        let side = v.cx() - 56.0 - 130.0;
        let rest = joined([text(kit, f.outside(), t, INK, side - 130.0)?, power(kit, f, t, INK, INK)?], 28.0);
        let playing = song(kit, f, t, INK, INK, side)?;
        self.low = Some(kit.lettering(true, (0.0, y - 4.0, v.w, 40.0), |p| {
            if let Some(s) = &playing {
                row(p, s, Side::Left, 56.0, y, 30.0);
            }
            row(p, &rest, Side::Right, v.w - 56.0, y, 30.0);
            Ok(())
        })?);
        Ok(())
    }

    fn draw(&self, pen: &Pen, now: &Now) -> Next {
        let v = pen.kit.view;
        let scene = !pen.kit.over();
        if scene {
            self.land(pen, now);
        }
        let left = 1.0 - now.go(FADE);
        if let Some(p) = &self.clock {
            pen.shift(0.0, -60.0 * now.go(MOVE)).faded(left).plate(p);
        }
        if let Some(p) = &self.low {
            pen.faded(1.0 - now.go(AWAY)).plate(p);
        }
        self.hint.draw(pen, now);
        let dusk = now.go(DUSK);
        if scene && dusk > 0.0 {
            pen.faded(dusk).rect(0.0, 0.0, v.w, v.h, &self.dusk);
        }
        if scene { super::AMBIENT } else { super::REST }
    }
}
