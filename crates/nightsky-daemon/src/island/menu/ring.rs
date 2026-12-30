//! The shape of the menu for files: a crescent of options that is widest at
//! the side the hand goes to and thins to a tail, open towards the file. The
//! lists behind an option stand past its outer edge, along a curve.
//!
//! Every option keeps its direction whatever the theme draws, so all of this
//! is the same for them; only how far out the edge runs is the form's own.
//! In DIPs from the crescent's centre; directions go clockwise from the top,
//! and `side` is -1 where the whole of it is turned round.

use nightsky_theme::MenuForm;

use super::super::start::place::Rect;

/// The middle's radius, and where the options start.
pub(crate) const MIDDLE: f32 = 48.0;
pub(crate) const INNER: f32 = 57.0;
/// Nearer than this points at the middle.
const NEAR: f32 = 36.0;
/// As far out as the options reach.
pub(crate) const REACH: f32 = 186.0;
/// Half the room its window has for it, with its plates coming in from
/// further out.
pub(crate) const ROOM: f32 = 256.0;
/// What the tail takes on the open side.
const BACK: f32 = 108.0;
/// This far past its first and last option still points at them.
const EDGE: f32 = 14.0;

/// The lists: a line's height, how many show at once, and how the curve runs.
pub(crate) const ROW: f32 = 33.0;
pub(crate) const SEE: usize = 11;
const CURVE: f32 = 250.0;
pub(crate) const GAP: f32 = 20.0;
pub(crate) const NARROW: f32 = 200.0;
pub(crate) const WIDE: f32 = 320.0;
/// The panel runs on past its lines by this much.
pub(crate) const LIP: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shape {
    pub form: MenuForm,
    pub n: usize,
    pub side: f32,
    /// Between one option and the next, where the first one is, and where
    /// the crescent begins and ends.
    pub step: f32,
    first: f32,
    pub from: f32,
    pub to: f32,
}

/// How a form's edge runs: where it starts, how far it swells, how much the
/// tail takes back.
fn edge(form: MenuForm) -> (f32, f32, f32) {
    match form {
        MenuForm::Blades => (130.0, 46.0, 18.0),
        MenuForm::Ink => (132.0, 42.0, 16.0),
        MenuForm::Wings => (128.0, 30.0, 16.0),
        MenuForm::Trails => (130.0, 44.0, 20.0),
        MenuForm::Field => (134.0, 42.0, 26.0),
        MenuForm::Reactor => (134.0, 38.0, 18.0),
        MenuForm::Scope => (134.0, 42.0, 18.0),
        MenuForm::Console => (134.0, 40.0, 18.0),
    }
}

impl Shape {
    pub(crate) fn new(form: MenuForm, n: usize, side: f32) -> Self {
        let n = n.max(1);
        let step = (238.0 / n as f32).min(46.0);
        let mid = if n > 5 { 106.0 } else { 92.0 };
        let first = mid - step * (n as f32 - 1.0) / 2.0;
        Self { form, n, side, step, first, from: first - step / 2.0, to: mid + step * n as f32 / 2.0 }
    }

    /// The direction of an option.
    pub(crate) fn angle(&self, i: usize) -> f32 {
        self.first + i as f32 * self.step
    }

    pub(crate) fn at(&self, r: f32, d: f32) -> (f32, f32) {
        let (s, c) = d.to_radians().sin_cos();
        (self.side * r * s, -r * c)
    }

    /// How far out the edge is in a direction.
    pub(crate) fn outer(&self, d: f32) -> f32 {
        let (start, swell, tail) = edge(self.form);
        let u = ((d - self.from) / (self.to - self.from)).clamp(-0.16, 1.22);
        start + swell * (std::f32::consts::PI * u * (1.28 - 0.28 * u)).sin() - if u > 0.0 { tail * u * u } else { 0.0 }
    }

    /// How far out an option's picture and name are.
    pub(crate) fn middle(&self, i: usize) -> f32 {
        if self.form == MenuForm::Field {
            // Hexagons fit together only at two distances, taking turns.
            const OUT: [f32; 8] = [126.0, 97.0, 137.0, 101.0, 141.0, 101.0, 130.0, 86.0];
            return OUT[if self.n > 5 { i.min(7) } else { (i + 1).min(7) }];
        }
        INNER * 0.44 + self.outer(self.angle(i)) * 0.56
    }

    /// Where an option's picture, name and count are drawn round.
    pub(crate) fn face(&self, i: usize) -> Face {
        let d = self.angle(i);
        let (x, y) = self.at(self.middle(i), d);
        let tail = d > 200.0;
        let upright = matches!(self.form, MenuForm::Field | MenuForm::Trails);
        let (s, c) = d.to_radians().sin_cos();
        // A slanted option leans what's on it the way it leans.
        let lean = if upright { 0.0 } else { self.side * -20.8 * s * c * if tail { 0.12 } else { 0.45 } };
        // The last plate of these two runs out to its point, away from the hand.
        let shift = if matches!(self.form, MenuForm::Blades | MenuForm::Wings) { -4.0 } else { 2.0 };
        let x = x + lean + if tail { self.side * shift } else { 0.0 };
        let count = self.side * if d > 95.0 && !tail { -16.0 } else { 16.0 };
        Face { icon: (x, y - 8.0), name: (x + lean * 0.8, y + 13.0), count: (x + count, y - 17.0), tail }
    }

    /// The option a point is towards; the middle and the open side are none.
    pub(crate) fn option_at(&self, x: f32, y: f32) -> Option<usize> {
        if x.hypot(y) <= NEAR {
            return None;
        }
        let d = (x * self.side).atan2(-y).to_degrees();
        // From a little before the top round to the tail.
        let d = if d < -90.0 { d + 360.0 } else { d };
        (d > self.from - EDGE && d < self.to + EDGE).then(|| (((d - self.from) / self.step).floor().max(0.0) as usize).min(self.n - 1))
    }

    pub(crate) fn in_middle(&self, x: f32, y: f32) -> bool {
        x.hypot(y) <= NEAR
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Face {
    pub icon: (f32, f32),
    pub name: (f32, f32),
    pub count: (f32, f32),
    pub tail: bool,
}

/// Where it stands for a press at `at` in a work area of `area`: its centre
/// at the press as near as the edges let it, and which way it opens. To the
/// right, unless a list there would run off the screen and the left has more.
pub(crate) fn stand(at: (f32, f32), area: (f32, f32)) -> ((f32, f32), f32) {
    let room = REACH + GAP + 6.0 + NARROW + 28.0;
    let side = if at.0 + room <= area.0 || area.0 - at.0 >= at.0 { 1.0 } else { -1.0 };
    let (near, far) = if side > 0.0 { (BACK, REACH + 14.0) } else { (REACH + 14.0, BACK) };
    let kept = |v: f32, lo: f32, hi: f32| v.min(hi).max(lo);
    ((kept(at.0, near, area.0 - far), kept(at.1, REACH + 4.0, area.1 - REACH - 4.0)), side)
}

/// A list beside the crescent: `n` lines, `w` wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bow {
    pub side: f32,
    pub n: usize,
    pub w: f32,
    /// How far it lies in over the crescent where the screen has no more room.
    pub inset: f32,
    /// The height of its middle.
    mid: f32,
}

impl Bow {
    /// For option `i` of `shape`, whose centre is `centre` in a work area of `area`.
    pub(crate) fn new(shape: &Shape, i: usize, lines: usize, w: f32, centre: (f32, f32), area: (f32, f32)) -> Self {
        let n = lines.clamp(1, SEE);
        let half = (n as f32 - 1.0) / 2.0 * ROW;
        // Level with its option, within the crescent's own height.
        let most = (190.0 - half).max(0.0);
        let mid = (shape.at(1.0, shape.angle(i)).1 * REACH * 0.6).clamp(-most, most);
        let (top, foot) = (half + 30.0 - centre.1, area.1 - half - 30.0 - centre.1);
        let need = REACH + GAP + w + LIP + 8.0;
        let left = if shape.side > 0.0 { area.0 - centre.0 } else { centre.0 };
        Self { side: shape.side, n, w, inset: (need - left).max(0.0), mid: mid.min(foot).max(top) }
    }

    /// How far to the side the curve is at a height.
    pub(crate) fn curve(&self, y: f32) -> f32 {
        self.side * ((CURVE * CURVE - y * y).max(0.0).sqrt() - CURVE + REACH + GAP - self.inset)
    }

    /// The middle of the `k`th line on show.
    pub(crate) fn line_y(&self, k: f32) -> f32 {
        self.mid + (k - (self.n as f32 - 1.0) / 2.0) * ROW
    }

    pub(crate) fn top(&self) -> f32 {
        self.line_y(0.0) - ROW / 2.0 - 5.0
    }

    pub(crate) fn foot(&self) -> f32 {
        self.line_y(self.n as f32 - 1.0) + ROW / 2.0 + 5.0
    }

    /// The box of the `k`th line on show.
    pub(crate) fn line(&self, k: usize) -> Rect {
        let y = self.line_y(k as f32);
        // The curve is nearest where it bulges, so a line clears it at both its ends.
        let x = self.curve(y) + self.side * 6.0;
        Rect::new(if self.side > 0.0 { x } else { x - self.w }, y - ROW / 2.0, self.w, ROW)
    }

    /// The panel's outline.
    pub(crate) fn outline(&self) -> Vec<(f32, f32)> {
        let ys: Vec<f32> = (0..=24).map(|k| self.top() + (self.foot() - self.top()) * k as f32 / 24.0).collect();
        let far = self.side * (self.w + LIP);
        ys.iter().map(|&y| (self.curve(y), y)).chain(ys.iter().rev().map(|&y| (self.curve(y) + far, y))).collect()
    }

    /// The box round all of it.
    pub(crate) fn bounds(&self) -> Rect {
        let (a, b) = self.outline().iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
        Rect::new(a, self.top(), b - a, self.foot() - self.top())
    }

    /// Whether a point is on it, and which line on show is there.
    pub(crate) fn hit(&self, x: f32, y: f32) -> Option<Option<usize>> {
        if y < self.top() || y >= self.foot() {
            return None;
        }
        let along = (x - self.curve(y)) * self.side;
        if !(0.0..self.w + LIP).contains(&along) {
            return None;
        }
        let k = ((y - self.line_y(0.0)) / ROW).round();
        Some((k >= 0.0 && (k as usize) < self.n).then_some(k as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: (f32, f32) = (2048.0, 1232.0);

    fn shapes() -> impl Iterator<Item = Shape> {
        MenuForm::ALL.iter().flat_map(|f| (1..=8).flat_map(move |n| [1.0, -1.0].map(|s| Shape::new(*f, n, s))))
    }

    /// Whatever is drawn, pointing at an option's picture, its name or straight
    /// out through it is that option.
    #[test]
    fn what_is_pointed_at_is_what_is_drawn_there() {
        for s in shapes() {
            for i in 0..s.n {
                let f = s.face(i);
                for (x, y) in [f.icon, f.name, s.at(NEAR + 4.0, s.angle(i)), s.at(900.0, s.angle(i))] {
                    assert_eq!(s.option_at(x, y), Some(i), "{:?} of {} {i} at {x} {y}", s.form, s.n);
                }
            }
            assert_eq!(s.option_at(0.0, 10.0), None);
            // The open side, towards the file.
            assert_eq!(s.option_at(-s.side * 120.0, -20.0), None, "{s:?}");
        }
    }

    #[test]
    fn the_options_are_in_the_same_place_in_every_form() {
        for i in 0..8 {
            let first = Shape::new(MenuForm::Blades, 8, 1.0).angle(i);
            assert!(MenuForm::ALL.iter().all(|f| Shape::new(*f, 8, 1.0).angle(i) == first));
        }
    }

    #[test]
    fn names_never_lie_over_each_other() {
        for s in shapes() {
            for i in 1..s.n {
                let (a, b) = (s.face(i - 1), s.face(i));
                let apart = (a.name.0 - b.name.0).hypot(a.name.1 - b.name.1);
                assert!(apart > 40.0, "{:?} of {}: {i} is {apart} from the last", s.form, s.n);
            }
        }
    }

    #[test]
    fn it_stays_on_the_screen_and_opens_where_there_is_room() {
        for at in [(0.0, 0.0), (1000.0, 600.0), (2047.0, 1231.0), (5.0, 700.0), (2040.0, 500.0)] {
            let (c, side) = stand(at, AREA);
            assert_eq!(side, if at.0 > 1800.0 { -1.0 } else { 1.0 }, "{at:?}");
            assert!(c.1 - REACH >= 0.0 && c.1 + REACH <= AREA.1, "{at:?} {c:?}");
            assert!(c.0 - if side > 0.0 { BACK } else { REACH } >= 0.0 && c.0 + if side > 0.0 { REACH } else { BACK } <= AREA.0, "{at:?} {c:?}");
        }
        assert_eq!(stand((1000.0, 600.0), AREA).0, (1000.0, 600.0), "right where the press was");
    }

    #[test]
    fn a_list_is_on_the_screen_and_its_lines_are_where_they_are_pointed_at() {
        for at in [(0.0, 0.0), (1000.0, 600.0), (2047.0, 1231.0), (2040.0, 10.0), (3.0, 1229.0)] {
            // A small screen too, where it has to lie over the crescent.
            for area in [AREA, (700.0, 460.0)] {
                let at: (f32, f32) = (f32::min(at.0, area.0), f32::min(at.1, area.1));
                let (c, side) = stand(at, area);
                let s = Shape::new(MenuForm::Ink, 8, side);
                for i in 0..8 {
                    for lines in [1, 4, 11, 60] {
                        let b = Bow::new(&s, i, lines, WIDE, c, area);
                        let r = b.bounds();
                        assert!(c.0 + r.x >= -1.0 && c.0 + r.right() <= area.0 + 1.0, "{at:?} {area:?} {i} {lines}: {r:?} round {c:?}");
                        assert!(c.1 + r.y >= 0.0 && c.1 + r.bottom() <= area.1, "{at:?} {area:?} {i} {lines}: {r:?} round {c:?}");
                        for k in 0..b.n {
                            let l = b.line(k);
                            assert_eq!(b.hit(l.x + l.w / 2.0, l.y + l.h / 2.0), Some(Some(k)));
                            assert!(l.x >= r.x && l.right() <= r.right() + 0.1);
                        }
                    }
                }
            }
        }
    }
}
