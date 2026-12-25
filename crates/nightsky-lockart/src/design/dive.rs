//! Dive: the time made of falling letters. The letters are one picture, and
//! the graphics card sets the whole screen of them in one go.

use std::cell::RefCell;

use windows::core::Result;

use super::parts::*;
use super::{Art, Left, Now};
use crate::ease::{EASE, Move, OFF, OUT, Turn, mix, turn};
use crate::fonts::MONO;
use crate::kit::{Kit, Pen, Plate, Side, Tiles, ty};
use crate::{Facts, Next};

const BACK: u32 = 0x030A06;
const INK: u32 = 0xDCFFEA;
const LIT: u32 = 0xB8FF4A;
const LETTERS: &str = "0123456789ABCDEFGHJKLMNPQRSTUVWXYZ#+";
/// A letter's place, and how often they change.
const CELL: f32 = 16.0;
const STEP: f64 = 0.05;

const DEEP: Turn = turn(Move(0.6, 0.0, OFF), Move(0.5, 0.0, OUT));
const DEEP_FADE: Turn = turn(Move(0.35, 0.25, EASE), Move(0.4, 0.0, EASE));

/// The letters fall on, and make no time.
const LEFT: Turn = turn(Move(0.3, 0.3, EASE), Move(0.3, 0.0, EASE));

/// The digits, five wide and seven tall.
const DIGITS: [[u8; 7]; 10] = [
    [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
    [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
    [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
    [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
];

/// Whether a place, counted from the clock's own corner on an 80 by 50 page,
/// is part of the time.
fn lit(time: [u8; 4], x: i32, y: i32) -> bool {
    let oy = y - 13;
    if !(0..21).contains(&oy) {
        return false;
    }
    for (digit, start) in time.into_iter().zip([7, 24, 44, 61]) {
        let ox = x - start;
        if (0..15).contains(&ox) {
            return DIGITS[digit as usize % 10][oy as usize / 3] >> (4 - ox / 3) & 1 == 1;
        }
    }
    (x == 40 || x == 41) && matches!(oy, 6 | 7 | 13 | 14)
}

/// How many of the first `ticks` changed the letter at place `i`.
fn changes(i: usize, ticks: u64) -> u64 {
    // The page changes it whenever (i * 31 + tick) is a multiple of 47.
    let first = match (i as u64 * 31) % 47 {
        0 => 47,
        r => 47 - r,
    };
    if ticks < first { 0 } else { (ticks - first) / 47 + 1 }
}

pub struct Dive {
    cols: usize,
    rows: usize,
    tiles: RefCell<Falling>,
    /// The clock's shade on a wallpaper.
    night: Option<Plate>,
    bar: Option<Plate>,
    time: [u8; 4],
    hint: Hint,
}

struct Falling {
    tiles: Tiles,
    /// The tick and the time they were last set for.
    set: Option<(u64, [u8; 4])>,
}

impl Dive {
    pub fn new(kit: &Kit) -> Result<Dive> {
        let v = kit.view;
        // An even count more than the page's, for its middle to stay ours.
        let count = |units: f32, page: usize| page + 2 * (((units / CELL - page as f32) * 0.5).ceil().max(0.0) as usize);
        let (cols, rows) = (count(v.w, 80), count(v.h, 50));
        let t = ty(MONO.at(600), 15.0, CELL);
        let letters: Vec<_> = LETTERS.chars().map(|c| kit.words(c.encode_utf8(&mut [0; 4]), t)).collect::<Result<_>>()?;
        // The last place in the picture is a lit letter's ground.
        let tiles = kit.tiles((CELL, CELL), LETTERS.len() + 1, cols * rows + cols * rows / 2, |p, i| {
            match letters.get(i) {
                Some(w) => p.words(w, Side::Middle, CELL * 0.5, 1.0, 0xFFFFFF),
                None => p.rect(1.0, 1.0, CELL - 2.0, CELL - 2.0, 0xFFFFFF),
            }
            Ok(())
        })?;
        Ok(Dive {
            cols,
            rows,
            tiles: RefCell::new(Falling { tiles, set: None }),
            night: None,
            bar: None,
            time: [0; 4],
            hint: Hint::new(kit, ty(MONO, 20.0, 26.0), Side::Middle, v.cx(), v.h - 140.0, INK, |p, _, _| p.rect(v.cx() - 150.0, v.h - 140.0, 300.0, 26.0, BACK))?,
        })
    }

    /// Sets every letter for a tick. Nothing is allocated: the list keeps its
    /// room, and the card's its own.
    fn set(&self, f: &mut Falling, tick: u64, fade: f32, over: bool, time: Option<[u8; 4]>) {
        let (left, top) = ((self.cols as i32 - 80) / 2, (self.rows as i32 - 50) / 2);
        // Tall screens need a longer way down than the page's 90.
        let way = 90.0f64.max(self.rows as f64 + 40.0);
        f.tiles.clear();
        for x in 0..self.cols {
            // As the page counts its columns, whichever is its first here.
            let px = (x as i32 - left).rem_euclid(80) as usize;
            let speed = 0.35 + ((px * 53) % 10) as f64 / 14.0;
            let head = ((px * 37 % 90) as f64 + (x / 80) as f64 * 31.0 + speed * tick as f64).rem_euclid(way) as f32;
            for y in 0..self.rows {
                let i = (y as i32 - top).rem_euclid(50) as usize * 80 + px;
                let letter = ((i as u64 * 7919) % 36 + 7 * changes(i, tick)) % 36;
                let d = (head - (y as i32 - top) as f32 + way as f32).rem_euclid(way as f32);
                let at = (x, y);
                if time.is_some_and(|t| lit(t, x as i32 - left, y as i32 - top)) {
                    f.tiles.add(LETTERS.len(), at, if d < 3.0 { 0xFFFFFF } else { LIT }, fade);
                    f.tiles.add(letter as usize, at, 0x0A2A14, fade);
                } else if !over {
                    let a = if d < 1.0 { 0.95 } else if d < 22.0 { 0.42 * (1.0 - d / 22.0) } else { 0.05 };
                    f.tiles.add(letter as usize, at, if d < 1.0 { INK } else { 0x2CFF9A }, a * fade);
                }
            }
        }
    }
}

impl Art for Dive {
    fn seconds(&self) -> (f32, f32) {
        (0.6, 0.5)
    }

    fn facts(&mut self, kit: &Kit, f: &Facts) -> Result<()> {
        let v = kit.view;
        for (to, c) in self.time.iter_mut().zip((f.two() + &f.minute()).bytes()) {
            *to = c - b'0';
        }
        if kit.over() {
            let (left, top) = (v.cx() - 640.0, v.cy() - 400.0);
            let shape = kit.plate((left + 96.0, top + 192.0, 1088.0, 368.0), |p| {
                for (x, y) in (13..34).flat_map(|y| (0..80).map(move |x| (x, y))).filter(|(x, y)| lit(self.time, *x, *y)) {
                    p.rect(left + x as f32 * CELL, top + y as f32 * CELL, CELL, CELL, BACK);
                }
                Ok(())
            })?;
            let (wide, close) = (kit.shadow(&shape, 70.0)?, kit.shadow(&shape, 10.0)?);
            let a = kit.shade(left + 96.0, top + 192.0, 1088.0, 368.0);
            self.night = Some(kit.plate((left - 14.0, top + 82.0, 1308.0, 588.0), |p| {
                p.faded(a).plate(&wide);
                p.faded(a).plate(&close);
                p.faded(a).plate(&shape);
                Ok(())
            })?);
        }
        let t = ty(MONO, 21.0, 28.0);
        let room = (v.w - 158.0) / 4.0;
        let mut words = vec![(kit.fitted(&f.day_date(), t, room * 1.3)?, LIT)];
        for s in [f.outside(), f.meeting().map(|m| format!("Next meeting {m}")), f.charge().map(|c| format!("Battery {c}"))].into_iter().flatten() {
            words.push((kit.fitted(&s, t, room)?, INK));
        }
        let y = v.h - 84.0;
        self.bar = Some(kit.plate((60.0, y, v.w - 120.0, 50.0), |p| {
            p.rect(60.0, y, v.w - 120.0, 50.0, BACK);
            p.frame(60.0, y, v.w - 120.0, 50.0, 0.0, 1.0, 0x1E5A40);
            // Spread from one end to the other.
            let free = v.w - 158.0 - words.iter().map(|w| w.0.w).sum::<f32>();
            let gap = free / (words.len() - 1).max(1) as f32;
            let mut x = 79.0;
            for (w, ink) in &words {
                p.words(w, Side::Left, x, y + 11.0, *ink);
                x += w.w + gap;
            }
            Ok(())
        })?);
        Ok(())
    }

    fn left(&self, kit: &Kit) -> Result<Option<Left>> {
        let v = kit.view;
        let mut f = self.tiles.borrow_mut();
        self.set(&mut f, 1, 1.0, false, None);
        f.set = None;
        let plate = kit.plate((0.0, 0.0, v.w, v.h), |p| {
            p.rect(0.0, 0.0, v.w, v.h, 0x05140C);
            p.shift((v.w - self.cols as f32 * CELL) * 0.5, (v.h - self.rows as f32 * CELL) * 0.5).tiles(&mut f.tiles);
            Ok(())
        })?;
        Ok(Some(Left(plate, LEFT)))
    }

    fn draw(&self, pen: &Pen, now: &Now) -> Next {
        let v = pen.kit.view;
        if !pen.kit.over() {
            pen.rect(0.0, 0.0, v.w, v.h, BACK);
        }
        let left = 1.0 - now.go(DEEP_FADE);
        if left > 0.0 {
            let deep = pen.scaled(mix(1.0, 3.2, now.go(DEEP)), v.cx(), v.cy() - 20.0).faded(left);
            // The letters stand still as the screen opens.
            let tick = if now.still { 1 } else { 1 + (now.held().max(0.0) / STEP) as u64 };
            let mut f = self.tiles.borrow_mut();
            if f.set != Some((tick, self.time)) || left < 1.0 {
                self.set(&mut f, tick, left, pen.kit.over(), Some(self.time));
                f.set = (left == 1.0).then_some((tick, self.time));
            }
            if let Some(p) = &self.night {
                deep.plate(p);
            }
            deep.shift((v.w - self.cols as f32 * CELL) * 0.5, (v.h - self.rows as f32 * CELL) * 0.5).tiles(&mut f.tiles);
            if let Some(p) = &self.bar {
                deep.plate(p);
            }
        }
        self.hint.draw(pen, now);
        Next::In(std::time::Duration::from_millis(50))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_change_as_the_page_changes_them() {
        for i in [0, 1, 46, 47, 100, 3999] {
            for ticks in [0u64, 1, 46, 47, 48, 300] {
                let page = (1..=ticks).filter(|t| (i as u64 * 31 + t).is_multiple_of(47)).count() as u64;
                assert_eq!(changes(i, ticks), page, "{i} {ticks}");
            }
        }
    }

    #[test]
    fn digits_stand_where_they_should() {
        // A one's stem, the colon, and nothing between.
        assert!(lit([1, 0, 2, 4], 7 + 6, 13));
        assert!(!lit([1, 0, 2, 4], 7, 13));
        assert!(lit([1, 0, 2, 4], 40, 13 + 6));
        assert!(!lit([1, 0, 2, 4], 40, 13));
        assert!(!lit([8, 8, 8, 8], 30, 0));
    }
}
