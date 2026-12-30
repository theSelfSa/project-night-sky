//! The crescent as a machine, in the wheel's own language: a belt of armour
//! blocks round the outside that crawls a block per option, a bearing of
//! bolts with a sensor round the middle, an iris over it, rods the plates
//! ride on, the lock that jumps onto the chosen one, and what fires with it.
//! Solid parts, flat tones and black outlines; nothing here fades in or
//! grows out of nothing. [`super::crescent`] says when each moves.

use nightsky_theme::{Form, MenuForm, Theme, contrast, mix};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows_numerics::Matrix3x2;

use super::super::gfx::{Gfx, place, rect, then};
use super::super::kit::{Draw, blades, brackets};
use super::super::mass;
use super::forms::{self, Pen};
use super::ring::{Bow, INNER, MIDDLE, Shape};

type Quad = [(f32, f32); 4];

const BLACK: u32 = 0;
/// The bearing lies between the middle and the plates.
const BEARING: f32 = (MIDDLE + INNER) / 2.0;
const BOLTS: usize = 20;
/// One block of the belt and the gap after it, in degrees.
pub(super) const PITCH: f32 = 5.0;

fn mixed(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The belt of a form: how far beyond the edge it runs, how deep its blocks
/// are, how far round it goes, where it's deepest, and its colour.
struct Belt {
    out: f32,
    deep: f32,
    from: f32,
    to: f32,
    peak: f32,
    rgb: u32,
}

fn belt_of(s: &Shape, t: &Theme) -> Option<Belt> {
    let (from, to) = (s.from, s.to);
    let b = |out, deep, from, to, peak, rgb| Some(Belt { out, deep, from, to, peak, rgb });
    match s.form {
        MenuForm::Blades => b(18.0, 11.0, from - 22.0, to + 46.0, 0.36, t.signal),
        MenuForm::Wings => b(3.0, 11.0, from - 4.0, to + 6.0, 0.5, t.bezel_lit),
        MenuForm::Ink => b(15.0, 7.0, from - 6.0, to + 40.0, 0.4, t.signal),
        MenuForm::Trails => b(17.0, 6.0, from - 14.0, to + 44.0, 0.4, t.accent),
        MenuForm::Field => b(0.0, 7.0, from - 12.0, to + 26.0, 0.45, t.signal),
        MenuForm::Reactor => b(14.0, 7.0, from - 12.0, to + 26.0, 0.45, t.accent),
        MenuForm::Scope => b(13.0, 6.0, from - 22.0, to + 32.0, 0.4, t.signal),
        // A console has its own long blocks there.
        MenuForm::Console => None,
    }
}

/// Where the belt runs in a direction, from the centre.
fn track(s: &Shape, out: f32, q: f32) -> f32 {
    if s.form == MenuForm::Field {
        // Along the flat walls.
        let off = (q + 22.5).rem_euclid(45.0) - 22.5;
        return (s.outer(100.0) + 10.0) * (1.0 - 0.12 * ((q - 110.0) / 120.0).clamp(0.0, 1.0)) / off.to_radians().cos();
    }
    s.outer(q) + out
}

/// The middle of the belt in a direction, and half its depth; where it would
/// be, on a form that has none.
pub(super) fn rail(s: &Shape, t: &Theme, q: f32) -> (f32, f32) {
    belt_of(s, t).map_or((s.outer(q) + 10.0, 3.0), |b| (track(s, b.out, q), b.deep / 2.0))
}

/// The belt, `turn` degrees round and laid as far as `laid` of its length.
pub(super) fn belt(g: &Gfx, s: &Shape, turn: f32, laid: f32) {
    let t = &g.theme;
    let Some(b) = belt_of(s, t) else { return };
    let reach = mixed(b.from, b.to, laid);
    let (mut rim, mut lit, mut dark): (Vec<Quad>, Vec<Quad>, Vec<Quad>) = Default::default();
    let mut k = ((b.from - turn) / PITCH).ceil();
    while k * PITCH + turn <= reach {
        let q = k * PITCH + turn;
        k += 1.0;
        let deep = b.deep * forms::swell((q - b.from) / (b.to - b.from), b.peak);
        if deep < 1.4 {
            continue;
        }
        let r = track(s, b.out, q);
        // Leaning, as everything here does: its outer side runs ahead.
        let block = |r0: f32, r1: f32, h: f32| {
            let lean = |r: f32| (r - track(s, b.out, q)) / b.deep * 2.2;
            [s.at(r0, q - h + lean(r0)), s.at(r1, q - h + lean(r1)), s.at(r1, q + h + lean(r1)), s.at(r0, q + h + lean(r0))]
        };
        rim.push(block(r - deep / 2.0 - 1.1, r + deep / 2.0 + 1.1, 2.3));
        dark.push(block(r - deep / 2.0, r + deep / 2.0, 1.9));
        lit.push(block(r, r + deep / 2.0, 1.9));
    }
    g.fill_quads(&rim, t.outline, 0.9);
    g.fill_quads(&dark, mix(b.rgb, BLACK, 0.34), 1.0);
    g.fill_quads(&lit, b.rgb, 1.0);
}

/// The rods each plate rides on, out of the bearing: `out` says how far each
/// plate is from home, or none where there's no plate.
pub(super) fn rods(g: &Gfx, s: &Shape, out: impl Fn(usize) -> Option<f32>) {
    let t = &g.theme;
    let (mut rim, mut sleeve, mut rod, mut glint): (Vec<Quad>, Vec<Quad>, Vec<Quad>, Vec<Quad>) = Default::default();
    for i in 0..s.n {
        let Some(out) = out(i) else { continue };
        let (from, to) = (BEARING, forms::inner(s, i) + out + 2.0);
        if to - from < 7.0 {
            continue;
        }
        let (x, y) = s.at(1.0, s.angle(i));
        let lateral = (s.step * 0.2).to_radians() * (INNER + 8.0);
        for side in [-lateral, lateral] {
            let part = |r0: f32, r1: f32, l0: f32, l1: f32| [(r0, l0), (r1, l0), (r1, l1), (r0, l1)].map(|(r, l)| (x * r - y * (side + l), y * r + x * (side + l)));
            let joint = mixed(from, to, 0.55);
            rim.push(part(from, joint + 1.0, -3.6, 3.6));
            rim.push(part(joint, to, -2.6, 2.6));
            sleeve.push(part(from, joint, -2.6, 2.6));
            rod.push(part(joint, to, -1.6, 1.6));
            glint.push(part(from, to, -1.1, -0.3));
        }
    }
    g.fill_quads(&rim, t.outline, 1.0);
    g.fill_quads(&sleeve, t.bezel_lit, 1.0);
    g.fill_quads(&rod, mix(t.bolt, t.ink, 0.45), 1.0);
    g.fill_quads(&glint, t.ink, 0.5);
}

/// The bearing round the middle, drawn once and turned as a picture.
pub(super) const BEARING_HALF: f32 = 60.0;

pub(super) fn bearing(g: &Gfx) -> Option<ID2D1Bitmap1> {
    g.offscreen(2.0 * BEARING_HALF, 2.0 * BEARING_HALF, |g| {
        let t = &g.theme;
        g.transform(place(1.0, 1.0, 0.0, BEARING_HALF, BEARING_HALF));
        let ring = |r: f32, rgb: u32, a: f32, w: f32| g.stroke_round(rect(-r, -r, 2.0 * r, 2.0 * r), r, rgb, a, w);
        ring(BEARING, t.machine, 1.0, INNER - MIDDLE + 1.0);
        for k in 0..BOLTS {
            let a = (k as f32 * 360.0 / BOLTS as f32).to_radians();
            let (x, y) = (BEARING * a.cos(), BEARING * a.sin());
            g.circle(x, y, 2.6, t.outline, 1.0);
            g.circle(x, y, 1.9, t.bolt, 1.0);
            g.circle(x - 0.5, y - 0.5, 0.7, t.ink, 0.6);
        }
        ring(INNER, t.outline, 1.0, 1.6);
        ring(INNER - 1.2, t.ink, 0.22, 0.8);
        ring(MIDDLE + 0.5, t.outline, 1.0, 2.0);
    })
}

/// The sensor in the bearing, looking `q` degrees round.
pub(super) fn eye(g: &Gfx, s: &Shape, q: f32) {
    let (d, t) = (Pen { g, s }, &g.theme);
    d.fill(&d.band(|_| MIDDLE + 1.8, |_| INNER - 1.2, q - 21.0, q + 21.0), t.outline, 1.0);
    d.fill(&d.band(|_| BEARING - 1.4, |_| BEARING + 1.4, q - 15.0, q + 15.0), t.signal, 0.55);
    let (x, y) = s.at(BEARING, q);
    g.circle(x, y, 3.6, t.signal, 1.0);
    g.circle(x, y, 1.5, t.hot_ink, 1.0);
}

/// The iris over the middle, `open` of the way, and its rim.
pub(super) fn iris(g: &Gfx, base: Matrix3x2, open: f32) {
    // As on the wheel, a console has none.
    if g.theme.island_form != Form::Elbow {
        blades(&Draw { g, p: &g.theme, base }, open, 1.0, MIDDLE - 1.0);
    }
    if open < 0.995 {
        g.stroke_round(rect(-MIDDLE, -MIDDLE, 2.0 * MIDDLE, 2.0 * MIDDLE), MIDDLE, g.theme.outline, 1.0, 2.0);
    }
}

/// The lock on the chosen option: brackets round what's on it and, where a
/// belt runs, a carriage on that.
pub(super) struct Lock {
    /// Where it is, in degrees and out from the centre.
    pub q: f32,
    pub r: f32,
    /// How far it has closed in, and how far the last jump has gone.
    pub closed: f32,
    pub step: f32,
    /// How long ago it landed, in ms; none on its way.
    pub landed: Option<f32>,
}

pub(super) fn lock(g: &Gfx, s: &Shape, l: &Lock) {
    let (d, t) = (Pen { g, s }, &g.theme);
    let lamp = |quad: &Quad, glow: &Quad| {
        let Some(since) = l.landed else { return g.fill_quads(&[*quad], mix(t.signal, BLACK, 0.7), 1.0) };
        g.fill_quads(&[*glow], t.signal, 0.6 * mass::light(since));
        g.fill_quads(&[*quad], t.signal, 1.0);
    };
    if let Some(b) = belt_of(s, t).filter(|_| s.form != MenuForm::Wings) {
        let r = track(s, b.out, l.q);
        let shoe = |deep: f32, h: f32| [s.at(r - deep, l.q - h * 0.55), s.at(r + deep, l.q - h), s.at(r + deep, l.q + h), s.at(r - deep, l.q + h * 0.55)];
        let deep = b.deep / 2.0 + 3.5;
        let body = shoe(deep, 4.6);
        d.fill(&body, t.accent, 1.0);
        d.stroke(&body, t.outline, 1.0, 1.8);
        let socket = shoe(deep * 0.62, 3.0);
        d.fill(&socket, t.outline, 1.0);
        lamp(&shoe(deep * 0.42, 2.2), &shoe(deep + 3.0, 6.0));
    }
    // Round the picture and its name.
    let (x, y) = s.at(l.r, l.q);
    let k = 1.0 + 0.6 * (1.0 - l.closed) + 0.12 * (1.0 - l.step);
    let (w, h) = (29.0 * k, 26.0 * k);
    let rgb = [t.accent, t.ink, t.hot_ink].into_iter().find(|c| contrast(*c, t.hot_lit) >= 2.2).unwrap_or(t.hot_ink);
    let round = rect(x - w, y - h, 2.0 * w, 2.0 * h);
    brackets(g, round, 1.0, 8.0, t.outline, 0.7, 3.4);
    brackets(g, round, 0.0, 8.0, rgb, 1.0, 1.8);
}

/// Thrusters behind a plate that fires, `burn` of the way from out to full.
pub(super) fn thrust(g: &Gfx, s: &Shape, i: usize, out: f32, burn: f32) {
    if burn <= 0.01 {
        return;
    }
    let (d, t) = (Pen { g, s }, &g.theme);
    let (q, h, r) = (s.angle(i), s.step / 2.0, forms::inner(s, i) + out);
    for (long, wide, rgb) in [(46.0, 0.3, t.accent), (28.0, 0.16, t.ink)] {
        for k in [-0.42, 0.42] {
            d.fill(&[s.at(r + 1.0, q + (k - wide) * h), s.at(r + 1.0, q + (k + wide) * h), s.at((r - long * burn).max(8.0), q + k * h)], rgb, 1.0);
        }
    }
}

/// Speed lines bursting outward round the option that fired; `held` picks
/// which, so they jump as drawn ones do.
pub(super) fn burst(g: &Gfx, s: &Shape, i: usize, held: u32, a: f32) {
    if a <= 0.01 {
        return;
    }
    let mut dice = forms::Dice(1009 + held * 97);
    let q = s.angle(i);
    let (mut light, mut dark): (Vec<Quad>, Vec<Quad>) = Default::default();
    for k in 0..26 {
        let at = q + (dice.roll() - 0.5) * 96.0;
        let (r, w) = (s.outer(at) + 12.0 + dice.roll() * 26.0, 0.25 + dice.roll() * 0.6);
        let far = r + 24.0 + dice.roll() * 34.0;
        let line = [s.at(r, at), s.at(far, at - w), s.at(far, at + w), s.at(r, at)];
        if k % 3 == 0 { dark.push(line) } else { light.push(line) }
    }
    g.fill_quads(&dark, BLACK, 0.6 * a);
    g.fill_quads(&light, g.theme.ink, 0.75 * a);
}

/// The arm a drawer hangs on: from its option's plate to the drawer.
pub(super) fn arm(g: &Gfx, s: &Shape, option: usize, out: f32, bow: &Bow, reach: f32) {
    let t = &g.theme;
    let q = s.angle(option);
    let a = s.at(s.outer(q) * 0.8 + out, q);
    let y = a.1.clamp(bow.top() + 12.0, bow.foot() - 12.0);
    let end = (bow.curve(y) + s.side * 6.0, y);
    let b = (mixed(a.0, end.0, reach), mixed(a.1, end.1, reach));
    g.line(a, b, t.outline, 1.0, 10.0);
    g.line(a, b, t.bezel_lit, 1.0, 7.0);
    g.line(a, b, mix(t.bolt, t.ink, 0.45), 1.0, 2.4);
    g.circle(b.0, b.1, 6.4, t.outline, 1.0);
    g.circle(b.0, b.1, 4.9, t.bezel_lit, 1.0);
    g.circle(b.0, b.1, 1.9, t.signal, 1.0);
}

/// Turns the bearing's picture and lays it down.
pub(super) fn turned(g: &Gfx, picture: &ID2D1Bitmap1, base: Matrix3x2, degrees: f32) {
    g.transform(then(place(1.0, 1.0, degrees, 0.0, 0.0), base));
    g.picture(picture, rect(-BEARING_HALF, -BEARING_HALF, 2.0 * BEARING_HALF, 2.0 * BEARING_HALF), 1.0);
    g.transform(base);
}
