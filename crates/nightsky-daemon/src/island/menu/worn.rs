//! What a theme wears on the wheel, worn by the crescent too: its weather,
//! veins, cables, trail of light, torn bands, the ornament round the middle,
//! print dots and grain, and the marks set along the belt. The drawing is the
//! wheel's own ([`super::super::flair`]) wherever it fits. All of it stays
//! within the crescent, as beside it is the desktop, and Calm has none of it.

use nightsky_theme::{Atmosphere, Centre, Form, MenuForm, Theme, mix, readable_on};
use windows::Win32::Graphics::Direct2D::{D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, ID2D1Bitmap1};
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER;
use windows_numerics::Matrix3x2;

use super::super::flair;
use super::super::gfx::{Gfx, place, rect, then};
use super::super::kit::{Draw, grain, lock_tab};
use super::super::motion::calm;
use super::super::start::place::Rect;
use super::super::start::style::{Type, words};
use super::forms::{self, Pen};
use super::machine;
use super::model::Line;
use super::ring::{INNER, MIDDLE, Shape};

/// The wheel's disc drawn as wide as the crescent, and its ornament as wide
/// as the bearing.
const DISC: f32 = 205.0 / 258.0;
const ORNAMENT: f32 = (INNER + 0.5) / 138.0;
/// How far from the centre the dots and grain on the plates reach.
const FILM: f32 = 216.0;
/// A mark's depth, and its writing.
const MARK: f32 = 15.0;
const MARK_TYPE: f32 = 11.0;

/// Something of it moves for as long as the menu is up.
pub(super) fn lively(t: &Theme) -> bool {
    !calm() && (t.atmosphere != Atmosphere::None || t.veins || t.wobble)
}

/// The armour's sensor sweeps while it has nothing to look at.
pub(super) fn sweeps(t: &Theme) -> bool {
    !calm() && t.island_form == Form::Vee
}

/// Where a hand-drawn frame is now, off its place.
pub(super) fn boil(t: &Theme, clock: f32) -> (f32, f32) {
    if t.wobble && !calm() { flair::wobble(clock) } else { (0.0, 0.0) }
}

/// Draws on the wheel's disc, brought to the crescent's size and kept to it.
fn within(g: &Gfx, s: &Shape, base: Matrix3x2, draw: impl Fn(&Draw)) {
    let n = ((s.to - s.from) / 4.0).ceil() as usize;
    let edge = (0..=n).map(|k| s.from + (s.to - s.from) * k as f32 / n as f32).map(|q| s.at(s.outer(q) + 5.0, q));
    let Some(shape) = g.polygon(&std::iter::once((0.0, 0.0)).chain(edge).collect::<Vec<_>>()) else { return };
    g.push_shape(&shape);
    let d = Draw { g, p: &g.theme, base: then(place(DISC, DISC, 0.0, 0.0, 0.0), base) };
    d.reset();
    draw(&d);
    g.transform(base);
    g.pop_shape();
}

pub(super) fn weather(g: &Gfx, s: &Shape, base: Matrix3x2, clock: f32, a: f32) {
    if g.theme.atmosphere != Atmosphere::None && !calm() && a > 0.0 {
        within(g, s, base, |d| flair::atmosphere(d, g.theme.atmosphere, clock, a));
    }
}

/// Bands torn across it as it opens and each time something else is chosen,
/// `since` ms ago.
pub(super) fn torn(g: &Gfx, s: &Shape, base: Matrix3x2, clock: f32, since: f32) {
    let strength = (1.0 - clock / 240.0).max(1.0 - since / 160.0).clamp(0.0, 1.0);
    if g.theme.glitch && !calm() && strength > 0.0 {
        within(g, s, base, |d| flair::glitch(d, clock, strength, 1.0));
    }
}

/// Lit lines out from the bearing, breathing.
pub(super) fn veins(g: &Gfx, s: &Shape, clock: f32, a: f32) {
    let t = &g.theme;
    if !t.veins || calm() || a <= 0.0 {
        return;
    }
    let pulse = 0.5 + 0.5 * (clock / 650.0).sin();
    for v in 0..9u32 {
        let mut q = s.from + (v as f32 + 0.2 + 0.6 * flair::rnd(v, 41)) * (s.to - s.from) / 9.0;
        let far = s.outer(q) + 4.0;
        let mut last = s.at(INNER, q);
        for k in 1..=10u32 {
            q += (flair::rnd(v, 50 + k) - 0.5) * 13.0;
            let next = s.at(INNER + (far - INNER) * k as f32 / 10.0, q);
            g.line(last, next, t.tone_b, (0.1 + 0.2 * pulse) * a, 4.4);
            g.line(last, next, t.tone_b, (0.35 + 0.6 * pulse) * a, 1.7);
            last = next;
        }
    }
}

/// Taut lines that pull each plate into place, slack once it's home: `out`
/// says how far from home each is, `most` how far they start.
pub(super) fn cables(g: &Gfx, s: &Shape, out: impl Fn(usize) -> Option<f32>, most: f32) {
    let t = &g.theme;
    if !t.cables || calm() {
        return;
    }
    for (i, far) in (0..s.n).filter_map(|i| Some((i, out(i)?))) {
        let pull = (far / most).clamp(0.0, 1.0);
        for side in [-0.74, 0.74] {
            let q = s.angle(i) + side * s.step / 2.0;
            let (a, b) = (s.at(INNER - 3.0, q), s.at(forms::inner(s, i) + far + 5.0, q));
            g.line(a, b, t.outline, 0.8, 3.2);
            g.line(a, b, t.line_strong, 0.4 + 0.6 * pull, 1.5);
            g.circle(b.0, b.1, 2.4, t.bolt, 1.0);
        }
    }
}

/// Light behind the lock, from where it is to where it's going.
pub(super) fn trail(g: &Gfx, s: &Shape, from: f32, to: f32) {
    if !g.theme.trails || calm() || (to - from).abs() < 0.5 {
        return;
    }
    let (d, cool) = (Pen { g, s }, g.theme.cool);
    for (half, a) in [(7.0, 0.3), (1.6, 0.95)] {
        let r = |q: f32| machine::rail(s, &g.theme, q).0;
        d.fill(&d.band(|q| r(q) - half, |q| r(q) + half, from.min(to), from.max(to)), cool, a);
    }
}

/// The ornament round the middle, `spin` degrees round and `open` of the way out.
pub(super) fn ornament(g: &Gfx, base: Matrix3x2, spin: f32, open: f32) {
    if g.theme.centre == Centre::Plain || calm() {
        return;
    }
    let d = Draw { g, p: &g.theme, base: then(place(ORNAMENT, ORNAMENT, 0.0, 0.0, 0.0), base) };
    d.reset();
    flair::centre(&d, g.theme.centre, spin, open, 1.0);
    g.transform(base);
}

/// A comic's print dots and film grain, made once for a menu.
pub(super) struct Film {
    dots: Option<ID2D1Bitmap1>,
    grain: Option<ID2D1Bitmap1>,
}

impl Film {
    pub(super) fn new(g: &Gfx) -> Self {
        let t = &g.theme;
        let on = |share: f32| share > 0.0 && !calm();
        Self { dots: on(t.halftone).then(|| flair::halftone(g, t)).flatten(), grain: on(t.grain).then(|| grain(g)).flatten() }
    }

    /// Lays it over all within `r` of the centre.
    fn lay(&self, g: &Gfx, r: f32, turned: impl Fn(f32)) {
        for (film, a, turns) in [(&self.dots, g.theme.halftone, false), (&self.grain, g.theme.grain, true)] {
            if let Some(film) = film {
                turned(if turns { 1.0 } else { 0.0 });
                // SAFETY: drawing between begin and end.
                unsafe { g.dc.DrawBitmap(film, Some(&rect(-r, -r, 2.0 * r, 2.0 * r)), a.min(1.0), D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None) };
            }
        }
    }

    /// Over one plate, for good: it's part of its picture.
    pub(super) fn plate(&self, g: &Gfx, s: &Shape, i: usize, hot: bool) {
        if self.dots.is_none() && self.grain.is_none() {
            return;
        }
        if let Some(shape) = g.polygon(&forms::plate(g, s, i, hot)) {
            g.push_shape(&shape);
            self.lay(g, FILM, |_| {});
            g.pop_shape();
        }
    }

    /// Over the middle, its grain turned `degrees` round.
    pub(super) fn middle(&self, g: &Gfx, base: Matrix3x2, degrees: f32) {
        self.lay(g, MIDDLE, |turns| g.transform(then(place(1.0, 1.0, degrees * turns, 0.0, 0.0), base)));
        g.transform(base);
    }
}

/// What's written on an option's mark: its kanji, or on a console the number
/// its control has.
fn written(t: &Theme, i: usize, line: &Line) -> Option<String> {
    if t.island_form == Form::Elbow {
        let number = line.label.bytes().fold(i as u32 * 131 + 47, |n, b| (n * 31 + u32::from(b)) % 9973);
        return Some(format!("{:02}-{number:04}", i + 1));
    }
    forms::kanji(&line.label).filter(|_| t.kanji).map(str::to_string)
}

/// Where option `i`'s mark begins, out from the centre, and its direction.
fn mark_at(s: &Shape, t: &Theme, i: usize) -> (f32, f32) {
    let q = s.angle(i);
    match s.form {
        // Between the points of its own plate and the last one's.
        MenuForm::Wings => (s.outer(q) + 9.0, q - 2.0),
        MenuForm::Console => (s.outer(q) + 14.5, q),
        MenuForm::Field => (machine::rail(s, t, q).0 + 5.0, q),
        _ => {
            let (r, half) = machine::rail(s, t, q);
            (r + half + 0.5, q)
        }
    }
}

/// Half the side of a mark's picture.
pub(super) const STAMP: f32 = 34.0;

/// An option's mark, turned as it stands, about where it stands; none in a
/// theme that has nothing to write on it.
pub(super) fn stamp(g: &Gfx, s: &Shape, i: usize, line: &Line, hot: bool) -> Option<ID2D1Bitmap1> {
    let t = &g.theme;
    let text = written(t, i, line)?;
    let console = t.island_form == Form::Elbow;
    let q = s.angle(i);
    // Along the curve, and always the right way up.
    let lower = q.to_radians().cos() < 0.0;
    let (half, w) = (MARK / 2.0, if console { 24.0 } else { 4.0 + text.chars().count() as f32 * MARK_TYPE / 2.0 });
    let far = if lower { half } else { -half };
    let block = [(-w - 3.0, -far), (w + 3.0, -far), (w, far), (-w, far)];
    let fill = match (hot, console) {
        (true, true) => t.hot_lit,
        (true, false) => t.signal,
        (false, true) => t.panel,
        (false, false) => t.bezel_shade,
    };
    let ink = if hot { readable_on(fill) } else { forms::read(if console { t.tone_a } else { t.soft }, fill) };
    let ink = if line.off && !hot { mix(fill, ink, 0.55) } else { ink };
    let face = if console { Type::ui(9.0).weight(600) } else { Type::kanji(MARK_TYPE) };
    g.offscreen(2.0 * STAMP, 2.0 * STAMP, |g| {
        g.transform(place(1.0, 1.0, s.side * q + if lower { 180.0 } else { 0.0 }, STAMP, STAMP));
        if let Some(shape) = g.polygon(&block) {
            g.fill(&shape, fill, 1.0);
            g.stroke(&shape, t.outline, 1.0, 1.4);
        }
        words(g, &text, face, Rect::new(-30.0, -8.0, 60.0, 16.0), ink, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
    })
}

/// Lays option `i`'s mark along the belt, `up` of the way out from under it
/// and rammed `ram` on by its plate.
pub(super) fn mark(g: &Gfx, s: &Shape, i: usize, picture: &ID2D1Bitmap1, up: f32, ram: f32) {
    if up > 0.01 {
        let (r, q) = mark_at(s, &g.theme, i);
        let (x, y) = s.at(r + ram.max(0.0) + MARK * (up - 0.5), q);
        g.picture(picture, rect(x.round() - STAMP, y.round() - STAMP, 2.0 * STAMP, 2.0 * STAMP), 1.0);
    }
}

/// The wheel's LOCK ON tab, beyond the lock and riding with it; `room` is the
/// span it may be in, from the centre.
pub(super) fn tab(g: &Gfx, s: &Shape, i: usize, q: f32, ram: f32, marked: bool, room: (f32, f32)) {
    let t = &g.theme;
    if t.island_form == Form::Elbow {
        return;
    }
    let (r, _) = mark_at(s, t, i);
    let (sin, cos) = q.to_radians().sin_cos();
    let r = r + ram.max(0.0) + if marked { MARK } else { 6.0 } + 5.0 + 8.0 * cos.abs() + 35.0 * sin.abs();
    let (x, y) = s.at(r, q);
    let x = x.min(room.1 - 38.0).max(room.0 + 38.0);
    lock_tab(g, (x + 35.0).round(), (y + 8.0).round(), t.accent, t.on_accent, 1.0);
}

/// Whether an option has a mark in this theme.
pub(super) fn marked(t: &Theme, i: usize, line: &Line) -> bool {
    written(t, i, line).is_some()
}
