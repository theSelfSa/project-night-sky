//! Neon: the time in glass tubes over a wet street at night.

use windows::Win32::Graphics::Direct2D::ID2D1BitmapBrush1;
use windows::core::Result;
use windows_numerics::Matrix3x2;

use super::parts::*;
use super::{Art, Left, Now};
use crate::ease::{EASE, LINEAR, Move, Turn, mix, turn};
use crate::fonts::{GOTHIC, NEON, SEGOE};
use crate::kit::{Kit, Pen, Plate, Side, ty};
use crate::{Facts, Next};

const INK: u32 = 0xF1F3FF;
const BLUE: u32 = 0x39C6FF;
const RED: u32 = 0xFF4A3D;
/// Where the street begins, on the page.
const STREET: f32 = 600.0;

const TOWN: Turn = turn(Move(0.4, 0.0, EASE), Move(0.4, 0.0, EASE));
/// The street stays, lit by its signs.
const LEFT: Turn = turn(Move(0.35, 0.2, EASE), Move(0.3, 0.0, EASE));
/// Each tube goes out at once, one after another, and lights again later.
const fn tube(at: f32) -> Turn {
    turn(Move(0.0, at, LINEAR), Move(0.05, 0.5, LINEAR))
}
const HOUR: Turn = tube(0.09);
const MINUTE: Turn = tube(0.24);
const COLON: Turn = tube(0.34);
/// The dead glass still shows a little; that goes as well by the last frame,
/// for the picture behind the PIN page can't tell the time.
const GLASS: Turn = turn(Move(0.22, 0.35, EASE), Move(0.1, 0.4, EASE));

pub struct Neon {
    town: Plate,
    walker: Plate,
    rain: ID2D1BitmapBrush1,
    /// The rain's piece in pixels, for its brush to be laid out in units.
    drop: (f32, f32),
    /// Hour, colon, minute; each with its picture in the wet street.
    tubes: Option<[(Plate, Plate); 3]>,
    night: Vec<Plate>,
    date: Option<Plate>,
    low: Option<Plate>,
    hint: Hint,
}

const STREET_SEED: u64 = 1837534748;
const TOWERS_SEED: u64 = 449087697;

fn sign(p: &Pen, (x, y, w, h): (f32, f32, f32, f32), ink: u32, text: &str, size: f32) -> Result<()> {
    p.rect(x, y, w, h, 0x080A16);
    p.frame(x - 1.5, y - 1.5, w + 3.0, h + 3.0, 0.0, 3.0, ink);
    for (i, c) in text.chars().enumerate() {
        let k = p.kit.words(c.encode_utf8(&mut [0; 4]), ty(GOTHIC, size, 0.0))?;
        p.on_line(&k, Side::Middle, x + w * 0.5, y + size * 1.05 + i as f32 * size * 1.12, ink);
    }
    Ok(())
}

impl Neon {
    pub fn new(kit: &Kit) -> Result<Neon> {
        let v = kit.view;
        // The street keeps to the foot of the screen, the houses to its sides.
        let (low, right) = (v.h - 800.0, v.w - 1280.0);
        let town = kit.plate((0.0, 0.0, v.w, v.h), |p| {
            let sky = kit.linear((0.0, 0.0), (0.0, 620.0 + low), &[(0.0, 0x0A0C1E, 1.0), (0.62, 0x2A1F56, 1.0), (0.76, 0x6A2A62, 1.0)])?;
            p.rect(0.0, 0.0, v.w, 620.0 + low, &sky);
            let p = p.shift(0.0, low);
            let mut r = Rnd(TOWERS_SEED);
            let towers: Vec<f32> = (0..16).map(|_| 420.0 - r.next() * 130.0).collect();
            for i in 0..((v.w - 704.0) / 36.0).round().max(0.0) as usize {
                p.rect(360.0 + i as f32 * 36.0, towers[if i < 16 { i } else { i * 7 % 16 }], 34.0, 260.0, 0x221A4C);
            }
            street(&p, right);
            for (from, bend, down, to) in [(120.0, 400.0, 210.0, 90.0), (160.0, 520.0, 250.0, 150.0), (70.0, 700.0, 190.0, 40.0)] {
                p.stroke(&kit.path(&format!("M0 {from}Q{} {down} {} {to}", bend * v.w / 1280.0, v.w))?, 3.0, 0x05060D);
            }
            let ground = kit.linear((0.0, STREET), (0.0, 800.0), &[(0.0, 0x1B1638, 1.0), (1.0, 0x05060D, 1.0)])?;
            p.rect(0.0, STREET, v.w, 200.0, &ground);
            let left = |p: &Pen| sign(p, (84.0, 190.0, 74.0, 262.0), BLUE, "電脳街", 72.0);
            let far = |p: &Pen| sign(p, (1118.0 + right, 150.0, 78.0, 282.0), RED, "拉麺屋", 76.0);
            left(&p)?;
            sign(&p, (236.0, 330.0, 54.0, 186.0), 0xB99CFF, "喫茶店", 50.0)?;
            far(&p)?;
            sign(&p, (996.0 + right, 356.0, 52.0, 130.0), BLUE, "夜市", 50.0)?;
            // The two large signs lie in the wet street.
            let wet = p.with(Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: -1.0, M31: 0.0, M32: 1206.0 }).faded(0.34);
            left(&wet)?;
            far(&wet)
        })?;
        let c = v.cx() - 640.0;
        let walker = kit.plate((v.cx() - 130.0, 530.0 + low, 260.0, 230.0), |p| {
            let p = p.shift(c, low);
            p.oval(640.0, 742.0, 120.0, 10.0, (0x03040A, 0.8));
            let dark = 0x04050C;
            p.fill(&kit.path("M560 600Q640 512 720 600Q700 590 680 600Q660 588 640 600Q620 588 600 600Q580 590 560 600z")?, dark);
            p.line((640.0, 540.0), (640.0, 690.0), 4.0, dark);
            p.circle(622.0, 622.0, 15.0, dark);
            p.fill(&kit.path("M600 642Q622 630 646 642L654 700H594zM600 698h16l-2 44h-12zM626 698h16l-1 44h-12z")?, dark);
            p.stroke(&kit.path("M560 600Q640 512 720 600")?, 2.0, (0xFF8A80, 0.8));
            Ok(())
        })?;
        // One piece of rain, as a whole number of pixels so that it joins up:
        // CSS's 98.5 degree gradient over 24 by 160.
        let drop = ((24.0 * v.u).round().max(1.0), (160.0 * v.u).round().max(1.0));
        let piece = kit.plate((0.0, 0.0, drop.0 / v.u, drop.1 / v.u), |p| {
            let (s, c) = 98.5f32.to_radians().sin_cos();
            let half = (24.0 * s.abs() + 160.0 * c.abs()) * 0.5;
            let (dx, dy) = (s * half, -c * half);
            let ink = 0xBCD6FF;
            let streak = kit.linear((12.0 - dx, 80.0 - dy), (12.0 + dx, 80.0 + dy), &[(0.0, ink, 0.0), (0.47, ink, 0.0), (0.495, ink, 1.0), (0.52, ink, 0.0), (1.0, ink, 0.0)])?;
            p.rect(-1.0, -1.0, 26.0, 162.0, &streak);
            Ok(())
        })?;
        Ok(Neon {
            town,
            walker,
            rain: kit.wrapping_brush(&piece)?,
            drop,
            tubes: None,
            night: Vec::new(),
            date: None,
            low: None,
            hint: Hint::new(kit, ty(NEON, 20.0, 26.0), Side::Left, 56.0, 44.0, INK, |_, _, _| {})?,
        })
    }
}

impl Neon {
    /// The rain in its two layers, each as far down as `fall` says.
    fn rains(&self, pen: &Pen, fall: impl Fn(f64) -> f32) {
        let v = pen.kit.view;
        for (secs, a) in [(0.5, 0.30), (0.8, 0.16)] {
            let fall = fall(secs);
            let m = Matrix3x2 { M11: 24.0 / self.drop.0, M12: 0.0, M21: 0.0, M22: 160.0 / self.drop.1, M31: -24.0 * fall, M32: 160.0 * fall };
            pen.faded(a).tiled(&self.rain, m, v.w, v.h);
        }
    }
}

/// The houses at both sides, a window here and there lit.
fn street(p: &Pen, right: f32) {
    let mut r = Rnd(STREET_SEED);
    let tone = |v: f32| (v * 10.0).round() / 10.0;
    for side in [false, true] {
        let mut x = if side { 1290.0 + right } else { -10.0 };
        for (i, wall) in [0x070914, 0x0A0E20, 0x0E132C, 0x131A3A, 0x182148].into_iter().enumerate() {
            let (w, h) = (92.0 - i as f32 * 8.0, 700.0 - i as f32 * 92.0);
            let left = if side { x - w } else { x };
            let top = STREET - h + i as f32 * 16.0;
            p.rect(left, top, w, h, wall);
            let mut row = 0.0;
            while row < h / 34.0 - 2.0 {
                let mut col = 0.0;
                while col < w / 24.0 - 1.0 {
                    if r.next() > 0.66 {
                        let ink = if r.next() > 0.3 { 0xFFCF8A } else { 0x7FD8FF };
                        p.rect(left + 9.0 + col * 22.0, top + 18.0 + row * 32.0, 12.0, 17.0, (ink, tone(0.25 + r.next() * 0.6)));
                    }
                    col += 1.0;
                }
                row += 1.0;
            }
            x = if side { x - w } else { x + w };
        }
    }
}

impl Art for Neon {
    fn seconds(&self) -> (f32, f32) {
        (0.57, 0.55)
    }

    fn facts(&mut self, kit: &Kit, f: &Facts) -> Result<()> {
        let v = kit.view;
        let low = v.h - 800.0;
        let t = ty(NEON, 300.0, 300.0);
        let parts = [(kit.words(&f.hour(), t)?, 0xFFE9E6, [(6.0, RED), (22.0, RED), (60.0, 0xFF2B1E)]), (kit.words(":", t)?, 0xE8FAFF, [(6.0, BLUE), (22.0, BLUE), (50.0, 0x0D8FE0)]), (kit.words(&f.minute(), t)?, 0xFFE9E6, [(6.0, RED), (22.0, RED), (60.0, 0xFF2B1E)])];
        let whole: f32 = parts.iter().map(|p| p.0.w).sum::<f32>();
        let mut x = v.cx() - whole * 0.5;
        // In the street the clock lies upside down, four fifths as tall, and
        // is lost towards the foot of the screen.
        let fade = kit.linear((0.0, 596.0 + low), (0.0, 800.0 + low), &[(0.0, 0, 1.0), (1.0, 0, 0.0)])?;
        let mut made = Vec::new();
        for (part, ink, glow) in &parts {
            let y = 214.0 + low;
            let room = (x - 40.0, y - 10.0, part.w + 80.0, 320.0);
            let mut soft = Vec::new();
            for (blur, colour) in glow {
                let shape = kit.plate(room, |p| {
                    p.words(part, Side::Left, x, y, *colour);
                    Ok(())
                })?;
                soft.push(kit.blurred(&shape, *blur)?);
            }
            let out = (room.0 - 60.0, room.1 - 60.0, room.2 + 120.0, room.3 + 120.0);
            let lit = kit.plate(out, |p| {
                soft.iter().rev().for_each(|s| p.plate(s));
                p.words(part, Side::Left, x, y, *ink);
                Ok(())
            })?;
            let wet = kit.plate((out.0, 596.0 + low, out.2, 204.0), |p| {
                // Moved down into its box, then turned over about a line 150
                // down in it.
                let (down, axis) = (596.0 - 214.0, 596.0 + low + 150.0);
                let over = p.with(Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: -0.8, M31: 0.0, M32: axis - 0.8 * (down - axis) });
                p.masked(out.0, 596.0 + low, out.2, 204.0, &fade, || {
                    soft.iter().rev().for_each(|s| over.plate(s));
                    over.words(part, Side::Left, x, y, *ink);
                });
                Ok(())
            })?;
            made.push((lit, wet));
            x += part.w;
        }
        // On a wallpaper each has a night of its own, which goes out with it.
        self.night.clear();
        if kit.over() {
            let a = kit.shade(v.cx() - whole * 0.5, 194.0 + low, whole, 340.0);
            let mut x = v.cx() - whole * 0.5;
            for ((lit, _), (part, ..)) in made.iter().zip(&parts) {
                let (wide, close) = (kit.shadow(lit, 130.0)?, kit.shadow(lit, 40.0)?);
                self.night.push(kit.plate((x - 300.0, low - 6.0, part.w + 600.0, 740.0), |p| {
                    p.faded(a * 0.8).plate(&wide);
                    p.faded(a * 0.8).plate(&close);
                    Ok(())
                })?);
                x += part.w;
            }
        }
        self.tubes = made.try_into().ok();

        let date = kit.words(&f.day_date(), ty(NEON, 34.0, 42.0))?;
        let y = 156.0 + low;
        let room = (v.cx() - date.w * 0.5 - 10.0, y - 4.0, date.w + 20.0, 50.0);
        let glow = kit.blurred(
            &kit.plate(room, |p| {
                p.words(&date, Side::Middle, v.cx(), y, BLUE);
                Ok(())
            })?,
            14.0,
        )?;
        self.date = Some(kit.lettering(true, (room.0 - 24.0, room.1 - 24.0, room.2 + 48.0, room.3 + 48.0), |p| {
            p.plate(&glow);
            p.words(&date, Side::Middle, v.cx(), y, INK);
            Ok(())
        })?);

        let t = ty(SEGOE, 21.0, 28.0);
        let y = v.h - 62.0;
        let rest = joined([text(kit, f.outside(), t, INK, v.w * 0.4)?, power(kit, f, t, INK, BLUE)?], 28.0);
        let playing = song(kit, f, t, BLUE, INK, v.w - 112.0 - wide(&rest) - 60.0)?;
        self.low = Some(kit.lettering(true, (0.0, y - 4.0, v.w, 40.0), |p| {
            if let Some(s) = &playing {
                row(p, s, Side::Left, 56.0, y, 28.0);
            }
            row(p, &rest, Side::Right, v.w - 56.0, y, 28.0);
            Ok(())
        })?);
        Ok(())
    }

    fn left(&self, kit: &Kit) -> Result<Option<Left>> {
        let v = kit.view;
        let plate = kit.plate((0.0, 0.0, v.w, v.h), |p| {
            p.plate(&self.town);
            p.plate(&self.walker);
            self.rains(p, |_| 0.0);
            p.rect(0.0, 0.0, v.w, v.h, (0x05060D, 0.45));
            Ok(())
        })?;
        Ok(Some(Left(plate, LEFT)))
    }

    fn draw(&self, pen: &Pen, now: &Now) -> Next {
        let v = pen.kit.view;
        let scene = !pen.kit.over();
        if scene {
            pen.plate(&self.town);
        }
        let dark = now.go(TOWN);
        if scene && dark > 0.0 {
            pen.rect(0.0, 0.0, v.w, v.h, (0x000000, 0.45 * dark));
        }
        if let Some(tubes) = &self.tubes {
            // The minutes' tube is an old one: every nine seconds it stutters.
            let buzz = if now.still {
                1.0
            } else {
                match (now.time / 9.0).rem_euclid(1.0) {
                    p if (0.965..0.972).contains(&p) => 0.45,
                    p if (0.98..0.985).contains(&p) => 0.6,
                    _ => 1.0,
                }
            };
            let glass = 1.0 - now.go(GLASS);
            let lit = [HOUR, COLON, MINUTE].map(|t| mix(1.0, 0.05, now.go(t)) * glass);
            for (p, a) in self.night.iter().zip(lit) {
                pen.faded(a).plate(p);
            }
            for (i, (tube, _)) in tubes.iter().enumerate() {
                pen.faded(lit[i] * if i == 2 { buzz } else { 1.0 }).plate(tube);
            }
            for (i, (_, wet)) in tubes.iter().enumerate().filter(|_| scene) {
                pen.faded(0.42 * lit[i] * if i == 2 { buzz } else { 1.0 }).plate(wet);
            }
        }
        if scene {
            pen.plate(&self.walker);
        }
        if scene {
            self.rains(pen, |secs| if now.still { 0.0 } else { now.cycle(secs) });
        }
        if let Some(p) = &self.date {
            pen.faded(1.0 - now.go(FADE)).plate(p);
        }
        if let Some(p) = &self.low {
            pen.faded(1.0 - now.go(AWAY)).plate(p);
        }
        self.hint.draw(pen, now);
        super::AMBIENT
    }
}
