//! What the crescent is made of in each theme's form: what lies behind the
//! options, one option at rest and chosen, the middle, and the lists beside
//! it. Drawn round its centre, in DIPs, from the theme's own colours; where
//! everything is comes from [`super::ring`] and never changes with the form.

use nightsky_theme::{Digits, Form, MenuForm, Theme, contrast, mix, over, readable_on};
use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING};

use super::super::flair;
use super::super::gfx::{Bitmaps, Gfx, rect};
use super::super::kit::{fitted_small, lit_part};
use super::super::start::place::Rect;
use super::super::start::style::{Type, fit, words};
use super::model::{Icon, Line, Mark};
use super::ring::{Bow, INNER, LIP, MIDDLE, ROW, Shape};

type Points = Vec<(f32, f32)>;

/// Under a plate: the same shadow in every theme.
const SHADOW: u32 = 0;
/// What the brush leaves white.
const PAPER: u32 = 0xFFFFFF;
/// What can't be undone lightly, on dark plates and on light ones.
const CARE: [u32; 2] = [0xFF6B5E, 0xB3261E];
/// Between two points along an edge that runs in and out.
const PIECE: f32 = 3.0;

fn mixed(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn between(a: (f32, f32), b: (f32, f32), t: f32) -> (f32, f32) {
    (mixed(a.0, b.0, t), mixed(a.1, b.1, t))
}

/// The same spray every time.
pub(super) struct Dice(pub u32);

impl Dice {
    pub(super) fn roll(&mut self) -> f32 {
        self.0 = (u64::from(self.0) * 16807 % 2_147_483_647) as u32;
        self.0 as f32 / 2_147_483_647.0
    }
}

/// Drawing round the crescent's centre.
pub(super) struct Pen<'a> {
    pub g: &'a Gfx,
    pub s: &'a Shape,
}

impl Pen<'_> {
    fn t(&self) -> &Theme {
        &self.g.theme
    }

    pub(super) fn fill(&self, p: &[(f32, f32)], rgb: u32, a: f32) {
        if let Some(shape) = self.g.polygon(p) {
            self.g.fill(&shape, rgb, a);
        }
    }

    pub(super) fn stroke(&self, p: &[(f32, f32)], rgb: u32, a: f32, width: f32) {
        if let Some(shape) = self.g.polygon(p) {
            self.g.stroke(&shape, rgb, a, width);
        }
    }

    /// An open line through points, as one filled ribbon.
    fn line(&self, p: &[(f32, f32)], rgb: u32, a: f32, width: f32) {
        for w in p.windows(2) {
            self.g.line(w[0], w[1], rgb, a, width);
        }
    }

    /// Along the edge, `out` beyond it, as a line of even width.
    fn rim(&self, out: f32, (from, to): (f32, f32), rgb: u32, a: f32, width: f32) {
        self.fill(&self.band(|d| self.s.outer(d) + out - width / 2.0, |d| self.s.outer(d) + out + width / 2.0, from, to), rgb, a);
    }

    /// Everything between two distances that may change along the way.
    pub(super) fn band(&self, inner: impl Fn(f32) -> f32, outer: impl Fn(f32) -> f32, from: f32, to: f32) -> Points {
        let n = ((to - from).abs() / PIECE).ceil().max(1.0) as usize;
        let d = |k: usize| from + (to - from) * k as f32 / n as f32;
        (0..=n).map(|k| self.s.at(outer(d(k)), d(k))).chain((0..=n).rev().map(|k| self.s.at(inner(d(k)), d(k)))).collect()
    }

    /// A stroke that comes from nothing, swells to `width` and goes to nothing.
    fn slash(&self, r: impl Fn(f32) -> f32, (from, to): (f32, f32), width: f32, peak: f32) -> Points {
        const N: usize = 48;
        let at = |k: usize, side: f32| {
            let u = k as f32 / N as f32;
            let w = width * swell(u, peak);
            let d = mixed(from, to, u);
            self.s.at(r(d) + side * w / 2.0, d)
        };
        (0..=N).map(|k| at(k, 1.0)).chain((0..=N).rev().map(|k| at(k, -1.0))).collect()
    }

    /// One plate, cel shaded: its shadow, its two tones and its outline.
    fn cel(&self, p: &[(f32, f32)], hot: bool) {
        let t = self.t();
        let shadow: Points = p.iter().map(|q| (q.0 + 4.0, q.1 + 6.0)).collect();
        self.g.shadow(&shadow, p, SHADOW, 0.32);
        let (solid, light) = if hot || !clear(t, self.s.form) { (1.0, 0.8) } else { (t.face(), t.plate_light()) };
        self.fill(p, if hot { t.hot_shade } else { t.plate_shade }, solid);
        self.fill(&lit_part(p), if hot { t.hot_lit } else { t.plate_lit }, light);
        // Its panel line, and a rivet in each outer corner.
        let n = p.len() as f32;
        let mid = p.iter().fold((0.0, 0.0), |m, q| (m.0 + q.0 / n, m.1 + q.1 / n));
        let inset = |q: (f32, f32), by: f32| between(q, mid, by / (q.0 - mid.0).hypot(q.1 - mid.1).max(by));
        let line: Points = p.iter().map(|q| inset(*q, 6.5)).collect();
        self.stroke(&line, if hot { t.hot_line } else { t.plate_ink }, if hot { 0.4 } else { 0.17 }, 1.0);
        self.stroke(p, if hot { t.hot_line } else { t.outline }, 1.0, t.outline_width + 0.2);
        // (A wing's other corners are where its name is.)
        let at: &[usize] = if self.s.form == MenuForm::Wings { &[2] } else { &[1, p.len() - 2] };
        for &k in at {
            let (x, y) = inset(p[k], 9.0);
            self.g.circle(x, y, 1.9, t.outline, 0.8);
            self.g.circle(x, y, 1.3, if hot { t.hot_ink } else { t.plate_ink }, 0.65);
        }
    }

    /// Warning stripes along an edge, `deep` in from it.
    fn stripes(&self, (a, b): ((f32, f32), (f32, f32)), deep: f32) {
        let t = self.t();
        let long = (b.0 - a.0).hypot(b.1 - a.1).max(1.0);
        let (x, y) = ((b.0 - a.0) / long, (b.1 - a.1) / long);
        // Inward is towards the centre.
        let n = if a.0 * -y + a.1 * x > 0.0 { (y, -x) } else { (-y, x) };
        let at = |along: f32, down: f32| (a.0 + x * along + n.0 * down, a.1 + y * along + n.1 * down);
        let step = long / (long / 5.5).round().max(2.0);
        let (mut one, mut two) = (Vec::new(), Vec::new());
        for k in 0..(long / step).round() as usize {
            let (from, to) = (k as f32 * step, (k + 1) as f32 * step);
            let lean = |v: f32| (v + deep * 0.7).min(long);
            let block = [at(from, 0.0), at(to, 0.0), at(lean(to), deep), at(lean(from), deep)];
            if k % 2 == 0 { one.push(block) } else { two.push(block) }
        }
        self.g.fill_quads(&one, t.accent, 1.0);
        self.g.fill_quads(&two, t.hazard, 1.0);
    }

    /// Warning stripes between two curves, a block every `step` degrees or so;
    /// `at` is a place across them (0 to 1) in a direction.
    fn hazard(&self, at: impl Fn(f32, f32) -> (f32, f32), (from, to): (f32, f32), step: f32) {
        let t = self.t();
        let n = ((to - from) / step).round().max(3.0);
        let step = (to - from) / n;
        let block = |k: usize| {
            let (a, b) = (from + k as f32 * step, from + (k + 1) as f32 * step);
            let lean = |q: f32| (q + step * 0.7).min(to);
            [at(0.0, a), at(1.0, lean(a)), at(1.0, lean(b)), at(0.0, b)]
        };
        let every = |first: usize| (first..n as usize).step_by(2).map(block).collect::<Vec<_>>();
        self.g.fill_quads(&every(0), t.accent, 1.0);
        self.g.fill_quads(&every(1), t.hazard, 1.0);
    }

    /// The armour's crest on the core: a fin either side of a marked block.
    fn crest(&self, fin: u32, block: u32) {
        let (t, s) = (self.t(), self.s);
        for w in [-1.0, 1.0] {
            let p = [s.at(MIDDLE - 4.0, 300.0 + w * 8.0), s.at(MIDDLE + 34.0, 300.0 + w * 34.0), s.at(MIDDLE + 30.0, 300.0 + w * 27.0), s.at(MIDDLE + 4.0, 300.0 + w * 3.0)];
            self.fill(&p, fin, 1.0);
            self.stroke(&p, t.outline, 1.0, 1.3);
        }
        let brow = [s.at(MIDDLE - 6.0, 291.0), s.at(MIDDLE + 12.0, 295.0), s.at(MIDDLE + 12.0, 305.0), s.at(MIDDLE - 6.0, 309.0)];
        self.fill(&brow, block, 1.0);
        self.stroke(&brow, t.outline, 1.0, 1.3);
    }
}

/// How a stroke swells from nothing to its deepest at `peak`, and goes again.
pub(super) fn swell(u: f32, peak: f32) -> f32 {
    use std::f32::consts::FRAC_PI_2;
    if u <= 0.0 || u >= 1.0 {
        0.0
    } else if u < peak {
        (u / peak * FRAC_PI_2).sin()
    } else {
        ((u - peak) / (1.0 - peak) * FRAC_PI_2).cos().max(0.0).powf(1.3)
    }
}

/// The edge a brush leaves: the outline wanders a little, always the same way.
fn brushed(p: &[(f32, f32)]) -> Points {
    let noise = |x: f32, y: f32, k: f32| {
        let v = |x: f32, y: f32| (x * 0.31 + (y * 0.67 + k).sin() * 1.7).sin() * (y * 0.36 - (x * 0.29 + k * 2.0).cos() * 1.3).cos();
        v(x * 0.7, y * 0.7) * 0.8 + v(x * 1.9 + 11.0, y * 1.8 - 7.0) * 0.2
    };
    let mut out = Vec::with_capacity(p.len() * 2);
    for (k, &a) in p.iter().enumerate() {
        let b = p[(k + 1) % p.len()];
        let n = ((b.0 - a.0).hypot(b.1 - a.1) / 4.0).ceil().clamp(1.0, 60.0) as usize;
        for j in 0..n {
            let (x, y) = between(a, b, j as f32 / n as f32);
            out.push((x + 2.4 * noise(x * 0.5, y, 1.0), y + 2.4 * noise(x * 0.5 + 40.0, y, 4.0)));
        }
    }
    out
}

/// How far a chosen option rams out.
pub(super) fn push(form: MenuForm) -> f32 {
    match form {
        MenuForm::Wings => 12.0,
        MenuForm::Blades | MenuForm::Reactor => 10.0,
        MenuForm::Ink | MenuForm::Console | MenuForm::Field => 8.0,
        MenuForm::Trails | MenuForm::Scope => 6.0,
    }
}

/// Where an option's plate begins, from the centre: its rods end there.
pub(super) fn inner(s: &Shape, i: usize) -> f32 {
    match s.form {
        MenuForm::Trails => s.middle(i) - 29.0,
        MenuForm::Field => s.middle(i) * 0.91 - 24.0,
        MenuForm::Reactor => INNER + 6.0,
        MenuForm::Wings => INNER + 4.0,
        _ => INNER,
    }
}

/// An option's plate as one shape, for light over all of it.
/// Whether what the menu is made of shows what's behind it: ink and paper
/// never do, nor a console's blocks of colour.
pub(super) fn clear(t: &Theme, form: MenuForm) -> bool {
    t.sees_through(t.panel_material) && !matches!(form, MenuForm::Ink | MenuForm::Console)
}

/// How solid a face of the menu's is, `usual` where nothing shows through.
fn face_of(t: &Theme, form: MenuForm, usual: f32) -> f32 {
    if clear(t, form) { t.face() } else { usual }
}

/// The bed under all the options in the forms that have one, for the blur
/// behind it, `share` of it laid.
pub(super) fn bed(s: &Shape, share: f32) -> Option<Points> {
    let to = mixed(s.from + SWEEP.0, s.to + SWEEP.1, share).min(s.to);
    (matches!(s.form, MenuForm::Scope | MenuForm::Trails) && to > s.from + 1.0).then(|| {
        let n = ((to - s.from) / PIECE).ceil().max(1.0) as usize;
        let d = |k: usize| mixed(s.from, to, k as f32 / n as f32);
        (0..=n).map(|k| s.at(s.outer(d(k)), d(k))).chain((0..=n).rev().map(|k| s.at(INNER, d(k)))).collect()
    })
}

pub(super) fn plate(g: &Gfx, s: &Shape, i: usize, hot: bool) -> Points {
    let (q, h) = (s.angle(i), s.step / 2.0);
    match s.form {
        MenuForm::Blades => blade(s, i).to_vec(),
        MenuForm::Wings => wing(s, i).to_vec(),
        MenuForm::Reactor => coil(s, i).to_vec(),
        MenuForm::Field => hexagon(s, i, s.middle(i) * 0.09 + 24.0),
        MenuForm::Trails => {
            let (x, y) = s.at(s.middle(i), q);
            (0..24).map(|k| (k as f32 * 15.0).to_radians()).map(|a| (x + 29.0 * a.cos(), y + 29.0 * a.sin())).collect()
        }
        MenuForm::Ink => inked(&Pen { g, s }, i, hot),
        MenuForm::Scope | MenuForm::Console => Pen { g, s }.band(|_| INNER + 1.0, |r| s.outer(r), q - h + 0.9, q + h - 0.9),
    }
}

/// How far round everything behind the options reaches, for the sweep.
pub(super) const SWEEP: (f32, f32) = (-34.0, 96.0);

/// What lies behind the options.
pub(super) fn under(g: &Gfx, s: &Shape) {
    let (d, t) = (Pen { g, s }, &g.theme);
    let (from, to) = (s.from, s.to);
    if t.island_form == Form::Vee && s.form != MenuForm::Wings {
        d.crest(t.tone_a, t.tone_b);
    }
    match s.form {
        MenuForm::Blades => {
            d.fill(&d.slash(|q| s.outer(q) + 27.5, (from + 24.0, to + 4.0), 2.0, 0.4), t.ink, 0.55);
        }
        MenuForm::Wings => {
            d.fill(&d.slash(|_| INNER + 4.0, (from - 8.0, to + 10.0), 12.0, 0.5), t.tone_a, 1.0);
            d.crest(t.accent, t.signal);
        }
        MenuForm::Ink => {
            let mut dice = Dice(77);
            d.fill(&brushed(&d.slash(|q| s.outer(q) - 2.0, (from - 26.0, from + 30.0), 26.0, 0.8)), t.ink, 1.0);
            // The brush runs dry, hair by hair.
            for _ in 0..22 {
                let r = mixed(INNER + 3.0, s.outer(to) - 1.0, dice.roll());
                let (length, width, a) = (dice.roll() * 62.0, 2.0 + dice.roll() * 5.0, 0.55 + dice.roll() * 0.45);
                d.fill(&brushed(&d.slash(|_| r, (to - 14.0, to + 14.0 + length), width, 0.2)), t.ink, a);
            }
            for _ in 0..9 {
                let (x, y) = s.at(s.outer(to) + 6.0 + dice.roll() * 26.0, from + dice.roll() * 200.0);
                g.circle(x, y, 0.8 + dice.roll() * 2.6, t.ink, 1.0);
            }
        }
        MenuForm::Trails => {
            let mut dice = Dice(41);
            d.fill(&d.band(|_| INNER + 2.0, |q| s.outer(q) - 2.0, from - 3.0, to), t.panel, if clear(t, s.form) { t.panel_opacity * 0.5 } else { 0.78 });
            for k in 0..13 {
                let u = k as f32 / 12.0;
                let (a, b) = (from - 8.0 - dice.roll() * 18.0, to + 12.0 + dice.roll() * 70.0);
                let rgb = if k % 5 == 2 {
                    t.accent
                } else if k % 4 == 3 {
                    t.ink
                } else {
                    t.signal
                };
                let w = if k % 3 == 0 { 3.4 } else { 1.6 };
                let r = |q: f32| mixed(INNER + 3.0, s.outer(q) + 9.0, u) + ((q - to + 10.0) / 70.0).clamp(0.0, 1.0) * (u - 0.2) * 26.0;
                d.fill(&d.slash(r, (a, b), w * 3.6, 0.3), rgb, 0.16);
                d.fill(&d.slash(r, (a, b), w, 0.3), rgb, if k % 3 == 0 { 0.95 } else { 0.7 });
            }
        }
        MenuForm::Reactor => {
            if !clear(t, s.form) {
                d.fill(&d.band(|_| INNER - 3.0, |q| s.outer(q) - 8.0, from - 1.0, to + 1.0), t.signal, 0.3);
            }
            if clear(t, s.form) {
                // Through glass it would colour the options: only between them.
                for i in 0..=s.n {
                    let q = if i < s.n { s.angle(i) - s.step / 2.0 } else { s.angle(s.n - 1) + s.step / 2.0 };
                    d.fill(&d.band(|_| INNER + 4.0, |q| s.outer(q) - 16.0, q - 1.6, q + 1.6), t.signal, 0.75);
                }
            } else {
                d.fill(&d.band(|_| INNER + 4.0, |q| s.outer(q) - 16.0, from, to), t.signal, 0.75);
            }
            // Its scale: a tick every couple of degrees.
            let ticks: Vec<_> = (0..=((to - from) / 2.1) as usize)
                .map(|k| {
                    let (q, r) = (from + k as f32 * 2.1, s.outer(from + k as f32 * 2.1) + 21.0);
                    [s.at(r - 1.5, q - 0.2), s.at(r + 1.5, q - 0.2), s.at(r + 1.5, q + 0.2), s.at(r - 1.5, q + 0.2)]
                })
                .collect();
            g.fill_quads(&ticks, t.signal, 0.7);
        }
        MenuForm::Field => {
            // Walls of light, flat sided.
            let swell = s.outer(100.0);
            for (r, width, a) in [(66.0, 1.2, 0.45), (swell + 10.0, 1.2, 0.6), (swell + 23.0, 1.2, 0.45)] {
                let mut wall = Vec::new();
                let mut q = ((from - 8.0) / 45.0).ceil() * 45.0 - 22.5;
                while q <= to + 24.0 {
                    wall.push(s.at(r / 22.5_f32.to_radians().cos() * (1.0 - 0.12 * ((q - 110.0) / 120.0).clamp(0.0, 1.0)), q));
                    q += 45.0;
                }
                d.line(&wall, t.signal, a, width);
            }
        }
        MenuForm::Scope => {
            if !clear(t, s.form) {
                d.fill(&d.band(|_| INNER, |q| s.outer(q), from, to), t.panel, 0.6);
            }
            d.rim(3.0, (from, to), t.signal, 1.0, 1.4);
            d.fill(&d.slash(|q| s.outer(q) + 21.0, (from + 50.0, to + 8.0), 1.4, 0.5), t.ink, 0.5);
        }
        MenuForm::Console => {
            d.fill(&d.band(|q| s.outer(q) - 34.0 * ((q - to) / 40.0).clamp(0.0, 1.0).powf(0.7), |q| s.outer(q) - 4.0, to + 1.0, to + 40.0), t.tone_b, 1.0);
            d.fill(&d.band(|_| INNER + 1.0, |_| INNER + 9.0, to + 1.0, to + 58.0), t.tone_a, 1.0);
            for (a, b, rgb) in [(from, from + 88.0, t.tone_c), (from + 90.0, to - 24.0, t.tone_a), (to - 22.0, to + 40.0, t.tone_b)] {
                if b > a {
                    d.fill(&d.band(|q| s.outer(q) + 7.0, |q| s.outer(q) + 13.0, a, b), rgb, 1.0);
                }
            }
        }
    }
}

/// The light a chosen option throws over what's behind them all.
pub(super) fn behind(g: &Gfx, s: &Shape, i: usize, a: f32) {
    if s.form != MenuForm::Trails || a <= 0.003 {
        return;
    }
    let (d, t) = (Pen { g, s }, &g.theme);
    let (q, r) = (s.angle(i), s.middle(i));
    d.fill(&d.slash(|_| r, (q - 8.0, q + 118.0), 46.0, 0.1), t.hot_lit, 0.75 * a);
    d.fill(&d.slash(|_| r + 10.0, (q - 6.0, q + 140.0), 5.0, 0.1), t.ink, 0.9 * a);
    d.fill(&d.slash(|_| r - 14.0, (q - 6.0, q + 125.0), 4.0, 0.1), t.signal, a);
}

/// The tone a console's block has, going round.
fn tone(t: &Theme, i: usize) -> u32 {
    [t.tone_a, t.tone_b, t.tone_c][i % 3]
}

/// The brush's red, deep enough for white on it.
fn vermilion(t: &Theme) -> u32 {
    let ink = |k: i32| mix(t.stamp(), SHADOW, k as f32 * 0.03);
    (0..12).map(ink).find(|c| contrast(PAPER, *c) >= 4.5).unwrap_or(ink(12))
}

/// What an option's picture and words are written in, and what's behind them.
fn inks(t: &Theme, form: MenuForm, i: usize, hot: bool) -> (u32, u32) {
    match (form, hot) {
        (MenuForm::Ink, true) => (PAPER, vermilion(t)),
        (MenuForm::Ink, false) => (if contrast(t.panel, t.ink) >= 4.5 { t.panel } else { readable_on(t.ink) }, t.ink),
        (MenuForm::Trails, true) => (t.hot_ink, t.hot_lit),
        (MenuForm::Trails, false) => (t.ink, t.screen),
        (MenuForm::Scope, true) => (t.hot_ink, t.hot_lit),
        (MenuForm::Scope, false) => (t.ink, t.panel),
        (MenuForm::Console, true) => (t.hot_ink, t.hot_lit),
        (MenuForm::Console, false) => (readable_on(tone(t, i)), tone(t, i)),
        (_, true) => (t.hot_ink, over(t.hot_lit, 0.8, t.hot_shade)),
        (_, false) => (t.plate_ink, over(t.plate_lit, 0.8, t.plate_shade)),
    }
}

/// `rgb` as it stands, or as close to it as still reads on `on`.
pub(super) fn read(rgb: u32, on: u32) -> u32 {
    let end = readable_on(on);
    (0..=10).map(|k| mix(rgb, end, k as f32 / 10.0)).find(|c| contrast(*c, on) >= 4.5).unwrap_or(end)
}

fn blade(s: &Shape, i: usize) -> [(f32, f32); 6] {
    let (q, h) = (s.angle(i), s.step / 2.0);
    let (a, b, r) = (q - h + 1.1, q + h - 1.1, s.outer(q));
    [s.at(INNER, a - 5.0), s.at(r - 9.0, a + 5.0), s.at(r - 3.0, a + 11.0), s.at(r + 7.0, b + 5.0), s.at(r - 16.0, b + 4.6), s.at(INNER, b - 5.0)]
}

fn wing(s: &Shape, i: usize) -> [(f32, f32); 6] {
    let (q, h) = (s.angle(i), s.step / 2.0);
    let (a, b, r) = (q - h + 1.2, q + h - 1.2, s.outer(q));
    let along = ((q - s.from) / (s.to - s.from)).clamp(0.0, 1.0);
    let long = 14.0 + 26.0 * (std::f32::consts::PI * along.powf(0.9)).sin();
    [s.at(INNER + 4.0, a - 4.0), s.at(r - 24.0, a + 4.0), s.at(r - 2.0, a + 9.0), s.at(r + long, b + 9.0), s.at(r - 22.0, b + 3.5), s.at(INNER + 4.0, b - 4.0)]
}

fn coil(s: &Shape, i: usize) -> [(f32, f32); 6] {
    let (q, h) = (s.angle(i), s.step / 2.0);
    let r = s.outer(q);
    [s.at(INNER + 6.0, q - h + 3.6), s.at(r - 24.0, q - h + 2.2), s.at(r, q - h + 5.4), s.at(r, q + h - 5.4), s.at(r - 24.0, q + h - 2.2), s.at(INNER + 6.0, q + h - 3.6)]
}

/// A stroke's worth of the crescent: at rest it runs into the ones beside it.
fn inked(d: &Pen, i: usize, hot: bool) -> Points {
    let s = d.s;
    let (q, h) = (s.angle(i), s.step / 2.0);
    if hot {
        return brushed(&d.band(|_| INNER + 4.0, |r| s.outer(r) + 9.0, q - h + 0.5, q + h - 0.5));
    }
    let (a, b) = (if i == 0 { q - h - 7.0 } else { q - h + 0.35 }, if i + 1 == s.n { q + h + 3.0 } else { q + h - 0.35 });
    brushed(&d.band(|q| INNER + 1.0 + 1.5 * (q / 17.0).sin(), |q| s.outer(q) + 3.0 + 2.5 * (q / 11.0).sin(), a, b))
}

fn hexagon(s: &Shape, i: usize, r: f32) -> Points {
    let (x, y) = s.at(s.middle(i), s.angle(i));
    (0..6).map(|k| s.at(r, s.angle(i) + k as f32 * 60.0)).map(|(a, b)| (x + a, y + b)).collect()
}

/// What one option is made of.
fn body(d: &Pen, i: usize, hot: bool) {
    let (s, g, t) = (d.s, d.g, d.t());
    let (q, h) = (s.angle(i), s.step / 2.0);
    match s.form {
        MenuForm::Blades => {
            let p = blade(s, i);
            d.cel(&p, hot);
            d.line(&p[1..4], if hot { t.hot_line } else { t.ink }, if hot { 1.0 } else { 0.55 }, 1.3);
            if hot && t.hazard_stripes {
                d.stripes((between(p[2], p[3], 0.06), between(p[2], p[3], 0.94)), 6.0);
            }
        }
        MenuForm::Wings => {
            let p = wing(s, i);
            let rgb = t.slot_colour(i, s.n, if hot { t.accent } else { [t.accent, t.signal, t.tone_c][i % 3] });
            d.cel(&p, hot);
            let tip = [between(p[2], p[3], 0.52), p[3], between(p[4], p[3], 0.42)];
            d.fill(&tip, rgb, 1.0);
            d.stroke(&tip, t.outline, 1.0, 1.0);
            g.line(s.at(INNER + 11.0, q - h * 0.7), s.at(INNER + 11.0, q + h * 0.45), rgb, 0.9, 2.4);
        }
        MenuForm::Ink => {
            d.fill(&inked(d, i, hot), if hot { vermilion(t) } else { t.ink }, 1.0);
            if hot && t.hazard_stripes {
                d.hazard(|k, q| s.at(s.outer(q) + 0.5 + 5.0 * k, q), (q - h + 3.0, q + h - 3.0), 1.9);
            }
        }
        MenuForm::Trails => {
            let (x, y) = s.at(s.middle(i), q);
            let (ring, width) = if hot { (t.ink, 2.2) } else { (t.signal, 1.4) };
            g.circle(x, y, 29.0, if hot { t.hot_lit } else { t.screen }, if hot { 1.0 } else { face_of(t, s.form, 1.0).max(0.86) });
            g.stroke_round(rect(x - 29.0, y - 29.0, 58.0, 58.0), 29.0, ring, 1.0, width);
            if hot && t.hazard_stripes {
                let round = |k: f32, q: f32| {
                    let (a, b) = s.at(23.5 + 4.0 * k, q);
                    (x + a, y + b)
                };
                d.hazard(round, (q - 46.0, q + 46.0), 11.0);
            }
            // A glint, top left as light falls everywhere here.
            let glint: Points = (0..=8).map(|k| (212.0 + k as f32 * 9.0_f32).to_radians()).map(|a| (x + 25.0 * a.cos(), y + 25.0 * a.sin())).collect();
            d.line(&glint, if hot { t.ink } else { t.accent }, 0.8, 1.6);
        }
        MenuForm::Reactor => {
            let p = coil(s, i);
            d.cel(&p, hot);
            let r = s.outer(q);
            if hot && t.hazard_stripes {
                d.stripes((between(p[2], p[3], 0.05), between(p[2], p[3], 0.95)), 6.0);
            } else {
                d.fill(&d.band(|_| r - 7.0, |_| r - 3.5, q - h + 7.0, q + h - 7.0), if hot { t.hot_ink } else { t.accent }, 1.0);
            }
            d.fill(&d.band(|_| INNER + 9.0, |_| INNER + 11.5, q - h + 5.0, q + h - 5.0), if hot { t.hot_ink } else { t.signal }, 1.0);
        }
        MenuForm::Field => {
            let r = s.middle(i) * 0.09 + 24.0;
            let (rim, a, width) = if hot { (t.accent, 1.0, 2.4) } else { (t.signal, 0.55, 1.0) };
            d.stroke(&hexagon(s, i, r + 4.0), rim, a, width);
            d.cel(&hexagon(s, i, r), hot);
            if hot && t.hazard_stripes {
                d.hazard(|k, e| s.at(s.middle(i) + 37.5 + 7.0 * k, e), (q - 12.5, q + 12.5), 2.8);
            } else if hot {
                for k in -2..=2 {
                    let e = q + k as f32 * 4.6;
                    d.fill(&d.band(|_| s.middle(i) + 38.0, |_| s.middle(i) + 45.0, e - 1.3, e + 1.3), t.accent, 1.0);
                }
            }
        }
        MenuForm::Scope => {
            let p = d.band(|_| INNER + 1.0, |r| s.outer(r), q - h + 0.8, q + h - 0.8);
            d.fill(&p, t.panel, if hot { 1.0 } else { face_of(t, s.form, 1.0) });
            d.stroke(&p, t.signal, 0.45, 1.0);
            for k in 0..=8 {
                let (r, long) = (mixed(q - h + 1.6, q + h - 1.6, k as f32 / 8.0), k % 4 == 0);
                g.line(s.at(s.outer(r) - if long { 7.0 } else { 3.5 }, r), s.at(s.outer(r) - 0.5, r), t.signal, if long { 0.9 } else { 0.45 }, 1.0);
            }
            if hot {
                d.fill(&d.band(|_| INNER + 3.0, |r| s.outer(r) - 1.0, q - h + 0.8, q + h - 0.8), t.hot_lit, 0.97);
                if t.hazard_stripes {
                    d.hazard(|k, q| s.at(s.outer(q) - 7.0 + 6.0 * k, q), (q - h + 2.0, q + h - 2.0), 2.0);
                }
                d.fill(&d.band(|r| s.outer(r) + 1.0, |r| s.outer(r) + 5.0, q - h + 0.8, q + h - 0.8), t.signal, 1.0);
            }
        }
        MenuForm::Console => {
            d.fill(&d.band(|_| INNER + 1.0, |r| s.outer(r), q - h + 0.9, q + h - 0.9), if hot { t.hot_lit } else { tone(t, i) }, 1.0);
            if hot {
                d.fill(&d.band(|r| s.outer(r) + 7.0, |r| s.outer(r) + 13.0, q - h + 0.9, q + h - 0.9), t.hot_lit, 1.0);
                if t.hazard_stripes {
                    d.hazard(|k, q| s.at(s.outer(q) - 8.0 + 6.0 * k, q), (q - h + 2.0, q + h - 2.0), 2.0);
                }
            }
        }
    }
}

fn glyph(g: &Gfx, name: &str, (x, y): (f32, f32), size: f32, rgb: u32, a: f32) {
    let Some(format) = g.format("Segoe Fluent Icons", "Segoe MDL2 Assets", 400, false, size, 0.0) else { return };
    g.center(&super::super::icons::glyph(name).to_string(), &format, rect(x - size, y - size, size * 2.0, size * 2.0), rgb, a);
}

/// The room an option's name has.
fn name_room(s: &Shape, i: usize) -> f32 {
    match s.form {
        MenuForm::Trails => 47.0,
        MenuForm::Field => (s.middle(i) * 0.09 + 24.0) * 1.66,
        // Across the plate at its middle.
        _ => (s.middle(i) * s.step.to_radians() - 8.0).clamp(46.0, 84.0),
    }
}

/// The biggest size of `sizes` that `text` fits in, and the text as it fits.
fn sized(g: &Gfx, text: &str, face: impl Fn(f32) -> Type, sizes: &[f32], room: f32) -> (Type, String) {
    for size in sizes {
        let f = face(*size);
        if f.format(g).is_some_and(|format| g.size_of(text, &format).0 <= room) {
            return (f, text.to_string());
        }
    }
    let f = face(sizes[sizes.len() - 1]);
    let cut = fit(g, text, f, room);
    (f, cut)
}

/// One option, at rest or chosen, where it stands at rest.
pub(super) fn option(g: &Gfx, s: &Shape, i: usize, line: &Line, hot: bool, bitmaps: &mut Bitmaps<usize>) {
    let (d, t) = (Pen { g, s }, &g.theme);
    body(&d, i, hot);
    let at = s.face(i);
    let (ink, on) = inks(t, s.form, i, hot);
    let ink = read(ink, on);
    let ink = if line.off { mix(on, ink, 0.55) } else { ink };
    let sign = if line.care && !hot && !line.off && matches!(s.form, MenuForm::Blades | MenuForm::Wings | MenuForm::Reactor | MenuForm::Field) {
        if contrast(CARE[0], on) >= contrast(CARE[1], on) { CARE[0] } else { CARE[1] }
    } else {
        ink
    };
    match &line.icon {
        Some(Icon::Named(name)) => glyph(g, name, at.icon, 20.0, sign, 1.0),
        Some(Icon::Art(art)) => {
            if let Some(b) = bitmaps.of(g, art) {
                fitted_small(g, &b, art.width, art.height, rect(at.icon.0 - 10.0, at.icon.1 - 10.0, 20.0, 20.0), 1.0);
            }
        }
        None => {}
    }
    let sizes: &[f32] = if at.tail { &[11.5, 11.0, 10.5, 10.0] } else { &[12.0, 11.5, 11.0, 10.5, 10.0] };
    let (face, name) = sized(g, &line.label, |z| Type::ui(z).weight(500), sizes, name_room(s, i));
    words(g, &name, face, Rect::new(at.name.0 - 60.0, at.name.1 - 8.0, 120.0, 16.0), ink, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
    if line.count > 0 {
        let rgb = match (s.form, hot) {
            (MenuForm::Ink, false) => t.stamp(),
            (MenuForm::Console, _) | (_, true) => ink,
            _ => t.accent,
        };
        let (x, y) = at.count;
        g.circle(x, y, 7.5, rgb, 1.0);
        words(g, &line.count.min(99).to_string(), Type::ui(if line.count > 9 { 9.0 } else { 10.5 }).weight(700), Rect::new(x - 9.0, y - 7.5, 18.0, 15.0), readable_on(rgb), 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
    }
    if line.main && !hot {
        // What letting go without choosing does.
        let (q, h) = (s.angle(i), s.step / 2.0);
        let rgb = if s.form == MenuForm::Ink { t.stamp() } else { read(t.accent, on) };
        let mark = match s.form {
            MenuForm::Field => d.band(|_| s.middle(i) + 38.0, |_| s.middle(i) + 42.0, q - 9.0, q + 9.0),
            // Its plates have a bar there already.
            MenuForm::Reactor => d.band(|_| s.outer(q) + 4.0, |_| s.outer(q) + 7.5, q - h * 0.5, q + h * 0.5),
            _ => d.band(|r| s.outer(r) - 6.0, |r| s.outer(r) - 3.0, q - h * 0.5, q + h * 0.5),
        };
        d.fill(&mark, rgb, 1.0);
    }
}

/// What a word of the menu is in kanji, where the theme writes them.
pub(super) fn kanji(label: &str) -> Option<&'static str> {
    Some(match label {
        "Open" => "開",
        "Open with" => "選択",
        "Cut" => "切",
        "Copy" => "写",
        "Rename" => "改名",
        "Apps" => "連携",
        "More" => "他",
        "Delete" => "消去",
        "Terminal" => "端末",
        "As admin" => "権限",
        "Paste" => "貼付",
        "New" => "新規",
        "View" => "表示",
        "Sort by" => "整列",
        "Refresh" => "更新",
        "Move here" => "移動",
        "Copy here" => "複写",
        "Shortcut" => "近道",
        "7-Zip" => "圧縮",
        _ => return None,
    })
}

/// What the middle says.
#[derive(Clone, Copy, Debug)]
pub(super) struct Middle<'a> {
    pub name: &'a str,
    /// The option it's about: its kanji.
    pub of: Option<&'a str>,
    /// Something is chosen now.
    pub hot: bool,
    /// Pressing it goes back a step instead of closing.
    pub back: bool,
    /// How long since it began to say this, in the feel's ms.
    pub since: f32,
}

/// How long a name of `n` letters takes to come up, in the feel's ms.
pub(super) fn name_ms(style: Digits, n: usize) -> f32 {
    match style {
        Digits::Plain => 0.0,
        Digits::Nixie => 280.0,
        Digits::Type => 28.0 * (n + 7) as f32,
        Digits::Sort => 18.0 * (n + 1) as f32,
        Digits::Ink => flair::wipe_ms(style),
    }
}

/// The middle: a card with the name of what's chosen, or of what it's all for.
pub(super) fn middle(g: &Gfx, s: &Shape, m: Middle, scan: f32) {
    let t = &g.theme;
    g.circle(0.0, 0.0, MIDDLE, t.screen, face_of(t, s.form, 1.0));
    // A screen: its faint grid.
    for k in -2..=2 {
        let x = k as f32 * 16.0;
        let h = (MIDDLE * MIDDLE - x * x).max(0.0).sqrt() - 1.5;
        g.line((x, -h), (x, h), t.ink, 0.06, 1.0);
        g.line((-h, x), (h, x), t.ink, 0.06, 1.0);
    }
    let ring = |r: f32, rgb: u32, a: f32, w: f32| g.stroke_round(rect(-r, -r, r * 2.0, r * 2.0), r, rgb, a, w);
    ring(MIDDLE, if m.hot { t.signal } else { t.line_strong }, 1.0, 1.5);
    if s.form == MenuForm::Reactor {
        for k in 0..3 {
            let k = k as f32;
            ring(MIDDLE + 4.0 - k * 3.0, t.signal, 1.0 - k * 0.3, 2.4 - k * 0.7);
        }
        let r = MIDDLE - 10.0;
        let cells: Vec<_> = (0..20).map(|k| k as f32 * 18.0).map(|q| [s.at(r - 1.2, q), s.at(r + 1.2, q), s.at(r + 1.2, q + 10.5), s.at(r - 1.2, q + 10.5)]).collect();
        g.fill_quads(&cells, t.signal, 0.5);
    }
    let style = if super::super::motion::calm() { Digits::Plain } else { t.digits };
    // Written in with a brush, from the left.
    let wipe = (m.since / flair::wipe_ms(style)).min(1.0);
    let inked = style == Digits::Ink && wipe < 1.0;
    if inked {
        let x = -MIDDLE + 2.0 * MIDDLE * wipe;
        let h = (MIDDLE * MIDDLE - x * x).max(0.0).sqrt().min(24.0);
        g.line((x, -h), (x, h), t.signal, 1.0, 2.2);
        g.push_clip(rect(-MIDDLE, -MIDDLE, x + MIDDLE, 2.0 * MIDDLE));
    }
    // What it says comes up from the top, behind a bright line.
    let scan = if style == Digits::Ink { 1.0 } else { scan };
    let down = -MIDDLE + 2.0 * MIDDLE * scan;
    if scan < 1.0 {
        let h = (MIDDLE * MIDDLE - down * down).max(0.0).sqrt() - 2.0;
        g.line((-h, down), (h, down), t.signal, 0.9, 1.6);
        g.push_clip(rect(-MIDDLE, -MIDDLE, 2.0 * MIDDLE, down + MIDDLE));
    }
    // Within the reactor's inner ring.
    let wide = if s.form == MenuForm::Reactor { 66.0 } else { 78.0 };
    let sign = m.of.filter(|_| t.kanji).and_then(kanji);
    let lines = in_two(m.name);
    let most = if sign.is_some() { 15.0 } else { 18.0 };
    let sizes = [most, most - 1.0, most - 2.0, most - 3.0, 12.0, 11.0, 10.5];
    let longest = lines.iter().max_by_key(|l| l.chars().count()).cloned().unwrap_or_default();
    let (face, _) = sized(g, &longest, Type::display, &sizes, wide);
    let step = face.size * 1.12;
    if let Some(sign) = sign {
        let size = if sign.chars().count() > 1 { 25.0 } else { 32.0 };
        words(g, sign, Type::kanji(size), Rect::new(-46.0, -29.0, 92.0, 34.0), if m.hot { read(t.signal, t.screen) } else { t.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
    }
    let top = if sign.is_some() { 14.0 } else { -(lines.len() as f32 - 1.0) * step / 2.0 };
    // How much of the name is there: all of it, the letters typed so far, or
    // figures still rolling. Each line keeps its place as the whole name's.
    let (arrived, cursor) = flair::shown(style, m.name, m.since);
    let mut start = 0;
    let there = arrived.chars().count();
    for (k, l) in lines.iter().enumerate() {
        let count = l.chars().count();
        let rolled: String = if style == Digits::Nixie { arrived.chars().skip(start).take(count).collect() } else { l.clone() };
        let here = there.saturating_sub(start).min(count);
        let last = there < start + count + 1 || k + 1 == lines.len();
        start += count + 1;
        let room = wide + 4.0 - if sign.is_some() { k as f32 * 16.0 } else { 0.0 };
        let l = fit(g, &rolled, face, room);
        let line = Rect::new(-46.0, top + k as f32 * step - 11.0, 92.0, 22.0);
        if style == Digits::Nixie && m.since < name_ms(style, 0) {
            // A tube's glow.
            words(g, &l, face, Rect::new(line.x, line.y - 0.8, line.w, line.h), t.accent, 0.5, DWRITE_TEXT_ALIGNMENT_CENTER);
        }
        if here >= count && !cursor {
            words(g, &l, face, line, t.ink, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
            continue;
        }
        let long = |text: &str| face.format(g).map_or(0.0, |f| g.width_of(text, &f));
        let from = -long(&l) / 2.0;
        let to = from + long(&l.chars().take(here).collect::<String>());
        if here > 0 {
            g.push_clip(rect(-MIDDLE, line.y - 4.0, to + 0.5 + MIDDLE, line.h + 8.0));
            words(g, &l, face, line, t.ink, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.pop_clip();
        }
        if cursor && last && (here > 0 || k == 0) {
            g.fill_round(rect(to + 2.0, line.y + 11.0 - face.size * 0.42, face.size * 0.42, face.size * 0.84), 0.0, t.accent, 1.0);
        }
    }
    if lines.len() < 2 || sign.is_none() {
        glyph(g, if m.back { "back" } else { "x" }, (0.0, if sign.is_some() { 34.0 } else { 32.0 }), 10.0, t.soft, 1.0);
    }
    if scan < 1.0 {
        g.pop_clip();
    }
    if inked {
        g.pop_clip();
    }
}

/// A name on one line, or on two if it's long and has a space.
fn in_two(name: &str) -> Vec<String> {
    let half = name.chars().count() as f32 / 2.0;
    let gap = name.char_indices().enumerate().filter(|(_, (_, c))| *c == ' ').min_by(|a, b| (a.0 as f32 - half).abs().total_cmp(&(b.0 as f32 - half).abs())).map(|(_, (i, _))| i);
    match gap {
        Some(i) if name.chars().count() > 9 => vec![name[..i].to_string(), name[i + 1..].to_string()],
        _ => vec![name.to_string()],
    }
}

/// The words of a list's lines, and the room each leaves for its keys.
pub(super) const FACE: Type = Type::ui(14.0);
pub(super) const HINT: Type = Type::ui(12.0);

/// A list's drawer as far `out` as it has come.
pub(super) fn drawn_out(whole: &Bow, out: f32) -> Bow {
    let mut b = *whole;
    b.w = (whole.w + LIP) * out - LIP;
    b
}

/// The drawer a list stands on: `out` as far as it has come, `flash` the light
/// as it slams.
pub(super) fn panel(g: &Gfx, s: &Shape, whole: &Bow, out: f32, flash: f32, (above, below): (bool, bool)) {
    let (d, t) = (Pen { g, s }, &g.theme);
    let b = &drawn_out(whole, out);
    let p = b.outline();
    g.shadow(&p.iter().map(|q| (q.0 + 5.0, q.1 + 7.0)).collect::<Points>(), &p, SHADOW, 0.3);
    // Over the options, on a narrow screen, it hides them.
    d.fill(&p, t.panel, if b.inset > 0.0 { 0.98 } else { face_of(t, s.form, 0.98) });
    d.fill(&p, t.impact, 0.35 * flash);
    d.stroke(&p, t.outline, 1.0, 1.6);
    // Its front: a steel lip along the far edge, bolted on.
    let far = |y: f32, back: f32| (b.curve(y) + b.side * ((b.w + LIP) - back).max(0.0), y);
    let ys: Vec<f32> = (0..=12).map(|k| mixed(b.top(), b.foot(), k as f32 / 12.0)).collect();
    let strip = |from: f32, to: f32| ys.iter().map(|y| far(*y, from)).chain(ys.iter().rev().map(|y| far(*y, to))).collect::<Points>();
    d.fill(&strip(0.0, FRONT), t.bezel_shade, 1.0);
    d.fill(&strip(0.0, FRONT * 0.45), t.bezel_lit, 1.0);
    d.stroke(&strip(0.0, FRONT), t.outline, 1.0, 1.2);
    for y in [b.top() + 7.0, b.foot() - 7.0] {
        let (x, y) = far(y, FRONT / 2.0);
        g.circle(x, y, 2.2, t.outline, 1.0);
        g.circle(x, y, 1.5, t.bolt, 1.0);
        g.circle(x - 0.4, y - 0.4, 0.6, t.ink, 0.6);
    }
    // Its near edge: a stroke, thickest in the middle.
    let half = p.len() / 2;
    let swell = |k: usize| (std::f32::consts::PI * k as f32 / (half - 1) as f32).sin();
    let edge: Points = (0..half).map(|k| (p[k].0 - b.side * 3.4 * swell(k), p[k].1)).chain((0..half).rev().map(|k| (p[k].0 + b.side * 2.2 * swell(k), p[k].1))).collect();
    let rgb = if s.form == MenuForm::Console { t.tone_a } else { t.signal };
    d.fill(&if s.form == MenuForm::Ink { brushed(&edge) } else { edge }, rgb, 1.0);
    let x = b.curve(0.0) + b.side * b.w / 2.0;
    let (above, below) = (above && out >= 1.0, below && out >= 1.0);
    for (on, y, way) in [(above, b.top() - 9.0, -1.0), (below, b.foot() + 9.0, 1.0)] {
        if on {
            d.line(&[(x - 7.0, y - way * 3.0), (x, y + way * 3.0), (x + 7.0, y - way * 3.0)], t.accent, 1.0, 2.4);
        }
    }
}

/// How wide the drawer's front is.
const FRONT: f32 = 8.0;

/// The bar on a list's chosen line, `k` lines down (between two, on its way),
/// with `flash` the light as it lands.
pub(super) fn bar(g: &Gfx, s: &Shape, b: &Bow, k: f32, off: bool, flash: f32) {
    let (d, t) = (Pen { g, s }, &g.theme);
    let lit = if s.form == MenuForm::Ink { vermilion(t) } else { t.hot_lit };
    // As wide as the panel there, and bent as it is.
    let y = b.line_y(k);
    let ys = [y - ROW / 2.0 + 1.5, y, y + ROW / 2.0 - 1.5];
    let edge = |y: f32, along: f32| (b.curve(y) + b.side * along, y);
    let p: Points = ys.iter().map(|&y| edge(y, 5.0)).chain(ys.iter().rev().map(|&y| edge(y, b.w + LIP - FRONT - 3.0))).collect();
    if off {
        return d.stroke(&p, lit, 1.0, 1.0);
    }
    d.fill(&p, lit, 1.0);
    d.fill(&p, t.impact, 0.4 * flash);
    // The notch it hangs in on the near edge.
    let (x0, y0) = edge(y, -3.0);
    d.fill(&[(x0, y0 - 7.0), (x0 + b.side * 8.0, y0), (x0, y0 + 7.0)], t.accent, 1.0);
}

/// One line of a list, cut to fit already, in its box. `onto`: how much of
/// the bar is on it.
#[allow(clippy::too_many_arguments)]
pub(super) fn row(g: &Gfx, s: &Shape, b: &Bow, k: usize, line: &Line, (label, hint): (&str, &str), onto: f32, pictures: bool, bitmaps: &mut Bitmaps<usize>) {
    let (t, r, a) = (&g.theme, b.line(k), 1.0);
    if line.is_separator() {
        let y = (r.y + r.h / 2.0).round();
        g.line((r.x + 8.0, y), (r.right() - 8.0, y), t.line_strong, a, 1.0);
        return;
    }
    let lit = if s.form == MenuForm::Ink { vermilion(t) } else { t.hot_lit };
    let hot = onto > 0.5 && !line.off;
    let ink = match (hot, line.off) {
        (_, true) => mix(t.panel, t.ink, 0.5),
        (true, _) => read(if s.form == MenuForm::Ink { PAPER } else { t.hot_ink }, lit),
        _ => t.ink,
    };
    let soft = if hot { ink } else { mix(t.panel, t.ink, match (line.off, clear(t, s.form)) {
            (true, false) => 0.45,
            (true, true) => 0.6,
            (false, false) => 0.72,
            (false, true) => 0.85,
        }) };
    let (cx, cy) = (r.x + 19.0, r.y + r.h / 2.0);
    match (line.mark, &line.icon) {
        (Mark::Tick, _) => glyph(g, "check", (cx, cy), 15.0, ink, a),
        (Mark::Dot, _) => g.circle(cx, cy, 3.0, ink, a),
        (Mark::None, Some(Icon::Named(name))) => glyph(g, name, (cx, cy), 16.0, soft, a),
        (Mark::None, Some(Icon::Art(art))) => {
            if let Some(b) = bitmaps.of(g, art) {
                fitted_small(g, &b, art.width, art.height, rect(cx - 8.0, cy - 8.0, 16.0, 16.0), a * if line.off { 0.5 } else { 1.0 } * bitmaps.fade_of(g, art));
            }
        }
        (Mark::None, None) => {}
    }
    let left = text_left(pictures);
    let text = Rect::new(r.x + left, r.y, (r.w - left - text_right(line)).max(0.0), r.h);
    words(g, label, FACE, text, ink, a, DWRITE_TEXT_ALIGNMENT_LEADING);
    if !hint.is_empty() {
        words(g, hint, HINT, text, soft, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
    }
    if line.sub.is_some() {
        glyph(g, "next_tab", (r.right() - 20.0, cy), 11.0, soft, a);
    }
}

/// Where a line's words start, and what's left free after them.
pub(super) fn text_left(pictures: bool) -> f32 {
    if pictures { 36.0 } else { 14.0 }
}

pub(super) fn text_right(line: &Line) -> f32 {
    if line.sub.is_some() { 32.0 } else { 16.0 }
}

/// What's behind an option is still being read.
pub(super) fn waiting(g: &Gfx, b: &Bow, a: f32) {
    let r = b.line(0);
    for k in -1..=1 {
        g.circle(r.x + r.w / 2.0 + k as f32 * 10.0, r.y + ROW / 2.0, 2.0, g.theme.soft, a);
    }
}

/// The sector swept so far, for [`Gfx::push_shape`]; none once it's all there.
pub(super) fn swept(s: &Shape, share: f32) -> Option<Points> {
    let (from, to) = (s.from + SWEEP.0, s.to + SWEEP.1);
    let q = mixed(from, to, share);
    if share >= 1.0 {
        return None;
    }
    let to = q.min(from + 359.0);
    let n = ((to - from) / 6.0).ceil().max(1.0) as usize;
    Some(std::iter::once((0.0, 0.0)).chain((0..=n).map(|k| s.at(260.0, mixed(from, to, k as f32 / n as f32)))).collect())
}
