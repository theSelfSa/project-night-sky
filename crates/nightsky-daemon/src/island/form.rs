//! The island's body, in the wheel's armour. A theme picks its form: the Clamp
//! is a plate bolted to the top of the screen, the Shutter a visor floating under
//! it, the Elbow a starship console of flat colour
//! blocks, and the Vee mobile armour with a chin and a sensor. Everything else the island draws sits in the
//! body's well, so a state never needs to know which form it is in.

use nightsky_theme::{Form, Theme};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::gfx::{Gfx, rect};
use super::kit::{BLACK, Surface, by_turns, lit_part, surface};

/// Space the body's frame takes round the content, in DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Chrome {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

pub(super) fn chrome(form: Form) -> Chrome {
    match form {
        Form::Clamp => Chrome { left: 12.0, right: 12.0, top: 0.0, bottom: 5.0 },
        Form::Shutter => Chrome { left: 12.0, right: 3.0, top: 3.0, bottom: 3.0 },
        Form::Elbow => Chrome { left: 16.0, right: 7.0, top: 4.0, bottom: 4.0 },
        Form::Vee => Chrome { left: 12.0, right: 12.0, top: 0.0, bottom: 7.0 },
    }
}

/// The form hangs from the very top of the screen.
pub(super) fn docked(form: Form) -> bool {
    matches!(form, Form::Clamp | Form::Vee)
}

/// Corners cut off the body. A low body can't take a full cut.
fn cut(h: f32, most: f32) -> f32 {
    most.min(h * 0.32)
}

/// The body's outline: Clamp cut at the bottom, Shutter on one diagonal.
pub(super) fn outline(form: Form, r: D2D_RECT_F) -> Vec<(f32, f32)> {
    let (l, t, rt, b) = (r.left, r.top, r.right, r.bottom);
    let c = cut(b - t, 14.0);
    match form {
        Form::Clamp => vec![(l, t), (rt, t), (rt, b - c), (rt - c, b), (l + c, b), (l, b - c)],
        Form::Elbow => rounded_left(r, ((b - t) / 2.0).min(18.0), 3.0),
        Form::Vee => {
            let (cx, half) = ((l + rt) / 2.0, ((rt - l) * 0.17).min(70.0));
            let side = b - CHIN;
            vec![(l, t), (rt, t), (rt, side - c), (rt - c, side), (cx + half + CHIN, side), (cx + half, b), (cx - half, b), (cx - half - CHIN, side), (l + c, side), (l, side - c)]
        }
        _ => vec![(l + c, t), (rt, t), (rt, b - c), (rt - c, b), (l, b), (l, t + c)],
    }
}

/// How far the Vee's chin hangs below its shoulders.
const CHIN: f32 = 3.0;

/// A rectangle whose left corners are round by `big` and right by `small`.
pub(super) fn rounded_left(r: D2D_RECT_F, big: f32, small: f32) -> Vec<(f32, f32)> {
    let corner = |cx: f32, cy: f32, radius: f32, from: f32| -> Vec<(f32, f32)> {
        (0..=8).map(|k| (from + k as f32 * 11.25).to_radians().sin_cos()).map(|(s, c)| (cx + c * radius, cy + s * radius)).collect()
    };
    let mut pts = corner(r.left + big, r.top + big, big, 180.0);
    pts.extend(corner(r.right - small, r.top + small, small, 270.0));
    pts.extend(corner(r.right - small, r.bottom - small, small, 0.0));
    pts.extend(corner(r.left + big, r.bottom - big, big, 90.0));
    pts
}

/// Where the content sits inside `r`, the body as it is now.
pub(super) fn well_rect(form: Form, r: D2D_RECT_F) -> D2D_RECT_F {
    let c = chrome(form);
    D2D_RECT_F { left: r.left + c.left, top: r.top + c.top, right: r.right - c.right, bottom: r.bottom - c.bottom }
}

fn well_outline(form: Form, r: D2D_RECT_F) -> Vec<(f32, f32)> {
    let (l, t, rt, b) = (r.left, r.top, r.right, r.bottom);
    let c = cut(b - t, 10.0);
    match form {
        Form::Clamp | Form::Vee => vec![(l, t), (rt, t), (rt, b - c), (rt - c, b), (l + c, b), (l, b - c)],
        Form::Elbow => rounded_left(r, ((b - t) / 2.0).min(9.0), 2.0),
        _ => vec![(l + c, t), (rt, t), (rt, b - c), (rt - c, b), (l, b), (l, t + c)],
    }
}

/// How solid the body is here: the blur shows through it only where it can.
fn solidity(s: Surface, opacity: f32) -> f32 {
    if s.blurred { opacity } else { 1.0 }
}

/// Slanted blocks along the band from (x, y), `w` wide and `h` tall, cut off
/// square at both ends.
fn stripes(g: &Gfx, x: f32, y: f32, w: f32, h: f32, a: f32) {
    let tk = &g.theme;
    let step = 8.0;
    let mut blocks = Vec::new();
    let mut at = -h;
    while at < w {
        let (p, q) = ((at).max(0.0).min(w), (at + step).max(0.0).min(w));
        let (pt, qt) = ((at + h).max(0.0).min(w), (at + step + h).max(0.0).min(w));
        blocks.push([(x + p, y + h), (x + pt, y), (x + qt, y), (x + q, y + h)]);
        at += step;
    }
    by_turns(g, blocks, (tk.accent, a), (tk.hazard, a));
}

/// The body, ready for content in its well: shadow, armour in two tones, the
/// well, bolts and cel outlines. `flash` lights the rim as it locks home, and
/// `alarm` lays hazard stripes along the frame.
pub(super) fn body(g: &Gfx, form: Form, r: D2D_RECT_F, flash: f32, alarm: bool, a: f32) {
    armour(g, form, r, None, flash, alarm, a, true);
}

/// The body as a plate anywhere on a surface, with no blur of its own.
pub(super) fn plate(g: &Gfx, form: Form, r: D2D_RECT_F, a: f32) {
    armour(g, form, r, None, 0.0, false, a, false);
}

/// Blurs behind several bodies at once. They mustn't overlap: an overlap is a hole.
pub(super) fn blur_behind(g: &Gfx, form: Form, bodies: &[D2D_RECT_F], a: f32) {
    let tk = &*g.theme;
    let s = surface(g, tk.island_material, tk.island_solid, tk.island_strength);
    if let Some(glass) = g.glass.as_ref() {
        let outlines: Vec<Vec<(f32, f32)>> = bodies.iter().map(|r| outline(form, *r).iter().map(|p| (p.0 * g.scale, p.1 * g.scale)).collect()).collect();
        glass.shapes(&outlines, if s.blurred { a } else { 0.0 });
    }
}

/// Lights the edge of a body.
pub(super) fn rim(g: &Gfx, form: Form, r: D2D_RECT_F, a: f32) {
    if let Some(shape) = g.polygon(&outline(form, r)) {
        g.stroke(&shape, g.theme.signal, a, 1.5);
    }
}

/// The body upside down, for the bottom of the screen: `flip` is what the
/// caller's mirroring transform adds to y.
pub(super) fn body_flipped(g: &Gfx, form: Form, r: D2D_RECT_F, flip: f32, a: f32) {
    armour(g, form, r, Some(flip), 0.0, false, a, true);
}

#[allow(clippy::too_many_arguments)]
fn armour(g: &Gfx, form: Form, r: D2D_RECT_F, flip: Option<f32>, flash: f32, alarm: bool, a: f32, mounted: bool) {
    #[cfg(test)]
    let _texture = super::start::style::Texture::begin();
    let tk = &*g.theme;
    let s = surface(g, tk.island_material, tk.island_solid, tk.island_strength);
    let pts = outline(form, r);
    if let Some(glass) = g.glass.as_ref().filter(|_| mounted) {
        // Upside down the frame is too fine to take the blur: it stops at the well.
        let edge = if flip.is_some() { well_outline(form, well_rect(form, r)) } else { pts.clone() };
        let scaled: Vec<(f32, f32)> = edge.iter().map(|p| (p.0 * g.scale, flip.map_or(p.1, |f| f - p.1) * g.scale)).collect();
        glass.shape(&scaled, if s.blurred { a } else { 0.0 });
    }
    if form == Form::Elbow {
        console(g, r, flash, alarm, a);
        return;
    }
    let shifted: Vec<(f32, f32)> = pts.iter().map(|p| (p.0, p.1 + 6.0)).collect();
    if s.blurred || tk.glass.is_none() {
        g.shadow(&shifted, &pts, BLACK, 0.3 * a);
    }
    let Some(shape) = g.polygon(&pts) else { return };
    if form == Form::Clamp && mounted {
        shoulders(g, r, a);
    }
    g.fill(&shape, tk.plate_shade, solidity(s, tk.plate_opacity) * a);
    if !(form == Form::Shutter && flip.is_some()) {
        if let Some(lit) = g.polygon(&lit_part(&pts)) {
            g.fill(&lit, tk.plate_lit, tk.plate_light() * a);
        }
    }

    if alarm && tk.hazard_stripes && form == Form::Clamp {
        g.push_shape(&shape);
        stripes(g, r.left, r.bottom - 5.0, r.right - r.left, 4.0, a);
        g.pop_shape();
    }
    if form == Form::Shutter {
        band(g, r, a);
    }

    let well = well_rect(form, r);
    let inner = well_outline(form, well);
    if let Some(screen) = g.polygon(&inner) {
        g.fill(&screen, tk.screen, solidity(s, tk.screen_opacity) * a);
        if well.bottom - well.top > 64.0 {
            screen_lines(g, &screen, well, a);
        }
        g.stroke(&screen, tk.outline, a, 1.0);
    }
    sheen(g, &shape, r, flip.is_some(), a);
    g.line((inner[0].0, inner[0].1 + 0.5), (inner[1].0, inner[1].1 + 0.5), tk.plate_ink, 0.08 * a, 1.0);

    bolts(g, form, r, a);
    g.stroke(&shape, tk.outline, a, tk.outline_width);
    // The edge that catches the light.
    g.line(pts[0], pts[pts.len() - 1], tk.plate_ink, 0.3 * a, 1.0);
    if form == Form::Vee {
        suit(g, r, flash, a);
    } else if flash > 0.01 {
        g.stroke(&shape, tk.signal, flash.min(1.0) * a, 2.0);
    }
}

/// The light across the top of a body that's glass or could be, gone by its
/// middle. A still blend: nothing moves, so nothing is drawn for it at rest.
fn sheen(g: &Gfx, shape: &super::gfx::Geometry, r: D2D_RECT_F, upside_down: bool, a: f32) {
    use nightsky_theme::Material;
    let tk = &*g.theme;
    if tk.island_sheen <= 0.0 || !matches!(tk.island_material, Material::Glass | Material::Frost) {
        return;
    }
    // A tall panel is lit no deeper than a short one.
    let deep = ((r.bottom - r.top) * 0.5).min(44.0);
    let (from, to) = if upside_down { (r.bottom, r.bottom - deep) } else { (r.top, r.top + deep) };
    g.push_shape(shape);
    g.fill_linear(r, (r.left, from), (r.left, to), &[(0.0, tk.island_rim, tk.island_sheen * a), (0.35, tk.island_rim, tk.island_sheen * 0.3 * a), (1.0, tk.island_rim, 0.0)]);
    g.pop_shape();
}

/// The Elbow: flat blocks of colour round a black screen, broken by clean gaps.
/// `flash` runs a lit block along the top as the body comes home.
fn console(g: &Gfx, r: D2D_RECT_F, flash: f32, alarm: bool, a: f32) {
    let tk = &*g.theme;
    let form = Form::Elbow;
    let Some(shape) = g.polygon(&outline(form, r)) else { return };
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let c = chrome(form);
    let s = surface(g, tk.island_material, tk.island_solid, tk.island_strength);
    g.fill(&shape, if alarm { tk.signal } else { tk.plate_shade }, solidity(s, if alarm { 0.9 } else { tk.plate_opacity }) * a);
    g.push_shape(&shape);
    // A second block at the far end, and a third round the bottom of the cap.
    let end = (w * 0.2).clamp(36.0, 96.0);
    g.fill_round(rect(r.right - end, r.top, end, h), 0.0, tk.tone_b, a);
    if h > 60.0 {
        g.fill_round(rect(r.left, r.top + h * 0.62, c.left + 40.0, h * 0.38), 0.0, tk.tone_c, a);
        g.fill_round(rect(r.left, r.top + h * 0.62 - 2.0, c.left, 4.0), 0.0, tk.screen, a);
    }
    for x in [r.right - end - 3.0, r.left + w * 0.34, r.left + w * 0.38] {
        g.fill_round(rect(x, r.top, 3.0, h), 0.0, tk.screen, a);
    }
    if flash > 0.01 {
        let x = r.left + w * (1.0 - flash.min(1.0));
        g.fill_round(rect(x - 30.0, r.top, 60.0, h), 0.0, tk.hot_lit, a);
    }
    g.pop_shape();
    if let Some(screen) = g.polygon(&well_outline(form, well_rect(form, r))) {
        g.fill(&screen, tk.screen, solidity(s, tk.screen_opacity) * a);
        if h - c.top - c.bottom > 64.0 {
            screen_lines(g, &screen, well_rect(form, r), a);
        }
    }
}

/// The Vee's detail over its armour: seams, vents, a marked chin with a gold
/// fin, and the sensor slit. `flash` sweeps the eye along the slit.
fn suit(g: &Gfx, r: D2D_RECT_F, flash: f32, a: f32) {
    let tk = &*g.theme;
    let cx = (r.left + r.right) / 2.0;
    let half = ((r.right - r.left) * 0.17).min(70.0);
    let (low, side) = (r.bottom - 1.0, r.bottom - CHIN);
    // A small body has no room for the detail beside its chin.
    let wide = r.right - r.left > 120.0;
    // Seams running off the chin's shoulders.
    for s in [-1.0f32, 1.0].into_iter().filter(|_| wide) {
        g.line((cx + s * (half + CHIN), side), (cx + s * (half + 10.0), side - 4.0), tk.line_strong, a, 1.0);
        for k in 0..3 {
            let x = cx + s * (half + 24.0 + k as f32 * 5.0);
            g.line((x, side - 3.5), (x + 2.0, side - 0.5), tk.line_strong, a, 1.0);
        }
    }
    // The chin's markings either side of the fin.
    if wide {
        g.fill_quads(&[[(cx - 26.0, low - 3.0), (cx - 13.0, low - 3.0), (cx - 13.0, low), (cx - 24.0, low)]], tk.tone_c, a);
        g.fill_quads(&[[(cx + 13.0, low - 3.0), (cx + 26.0, low - 3.0), (cx + 24.0, low), (cx + 13.0, low)]], tk.tone_b, a);
    }
    // The fin.
    let (top, rise) = (low - 5.0, 5.0);
    g.fill_quads(&[[(cx - 10.0, top), (cx - 7.0, top), (cx, top + rise), (cx - 1.5, top + rise)], [(cx + 7.0, top), (cx + 10.0, top), (cx + 1.5, top + rise), (cx, top + rise)]], tk.tone_a, a);
    // The sensor, sweeping, with a fading wake.
    if flash > 0.01 {
        let run = 1.0 - flash.min(0.9) / 0.9;
        let (from, to) = (r.left + 18.0, r.right - 18.0);
        let eye = from + (to - from) * super::kit::ease_in_out(run);
        for k in 0..5 {
            let wake = k as f32 * 7.0;
            g.fill_round(rect(eye - wake - 6.0, side - 3.0, 12.0, 2.0), 1.0, tk.signal, (1.0 - k as f32 / 5.0) * flash.min(0.9) / 0.9 * a);
        }
        g.circle(eye, side - 2.0, 2.2, tk.hot_ink, flash.min(0.9) / 0.9 * a);
    }
}

fn shoulders(g: &Gfx, r: D2D_RECT_F, a: f32) {
    let tk = &*g.theme;
    let size = cut(r.bottom - r.top, 10.0) + 1.0;
    for points in [[(r.left - size, r.top), (r.left + 1.0, r.top), (r.left + 1.0, r.top + size)], [(r.right + size, r.top), (r.right - 1.0, r.top), (r.right - 1.0, r.top + size)]] {
        if let Some(part) = g.polygon(&points) {
            g.fill(&part, tk.plate_shade, a);
            g.fill(&part, tk.plate_lit, tk.plate_light() * a);
            g.stroke(&part, tk.outline, a, tk.outline_width);
        }
    }
}

/// The Shutter's hazard band down its leading edge.
fn band(g: &Gfx, r: D2D_RECT_F, a: f32) {
    let tk = &*g.theme;
    if !tk.hazard_stripes {
        return;
    }
    let h = r.bottom - r.top;
    let c = cut(h, 14.0);
    let (x0, x1) = (r.left + 2.0, r.left + 11.0);
    let step = 8.0;
    let mut blocks = Vec::new();
    let mut y = r.top - 9.0;
    while y < r.bottom {
        // Keeps inside the diagonal cut at the top left.
        let inside = |x: f32, v: f32| v.max(r.top + c - (x - r.left).min(c) + 1.0).min(r.bottom - 1.0);
        blocks.push([(x0, inside(x0, y + 9.0)), (x1, inside(x1, y)), (x1, inside(x1, y + step)), (x0, inside(x0, y + 9.0 + step))]);
        y += step;
    }
    by_turns(g, blocks, (tk.accent, a), (tk.hazard, a));
}

/// A faint grid on a tall screen, and the theme's scan lines.
fn screen_lines(g: &Gfx, screen: &super::gfx::Geometry, well: D2D_RECT_F, a: f32) {
    let tk = &*g.theme;
    g.push_shape(screen);
    let mut x = well.left + 16.0;
    while x < well.right {
        g.line((x, well.top), (x, well.bottom), tk.ink, 0.035 * a, 1.0);
        x += 16.0;
    }
    let mut y = well.top + 16.0;
    while y < well.bottom {
        g.line((well.left, y), (well.right, y), tk.ink, 0.035 * a, 1.0);
        y += 16.0;
    }
    if tk.scanlines > 0.0 {
        let mut y = well.top;
        while y < well.bottom {
            g.line((well.left, y), (well.right, y), BLACK, tk.scanlines * a, 1.0);
            y += 3.0;
        }
    }
    g.pop_shape();
}

fn bolts(g: &Gfx, form: Form, r: D2D_RECT_F, a: f32) {
    let tk = &*g.theme;
    let h = r.bottom - r.top;
    let places: Vec<(f32, f32)> = match form {
        Form::Clamp | Form::Vee if h > 70.0 => vec![(r.left + 6.0, r.top + 9.0), (r.right - 6.0, r.top + 9.0), (r.left + 6.0, r.bottom - 16.0), (r.right - 6.0, r.bottom - 16.0)],
        Form::Clamp | Form::Vee if h > 32.0 => vec![(r.left + 6.0, r.top + h * 0.44), (r.right - 6.0, r.top + h * 0.44)],
        _ => Vec::new(),
    };
    for (x, y) in places {
        g.circle(x + 0.5, y + 0.7, 2.1, BLACK, 0.5 * a);
        g.circle(x, y, 1.9, tk.bolt, a);
        g.circle(x - 0.4, y - 0.5, 0.7, tk.plate_ink, 0.4 * a);
    }
}

/// Blast doors over the well: `closed` 1 meets in the middle, 0 is clear of it;
/// `flash`, their impact's light along both edges as they land.
pub(super) fn doors(g: &Gfx, form: Form, r: D2D_RECT_F, closed: f32, flash: f32, a: f32) {
    if closed <= 0.001 && flash <= 0.0 {
        return;
    }
    let tk = &*g.theme;
    let well = well_rect(form, r);
    let (ww, wh) = (well.right - well.left, well.bottom - well.top);
    let Some(mask) = g.polygon(&well_outline(form, well)) else { return };
    let slant = if form == Form::Shutter { wh * 0.42 } else { 0.0 };
    let travel = (1.0 - closed) * (ww / 2.0 + slant.abs() + 14.0);
    let (cx, top, bottom) = ((well.left + well.right) / 2.0, well.top - 2.0, well.bottom + 2.0);
    g.push_shape(&mask);
    // Landed in their pockets: the blow lights the well's edges, decaying.
    if flash > 0.0 {
        for x in [well.left + 1.0, well.right - 1.0] {
            g.line((x, top), (x, bottom), tk.impact, flash.min(1.0) * a, 2.0);
        }
    }
    for side in [-1.0f32, 1.0].into_iter().filter(|_| closed > 0.001) {
        // The seam leans the same way for both, so they mesh.
        let (seam_top, seam_bottom) = (cx + slant / 2.0 + side * travel, cx - slant / 2.0 + side * travel);
        let far = if side < 0.0 { well.left - 4.0 } else { well.right + 4.0 };
        let pts = [(far, top), (seam_top, top), (seam_bottom, bottom), (far, bottom)];
        if let Some(door) = g.polygon(&pts) {
            g.fill(&door, if side < 0.0 { tk.blade_lit } else { tk.blade_shade }, a);
            g.stroke(&door, tk.outline, a, tk.outline_width);
        }
        if tk.hazard_stripes {
            let width = 9.0 * -side;
            let step = 8.0;
            let dx = (seam_bottom - seam_top) / (bottom - top);
            let (mut y, mut blocks) = (top, Vec::new());
            while y < bottom {
                let next = (y + step).min(bottom);
                let at = |v: f32| seam_top + dx * (v - top);
                blocks.push([(at(y), y), (at(next), next), (at(next) + width, (next + step * 0.6).min(bottom)), (at(y) + width, (y + step * 0.6).min(bottom))]);
                y = next;
            }
            by_turns(g, blocks, (tk.accent, a), (tk.hazard, a));
        }
        g.circle((far + seam_bottom) / 2.0, (top + bottom) / 2.0, 2.0, tk.bolt, a);
    }
    g.pop_shape();
}

/// Sets `level` (0 to 1) on a row of blocks; `trail` is where it was a moment
/// ago, so a fall leaves a fading ghost.
#[allow(clippy::too_many_arguments)]
pub(super) fn meter(g: &Gfx, form: Form, x: f32, y: f32, w: f32, h: f32, level: f32, trail: f32, rgb: u32, a: f32) {
    let tk = &*g.theme;
    let level = level.clamp(0.0, 1.0);
    let (seg, gap) = (if h > 8.0 { 7.0 } else { 5.0 }, 2.0);
    let n = (((w + gap) / (seg + gap)).floor() as usize).max(1);
    let seg = (w - gap * (n - 1) as f32) / n as f32;
    let lean = if form == Form::Shutter { h * 0.32 } else { 0.0 };
    let quad = |i: usize| {
        let at = x + i as f32 * (seg + gap);
        [(at + lean, y), (at + seg + lean, y), (at + seg, y + h), (at, y + h)]
    };
    let lit = level * n as f32;
    let whole = lit.floor() as usize;
    let ghost = (trail.clamp(0.0, 1.0) * n as f32).ceil() as usize;
    let (mut on, mut off, mut fading) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::new());
    for i in 0..n {
        if i < whole {
            on.push(quad(i));
        } else if i < ghost {
            fading.push(quad(i));
        } else {
            off.push(quad(i));
        }
    }
    g.fill_quads(&off, tk.ink, 0.13 * a);
    g.fill_quads(&fading, rgb, 0.4 * a);
    g.fill_quads(&on, rgb, a);
    if whole < n && lit > whole as f32 {
        g.fill_quads(&[quad(whole)], rgb, (lit - whole as f32).max(0.2) * a);
    }
}

/// How wide a state's tag is: on a low state it runs along one line.
pub(super) fn tag_width(h: f32) -> f32 {
    if h >= 40.0 { 62.0 } else { 86.0 }
}

/// A small stencilled label and its kana, and the rule after them. A tall state
/// stacks them; a low one runs them along one line.
#[allow(clippy::too_many_arguments)]
pub(super) fn tag(g: &Gfx, x: f32, y: f32, w: f32, h: f32, code: &str, kana: &str, a: f32) {
    let tk: &Theme = &g.theme;
    let cy = y + h / 2.0;
    if tk.island_form == Form::Elbow {
        let block = rect(x, cy - 8.0, w - 8.0, 16.0);
        g.fill_round(block, 8.0, tk.tone_c, a);
        g.center(code, &g.fonts.tag, block, tk.plate_ink, a);
        return;
    }
    if tk.kanji && !kana.is_empty() {
        if h >= 40.0 {
            g.left(code, &g.fonts.tag, rect(x, cy - 15.0, w, 15.0), tk.soft, a);
            g.left(kana, &g.fonts.kana, rect(x, cy, w, 14.0), tk.dim, a);
        } else {
            g.left(code, &g.fonts.tag, rect(x, y, w, h), tk.soft, a);
            let at = g.width_of(code, &g.fonts.tag) + 6.0;
            g.left(kana, &g.fonts.kana, rect(x + at, y, w - at, h), tk.dim, a);
        }
    } else {
        g.left(code, &g.fonts.tag, rect(x, y, w, h), tk.soft, a);
    }
    let rule = x + w - 6.0;
    let reach = (h / 2.0 - 5.0).min(13.0);
    g.line((rule, cy - reach), (rule, cy + reach), tk.line_strong, a, 1.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(r: D2D_RECT_F, points: &[(f32, f32)]) -> bool {
        points.iter().all(|p| p.0 >= r.left - 0.01 && p.0 <= r.right + 0.01 && p.1 >= r.top - 0.01 && p.1 <= r.bottom + 0.01)
    }

    #[test]
    fn new_bodies_stay_in_their_box_at_every_height_the_island_takes() {
        for h in [8.0, 30.0, 42.0, 84.0, 300.0] {
            let r = rect(100.0, 10.0, 340.0, h);
            for form in [Form::Elbow, Form::Vee] {
                assert!(inside(r, &outline(form, r)), "{form:?} at {h}");
                let well = well_rect(form, r);
                assert!(well.left > r.left && well.right < r.right, "{form:?} at {h}");
            }
        }
    }

    #[test]
    fn the_vee_hangs_from_the_top_and_the_elbow_floats() {
        assert!(docked(Form::Vee));
        assert!(!docked(Form::Elbow));
    }
}
