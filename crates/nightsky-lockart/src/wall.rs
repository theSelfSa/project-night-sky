//! The picture behind Depth, Hatch and Quiet: the user's wallpaper with the
//! cutout of its subject, or Project Night Sky's own robot when there is none.

use windows::Win32::Graphics::Direct2D::ID2D1Brush;
use windows::core::Result;

use crate::{Ground, Layers};
use crate::design::Now;
use crate::ease::{Curve, Move, Turn, mix, turn};
use crate::kit::{Kit, Pen, Plate};

static BACK: &[u8] = include_bytes!("../art/back.svg");
static FRONT: &[u8] = include_bytes!("../art/front.svg");
/// The size the robot picture was drawn at; its sky goes 130 further up.
const ART: (f32, f32) = (1280.0, 800.0);
const SKY: f32 = 130.0;
/// The colour its sky ends in.
const TOP: u32 = 0x0D0308;

/// The layers stand this much larger than the screen at rest, so that they
/// can follow the pointer, and settle to its size as it opens.
pub const LOOSE: f32 = 1.03;
const SETTLE: Turn = turn(Move(0.7, 0.0, Curve(0.2, 0.8, 0.2, 1.0)), Move(0.7, 0.0, Curve(0.2, 0.8, 0.2, 1.0)));

/// How far each layer follows the pointer.
pub const FAR: f32 = 5.0;
pub const MID: f32 = 11.0;
pub const NEAR: f32 = 20.0;

/// Something that follows the pointer is baked with this pen, at the size it
/// has at rest, …
pub fn loose<'a>(pen: &Pen<'a>) -> Pen<'a> {
    let v = pen.kit.view;
    pen.scaled(LOOSE, v.cx(), v.cy())
}

/// … and drawn with this one.
pub fn layer<'a>(pen: &Pen<'a>, now: &Now, depth: f32) -> Pen<'a> {
    let (v, p) = (pen.kit.view, now.go(SETTLE));
    pen.shift(-now.nudge.0 * depth * (1.0 - p), -now.nudge.1 * depth * 0.5 * (1.0 - p)).scaled(mix(LOOSE, 1.0, p) / LOOSE, v.cx(), v.cy())
}

pub struct Wall {
    /// None where somebody else shows the wallpaper.
    back: Option<Plate>,
    pub front: Option<Plate>,
    robot: Option<Eye>,
    light: Light,
}

/// The robot's sky without the ring across it.
fn without_ring(svg: &[u8]) -> Vec<u8> {
    let s = String::from_utf8_lossy(svg);
    let ring = s.find("<g transform=\"rotate(-17").and_then(|from| Some((from, from + s[from..].find("</g>")? + 4)));
    ring.map_or(svg.to_vec(), |(from, to)| [&svg[..from], &svg[to..]].concat())
}

struct Eye {
    glow: ID2D1Brush,
    /// Where the robot picture's own corner is.
    at: (f32, f32),
}

const EYE: Curve = Curve(0.65, 0.0, 0.35, 1.0);
const LID: Turn = turn(Move(0.1, 0.0, crate::ease::LINEAR), Move(0.2, 0.0, crate::ease::EASE));

impl Wall {
    pub fn new(kit: &Kit, layers: &Layers) -> Result<Wall> {
        let v = kit.view;
        // Over the whole screen, whatever its shape, from the middle.
        let cover = |w: u32, h: u32| {
            let k = (v.w / w as f32).max(v.h / h as f32);
            let (w, h) = (w as f32 * k, h as f32 * k);
            ((v.w - w) * 0.5, (v.h - h) * 0.5, w, h)
        };
        if layers.ground == Ground::Clear {
            // It may move, so its still says only roughly how light it is.
            let light = layers.back.as_ref().filter(|p| p.sound()).map_or(Light::unknown(), |p| {
                let (x, y, w, h) = cover(p.w, p.h);
                Light { least: 0.5, ..Light::of(p, (x / v.w, y / v.h, w / v.w, h / v.h)) }
            });
            return Ok(Wall { back: None, front: None, robot: None, light });
        }
        // A little past the edges, for the layers draw in as the screen opens.
        let all = (-0.016 * v.w, -0.016 * v.h, 1.032 * v.w, 1.032 * v.h);
        if let Some((bmp, p)) = layers.back.as_ref().and_then(|p| Some((kit.upload(p)?, p))) {
            let (x, y, w, h) = cover(p.w, p.h);
            let back = kit.plate(all, |pen| {
                pen.rect(0.0, 0.0, v.w, v.h, 0x000000);
                loose(pen).picture(&bmp, x, y, w, h);
                Ok(())
            })?;
            let front = match layers.front.as_ref().and_then(|f| Some((kit.upload(f)?, cover(f.w, f.h)))) {
                Some((bmp, (x, y, w, h))) => Some(kit.plate(all, |pen| {
                    loose(pen).picture(&bmp, x, y, w, h);
                    Ok(())
                })?),
                None => None,
            };
            return Ok(Wall { back: Some(back), front, robot: None, light: Light::of(p, (x / v.w, y / v.h, w / v.w, h / v.h)) });
        }
        // The robot stands on the screen's foot. More sky is only more of the
        // same colour; more city to the sides is the same city turned round.
        let at = (v.cx() - ART.0 * 0.5, v.h - ART.1);
        let back = kit.plate(all, |pen| {
            pen.rect(0.0, 0.0, v.w, v.h, TOP);
            let pen = loose(pen).shift(at.0, at.1 - SKY);
            pen.svg(BACK, ART.0, ART.1 + SKY)?;
            if at.0 > 0.0 {
                let (plain, half) = (without_ring(BACK), ART.0 * 0.5);
                pen.stretched(-1.0, 1.0, 0.5, 0.0).svg(&plain, ART.0, ART.1 + SKY)?;
                pen.stretched(-1.0, 1.0, ART.0 - 0.5, 0.0).svg(&plain, ART.0, ART.1 + SKY)?;
                // The ring goes on round to both sides, down to the city.
                for x in [-at.0 - 40.0, ART.0] {
                    pen.clip(x, 0.0, at.0 + 40.0, SKY + 500.0, || {
                        let ring = pen.turned(-17.0, half, SKY + 330.0);
                        for (rx, ry, line, a) in [(800.0, 150.0, 2.0, 0.3), (818.0, 158.0, 9.0, 0.16), (838.0, 167.0, 1.0, 0.22)] {
                            ring.oval_line(half, SKY + 330.0, (rx, ry), line, (0xFF9D86, a));
                        }
                    });
                }
            }
            Ok(())
        })?;
        let front = kit.plate(all, |pen| loose(pen).shift(at.0, at.1).svg(FRONT, ART.0, ART.1))?;
        let glow = kit.radial((15.0, 12.0), (15.0, 12.0), &[(0.0, 0xFFD3DE, 1.0), (0.45, 0xFF3B6B, 1.0), (1.0, 0xFF3B6B, 0.0)])?;
        Ok(Wall { back: Some(back), front: Some(front), robot: Some(Eye { glow, at }), light: Light::none() })
    }

    pub fn robot(&self) -> bool {
        self.robot.is_some()
    }

    /// Whether anything in the picture moves by itself.
    pub fn alive(&self) -> bool {
        self.robot()
    }

    pub fn draw_back(&self, pen: &Pen, now: &Now) {
        let Some(back) = &self.back else { return };
        let v = pen.kit.view;
        // What shows past the edge when the picture leans far over.
        pen.rect(0.0, 0.0, v.w, v.h, TOP);
        layer(pen, now, FAR).plate(back);
    }

    pub fn draw_front(&self, pen: &Pen, now: &Now, depth: f32) {
        let Some(front) = &self.front else { return };
        let pen = layer(pen, now, depth);
        pen.plate(front);
        let Some(eye) = &self.robot else { return };
        let open = 1.0 - now.go(LID);
        if open > 0.0 {
            let pen = loose(&pen).shift(eye.at.0 + 550.0, eye.at.1 + 398.0).faded(open);
            pen.clip(0.0, 0.0, 180.0, 24.0, || {
                pen.rect(0.0, 11.0, 180.0, 2.0, (0xFF3B6B, 0.35));
                let along = if now.still { 0.5 } else { EYE.at(now.sway(5.2)) };
                pen.shift(150.0 * along, 0.0).rect(0.0, 0.0, 30.0, 24.0, &eye.glow);
            });
        }
    }

    pub fn light(&self) -> Light {
        self.light.clone()
    }

    /// How much shade text over this part of the screen needs, 0 to 1.
    pub fn shade(&self, kit: &Kit, x: f32, y: f32, w: f32, h: f32) -> f32 {
        let v = kit.view;
        self.light.shade(x / v.w, y / v.h, w / v.w, h / v.h)
    }
}

const COLS: usize = 32;
const ROWS: usize = 20;

/// How light the wallpaper is over the screen, in coarse cells.
#[derive(Clone)]
pub struct Light {
    cells: Vec<f32>,
    /// The least shade there is anywhere.
    least: f32,
}

impl Light {
    fn none() -> Light {
        Light { cells: Vec::new(), least: 0.0 }
    }

    /// As light as can be, for all that is known.
    fn unknown() -> Light {
        Light { cells: Vec::new(), least: 1.0 }
    }

    /// `over` is where the picture lies, in parts of the screen.
    fn of(p: &crate::Pixels, over: (f32, f32, f32, f32)) -> Light {
        let mut cells = Vec::with_capacity(COLS * ROWS);
        for r in 0..ROWS {
            for c in 0..COLS {
                // Sixteen looks at each cell are plenty for a shade.
                let mut sum = 0.0;
                for i in 0..16 {
                    let sx = (c as f32 + (i % 4) as f32 / 4.0 + 0.125) / COLS as f32;
                    let sy = (r as f32 + (i / 4) as f32 / 4.0 + 0.125) / ROWS as f32;
                    let x = (((sx - over.0) / over.2) * p.w as f32).clamp(0.0, p.w as f32 - 1.0) as usize;
                    let y = (((sy - over.1) / over.3) * p.h as f32).clamp(0.0, p.h as f32 - 1.0) as usize;
                    let at = (y * p.w as usize + x) * 4;
                    let lin = |v: u8| (v as f32 / 255.0).powf(2.2);
                    sum += 0.0722 * lin(p.bgra[at]) + 0.7152 * lin(p.bgra[at + 1]) + 0.2126 * lin(p.bgra[at + 2]);
                }
                cells.push(sum / 16.0);
            }
        }
        Light { cells, least: 0.0 }
    }

    pub fn shade(&self, x: f32, y: f32, w: f32, h: f32) -> f32 {
        if self.cells.is_empty() {
            return self.least;
        }
        let cell = |v: f32, n: usize| ((v * n as f32).max(0.0) as usize).min(n - 1);
        // By the lightest part, for a letter there has to be read as well.
        let mut most = 0.0f32;
        for r in cell(y, ROWS)..=cell(y + h, ROWS) {
            for c in cell(x, COLS)..=cell(x + w, COLS) {
                most = most.max(self.cells[r * COLS + c]);
            }
        }
        // None on a dark wallpaper, all of it well before white.
        let t = ((most - 0.06) / 0.5).clamp(0.0, 1.0);
        (t * t * (3.0 - 2.0 * t)).max(self.least)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Pixels;

    #[test]
    fn the_ring_comes_off_whole() {
        let s = String::from_utf8(without_ring(BACK)).unwrap();
        assert!(s.len() < BACK.len() && !s.contains("ellipse") && s.contains("url(#sun)"));
        assert_eq!(s.matches("<g").count(), s.matches("</g>").count());
    }

    #[test]
    fn shade_goes_by_what_is_behind() {
        // White on the left half, black on the right.
        let (w, h) = (64u32, 40u32);
        let bgra = (0..h).flat_map(|_| (0..w).flat_map(|x| if x < 32 { [255; 4] } else { [0, 0, 0, 255] })).collect();
        let l = Light::of(&Pixels { w, h, bgra }, (0.0, 0.0, 1.0, 1.0));
        assert_eq!(l.shade(0.1, 0.1, 0.2, 0.2), 1.0);
        assert_eq!(l.shade(0.6, 0.1, 0.3, 0.2), 0.0);
        assert_eq!(l.shade(0.3, 0.1, 0.4, 0.2), 1.0);
        assert_eq!(l.shade(-3.0, -3.0, 9.0, 9.0), 1.0);
        assert_eq!(Light::none().shade(0.0, 0.0, 1.0, 1.0), 0.0);
        assert_eq!(Light::unknown().shade(0.0, 0.0, 1.0, 1.0), 1.0);
        assert_eq!(Light { least: 0.5, ..l }.shade(0.6, 0.1, 0.3, 0.2), 0.5);
    }
}
