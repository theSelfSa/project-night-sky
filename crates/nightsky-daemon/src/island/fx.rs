//! What each Alt+Tab style draws behind its windows. The film-inspired ones have
//! one idea each: a reactor's turning rings, a red slash with tail-lights,
//! falling code over a grid, a hexagon alert. The rest share a targeting deck, so
//! no style is left bare. They take every colour from the theme.

use nightsky_theme::{SwitchStyle, Theme};
use windows_numerics::Matrix3x2;

use super::gfx::{Gfx, rect};
use super::kit::{arc, at, by_turns, clamp01, ease_out, slanted};

/// How fine the reactor's arcs are, in degrees.
const PIECE: f32 = 3.0;

/// The targeting deck behind the stack: a faint grid in register marks, a ruler
/// that runs with the stack, a slow scan and the theme's hazard markings.
#[allow(clippy::too_many_arguments)]
fn deck(g: &Gfx, tk: &Theme, cx: f32, cy: f32, u: f32, open: f32, spin: f32, t: f32) {
    let a = ease_out(open);
    let (hw, hh) = (680.0 * u, 390.0 * u);
    let (left, right, top, bottom) = (cx - hw, cx + hw, cy - hh, cy + hh);
    let mut x = left;
    while x <= right {
        g.line((x, top), (x, bottom), tk.ink, 0.022 * a, 1.0);
        x += 48.0;
    }
    let mut y = top;
    while y <= bottom {
        g.line((left, y), (right, y), tk.ink, 0.022 * a, 1.0);
        y += 48.0;
    }
    if tk.scanlines > 0.0 {
        let mut y = top;
        while y <= bottom {
            g.line((left, y), (right, y), super::kit::BLACK, tk.scanlines * a, 1.0);
            y += 4.0;
        }
    }
    let scan = top + (t * 0.22).fract() * (bottom - top);
    g.line((left, scan), (right, scan), tk.signal, 0.2 * a, 1.0);
    let reach = 34.0;
    for (px, py, sx, sy) in [(left, top, 1.0, 1.0), (right, top, -1.0, 1.0), (left, bottom, 1.0, -1.0), (right, bottom, -1.0, -1.0)] {
        g.line((px, py), (px + reach * sx, py), tk.line_strong, a, 2.0);
        g.line((px, py), (px, py + reach * sy), tk.line_strong, a, 2.0);
    }
    // The ruler runs as the stack steps, and the marker shows where you are.
    let (ruler_left, width, ruler_y) = (cx - 240.0, 480.0, top + 8.0);
    g.push_clip(rect(ruler_left, ruler_y - 2.0, width, 20.0));
    let step = 14.0;
    let shift = (spin * 42.0).rem_euclid(step * 5.0);
    let mut tick = ruler_left - shift;
    let mut k = 0;
    while tick < ruler_left + width {
        let long = k % 5 == 0;
        g.line((tick, ruler_y), (tick, ruler_y + if long { 12.0 } else { 7.0 }), tk.soft, if long { 0.8 * a } else { 0.45 * a }, 1.0);
        tick += step;
        k += 1;
    }
    g.pop_clip();
    g.fill_round(rect(cx - 1.5, ruler_y - 2.0, 3.0, 17.0), 0.0, tk.signal, a);
    if tk.kanji {
        g.left("切替", &g.fonts.unit.kanji_big, rect(left + 12.0, top + 8.0, 90.0, 34.0), tk.soft, 0.5 * a);
    }
    g.left("SWITCH", &g.fonts.tag, rect(left + 12.0, top + 42.0, 90.0, 16.0), tk.soft, 0.7 * a);
    if tk.hazard_stripes {
        let (w, h, step) = (112.0, 5.0, 12.0);
        by_turns(g, slanted(right - 12.0 - w, bottom - 10.0 - h, w, h, step), (tk.accent, a), (tk.hazard, 0.9 * a));
    }
}

/// Which way a card is going, and how fast, feeds the motion: `spin` is the
/// stack's position, `speed` how fast it's moving, `t` seconds since it opened.
#[allow(clippy::too_many_arguments)]
pub(super) fn behind(g: &Gfx, tk: &Theme, style: SwitchStyle, cx: f32, cy: f32, u: f32, open: f32, spin: f32, speed: f32, t: f32) {
    match style {
        SwitchStyle::Reactor => reactor(g, tk, cx, cy, u, open, spin, t),
        SwitchStyle::Rider => rider(g, tk, cx, cy, u, open, speed, t),
        SwitchStyle::Dive => dive(g, tk, cx, cy, u, open, t),
        SwitchStyle::Sortie => sortie(g, tk, cx, cy, u, open, t),
        // Rail draws its own; Flip 3D is the windows over your screen, as Vista's was.
        SwitchStyle::Rail | SwitchStyle::Spread | SwitchStyle::Flip => {}
        _ => deck(g, tk, cx, cy, u, open, spin, t),
    }
}

/// Rings that spin up and step round with each window: a heart of light under
/// a targeting display.
#[allow(clippy::too_many_arguments)]
fn reactor(g: &Gfx, tk: &Theme, cx: f32, cy: f32, u: f32, open: f32, spin: f32, t: f32) {
    let a = ease_out(open);
    let grow = 0.82 + 0.18 * a;
    let r = 420.0 * u * grow;
    let turn = spin * 36.0;
    // A dark disc, so the rings read over a bright screen.
    g.circle(cx, cy, r * 1.16, tk.screen, 0.55 * a);
    // Fine ticks, heavier every fifth.
    for k in 0..72 {
        let deg = k as f32 * 5.0 + turn * 0.5;
        let long = k % 6 == 0;
        let (x0, y0) = at(r * if long { 0.9 } else { 0.94 }, deg);
        let (x1, y1) = at(r, deg);
        g.line((cx + x0, cy + y0), (cx + x1, cy + y1), tk.signal, if long { 0.9 * a } else { 0.45 * a }, 1.2);
    }
    arc(g, (cx, cy), r * 1.04, (0.0, 360.0), PIECE, tk.signal, 0.35 * a, 1.0);
    // The rings: thick pieces, each turning its own way, drawn out as it opens.
    for k in 0..3 {
        let from = k as f32 * 120.0 + t * 26.0 + turn;
        arc(g, (cx, cy), r * 1.09, (from, from + 84.0 * a), PIECE, tk.signal, 0.85 * a, 5.0);
    }
    for k in 0..4 {
        let from = k as f32 * 90.0 - t * 15.0 - turn * 0.6;
        arc(g, (cx, cy), r * 1.15, (from, from + 44.0 * a), PIECE, tk.accent, 0.8 * a, 3.0);
    }
    // The sweep, with a fading tail.
    let head = t * 80.0;
    for k in 0..14 {
        let deg = head - k as f32 * 2.2;
        let (x, y) = at(r * 1.16, deg);
        g.line((cx, cy), (cx + x, cy + y), tk.signal, 0.13 * (1.0 - k as f32 / 14.0) * a, 2.0);
    }
    // The heart.
    let core = 60.0 * u;
    let triangle: Vec<(f32, f32)> = (0..3).map(|k| at(core, k as f32 * 120.0 - 90.0 + turn * 0.25)).map(|p| (cx + p.0, cy + p.1)).collect();
    if let Some(shape) = g.polygon(&triangle) {
        g.fill(&shape, tk.signal, 0.1 * a);
        g.stroke(&shape, tk.signal, 0.7 * a, 2.0);
    }
    for (k, label) in ["TARGET", "SCAN", "POWER", "ORBIT"].iter().enumerate() {
        let (x, y) = at(r * 1.25, k as f32 * 90.0 - 45.0 + 8.0);
        g.center(label, &g.fonts.tag, rect(cx + x - 40.0, cy + y - 8.0, 80.0, 16.0), tk.accent, 0.8 * a);
    }
}

/// One red slash across the stack, with tail-lights streaming past it. Moving
/// through the windows stretches them.
#[allow(clippy::too_many_arguments)]
fn rider(g: &Gfx, tk: &Theme, cx: f32, cy: f32, u: f32, open: f32, speed: f32, t: f32) {
    let a = ease_out(open);
    let (half, tall) = (900.0 * u, 230.0 * u);
    // It tears in from the left.
    let reach = half * 2.0 * a;
    let (x0, top, bottom) = (cx - half, cy - tall, cy + tall);
    let lean = 150.0 * u;
    let slash = [(x0 + lean, top), (x0 + lean + reach, top), (x0 + reach, bottom), (x0, bottom)];
    if let Some(shape) = g.polygon(&slash) {
        g.fill(&shape, tk.signal, 0.82 * a);
    }
    g.fill_quads(&[[(x0 + lean, top - 8.0 * u), (x0 + lean + reach, top - 8.0 * u), (x0 + lean + reach - 2.0, top - 3.0 * u), (x0 + lean, top - 3.0 * u)]], tk.ink, 0.9 * a);
    // The big word, cut out of the slash.
    let scale = 7.0 * u.max(0.4);
    g.transform(Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: cx + 40.0 * u, M32: bottom - 60.0 * u });
    g.left("疾走", &g.fonts.unit.kanji_big, rect(0.0, -13.0, 60.0, 26.0), tk.hot_shade, 0.8 * a);
    g.transform(Matrix3x2::identity());
    // Tail-lights.
    let stretch = 1.0 + speed.abs().min(10.0) * 1.2;
    for k in 0..16 {
        let seed = (k * 7919 % 97) as f32 / 97.0;
        let y = top - 90.0 * u + seed * (bottom - top + 180.0 * u);
        let run = (t * (340.0 + seed * 620.0) + seed * 2000.0).rem_euclid(half * 2.4);
        let x = cx + half * 1.2 - run;
        let length = (60.0 + seed * 170.0) * u * stretch;
        g.fill_round(rect(x, y, length, 2.5 * u.max(0.6)), 0.0, if k % 3 == 0 { tk.ink } else { tk.accent }, (0.28 + 0.4 * seed) * a);
    }
}

const GLYPHS: [&str; 24] = ["ア", "イ", "ウ", "エ", "カ", "キ", "ク", "ケ", "コ", "サ", "シ", "ス", "セ", "タ", "チ", "ツ", "ナ", "ニ", "0", "1", "7", "3", "ハ", "ヒ"];

/// Falling code over a floor of light: going deeper into the net.
#[allow(clippy::too_many_arguments)]
fn dive(g: &Gfx, tk: &Theme, cx: f32, cy: f32, u: f32, open: f32, t: f32) {
    let a = ease_out(open);
    let (half, tall) = (700.0 * u, 380.0 * u);
    // The floor: lines running to one point, and bands rushing toward you.
    let horizon = cy + 90.0 * u;
    let bottom = cy + tall;
    for k in -12..=12 {
        let x = cx + k as f32 * half / 6.0;
        g.line((cx + k as f32 * 18.0 * u, horizon), (x, bottom), tk.signal, 0.22 * a, 1.0);
    }
    for k in 0..7 {
        let phase = ((k as f32 + t * 0.7) % 7.0) / 7.0;
        let y = horizon + (bottom - horizon) * phase * phase;
        g.line((cx - half, y), (cx + half, y), tk.signal, 0.3 * phase * a, 1.0);
    }
    // The code.
    let step = 22.0 * u.max(0.6);
    let columns = 26;
    for c in 0..columns {
        let seed = (c * 2971 % 89) as f32 / 89.0;
        let x = cx - half + (c as f32 + 0.5) * half * 2.0 / columns as f32;
        let fall = t * (120.0 + seed * 260.0) + seed * 900.0;
        let head = fall.rem_euclid(tall * 2.0 + 200.0 * u) - tall;
        for k in 0..10 {
            let y = cy + head - k as f32 * step;
            if y < cy - tall || y > cy + tall {
                continue;
            }
            let i = (c * 31 + k * 7 + (fall / step) as usize) % GLYPHS.len();
            let fade = (1.0 - k as f32 / 10.0) * a;
            let rgb = if k == 0 { tk.ink } else { tk.signal };
            g.center(GLYPHS[i], &g.fonts.kana, rect(x - 10.0, y - 8.0, 20.0, 16.0), rgb, fade * 0.8);
        }
    }
}

fn hexagon(cx: f32, cy: f32, r: f32) -> Vec<(f32, f32)> {
    (0..6).map(|k| at(r, k as f32 * 60.0)).map(|p| (cx + p.0, cy + p.1)).collect()
}

/// A wall of hexagons with an alert running out through them.
#[allow(clippy::too_many_arguments)]
fn sortie(g: &Gfx, tk: &Theme, cx: f32, cy: f32, u: f32, open: f32, t: f32) {
    let a = ease_out(open);
    let r = 52.0 * u.max(0.5);
    let (dx, dy) = (r * 1.5, r * 1.732);
    let reach = 760.0 * u;
    let wave = (t * 0.9).rem_euclid(1.0) * reach * 1.3;
    for col in -11..=11 {
        for row in -6..=6 {
            let x = cx + col as f32 * dx;
            let y = cy + row as f32 * dy + if col % 2 != 0 { dy / 2.0 } else { 0.0 };
            let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
            if d > reach * a {
                continue;
            }
            let Some(cell) = g.polygon(&hexagon(x, y, r * 0.93)) else { continue };
            let near = clamp01(1.0 - (d - wave).abs() / (r * 2.2));
            if near > 0.0 {
                g.fill(&cell, tk.signal, 0.5 * near * a);
            }
            g.stroke(&cell, tk.signal, (0.3 + 0.5 * near) * a * (1.0 - d / reach * 0.6), 1.4);
        }
    }
    // The alert strips, running.
    let (w, h) = (900.0 * u, 16.0 * u.max(0.7));
    for y in [cy - 330.0 * u, cy + 300.0 * u] {
        let mut blocks = Vec::new();
        let run = (t * 90.0).rem_euclid(h * 4.0);
        let mut x = -run;
        while x < w * a {
            let (l, r_) = ((cx - w / 2.0 + x).max(cx - w / 2.0), cx - w / 2.0 + x + h * 2.0);
            blocks.push([(l + h, y), (r_ + h, y), (r_, y + h), (l, y + h)]);
            x += h * 2.0;
        }
        by_turns(g, blocks, (tk.signal, a), (tk.hazard, a));
    }
}
