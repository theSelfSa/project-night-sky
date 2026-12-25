//! Dial: two rings turn until the hour and the minute stand at the mark.

use windows::Win32::Graphics::Direct2D::ID2D1GeometryRealization;
use windows::core::Result;

use super::parts::*;
use super::{Art, Left, Now};
use crate::ease::{Curve, EASE, HEAVY, Move, OFF, OUT, Turn, turn};
use crate::fonts::SEGOE;
use crate::kit::{Kit, Pen, Plate, Side, View, Words, ty};
use crate::path::Step;
use crate::{Facts, Next};

const BACK: u32 = 0x08090A;
const FACE: u32 = 0x0D0E10;
const INK: u32 = 0xF2F3F5;
const RED: u32 = 0xFF4A5C;
const LINE: u32 = 0x2A2C31;
const GREY: u32 = 0x8D9299;

const WHOLE: Turn = off(0.7, 0.0, 0.75);
const MARK: Turn = turn(Move(0.15, 0.0, EASE), Move(0.25, 0.4, EASE));
/// The rings come back with no numbers, and so tell no time.
const LEFT: Turn = turn(Move(0.3, 0.4, EASE), Move(0.3, 0.0, EASE));
const TEXT: Turn = turn(Move(0.4, 0.0, OFF), Move(0.6, 0.1, OUT));
const TEXT_FADE: Turn = turn(Move(0.3, 0.0, EASE), Move(0.4, 0.1, EASE));
/// How long the rings take to the next minute.
const TICK: f32 = 0.7;
const TICK_CURVE: Curve = HEAVY;

/// Where the dial ends when it lies on a wallpaper, just past its pointer.
const RIM: f32 = 780.0;

pub struct Dial {
    /// Where the rings' middle is.
    at: (f32, f32),
    hours: Ring,
    minutes: Ring,
    hour: f32,
    minute: f32,
    /// The rings as they stand this minute.
    rest: Option<Plate>,
    mark: Option<Plate>,
    text: Option<Plate>,
    hint: Hint,
    column: f32,
}

/// The rings' middle: a wider screen shows more of them.
pub fn middle(v: View) -> (f32, f32) {
    ((v.w - 1280.0).max(0.0) * 0.4, v.cy())
}

impl Dial {
    pub fn new(kit: &Kit) -> Result<Dial> {
        let v = kit.view;
        let (over, _) = middle(v);
        let column = 830.0 + over;
        let mut minutes = Ring::new(kit, 690.0, (60, 5), (34.0, 18.0), 580.0, 46.0)?;
        minutes.label(kit, |i| format!("{:02}", i * 5))?;
        Ok(Dial {
            at: middle(v),
            hours: Ring::new(kit, 396.0, (48, 4), (24.0, 12.0), 300.0, 64.0)?,
            minutes,
            hour: 0.0,
            minute: 0.0,
            rest: None,
            mark: None,
            text: None,
            hint: Hint::new(kit, ty(SEGOE, 20.0, 26.0), Side::Left, column, v.h - 70.0, INK, |_, _, _| {})?,
            column,
        })
    }

    /// The rings with the pen at their middle, turned to an hour and a minute
    /// in degrees. When it `turns`, by the numbers' pictures.
    fn rings(&self, pen: &Pen, hour: f32, minute: f32, turns: bool) {
        if pen.kit.over() {
            // On a wallpaper the dial is a thing of its own.
            pen.circle(0.0, 0.0, RIM, BACK);
        }
        circles(pen);
        self.hours.draw(&pen.turned(hour, 0.0, 0.0), turns);
        self.minutes.draw(&pen.turned(minute, 0.0, 0.0), turns);
    }
}

/// What's the same at any angle.
fn circles(pen: &Pen) {
    pen.ring(0.0, 0.0, 196.0, 2.0, None, LINE);
    pen.circle(0.0, 0.0, 430.0, FACE);
    pen.ring(0.0, 0.0, 430.0, 2.0, None, 0x3A3C42);
    pen.ring(0.0, 0.0, 742.0, 2.0, None, LINE);
}

/// The red line the time stands at, and its pointer. The pen is 82 over the
/// rings' middle, which is `x` from the left.
fn mark(p: &Pen, x: f32) -> Result<()> {
    p.fill(&p.kit.path("M742 82L772 66V98z")?, RED);
    for (a, b) in [(-x, 186.0), (434.0, 470.0), (690.0, 738.0)] {
        p.rect(a, 80.5, b - a, 3.0, RED);
    }
    Ok(())
}

/// One ring's marks and numbers, made ready to turn: letters set anew at every
/// angle would cost more than all the rest of the screen.
struct Ring {
    main: ID2D1GeometryRealization,
    minor: ID2D1GeometryRealization,
    /// Where the numbers stand, and how large they are.
    at: f32,
    size: f32,
    labels: Vec<(Words, Plate)>,
}

impl Ring {
    fn new(kit: &Kit, r: f32, (count, every): (usize, usize), (long, short): (f32, f32), at_: f32, size: f32) -> Result<Ring> {
        let marks = |main: bool| -> Result<ID2D1GeometryRealization> {
            let steps: Vec<Step> = (0..count)
                .filter(|i| (i % every == 0) == main)
                .flat_map(|i| {
                    let d = i as f32 * 360.0 / count as f32;
                    let ((x, y), (p, q)) = (at(r, d), at(r + if main { long } else { short }, d));
                    [Step::Move(x, y), Step::Line(p, q)]
                })
                .collect();
            kit.made(&kit.shape(&steps)?, if main { 3.0 } else { 1.6 }, None)
        };
        Ok(Ring { main: marks(true)?, minor: marks(false)?, at: at_, size, labels: Vec::new() })
    }

    fn label(&mut self, kit: &Kit, text: impl Fn(u32) -> String) -> Result<()> {
        self.labels = (0..12)
            .map(|i| {
                let w = kit.words(&text(i), ty(SEGOE.at(500), self.size, self.size))?;
                let p = kit.plate((-w.w * 0.5 - 3.0, -self.size * 0.5 - 8.0, w.w + 6.0, self.size + 16.0), |p| {
                    p.words(&w, Side::Middle, 0.0, -self.size * 0.5, GREY);
                    Ok(())
                })?;
                Ok((w, p))
            })
            .collect::<Result<_>>()?;
        Ok(())
    }

    fn marks(&self, pen: &Pen) {
        pen.put(&self.main, (INK, 0.95));
        pen.put(&self.minor, (INK, 0.45));
    }

    fn draw(&self, pen: &Pen, turns: bool) {
        self.marks(pen);
        for (i, (w, plate)) in self.labels.iter().enumerate() {
            let d = i as f32 * 30.0;
            let (x, y) = at(self.at, d);
            let pen = pen.shift(x, y).turned(d, 0.0, 0.0);
            if turns { pen.plate(plate) } else { pen.words(w, Side::Middle, 0.0, -self.size * 0.5, GREY) }
        }
    }
}

/// What stands at place `i` of the hours' twelve. On a day of 24 hours it is
/// whichever hour of the two there is nearer to `hour`; they change places
/// opposite the mark, where the screen has ended.
fn label(i: u32, hour: u32, hour24: bool) -> String {
    match (hour24, i % 12) {
        (true, _) => format!("{:02}", (hour + 24 + (i + 24 - hour % 24 + 6) % 12 - 6) % 24),
        (false, 0) => "12".into(),
        (false, i) => i.to_string(),
    }
}

impl Art for Dial {
    fn seconds(&self) -> (f32, f32) {
        (0.7, 0.75)
    }

    fn facts(&mut self, kit: &Kit, f: &Facts) -> Result<()> {
        let v = kit.view;
        self.hour = -((f.now.hour % 12) as f32) * 30.0;
        self.minute = -(f.now.minute as f32) * 6.0;
        self.hours.label(kit, |i| label(i, f.now.hour.into(), f.hour24))?;
        let (x, y) = self.at;
        self.rest = Some(kit.plate((0.0, 0.0, (x + RIM + 2.0).min(v.w), v.h), |p| {
            if !kit.over() {
                p.rect(0.0, 0.0, v.w, v.h, BACK);
            }
            self.rings(&p.shift(x, y), self.hour, self.minute, false);
            Ok(())
        })?);
        let big = ty(SEGOE.at(600), 176.0, 158.0).spaced(-8.0);
        let (hour, minute) = (kit.words(&f.hour(), big)?, kit.words(&f.minute(), big)?);
        self.mark = Some(kit.plate((0.0, y - 82.0, x + 780.0, 164.0), |p| {
            let p = p.shift(x, y - 82.0);
            p.rect(204.0, 0.0, 184.0, 164.0, FACE);
            p.rect(480.0, 0.0, 200.0, 164.0, BACK);
            p.words(&hour, Side::Middle, 296.0, 0.0, INK);
            p.words(&minute, Side::Middle, 580.0, 0.0, INK);
            mark(&p, x)
        })?);
        let left = self.column;
        let room = v.w - 56.0 - left;
        let day = kit.fitted(f.day(), ty(SEGOE.at(600), 76.0, 84.0).spaced(-2.0), room)?;
        let date = kit.fitted(&f.date(), ty(SEGOE, 36.0, 44.0), room)?;
        let t = ty(SEGOE, 24.0, 32.0);
        let rows: Vec<_> = [text(kit, f.outside(), t, INK, room)?, song(kit, f, t, RED, INK, room)?, text(kit, f.meeting().map(|m| format!("Next meeting {m}")), t, INK, room)?, power(kit, f, t, INK, INK)?].into_iter().flatten().collect();
        let top = y - 114.0;
        self.text = Some(kit.lettering(true, (left - 6.0, top, room + 12.0, 360.0), |p| {
            p.words(&day, Side::Left, left, top, INK);
            p.words(&date, Side::Left, left, top + 88.0, if kit.over() { INK } else { 0xB4B8BF });
            for (i, r) in rows.iter().enumerate() {
                row(p, r, Side::Left, left, top + 174.0 + 44.0 * i as f32, 32.0);
            }
            Ok(())
        })?);
        Ok(())
    }

    fn left(&self, kit: &Kit) -> Result<Option<Left>> {
        let v = kit.view;
        let plate = kit.plate((0.0, 0.0, v.w, v.h), |p| {
            // A little light behind the rings: without their numbers they are
            // next to nothing in the dark.
            let far = 1100.0 * (v.w / 1280.0).max(v.h / 800.0);
            p.rect(0.0, 0.0, v.w, v.h, &kit.radial(self.at, (far, far), &[(0.0, 0x23262C, 1.0), (0.7, 0x121417, 1.0), (1.0, BACK, 1.0)])?);
            let mid = p.shift(self.at.0, self.at.1);
            circles(&mid);
            self.hours.marks(&mid);
            self.minutes.marks(&mid);
            mark(&mid.shift(0.0, -82.0).faded(0.7), self.at.0)
        })?;
        Ok(Some(Left(plate, LEFT)))
    }

    fn draw(&self, pen: &Pen, now: &Now) -> Next {
        let v = pen.kit.view;
        if !pen.kit.over() {
            pen.rect(0.0, 0.0, v.w, v.h, BACK);
        }
        let since = now.clock.second as f32 + now.clock.ms as f32 / 1000.0;
        // Into a new minute the rings turn on, the short way.
        let ticking = !now.still && since < TICK;
        let gone = now.go(WHOLE);
        if gone < 1.0 {
            let whole = pen.shift(self.at.0 - (980.0 + self.at.0) * gone, self.at.1);
            if gone == 0.0 && !ticking {
                if let Some(p) = &self.rest {
                    pen.plate(p);
                }
            } else {
                let left = if ticking { 1.0 - TICK_CURVE.at(since / TICK) } else { 0.0 };
                let hour = if now.clock.minute == 0 { left * 30.0 } else { 0.0 };
                // The circles are the same at any angle, and cheaper at none.
                let turn = -70.0 * gone;
                self.rings(&whole, turn + self.hour + hour, turn + self.minute + left * 6.0, true);
            }
            let (x, y) = at(742.0, -90.0 + 6.0 * if now.still { now.clock.second as f32 } else { since });
            whole.turned(-70.0 * gone, 0.0, 0.0).circle(x, y, 9.0, RED);
        }
        if let Some(p) = &self.mark {
            pen.faded(1.0 - now.go(MARK)).plate(p);
        }
        if let Some(p) = &self.text {
            pen.shift(120.0 * now.go(TEXT), 0.0).faded(1.0 - now.go(TEXT_FADE)).plate(p);
        }
        self.hint.draw(pen, now);
        if ticking { Next::Frame } else { super::AMBIENT }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hours_round_the_mark() {
        let all = |hour, day| (0..12).map(|i| label(i, hour, day)).collect::<Vec<_>>().join(" ");
        assert_eq!(all(10, false), "12 1 2 3 4 5 6 7 8 9 10 11");
        assert_eq!(all(10, true), "12 13 14 15 04 05 06 07 08 09 10 11");
        assert_eq!(all(23, true), "00 01 02 03 04 17 18 19 20 21 22 23");
        assert_eq!(all(0, true), "00 01 02 03 04 05 18 19 20 21 22 23");
        // The hour itself is always at the mark.
        assert!((0..24).all(|h| label(h % 12, h, true) == format!("{h:02}")));
    }
}
