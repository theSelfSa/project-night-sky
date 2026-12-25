//! What several designs share: the song's bars, the battery, rows of facts,
//! the hint, and the page's own random numbers.

use windows::core::Result;

use super::Now;
use crate::Facts;
use crate::ease::{EASE, Move, OFF, OUT, Turn, turn};
use crate::kit::{Kit, Pen, Plate, Side, Type, Words};

/// The way most pieces leave and come back.
pub const MOVE: Turn = turn(Move(0.5, 0.0, crate::ease::Curve(0.6, 0.0, 0.85, 0.35)), Move(0.62, 0.0, OUT));
/// What only fades (`.mv`'s opacity, and `.away`).
pub const FADE: Turn = turn(Move(0.32, 0.0, EASE), Move(0.4, 0.0, EASE));
pub const AWAY: Turn = turn(Move(0.28, 0.0, EASE), Move(0.4, 0.1, EASE));
pub const fn off(secs: f32, wait: f32, back: f32) -> Turn {
    turn(Move(secs, wait, OFF), Move(back, 0.0, OUT))
}

/// One thing in a row of facts.
pub enum Bit {
    Words(Words, u32),
    /// The song's four bars, in a colour.
    Bars(u32),
    /// The battery: its part full, whether it charges, its case and its fill.
    Cell(f32, bool, u32, u32),
    Gap(f32),
}

impl Bit {
    fn wide(&self) -> f32 {
        match self {
            Bit::Words(w, _) => w.w,
            Bit::Bars(_) => 24.0,
            Bit::Cell(..) => 34.0,
            Bit::Gap(g) => *g,
        }
    }
}

pub fn wide(row: &[Bit]) -> f32 {
    row.iter().map(Bit::wide).sum()
}

/// Draws a row in a line `line` tall, from `x` or up to it.
pub fn row(pen: &Pen, row: &[Bit], side: Side, x: f32, y: f32, line: f32) {
    let mut x = match side {
        Side::Left => x,
        Side::Middle => x - wide(row) * 0.5,
        Side::Right => x - wide(row),
    };
    for bit in row {
        match bit {
            Bit::Words(w, ink) => pen.words(w, Side::Left, x, y, *ink),
            Bit::Bars(ink) => {
                let y = y + (line - 20.0) * 0.5;
                for (bx, by, h) in [(0.0, 8.0, 12.0), (6.6, 2.0, 18.0), (13.2, 6.0, 14.0), (19.8, 11.0, 9.0)] {
                    pen.rect(x + bx, y + by, 4.0, h, *ink);
                }
            }
            Bit::Cell(full, charging, case, fill) => {
                let y = y + (line - 18.0) * 0.5;
                pen.frame(x, y, 30.0, 18.0, 0.0, 2.0, *case);
                pen.rect(x + 4.0, y + 4.0, 22.0 * full, 10.0, *fill);
                pen.rect(x + 31.0, y + 6.0, 3.0, 6.0, *case);
                if *charging {
                    // A bolt over the fill, dark or light by what is under it.
                    if let Ok(bolt) = pen.kit.path("M16.6 2.6L10.4 10H14.4L13 15.4L19.6 7.8H15.4z") {
                        pen.shift(x, y).stroke(&bolt, 2.4, 0x101014);
                        pen.shift(x, y).fill(&bolt, *case);
                    }
                }
            }
            Bit::Gap(_) => {}
        }
        x += bit.wide();
    }
}

/// "▮ Title, Artist", ending in "…" where it would pass `most`.
pub fn song(kit: &Kit, f: &Facts, t: Type, bars: u32, ink: u32, most: f32) -> Result<Option<Vec<Bit>>> {
    let Some(s) = f.playing() else { return Ok(None) };
    Ok(Some(vec![Bit::Bars(bars), Bit::Gap(12.0), Bit::Words(kit.cut(&s, t, (most - 36.0).max(40.0))?, ink)]))
}

/// "▭ 82%"
pub fn power(kit: &Kit, f: &Facts, t: Type, ink: u32, fill: u32) -> Result<Option<Vec<Bit>>> {
    let (Some(b), Some(s)) = (f.battery, f.charge()) else { return Ok(None) };
    Ok(Some(vec![Bit::Cell(b.percent.min(100) as f32 / 100.0, b.charging, ink, fill), Bit::Gap(12.0), Bit::Words(kit.words(&s, t)?, ink)]))
}

/// The rows there are, `gap` apart on one line.
pub fn joined(rows: impl IntoIterator<Item = Option<Vec<Bit>>>, gap: f32) -> Vec<Bit> {
    let mut all: Vec<Bit> = Vec::new();
    for r in rows.into_iter().flatten() {
        if !all.is_empty() {
            all.push(Bit::Gap(gap));
        }
        all.extend(r);
    }
    all
}

pub fn text(kit: &Kit, s: Option<String>, t: Type, ink: u32, most: f32) -> Result<Option<Vec<Bit>>> {
    s.map(|s| Ok(vec![Bit::Words(kit.cut(&s, t, most)?, ink)])).transpose()
}

/// "Press any key or click", which shows while the pointer moves.
pub struct Hint(Plate);

impl Hint {
    /// `y` is the top of its line, 26 tall.
    pub fn new(kit: &Kit, t: Type, side: Side, x: f32, y: f32, ink: u32, under: impl FnOnce(&Pen, &Words, f32)) -> Result<Hint> {
        let w = kit.words("Press any key or click", t)?;
        let left = match side {
            Side::Left => x,
            Side::Middle => x - w.w * 0.5,
            Side::Right => x - w.w,
        };
        Ok(Hint(kit.lettering(true, (left - 40.0, y - 20.0, w.w + 80.0, 66.0), |p| {
            under(p, &w, left);
            p.words(&w, Side::Left, left, y, ink);
            Ok(())
        })?))
    }
    pub fn draw(&self, pen: &Pen, now: &Now) {
        pen.faded(now.hint).plate(&self.0);
    }
}

/// The numbers the pages were drawn with, from the same start.
pub struct Rnd(pub u64);

impl Rnd {
    pub fn next(&mut self) -> f32 {
        self.0 = self.0 * 16807 % 2147483647;
        (self.0 as f64 / 2147483647.0) as f32
    }
}

/// From one colour to another.
pub fn blend(a: u32, b: u32, t: f32) -> u32 {
    let part = |n: u32| crate::ease::mix((a >> n & 255) as f32, (b >> n & 255) as f32, t.clamp(0.0, 1.0)).round() as u32;
    part(16) << 16 | part(8) << 8 | part(0)
}

pub fn at(r: f32, degrees: f32) -> (f32, f32) {
    let (s, c) = degrees.to_radians().sin_cos();
    (c * r, s * r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_numbers_as_the_page() {
        let mut r = Rnd(11);
        r.next();
        assert_eq!(r.0, 184877);
        r.next();
        assert_eq!(r.0, 184877 * 16807 % 2147483647);
    }

    #[test]
    fn colours_blend() {
        assert_eq!((blend(0xFF0000, 0x0000FF, 0.0), blend(0xFF0000, 0x0000FF, 1.0), blend(0x000000, 0xFFFFFF, 0.5)), (0xFF0000, 0x0000FF, 0x808080));
    }

    #[test]
    fn rows_close_up() {
        let bars = || Some(vec![Bit::Bars(0)]);
        assert_eq!(wide(&joined([bars(), None, bars()], 28.0)), 24.0 + 28.0 + 24.0);
        assert_eq!(wide(&joined([None, bars()], 28.0)), 24.0);
        assert_eq!(wide(&joined([None, None], 28.0)), 0.0);
    }
}
