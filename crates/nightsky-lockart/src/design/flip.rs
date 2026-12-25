//! Flip: a departures board whose flaps all fall shut.

use windows::core::Result;
use windows_numerics::Matrix4x4;

use super::parts::*;
use super::{Art, Left, Now};
use crate::ease::{Curve, EASE, Move, OFF, OUT, Turn, turn};
use crate::fonts::BAHN;
use crate::kit::{Kit, Pen, Plate, Side, ty};
use crate::{Facts, Next};
use windows::Win32::Graphics::Direct2D::ID2D1Brush;

const INK: u32 = 0xF6F3E8;
const GOLD: u32 = 0xFFC400;
const HOLE: u32 = 0x0B0B0D;
const HINGE: u32 = 0x6D6F77;

const FALL: Curve = Curve(0.3, 0.8, 0.4, 1.0);
const fn fall(wait: f32) -> Turn {
    turn(Move(0.34, wait, FALL), Move(0.34, wait, FALL))
}
const BOARD: Turn = turn(Move(0.55, 0.34, OFF), Move(0.5, 0.0, OUT));

/// The flaps have fallen shut: the board stays, with nothing on it.
const LEFT: Turn = turn(Move(0.35, 0.4, EASE), Move(0.3, 0.0, EASE));

/// The large flaps: where each is, how large all are.
const AT: [f32; 4] = [94.0, 358.0, 672.0, 936.0];
const TOP: f32 = 110.0;
const FLAP: (f32, f32) = (250.0, 376.0);
/// The small ones, and how far one is from the next.
const COLS: usize = 22;
const SMALL: (f32, f32) = (44.0, 58.0);
const PITCH: (f32, f32) = (50.0, 68.0);
const FIRST: (f32, f32) = (93.0, 520.0);

pub struct Flip {
    ground: Plate,
    board: Plate,
    large: Option<[Plate; 4]>,
    small: Option<Plate>,
    hint: Hint,
    /// The page's corner on this screen.
    at: (f32, f32),
}

/// The board's three lines, each 22 letters: the first facts there are.
fn lines(f: &Facts) -> [Vec<char>; 3] {
    let two = |a: &str, b: &str| -> Vec<char> {
        let b: Vec<char> = b.to_uppercase().chars().take(COLS - 2).collect();
        let mut line: Vec<char> = a.to_uppercase().chars().collect();
        // Too long: cut short with a full stop, as boards do.
        let room = COLS - 1 - b.len();
        if line.len() > room {
            line.truncate(room - 1);
            while line.last() == Some(&' ') {
                line.pop();
            }
            line.push('.');
        }
        line.resize(COLS - b.len(), ' ');
        line.extend(b);
        line
    };
    let mut all = vec![two(f.day(), &f.short_date())];
    if let Some(d) = f.degrees() {
        all.push(two(&f.sky().unwrap_or("Outside".into()), &d));
    }
    if let Some(m) = f.meeting() {
        all.push(two("Next meeting", &m));
    }
    if let Some(c) = f.charge() {
        all.push(two("Battery", &c));
    }
    all.resize(3, vec![' '; COLS]);
    all.try_into().unwrap_or_default()
}

impl Flip {
    pub fn new(kit: &Kit) -> Result<Flip> {
        let v = kit.view;
        let at = (v.cx() - 640.0, v.cy() - 400.0);
        let ground = kit.plate((0.0, 0.0, v.w, v.h), |p| {
            p.rect(0.0, 0.0, v.w, v.h, &kit.linear((0.0, 0.0), (0.0, v.h), &[(0.0, 0x26272B, 1.0), (1.0, 0x0C0D0E, 1.0)])?);
            Ok(())
        })?;
        let board = kit.plate((at.0 + 46.0, at.1 + 54.0, 1188.0, 696.0), |p| {
            let p = p.shift(at.0, at.1);
            p.round_rect(48.0, 56.0, 1184.0, 692.0, 22.0, 0x17181B);
            p.frame(48.0, 56.0, 1184.0, 692.0, 22.0, 3.0, 0x35363C);
            AT.iter().for_each(|x| p.round_rect(*x, TOP, FLAP.0, FLAP.1, 16.0, HOLE));
            for y in [224.0, 346.0] {
                p.circle(640.0, y + 13.0, 13.0, GOLD);
            }
            Ok(())
        })?;
        Ok(Flip { ground, board, large: None, small: None, hint: Hint::new(kit, ty(BAHN, 20.0, 26.0), Side::Middle, v.cx(), (at.1 + 761.0).min(v.h - 39.0), INK, |_, _, _| {})?, at })
    }
}

/// A large flap's face, and a small one's in the board's line `r`.
fn large_face(kit: &Kit) -> Result<ID2D1Brush> {
    kit.linear((0.0, TOP), (0.0, TOP + FLAP.1), &[(0.0, 0x2C2D32, 1.0), (0.496, 0x232429, 1.0), (0.504, 0x1A1B1F, 1.0), (1.0, 0x26272C, 1.0)])
}
fn small_face(kit: &Kit, r: usize) -> Result<ID2D1Brush> {
    let y = FIRST.1 + r as f32 * PITCH.1;
    kit.linear((0.0, y), (0.0, y + SMALL.1), &[(0.0, 0x2A2B30, 1.0), (0.48, 0x222328, 1.0), (0.4801, HOLE, 1.0), (0.51, HOLE, 1.0), (0.5101, 0x1C1D21, 1.0), (1.0, 0x1C1D21, 1.0)])
}

/// Where the small flap `i` is.
fn small_at(i: usize) -> (f32, f32) {
    (FIRST.0 + (i % COLS) as f32 * PITCH.0, FIRST.1 + (i / COLS) as f32 * PITCH.1)
}

/// The large flaps' hinges, with the pen at the page's corner.
fn hinges(p: &Pen) {
    for x in AT {
        for x in [x - 7.0, x + FLAP.0 - 7.0] {
            p.round_rect(x, TOP + 168.0, 14.0, 40.0, 3.0, HINGE);
        }
    }
}

/// CSS's `perspective(d) rotateX(a)` about a point, the perspective itself
/// `p` of the way there.
fn tipped(degrees: f32, p: f32, (cx, cy): (f32, f32)) -> Matrix4x4 {
    let (s, c) = degrees.to_radians().sin_cos();
    let w = -p / 900.0;
    // (x, y) becomes (x, y c, z = y s), and is divided by 1 + z w.
    let m = |a, b, c, d| [a, b, c, d];
    let rows = [m(1.0, 0.0, 0.0, 0.0), m(0.0, c, s, s * w), m(0.0, -s, c, c * w), m(cx, cy, 0.0, 1.0)];
    // To the point first, and back again after the division: back is a shift
    // by the divisor, which the last column holds.
    let first = |r: [f32; 4]| [r[0] + r[3] * cx, r[1] + r[3] * cy, r[2], r[3]];
    let (a, b, z) = (first(rows[0]), first(rows[1]), first(rows[2]));
    let o = [cx - cx * a[0] - cy * b[0], cy - cx * a[1] - cy * b[1], -cx * a[2] - cy * b[2], 1.0 - cx * a[3] - cy * b[3]];
    Matrix4x4 { M11: a[0], M12: a[1], M13: a[2], M14: a[3], M21: b[0], M22: b[1], M23: b[2], M24: b[3], M31: z[0], M32: z[1], M33: z[2], M34: z[3], M41: o[0], M42: o[1], M43: o[2], M44: o[3] }
}

impl Art for Flip {
    fn seconds(&self) -> (f32, f32) {
        (0.89, 0.7)
    }

    fn facts(&mut self, kit: &Kit, f: &Facts) -> Result<()> {
        let (ox, oy) = self.at;
        let face = large_face(kit)?;
        let digits = f.two() + &f.minute();
        let mut flaps = Vec::new();
        for (c, x) in digits.chars().zip(AT) {
            let w = kit.words(c.encode_utf8(&mut [0; 4]), ty(BAHN.at(700).narrow(), 400.0, 392.0))?;
            flaps.push(kit.plate((ox + x, oy + TOP, FLAP.0, FLAP.1), |p| {
                let p = p.shift(ox, oy);
                p.round_rect(x, TOP, FLAP.0, FLAP.1, 16.0, &face);
                p.words(&w, Side::Middle, x + FLAP.0 * 0.5, TOP + 16.0, INK);
                p.rect(x, TOP + 186.0, FLAP.0, 4.0, HOLE);
                Ok(())
            })?);
        }
        self.large = flaps.try_into().ok();

        let t = ty(BAHN.at(600), 42.0, 60.0);
        let lines = lines(f);
        let letters = lines.iter().flatten().map(|c| if *c == ' ' { Ok(None) } else { kit.words(c.encode_utf8(&mut [0; 4]), t).map(Some) }).collect::<Result<Vec<_>>>()?;
        let faces = (0..3).map(|r| small_face(kit, r)).collect::<Result<Vec<_>>>()?;
        self.small = Some(kit.plate((ox + FIRST.0 - 2.0, oy + FIRST.1 - 2.0, 1098.0, 200.0), |p| {
            let p = p.shift(ox, oy);
            for (i, w) in letters.iter().enumerate() {
                let (x, y) = small_at(i);
                p.round_rect(x, y, SMALL.0, SMALL.1, 5.0, &faces[i / COLS]);
                if let Some(w) = w {
                    p.words(w, Side::Middle, x + SMALL.0 * 0.5, y, if i < COLS { GOLD } else { INK });
                }
            }
            Ok(())
        })?);
        Ok(())
    }

    fn left(&self, kit: &Kit) -> Result<Option<Left>> {
        let v = kit.view;
        let plate = kit.plate((0.0, 0.0, v.w, v.h), |p| {
            p.plate(&self.ground);
            p.plate(&self.board);
            let page = p.shift(self.at.0, self.at.1);
            let face = large_face(kit)?;
            for x in AT {
                page.round_rect(x, TOP, FLAP.0, FLAP.1, 16.0, &face);
                page.rect(x, TOP + 186.0, FLAP.0, 4.0, HOLE);
            }
            hinges(&page);
            for r in 0..3 {
                let face = small_face(kit, r)?;
                for (x, y) in (r * COLS..(r + 1) * COLS).map(small_at) {
                    page.round_rect(x, y, SMALL.0, SMALL.1, 5.0, &face);
                }
            }
            p.rect(0.0, 0.0, v.w, v.h, (HOLE, 0.3));
            Ok(())
        })?;
        Ok(Some(Left(plate, LEFT)))
    }

    fn draw(&self, pen: &Pen, now: &Now) -> Next {
        if !pen.kit.over() {
            pen.plate(&self.ground);
        }
        // Over a wallpaper the board goes up and away.
        let gone = if pen.kit.over() { now.go(BOARD) } else { 0.0 };
        if gone < 1.0 {
            let (ox, oy) = self.at;
            let pen = pen.shift(0.0, -(820.0 + oy) * gone);
            pen.plate(&self.board);
            let falls = [0.0, 0.06, 0.12, 0.18].map(|w| now.go(fall(w)));
            for (i, p) in self.large.iter().flatten().enumerate() {
                let (x, y) = (ox + AT[i], oy + TOP);
                match falls[i] {
                    0.0 => pen.plate(p),
                    // Past upright its back would show, and it has none.
                    t if t * 92.0 < 90.0 => pen.plate_in_space(p, (x, y, FLAP.0, FLAP.1), &tipped(-92.0 * t, t, (x + FLAP.0 * 0.5, y + FLAP.1 * 0.5))),
                    _ => {}
                }
            }
            hinges(&pen.shift(ox, oy));
            if let Some(p) = &self.small {
                if now.go(fall(0.0)) == 0.0 {
                    pen.plate(p);
                } else {
                    for i in 0..COLS * 3 {
                        let (c, r) = (i % COLS, i / COLS);
                        let t = now.go(fall((c * 12 + r * 40) as f32 / 1000.0)) * 92.0;
                        if t < 90.0 {
                            pen.plate_part(p, (ox + FIRST.0 + c as f32 * PITCH.0, oy + FIRST.1 + r as f32 * PITCH.1, SMALL.0, SMALL.1), t.to_radians().cos());
                        }
                    }
                }
            }
        }
        self.hint.draw(pen, now);
        super::REST
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Battery, Clock, Weather};

    fn said(f: &Facts) -> Vec<String> {
        lines(f).iter().map(|l| l.iter().collect()).collect()
    }

    #[test]
    fn the_board_as_on_the_page() {
        let f = Facts { now: Clock { month: 12, day: 22, weekday: 2, ..Default::default() }, weather: Some(Weather { degrees: 14, sky: "Clear".into() }), meeting: Some("11:00".into()), ..Default::default() };
        assert_eq!(said(&f), ["TUESDAY         22 DEC", "CLEAR              14°", "NEXT MEETING     11:00"]);
    }

    #[test]
    fn lines_close_up_and_never_run_over() {
        let mut f = Facts { now: Clock { month: 9, day: 30, weekday: 3, ..Default::default() }, battery: Some(Battery { percent: 100, charging: false }), ..Default::default() };
        assert_eq!(said(&f), ["WEDNESDAY       30 SEP", "BATTERY           100%", "                      "]);
        f.weather = Some(Weather { degrees: -14, sky: "Heavy thunderstorms and hail ß".into() });
        f.meeting = Some("a very long time indeed, longer than all".into());
        assert!(lines(&f).iter().all(|l| l.len() == COLS));
        assert_eq!(said(&f)[1], "HEAVY THUNDERSTO. -14°");
    }

    #[test]
    fn tipping_keeps_the_middle() {
        for (d, p) in [(0.0, 0.0), (-45.0, 0.5), (-80.0, 0.9)] {
            let m = tipped(d, p, (100.0, 200.0));
            let at = |x: f32, y: f32| {
                let w = x * m.M14 + y * m.M24 + m.M44;
                ((x * m.M11 + y * m.M21 + m.M41) / w, (x * m.M12 + y * m.M22 + m.M42) / w)
            };
            let (x, y) = at(100.0, 200.0);
            assert!((x - 100.0).abs() < 0.01 && (y - 200.0).abs() < 0.01);
            // The top comes towards the eye: wider there than at the foot.
            let wide = |y: f32| at(150.0, y).0 - at(50.0, y).0;
            assert!(d == 0.0 || wide(100.0) > wide(300.0));
        }
    }
}
