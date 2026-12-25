//! Paper: an ink circle round a red sun, and a drop of ink that covers it all.

use windows::core::Result;

use super::parts::*;
use super::{Art, Left, Now};
use crate::ease::{Curve, EASE, HEAVY, Move, OFF, Turn, mix, turn};
use crate::fonts::{BRUSH, GOTHIC};
use crate::kit::{Kit, Pen, Plate, Side, View, Words, ty};
use crate::path::Step;
use crate::{Facts, Next};

const SHEET: u32 = 0xF3EEE1;
const INK: u32 = 0x16140F;
const RED: u32 = 0xC5281F;
const PALE: u32 = 0xF7F2E6;
const BLOT: Turn = turn(Move(0.85, 0.0, Curve(0.75, 0.0, 0.5, 1.0)), Move(0.5, 0.0, OFF));
/// In the ink the same picture shows again, by night.
const LEFT: Turn = turn(Move(0.35, 0.5, EASE), Move(0.3, 0.0, EASE));
const SEAL: Turn = turn(Move(0.28, 0.0, HEAVY), Move(0.28, 0.0, HEAVY));

/// On a wallpaper the sheet is cut into a scroll with the time written down it,
/// and a slip with everything else. They leave instead of the ink spreading.
const AWAY_UP: Turn = off(0.6, 0.06, 0.5);
const AWAY_LEFT: Turn = off(0.5, 0.0, 0.5);
/// From the right: where the scroll begins and ends.
const SCROLL: (f32, f32) = (524.0, 48.0);

/// The picture's colours, by day and by night.
struct Tone {
    sheet: u32,
    ink: u32,
    sun: u32,
    /// The nearest hills, from their tops down.
    near: [u32; 3],
}
const DAY: Tone = Tone { sheet: SHEET, ink: INK, sun: RED, near: [0x3A362D, 0x1C1A14, INK] };
const NIGHT: Tone = Tone { sheet: INK, ink: 0x8F8876, sun: 0x8E211B, near: [0x0E0D0A, 0x0B0A08, 0x080705] };

pub struct Paper {
    sheet: Plate,
    seal: Plate,
    text: Option<Plate>,
    /// The scroll and the slip, once there is a wallpaper to lie on.
    cut: Option<(Plate, Plate)>,
    hint: Hint,
    /// The seal's middle, where the drop falls.
    drop: (f32, f32),
}

/// Where the page's random numbers stood when it drew the circle.
const ENSO: u64 = 357899414;

/// How much higher the brush's letters stand under one another than beside
/// one another, in parts of their size.
const UP: f32 = 0.056;

/// Where the sun is: the hills stay at the foot, and it between them and the
/// top.
pub fn sun(v: View) -> (f32, f32) {
    let (o, low) = (v.cx() - 640.0, v.h - 800.0);
    if v.upright() { (v.w * 0.42, v.h - 420.0) } else { (520.0 + o * 0.6, 410.0 + low * 0.6) }
}

impl Paper {
    /// The picture without a word on it.
    fn picture(kit: &Kit, tone: &Tone) -> Result<Plate> {
        let v = kit.view;
        let (o, low) = (v.cx() - 640.0, v.h - 800.0);
        let sun = if kit.over() {
            // The scroll is too narrow for it.
            (-v.w, 0.0)
        } else {
            sun(v)
        };
        let ink = tone.ink;
        kit.plate((0.0, 0.0, v.w, v.h), |p| {
            p.rect(0.0, 0.0, v.w, v.h, tone.sheet);
            if tone.sheet == SHEET {
                fibres(p, v.w, v.h)?;
            }
            p.circle(sun.0, sun.1, 84.0, tone.sun);
            let mut r = Rnd(ENSO);
            enso(p, sun, 200.0, ink, &mut r)?;
            for (base, amp, stops, a) in [
                (640.0, 150.0, [(0.0, ink, 0.85), (0.55, ink, 0.22), (1.0, ink, 0.0)], 0.3),
                (690.0, 130.0, [(0.0, ink, 0.85), (0.55, ink, 0.22), (1.0, ink, 0.0)], 0.5),
                (748.0, 90.0, [(0.0, tone.near[0], 1.0), (0.5, tone.near[1], 1.0), (1.0, tone.near[2], 1.0)], 1.0),
            ] {
                let hill = kit.shape(&wash(base, amp, &mut r, o))?;
                let (_, y, _, h) = kit.bounds(&hill)?;
                let ink = kit.linear((0.0, y), (0.0, y + h), &stops)?;
                p.shift(0.0, low).faded(a).fill(&hill, &ink);
            }
            for (x, y, s) in [(560.0, 96.0, 1.1), (624.0, 130.0, 0.8), (614.0, 72.0, 0.65), (676.0, 104.0, 0.5)] {
                let n = |v: f32| v * s;
                let bird = kit.path(&format!(
                    "M{x} {y}q{} {} {} {}q{} {} {} {}q{} {} {} {}q{} {} {} {}z",
                    n(-9.0), n(-9.0), n(-22.0), n(-6.0), n(12.0), n(1.0), n(21.0), n(11.0), n(10.0), n(-13.0), n(25.0), n(-14.0), n(-14.0), n(-2.0), n(-24.0), n(9.0)
                ))?;
                // An upright sheet has its room for them under the date.
                let (dx, dy) = if kit.over() { (-v.w, 0.0) } else if v.upright() { (-220.0, 600.0) } else { (o * 0.6, 0.0) };
                p.shift(dx, dy).fill(&bird, ink);
            }
            Ok(())
        })
    }

    pub fn new(kit: &Kit) -> Result<Paper> {
        let v = kit.view;
        let sheet = Paper::picture(kit, &DAY)?;
        let drop = (v.w - 440.0, 518.0);
        let sign = kit.words("封", ty(BRUSH, 56.0, 76.0))?;
        let seal = kit.plate((drop.0 - 40.0, drop.1 - 40.0, 80.0, 80.0), |p| {
            p.rect(drop.0 - 38.0, drop.1 - 38.0, 76.0, 76.0, RED);
            p.words(&sign, Side::Middle, drop.0, drop.1 - 38.0, PALE);
            Ok(())
        })?;
        Ok(Paper { sheet, seal, text: None, cut: None, hint: Hint::new(kit, ty(BRUSH, 20.0, 26.0), Side::Left, 66.0, v.h - 60.0, if kit.over() { INK } else { PALE }, |p, w, x| {
            if kit.over() {
                p.rect(x - 16.0, v.h - 68.0, w.w + 32.0, 42.0, SHEET);
            }
        })?, drop })
    }
}

fn fibres(p: &Pen, w: f32, h: f32) -> Result<()> {
    let mut r = Rnd(11);
    // The page's own 150, then as many more as a larger sheet has room for.
    let (more_w, more_h) = ((w - 1280.0).max(0.0), (h - 800.0).max(0.0));
    let right = (150.0 * more_w * 800.0 / 1_024_000.0) as usize;
    let below = (150.0 * more_h * w / 1_024_000.0) as usize;
    for i in 0..150 + right + below {
        let (x, y) = (r.next(), r.next());
        let (x, y) = if i < 150 {
            (x * 1280.0, y * 800.0)
        } else if i < 150 + right {
            (1280.0 + x * more_w, y * 800.0)
        } else {
            (x * w, 800.0 + y * more_h)
        };
        let (a, l) = (r.next() * 6.3, 8.0 + r.next() * 26.0);
        let (s, c) = a.sin_cos();
        let d = [Step::Move(x, y), Step::Quad(x + c * l * 0.5 + 4.0, y + s * l * 0.5, x + c * l, y + s * l)];
        p.stroke(&p.kit.shape(&d)?, 1.0, if r.next() > 0.5 { 0xCFC6B0 } else { 0xFFFDF6 });
    }
    Ok(())
}

/// A circle in one stroke of a dry brush: 26 hairs of it.
fn enso(p: &Pen, (cx, cy): (f32, f32), radius: f32, ink: u32, r: &mut Rnd) -> Result<()> {
    for k in 0..26 {
        let rr = radius - 17.0 + k as f32 * 1.4 + r.next() * 1.4;
        let from = -62.0 + r.next() * 7.0 + k as f32 * 0.25;
        let sweep = 300.0 + r.next() * 34.0 - if k % 5 == 0 { 26.0 } else { 0.0 };
        let (x0, y0) = at(rr, from);
        let (x1, y1) = at(rr + r.next() * 5.0 - 2.0, from + sweep);
        let hair = p.kit.shape(&[Step::Move(cx + x0, cy + y0), Step::Arc(rr, rr, 0.0, true, true, cx + x1, cy + y1)])?;
        let line = 1.0 + r.next() * 2.6;
        p.brushed(&hair, line, (ink, 0.55 + r.next() * 0.45));
    }
    Ok(())
}

/// A row of hills. The page's own are in its middle; `o` is how far that is
/// from the left, and to both sides they go on as they came.
fn wash(base: f32, amp: f32, r: &mut Rnd, o: f32) -> Vec<Step> {
    let (mut q, mut x, mut up) = (vec![(-80.0, base)], -80.0, true);
    while x < 1360.0 {
        x += 45.0 + r.next() * 95.0;
        q.push((x, if up { base - amp * (0.45 + r.next() * 0.75) } else { base - amp * r.next() * 0.3 }));
        up = !up;
    }
    let last = q[q.len() - 1].0;
    let far = if o > 0.0 { o + 200.0 } else { 0.0 };
    let mut all: Vec<(f32, f32)> = q.iter().skip(1).rev().filter(|(x, _)| -160.0 - x >= -far && *x > -80.0).map(|&(x, y)| (-160.0 - x, y)).collect();
    all.extend(&q);
    all.extend(q.iter().rev().skip(1).map(|&(x, y)| (2.0 * last - x, y)).filter(|(x, _)| *x < 1280.0 + far));
    let foot = 820.0;
    let mut d = vec![Step::Move(all[0].0 + o, foot), Step::Line(all[0].0 + o, all[0].1)];
    for i in 1..all.len() - 1 {
        let (a, b) = (all[i], all[i + 1]);
        d.push(Step::Quad(a.0 + o, a.1, (a.0 + b.0) * 0.5 + o, (a.1 + b.1) * 0.5));
    }
    d.extend([Step::Line(all[all.len() - 1].0 + o, foot), Step::Close]);
    d
}

impl Paper {
    fn lay(&mut self, kit: &Kit, f: &Facts, (time, date): (&Words, &Words), columns: impl FnOnce(&Pen)) -> Result<()> {
        let v = kit.view;
        // Each lies a little above the wallpaper.
        let raised = |(x, y, w, h): (f32, f32, f32, f32), draw: &dyn Fn(&Pen) -> Result<()>| -> Result<Plate> {
            let flat = kit.plate((x, y, w, h), draw)?;
            let shade = kit.shadow(&flat, 44.0)?;
            kit.plate((x - 70.0, y - 70.0, w + 140.0, h + 150.0), |p| {
                p.shift(0.0, 10.0).faded(0.55).plate(&shade);
                p.plate(&flat);
                Ok(())
            })
        };
        let (left, wide) = (v.w - SCROLL.0, SCROLL.0 - SCROLL.1);
        // An upright screen has no room beside the scroll, but plenty below.
        let tall = if v.upright() { (v.h - 44.0).min(860.0) } else { v.h - 44.0 };
        let written = kit.plate((left, 0.0, wide, tall), |p| {
            p.shift(0.0, tall + 44.0 - v.h).plate(&self.sheet);
            columns(p);
            // The rod it is wound on.
            p.rect(left, tall - 14.0, wide, 14.0, 0x2A2620);
            Ok(())
        })?;
        let scroll = raised((left, -20.0, wide, tall + 20.0), &|p| {
            p.plate(&written);
            Ok(())
        })?;
        let t = ty(BRUSH, 25.0, 38.0);
        let most = if v.upright() { v.w - 200.0 } else { left - 36.0 - 40.0 - 60.0 };
        let rows = [f.outside(), f.meeting().map(|m| format!("Next meeting {m}")), f.charge()].into_iter().flatten().map(|s| kit.cut(&s, t, most)).collect::<Result<Vec<_>>>()?;
        let w = rows.iter().map(|w| w.w).fold(time.w.max(date.w + 6.0), f32::max) + 58.0;
        let h = 182.0 + if rows.is_empty() { 0.0 } else { 18.0 + 38.0 * rows.len() as f32 };
        let top = if v.upright() { (tall + 40.0).min(v.h - h - 90.0) } else { 36.0 };
        let slip = raised((36.0, top, w, h), &|p| {
            let p = &p.shift(0.0, top - 36.0);
            p.rect(36.0, 36.0, w, h, SHEET);
            fibres(p, 1280.0, 800.0)?;
            p.words(time, Side::Left, 60.0, 52.0, INK);
            p.words(date, Side::Left, 66.0, 160.0, INK);
            if !rows.is_empty() {
                p.rect(66.0, 210.0, w - 60.0, 1.0, (INK, 0.3));
            }
            for (i, r) in rows.iter().enumerate() {
                p.words(r, Side::Left, 66.0, 221.0 + 38.0 * i as f32, INK);
            }
            Ok(())
        })?;
        self.cut = Some((scroll, slip));
        Ok(())
    }
}

impl Art for Paper {
    fn seconds(&self) -> (f32, f32) {
        (0.85, 0.5)
    }

    fn facts(&mut self, kit: &Kit, f: &Facts) -> Result<()> {
        let v = kit.view;
        let time = kit.words(&f.time(), ty(BRUSH, 104.0, 104.0).spaced(-2.0))?;
        let date = kit.words(&f.day_date(), ty(BRUSH, 30.0, 38.0))?;
        // Kanji stand one under another, each as tall as it is wide.
        let down = |s: &str, size: f32| -> Result<Vec<(Words, f32)>> {
            let mut y = 0.0;
            s.chars()
                .map(|c| {
                    let at = y;
                    y += if c == ' ' { size * 0.3 } else { size };
                    // The brush has no letters for a few rare kanji: Gothic does.
                    Ok((kit.words(c.encode_utf8(&mut [0; 4]), ty(if c == ' ' { GOTHIC } else { BRUSH }, size, size))?, at))
                })
                .collect()
        };
        let (hour, minute) = f.time_kanji();
        let columns = [(down(&hour, 118.0)?, 118.0, v.w - 147.0, 60.0, INK), (down(&minute, 118.0)?, 118.0, v.w - 293.0, 60.0, INK), (down(&f.date_kanji(), 34.0)?, 34.0, v.w - 434.0, 70.0, 0x47433A)];
        let t = ty(BRUSH, 25.0, 32.0);
        let facts = joined([text(kit, f.outside(), t, PALE, 420.0)?, text(kit, f.meeting().map(|m| format!("Next meeting {m}")), t, PALE, 320.0)?, text(kit, f.charge(), t, PALE, 100.0)?], 32.0);
        if kit.over() {
            return self.lay(kit, f, (&time, &date), |p| {
                for (letters, size, x, y, ink) in &columns {
                    for (w, down) in letters {
                        p.words(w, Side::Middle, *x, y + down - UP * size, *ink);
                    }
                }
            });
        }
        self.text = Some(kit.plate((0.0, 0.0, v.w, v.h), |p| {
            p.words(&time, Side::Left, 60.0, 52.0, INK);
            p.words(&date, Side::Left, 66.0, 160.0, INK);
            for (letters, size, x, y, ink) in &columns {
                for (w, down) in letters {
                    p.words(w, Side::Middle, *x, y + down - UP * size, *ink);
                }
            }
            row(p, &facts, Side::Right, v.w - 60.0, v.h - 66.0, 32.0);
            Ok(())
        })?);
        Ok(())
    }

    fn left(&self, kit: &Kit) -> Result<Option<Left>> {
        Ok(Some(Left(Paper::picture(kit, &NIGHT)?, LEFT)))
    }

    fn draw(&self, pen: &Pen, now: &Now) -> Next {
        let v = pen.kit.view;
        if let Some((scroll, slip)) = &self.cut {
            let (up, left) = (now.go(AWAY_UP), now.go(AWAY_LEFT));
            if up < 1.0 {
                let p = pen.shift(0.0, -(v.h + 60.0) * up);
                p.plate(scroll);
                p.plate(&self.seal);
            }
            if left < 1.0 {
                pen.shift(-v.w * 0.7 * left, 0.0).plate(slip);
            }
            self.hint.draw(pen, now);
            return super::REST;
        }
        let (x, y) = self.drop;
        // The page's drop is 1600 at its largest; a wider sheet needs more.
        let far = x.max(v.w - x).hypot(y.max(v.h - y)) * 1.02;
        let gone = now.go(BLOT);
        if gone < 1.0 {
            pen.plate(&self.sheet);
            if let Some(p) = &self.text {
                pen.plate(p);
            }
            self.hint.draw(pen, now);
            pen.scaled(mix(1.0, 0.86, now.go(SEAL)), x, y).plate(&self.seal);
            if gone > 0.0 {
                pen.circle(x, y, far.max(1600.0) * gone, INK);
            }
        } else {
            pen.rect(0.0, 0.0, v.w, v.h, INK);
        }
        super::REST
    }
}
