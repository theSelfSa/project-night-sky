//! The parts every overlay is built from: plates, panels, labels, hazard stripes,
//! shutters and film grain, all drawn from the theme. A new tool uses these and
//! the theme's tokens, so it looks right in every theme from the day it's made:
//!
//! ```ignore
//! let d = Draw::hud(g);                        // or Draw::scaled(g, k), centred on the screen
//! panel(&d, x, y, 148.0, 60.0, "PILOT", "操作", a);
//! d.label("Ready", &g.fonts.unit.small, rect(x, y, 148.0, 20.0), d.p.ink, a);
//! ```
//!
//! Colours never appear in drawing code (a test checks): they are tokens. Anything
//! new that needs its own gets a token in nightsky-theme, following an existing one.

use std::time::{Duration, Instant};

use nightsky_theme::{Form, Material, Theme};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_INTERPOLATION_MODE_LINEAR, ID2D1Bitmap1};
use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_ALIGNMENT_TRAILING, IDWriteTextFormat};
use windows_numerics::Matrix3x2;

use super::gfx::{Gfx, place, rect, then};

/// Hard shadows are black in every theme.
pub(super) const BLACK: u32 = 0x000000;
/// Light comes from the top left.
const LIGHT: f32 = -135.0;

/// Tells one theme from another by everything in it: a change to any value in
/// the Studio is a change here.
pub(super) fn fingerprint(theme: &Theme) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ 2;
    for (name, value) in theme.values() {
        for b in name.bytes().chain(value.bytes()) {
            hash = (hash ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

/// `value` kept between two bounds worked out at run time. Unlike `clamp` it
/// can't panic when they cross (a narrow screen, a wide panel): `lo` wins.
pub(super) fn within(value: f32, lo: f32, hi: f32) -> f32 {
    value.min(hi).max(lo)
}

pub(super) fn clamp01(t: f32) -> f32 {
    t.clamp(0.0, 1.0)
}

/// The curves the mass classes don't cover, written once, in the mass table's
/// module.
pub(super) use super::mass::{ease_in, ease_in_out, ease_out};

/// Time held in steps of 1/12 s ("on twos"), in a theme whose parts move that way.
pub(super) fn twos(ms: f32) -> f32 {
    super::motion::feel().stepped(ms)
}

pub(super) fn wrap(d: f32) -> f32 {
    (d + 540.0).rem_euclid(360.0) - 180.0
}

pub(super) fn at(r: f32, degrees: f32) -> (f32, f32) {
    let (s, c) = degrees.to_radians().sin_cos();
    (c * r, s * r)
}

/// `text` on two lines when it is longer than `limit`, split at the space
/// nearest the middle (a single long word stays whole).
pub(super) fn two_lines(text: &str, limit: usize) -> Vec<String> {
    let n = text.chars().count();
    if n <= limit {
        return vec![text.to_string()];
    }
    let middle = n / 2;
    let split = text.char_indices().filter(|(_, c)| *c == ' ').map(|(i, _)| i).min_by_key(|i| text[..*i].chars().count().abs_diff(middle));
    match split {
        Some(i) => vec![text[..i].trim().to_string(), text[i..].trim().to_string()],
        None => vec![text.to_string()],
    }
}

/// A plate's outline: a trapezoid with its outer corners cut.
pub(super) fn plate_points(degrees: f32, r0: f32, r1: f32, half: f32, cut: f32) -> Vec<(f32, f32)> {
    let ca = (cut / r1).to_degrees();
    vec![at(r0, degrees - half + 1.0), at(r1 - cut, degrees - half), at(r1, degrees - half + ca), at(r1, degrees + half - ca), at(r1 - cut, degrees + half), at(r0, degrees + half - 1.0)]
}

/// The part of a convex outline facing the light: cel shading's lit tone.
pub(super) fn lit_part(points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let n = points.len() as f32;
    let (cx, cy) = points.iter().fold((0.0, 0.0), |(x, y), p| (x + p.0 / n, y + p.1 / n));
    let (lx, ly) = at(1.0, LIGHT);
    let side = |p: (f32, f32)| (p.0 - cx) * lx + (p.1 - cy) * ly;
    let mut out = Vec::new();
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        let (sa, sb) = (side(a), side(b));
        if sa >= 0.0 {
            out.push(a);
        }
        if (sa >= 0.0) != (sb >= 0.0) {
            let t = sa / (sa - sb);
            out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
        }
    }
    out
}

/// An arc of a circle round `centre`, in straight pieces of at most `piece` degrees.
#[allow(clippy::too_many_arguments)]
pub(super) fn arc(g: &Gfx, (cx, cy): (f32, f32), r: f32, (from, to): (f32, f32), piece: f32, rgb: u32, a: f32, width: f32) {
    let steps = ((to - from).abs() / piece).ceil().max(1.0) as usize;
    for k in 0..steps {
        let (p, q) = (from + (to - from) * k as f32 / steps as f32, from + (to - from) * (k + 1) as f32 / steps as f32);
        let (px, py) = at(r, p);
        let (qx, qy) = at(r, q);
        g.line((cx + px, cy + py), (cx + qx, cy + qy), rgb, a, width);
    }
}

/// A rectangle with two corners cut on its long diagonal, by at most `most` and
/// never more than `share` of its height.
pub(super) fn cut_corners(r: D2D_RECT_F, most: f32, share: f32) -> Vec<(f32, f32)> {
    let c = most.min((r.bottom - r.top) * share);
    vec![(r.left, r.top), (r.right - c, r.top), (r.right, r.top + c), (r.right, r.bottom), (r.left + c, r.bottom), (r.left, r.bottom - c)]
}

/// Something waiting on a second click, until its deadline. Each kind of second
/// click (a confirm from the engine, a panel's power button, a warning on a
/// switch) counts down the same way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Armed {
    from: Instant,
    until: Instant,
}

impl Armed {
    pub(super) fn new(from: Instant, until: Instant) -> Self {
        Self { from, until }
    }

    pub(super) fn lasting(from: Instant, length: Duration) -> Self {
        Self::new(from, from + length)
    }

    pub(super) fn over(&self, now: Instant) -> bool {
        now >= self.until
    }

    /// What's left of the wait, 1 falling to 0.
    pub(super) fn left(&self, now: Instant) -> f32 {
        let whole = self.until.saturating_duration_since(self.from).as_secs_f32();
        if whole <= 0.0 { 0.0 } else { clamp01(self.until.saturating_duration_since(now).as_secs_f32() / whole) }
    }

    /// The time left as a line of blocks.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bar(&self, g: &Gfx, x: f32, y: f32, w: f32, h: f32, now: Instant, a: f32) {
        super::form::meter(g, g.theme.island_form, x, y, w, h, self.left(now), 0.0, g.theme.signal, a);
    }
}

/// Brackets on the corners of `r`, `out` outside it and `reach` long: what's
/// being pointed at, on the wheel, the switcher and the panels alike.
pub(super) fn brackets(g: &Gfx, r: D2D_RECT_F, out: f32, reach: f32, rgb: u32, a: f32, width: f32) {
    let (left, top, right, bottom) = (r.left - out, r.top - out, r.right + out, r.bottom + out);
    for (x, y, sx, sy) in [(left, top, 1.0, 1.0), (right, top, -1.0, 1.0), (left, bottom, 1.0, -1.0), (right, bottom, -1.0, -1.0)] {
        g.line((x, y), (x + reach * sx, y), rgb, a, width);
        g.line((x, y), (x, y + reach * sy), rgb, a, width);
    }
}

/// The LOCK ON tab's size, the same everywhere so the words always fit.
const LOCK_TAB: (f32, f32) = (70.0, 16.0);

/// The LOCK ON tab, ending at (`right`, `bottom`), in `fill` with `ink` words.
/// Gives back where it is.
pub(super) fn lock_tab(g: &Gfx, right: f32, bottom: f32, fill: u32, ink: u32, a: f32) -> D2D_RECT_F {
    let tab = rect(right - LOCK_TAB.0, bottom - LOCK_TAB.1, LOCK_TAB.0, LOCK_TAB.1);
    g.fill_round(tab, 0.0, fill, a);
    g.center("LOCK ON", &g.fonts.tag, tab, ink, a);
    tab
}

/// The small lamp that sits by a LOCK ON tab.
pub(super) fn tab_lamp(g: &Gfx, tab: D2D_RECT_F, a: f32) {
    g.fill_round(rect(tab.left - 11.0, tab.top + 4.0, 8.0, 8.0), 0.0, g.theme.signal, a);
}

/// Where the dial's highlight is: brackets round `r`, or locked on, the cool
/// tone with its tab, so a turn that changes something can't be mistaken for one
/// that doesn't.
pub(super) fn dial_mark(g: &Gfx, r: D2D_RECT_F, locked: bool, a: f32) {
    let tk = &*g.theme;
    let rgb = if locked { tk.cool } else { tk.accent };
    brackets(g, r, 2.0, 8.0, rgb, a, 2.0);
    if locked {
        lock_tab(g, r.right + 2.0, r.top - 3.0, tk.cool, tk.on_cool, a);
    }
}

/// What a line stands in for, where there's nothing to show yet or at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Line {
    /// It's on its way.
    Waiting,
    /// There's none, and that's all there is to it.
    Empty,
    /// It didn't work.
    Failed,
}

/// One line in place of what isn't there, the same on every surface, so that a
/// blank is never left to mean any of these.
pub(super) fn status_line(g: &Gfx, line: Line, text: &str, r: D2D_RECT_F, a: f32) {
    let tk = &*g.theme;
    let (icon, rgb, ink) = match line {
        Line::Waiting => (Some("refresh"), tk.soft, tk.soft),
        Line::Empty => (None, tk.dim, tk.soft),
        Line::Failed => (Some("warning"), tk.signal, tk.ink),
    };
    let at = if let Some(icon) = icon {
        g.icon(icon, r.left + 9.0, (r.top + r.bottom) / 2.0, 13.0, rgb, a);
        24.0
    } else {
        0.0
    };
    g.left(text, &g.fonts.small, rect(r.left + at, r.top, r.right - r.left - at, r.bottom - r.top), ink, a);
}

/// One side of a pair of hazard colours: the colour and its alpha.
pub(super) type Stripe = (u32, f32);

/// Four-sided blocks that take turns between two colours.
pub(super) fn by_turns(g: &Gfx, blocks: impl IntoIterator<Item = [(f32, f32); 4]>, one: Stripe, other: Stripe) {
    let mut quads = [Vec::new(), Vec::new()];
    for (k, block) in blocks.into_iter().enumerate() {
        quads[k % 2].push(block);
    }
    g.fill_quads(&quads[0], one.0, one.1);
    g.fill_quads(&quads[1], other.0, other.1);
}

/// Slanted stripes along a band `w` long and `h` deep from (x, y), `step` wide.
/// The band runs on to whole stripes, so it may end a little past `w`.
pub(super) fn slanted(x: f32, y: f32, w: f32, h: f32, step: f32) -> Vec<[(f32, f32); 4]> {
    let (mut blocks, mut at) = (Vec::new(), 0.0);
    while at < w {
        blocks.push([(x + at + h, y), (x + at + h + step, y), (x + at + step, y + h), (x + at, y + h)]);
        at += step;
    }
    blocks
}

/// Whether words in this colour stand on a hard black shadow. Only light ones do:
/// under dark ones on light armour it's a smear.
pub(super) fn shadowed(rgb: u32) -> bool {
    (rgb >> 16) & 255 > 96 || (rgb >> 8) & 255 > 96
}

/// Drawing in design units: `base` maps them onto the screen.
pub(super) struct Draw<'a> {
    pub g: &'a Gfx,
    pub p: &'a Theme,
    pub base: Matrix3x2,
}

impl Draw<'_> {
    pub(super) fn reset(&self) {
        self.g.transform(self.base);
    }
    pub(super) fn set(&self, local: Matrix3x2) {
        self.g.transform(then(local, self.base));
    }
    pub(super) fn disc(&self, x: f32, y: f32, r: f32, rgb: u32, a: f32) {
        self.g.fill_round(rect(x - r, y - r, 2.0 * r, 2.0 * r), r, rgb, a);
    }
    pub(super) fn ring(&self, x: f32, y: f32, r: f32, rgb: u32, a: f32, width: f32) {
        self.g.stroke_round(rect(x - r, y - r, 2.0 * r, 2.0 * r), r, rgb, a, width);
    }
    /// An arc of a circle round the middle, `a0` to `a1` degrees.
    pub(super) fn arc(&self, r: f32, a0: f32, a1: f32, rgb: u32, a: f32, width: f32) {
        arc(self.g, (0.0, 0.0), r, (a0, a1), 4.0, rgb, a, width);
    }
    /// Text that stays readable over whatever is behind: a hard black shadow.
    pub(super) fn label(&self, text: &str, font: &IDWriteTextFormat, area: D2D_RECT_F, rgb: u32, a: f32) {
        if shadowed(rgb) {
            let shifted = rect(area.left + 1.0, area.top + 1.2, area.right - area.left, area.bottom - area.top);
            self.g.center(text, font, shifted, BLACK, 0.9 * a);
        }
        self.g.center(text, font, area, rgb, a);
    }
}

/// One armour plate: a hard shadow, two tones, panel lines, rivets, a black
/// outline and an edge catching the light. See-through unless chosen.
#[allow(clippy::too_many_arguments)]
pub(super) fn plate(d: &Draw, (slot, slots): (usize, usize), deg: f32, half: f32, (inner, outer): (f32, f32), ext: f32, chosen: bool, impact: f32, pa: f32) {
    let g = d.g;
    if d.p.island_form == Form::Elbow {
        console_block(d, (slot, slots), deg, half, (inner, outer), chosen, pa);
        return;
    }
    let pts = plate_points(deg, inner, outer, half, 12.0);
    let shadow: Vec<(f32, f32)> = pts.iter().map(|p| (p.0 + 6.0 + ext * 4.0, p.1 + 8.0 + ext * 5.0)).collect();
    if let Some(s) = g.polygon(&shadow) {
        g.fill(&s, BLACK, 0.3 * pa);
    }
    let Some(shape) = g.polygon(&pts) else { return };
    g.fill(&shape, if chosen { d.p.hot_shade } else { d.p.plate_shade }, if chosen { d.p.hot_opacity } else { d.p.plate_opacity } * pa);
    if let Some(lit) = g.polygon(&lit_part(&pts)) {
        g.fill(&lit, if chosen { d.p.hot_lit } else { d.p.plate_lit }, d.p.plate_lit_mix * pa);
    }
    // A press's flash over it, as light (`impact`: how much is left).
    if impact > 0.0 {
        g.fill(&shape, d.p.impact, impact * pa);
    }
    if let Some(inner) = g.polygon(&plate_points(deg, inner + 9.0, outer - 9.0, half - 3.5, 7.0)) {
        g.stroke(&inner, if chosen { d.p.hot_line } else { d.p.plate_ink }, if chosen { 0.35 } else { 0.14 } * pa, 1.0);
    }
    for s in [-1.0, 1.0] {
        let (rx, ry) = at(outer - 6.0, deg + s * (half - 4.0));
        d.disc(rx, ry, 1.6, d.p.plate_ink, 0.45 * pa);
    }
    g.stroke(&shape, d.p.outline, pa, d.p.outline_width);
    let edge = if chosen { d.p.hot_line } else { d.p.plate_ink };
    g.line(pts[0], pts[1], edge, if chosen { 0.7 } else { 0.35 } * pa, 1.0);
    g.line(pts[1], pts[2], edge, if chosen { 0.7 } else { 0.35 } * pa, 1.0);
    if chosen && d.p.hazard_stripes {
        hazard(d, outer - 7.0, outer - 1.0, deg - half + 3.0, deg + half - 3.0, 0.9 * pa);
    }
    if d.p.island_form == Form::Vee {
        // The armour's marking across the plate's inner edge.
        let band = [at(inner + 3.0, deg - half + 3.0), at(inner + 8.0, deg - half + 3.0), at(inner + 8.0, deg + half - 3.0), at(inner + 3.0, deg + half - 3.0)];
        g.fill_quads(&[band], d.p.slot_colour(slot, slots, if chosen { d.p.tone_a } else { d.p.tone_c }), 0.9 * pa);
    }
}

/// An arc of the ring between two radii, as a flat outline.
pub(super) fn wedge(r0: f32, r1: f32, a0: f32, a1: f32) -> Vec<(f32, f32)> {
    let steps = ((a1 - a0).abs() / 3.0).ceil().max(1.0) as usize;
    let along = |r: f32, k: usize| at(r, a0 + (a1 - a0) * k as f32 / steps as f32);
    (0..=steps).map(|k| along(r1, k)).chain((0..=steps).rev().map(|k| along(r0, k))).collect()
}

/// One console block: a flat wedge of colour with no outline, its tone set by
/// where it sits, so the ring reads as a panel of labelled controls.
fn console_block(d: &Draw, (slot, slots): (usize, usize), deg: f32, half: f32, (inner, outer): (f32, f32), chosen: bool, pa: f32) {
    let tone = match (deg.rem_euclid(360.0) / 45.0).round() as i32 % 3 {
        0 => d.p.plate_shade,
        1 => d.p.tone_b,
        _ => d.p.tone_c,
    };
    if let Some(shape) = d.g.polygon(&wedge(inner, outer, deg - half, deg + half)) {
        d.g.fill(&shape, if chosen { d.p.hot_lit } else { d.p.slot_colour(slot, slots, tone) }, pa);
    }
}

/// A faint grid inside a circle of radius `r`.
pub(super) fn grid(d: &Draw, r: f32, a: f32) {
    let mut x = -r + 4.0;
    while x < r {
        let h = (r * r - x * x).max(0.0).sqrt();
        d.g.line((x, -h), (x, h), d.p.ink, 0.05 * a, 1.0);
        d.g.line((-h, x), (h, x), d.p.ink, 0.05 * a, 1.0);
        x += 16.0;
    }
}

/// An icon (Windows' icon font) centred on (x, y), with a hard shadow.
pub(super) fn icon(d: &Draw, name: &str, x: f32, y: f32, rgb: u32, a: f32) {
    let glyph = super::icons::glyph(name).to_string();
    d.label(&glyph, &d.g.fonts.unit.icon, rect(x - 24.0, y - 24.0, 48.0, 48.0), rgb, a);
}

/// Hazard stripes along a ring, from `r0` to `r1`, between two angles:
/// slanted blocks of amber and black, no clipping needed.
pub(super) fn hazard(d: &Draw, r0: f32, r1: f32, a0: f32, a1: f32, a: f32) {
    let g = d.g;
    let r = (r0 + r1) / 2.0;
    let step = (7.0 / r).to_degrees();
    let skew = (r1 - r0) / r * 57.3 * 0.8;
    let mut at_deg = a0;
    let mut k = 0;
    while at_deg < a1 {
        let next = (at_deg + step).min(a1);
        let quad = [at(r0, at_deg), at(r1, (at_deg + skew).min(a1)), at(r1, (next + skew).min(a1)), at(r0, next)];
        if let Some(q) = g.polygon(&quad) {
            g.fill(&q, if k % 2 == 0 { d.p.accent } else { d.p.hazard }, a);
        }
        at_deg = next;
        k += 1;
    }
}

/// A quiet panel in the island's glass: a hairline rim, an angular mark in one
/// corner, and a small title with one red tick. `glass` is its surface; a blurred
/// one needs a pane placed behind it.
#[allow(clippy::too_many_arguments)]
pub(super) fn panel(d: &Draw, x: f32, y: f32, w: f32, h: f32, title: &str, kana: &str, glass: Surface, a: f32) {
    let g = d.g;
    g.fill_round(rect(x, y, w, h), 0.0, glass.tint, glass.alpha * a);
    if d.p.island_form == Form::Elbow {
        // A console's readout: a title block with a rounded end.
        let bar = rect(x, y, w, 15.0);
        if let Some(block) = g.polygon(&super::form::rounded_left(bar, 7.5, 0.5)) {
            g.fill(&block, d.p.tone_b, a);
        }
        g.left(title, &g.fonts.unit.stencil, rect(x + 11.0, y + 1.0, w - 16.0, 14.0), d.p.plate_ink, a);
        return;
    }
    g.stroke_round(rect(x, y, w, h), 0.0, d.p.panel_edge, 0.16 * a, 1.0);
    let m = 9.0;
    g.line((x + w - m, y), (x + w, y + m), d.p.panel_edge, 0.5 * a, 1.0);
    g.fill_round(rect(x + 7.0, y + 5.0, 2.0, 6.0), 0.0, d.p.signal, a);
    g.left(title, &g.fonts.unit.stencil, rect(x + 13.0, y + 1.0, w - 60.0, 14.0), d.p.soft, a);
    g.text(kana, &g.fonts.unit.stencil, rect(x, y + 1.0, w - 14.0, 14.0), d.p.dim, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
}

/// An iris: eight blades that close to a point and open to the rim.
pub(super) fn blades(d: &Draw, open: f32, a: f32, radius: f32) {
    if open > 0.995 {
        return;
    }
    let g = d.g;
    let (n, ap, rot) = (8, radius * open, -55.0 * (1.0 - open));
    for i in 0..n {
        let t0 = i as f32 * 45.0;
        let mut pts: Vec<(f32, f32)> = (0..=6).map(|k| at(radius + 2.0, t0 + 45.0 * 1.7 * k as f32 / 6.0)).collect();
        pts.push(at(ap, t0 + 45.0 + rot));
        pts.push(at(ap, t0 + rot));
        if let Some(b) = g.polygon(&pts) {
            g.fill(&b, if i % 2 == 1 { d.p.blade_shade } else { d.p.blade_lit }, a);
            g.stroke(&b, d.p.outline, a, 1.6);
        }
        let (e0, e1) = (pts[pts.len() - 1], pts[0]);
        g.line(e0, e1, d.p.ink, 0.22 * a, 1.0);
    }
}

/// A picture in `cell`: wide and tall ones fill it, cropped; square ones
/// (app icons) sit inside it whole.
pub(super) fn fitted(g: &Gfx, bitmap: &ID2D1Bitmap1, w: u32, h: u32, cell: D2D_RECT_F, a: f32) {
    let (cw, ch) = (cell.right - cell.left, cell.bottom - cell.top);
    let (pw, ph) = (w as f32, h as f32);
    let aspect = pw / ph;
    let (dest, source) = if (0.8..=1.25).contains(&aspect) {
        let scale = (cw / pw).min(ch / ph);
        let (dw, dh) = (pw * scale, ph * scale);
        (rect(cell.left + (cw - dw) / 2.0, cell.top + (ch - dh) / 2.0, dw, dh), rect(0.0, 0.0, pw, ph))
    } else {
        let scale = (cw / pw).max(ch / ph);
        let (sw, sh) = (cw / scale, ch / scale);
        // Tall covers keep their upper part, where the art and the name are.
        (cell, rect((pw - sw) / 2.0, (ph - sh) * 0.25, sw, sh))
    };
    // SAFETY: drawing between begin and end.
    unsafe { g.dc.DrawBitmap(bitmap, Some(&dest), a, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, Some(&source), None) };
}

/// The same for a picture already made about the size it's drawn at: plain
/// bilinear is all that needs, which a dock's worth of icons can afford each frame.
pub(super) fn fitted_small(g: &Gfx, bitmap: &ID2D1Bitmap1, w: u32, h: u32, cell: D2D_RECT_F, a: f32) {
    let (cw, ch) = (cell.right - cell.left, cell.bottom - cell.top);
    let scale = (cw / w as f32).min(ch / h as f32);
    let (dw, dh) = (w as f32 * scale, h as f32 * scale);
    let dest = rect(cell.left + (cw - dw) / 2.0, cell.top + (ch - dh) / 2.0, dw, dh);
    // SAFETY: drawing between begin and end.
    unsafe { g.dc.DrawBitmap(bitmap, Some(&dest), a, D2D1_INTERPOLATION_MODE_LINEAR, None, None) };
}

/// A small picture filling `cell`, its middle cut to the cell's shape.
pub(super) fn filled(g: &Gfx, bitmap: &ID2D1Bitmap1, w: u32, h: u32, cell: D2D_RECT_F, a: f32) {
    let (cw, ch) = (cell.right - cell.left, cell.bottom - cell.top);
    if w == 0 || h == 0 || cw <= 0.0 || ch <= 0.0 {
        return;
    }
    let (sw, sh) = (w as f32, h as f32);
    let (uw, uh) = if sw / sh > cw / ch { (sh * cw / ch, sh) } else { (sw, sw * ch / cw) };
    let source = rect((sw - uw) / 2.0, (sh - uh) / 2.0, uw, uh);
    // SAFETY: drawing between begin and end.
    unsafe { g.dc.DrawBitmap(bitmap, Some(&cell), a, D2D1_INTERPOLATION_MODE_LINEAR, Some(&source), None) };
}

/// Film grain inside a disc (so turning it keeps it round), made once.
pub(super) fn grain(g: &Gfx) -> Option<ID2D1Bitmap1> {
    let n = 256usize;
    let mut px = vec![0u8; n * n * 4];
    let mut s: u64 = 0x2545F4914F6CDD1D;
    for y in 0..n {
        for x in 0..n {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let (dx, dy) = (x as f32 - 127.5, y as f32 - 127.5);
            if dx * dx + dy * dy > 127.0 * 127.0 || s & 1 == 0 {
                continue;
            }
            let alpha = 30u32;
            let v = ((s >> 8) & 0xFF) as u32 * alpha / 255;
            let i = (y * n + x) * 4;
            px[i..i + 4].copy_from_slice(&[v as u8, v as u8, v as u8, alpha as u8]);
        }
    }
    g.bitmap(&px, n as u32, n as u32)
}

impl<'a> Draw<'a> {
    /// Drawing at the island's own scale, with (0, 0) in the middle of the screen.
    pub(super) fn hud(g: &'a Gfx) -> Self {
        let (vw, vh) = size(g);
        Self { g, p: &g.theme, base: place(1.0, 1.0, 0.0, vw / 2.0, vh / 2.0) }
    }

    /// Drawing in units of `k` DIPs, centred on the screen and moved by (dx, dy).
    pub(super) fn scaled(g: &'a Gfx, k: f32, dx: f32, dy: f32) -> Self {
        let (vw, vh) = size(g);
        Self { g, p: &g.theme, base: place(k, k, 0.0, vw / 2.0 + dx, vh / 2.0 + dy) }
    }
}

/// A surface as it can be drawn on this PC: blurred or not, and its tint.
#[derive(Clone, Copy)]
pub(super) struct Surface {
    pub blurred: bool,
    pub tint: u32,
    pub alpha: f32,
}

/// What `material` means here: glass is a lighter tint than frost, and with
/// Windows' transparency effects off, anything blurred becomes solid.
pub(super) fn surface(g: &Gfx, material: Material, tint: u32, strength: f32) -> Surface {
    match material {
        Material::Glass if g.glassy() => Surface { blurred: true, tint, alpha: strength * nightsky_theme::GLASS },
        Material::Frost if g.glassy() => Surface { blurred: true, tint, alpha: strength },
        Material::Amoled => Surface { blurred: false, tint: BLACK, alpha: 0.97 },
        _ => Surface { blurred: false, tint, alpha: 0.97 },
    }
}

/// The window's size in DIPs.
pub(super) fn size(g: &Gfx) -> (f32, f32) {
    (g.width as f32 / g.scale, g.height as f32 / g.scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_change_to_a_theme_changes_its_fingerprint() {
        let theme = nightsky_theme::by_id("ghost");
        assert_eq!(fingerprint(&theme), fingerprint(&theme.clone()));
        let mut edited = theme.clone();
        edited.outline_width += 0.5;
        assert_ne!(fingerprint(&theme), fingerprint(&edited));
        let mut edited = theme.clone();
        edited.plate_shade ^= 1;
        assert_ne!(fingerprint(&theme), fingerprint(&edited));
    }

    #[test]
    fn only_light_words_stand_on_a_black_shadow() {
        assert!(shadowed(nightsky_theme::by_id("graphite").ink));
        let light = nightsky_theme::resolve("washi", &[], nightsky_theme::Mode::Light).0;
        assert!(!shadowed(light.ink), "it would smear");
    }

    #[test]
    fn a_wait_counts_down_to_its_deadline_and_ends_there() {
        let now = Instant::now();
        let armed = Armed::lasting(now, Duration::from_secs(4));
        assert_eq!(armed.left(now), 1.0);
        assert!((armed.left(now + Duration::from_secs(1)) - 0.75).abs() < 0.01);
        assert!(!armed.over(now + Duration::from_millis(3999)));
        assert!(armed.over(now + Duration::from_secs(4)));
        assert_eq!(armed.left(now + Duration::from_secs(9)), 0.0);
        // A deadline already past waits for nothing.
        assert_eq!(Armed::new(now, now).left(now), 0.0);
    }

    #[test]
    fn crossed_bounds_settle_on_the_lower_one() {
        assert_eq!(within(5.0, 0.0, 10.0), 5.0);
        assert_eq!(within(50.0, 0.0, 10.0), 10.0);
        assert_eq!(within(-5.0, 0.0, 10.0), 0.0);
        assert_eq!(within(5.0, 6.0, -18.0), 6.0);
        assert_eq!(within(f32::NAN, 6.0, 10.0), 10.0);
    }

    #[test]
    fn the_lit_part_of_a_plate_faces_the_light() {
        let square = [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)];
        let lit = lit_part(&square);
        // The top-left half of a square: a triangle with the top-left corner.
        assert!(lit.contains(&(-10.0, -10.0)));
        assert!(!lit.contains(&(10.0, 10.0)));
    }

    #[test]
    fn long_names_split_at_the_space_nearest_the_middle() {
        assert_eq!(two_lines("Apps", 12), ["Apps"]);
        assert_eq!(two_lines("Assassin's Creed IV Black Flag", 12), ["Assassin's Creed", "IV Black Flag"]);
        assert_eq!(two_lines("Supercalifragilistic", 12), ["Supercalifragilistic"]);
    }

    /// Drawing code asks the theme for colours, so nothing can miss a theme.
    #[test]
    fn no_colours_are_written_in_drawing_code() {
        for (file, text) in [("scene.rs", include_str!("scene.rs")), ("scene/bubble.rs", include_str!("scene/bubble.rs")), ("scene/content.rs", include_str!("scene/content.rs")), ("scene/dashboard.rs", include_str!("scene/dashboard.rs")), ("scene/pictures.rs", include_str!("scene/pictures.rs")), ("scene/states.rs", include_str!("scene/states.rs")), ("scene/typing.rs", include_str!("scene/typing.rs")), ("unit.rs", include_str!("unit.rs")), ("kit.rs", include_str!("kit.rs")), ("gfx.rs", include_str!("gfx.rs")), ("form.rs", include_str!("form.rs")), ("switcher.rs", include_str!("switcher.rs")), ("dock.rs", include_str!("dock.rs")), ("panel.rs", include_str!("panel.rs")), ("stack.rs", include_str!("stack.rs")), ("fx.rs", include_str!("fx.rs"))] {
            for (n, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or_default();
                let allowed = code.contains("const BLACK") || code.contains("color(0xFFFFFF, 1.0)") || code.contains("0x2545F4914F6CDD1D") || code.contains("0xFF;");
                let hex = code.match_indices("0x").any(|(i, _)| code[i + 2..].chars().take(6).filter(char::is_ascii_hexdigit).count() == 6);
                assert!(allowed || !hex, "{file}:{}: {line}", n + 1);
            }
        }
    }
}
