//! What a widget stands on: a soft shade, glass cut from the wallpaper, a
//! colour, two colours or a picture, in an outline whose four corners are
//! each their own size, with a border and a shadow.

use nightsky_widgets::colour::packed;
use nightsky_widgets::options::{Align, Back, Border, Corner, Look, Pick};
use nightsky_widgets::tone::Tone;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COMPOSITE_MODE_DESTINATION_OUT, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_BRUSH_PROPERTIES, D2D1_CAP_STYLE_FLAT, D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_CUSTOM, D2D1_DASH_STYLE_SOLID, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_LINE_JOIN_MITER, D2D1_LINE_JOIN_ROUND, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_STROKE_STYLE_PROPERTIES1, ID2D1Bitmap1, ID2D1Brush, ID2D1RenderTarget, ID2D1StrokeStyle,
};
use windows::core::Interface;
use windows_numerics::{Matrix3x2, Vector2};

use super::pen::arc;
use crate::island::gfx::{Gfx, color, place, rect, then};

/// A panel's outline: its size in DIPs, and DIPs to one of its own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box2 {
    pub w: f32,
    pub h: f32,
    pub unit: f32,
}

/// The four corners' radii (top left, top right, bottom right, bottom
/// left), made to fit, for an outline `inset` within the box.
fn radii(b: &Box2, look: &Look, inset: f32) -> [f32; 4] {
    let fitted = |r: [f32; 4], w: f32, h: f32| {
        let fit = |side: f32, a: f32, b: f32| if a + b > 0.0 { side / (a + b) } else { 1.0 };
        let k = 1f32.min(fit(w, r[0], r[1])).min(fit(w, r[2], r[3])).min(fit(h, r[0], r[3])).min(fit(h, r[1], r[2]));
        r.map(|v| v * k)
    };
    let r = fitted(look.corners.unwrap_or([look.corner_size; 4]).map(|v| v * b.unit), b.w, b.h);
    // A cut corner's side stays as far from the edge as the others; a scoop
    // is wider within.
    let less = match look.corner {
        Corner::Round => 1.0,
        Corner::Cut => 0.586,
        Corner::Scoop => -1.0,
    };
    fitted(r.map(|v| if v > 0.0 { (v - inset * less).max(0.0) } else { 0.0 }), (b.w - 2.0 * inset).max(0.0), (b.h - 2.0 * inset).max(0.0))
}

/// One corner's points, clockwise: `i` 0 is the top left.
fn corner(b: &Box2, look: &Look, r: f32, i: usize, inset: f32) -> Vec<(f32, f32)> {
    let (l, t, rt, bt) = (inset, inset, b.w - inset, b.h - inset);
    let (x, y) = [(l, t), (rt, t), (rt, bt), (l, bt)][i];
    if r <= 0.0 {
        return vec![(x, y)];
    }
    // From the middle of the box towards this corner.
    let (sx, sy) = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)][i];
    let from = [270.0, 0.0, 90.0, 180.0][i];
    match look.corner {
        Corner::Round => arc((x - sx * r, y - sy * r), (r, r), from, 90.0),
        // The same two ends, bent the other way round the corner itself.
        Corner::Scoop => arc((x, y), (r, r), from - 90.0, -90.0),
        Corner::Cut => {
            let ends = arc((x - sx * r, y - sy * r), (r, r), from, 90.0);
            vec![ends[0], ends[ends.len() - 1]]
        }
    }
}

/// The whole outline, `inset` within the box.
pub fn outline(b: &Box2, look: &Look, inset: f32) -> Vec<(f32, f32)> {
    let r = radii(b, look, inset);
    (0..4).flat_map(|i| corner(b, look, r[i], i, inset)).collect()
}

/// The lines a border is drawn along, and whether they close.
fn edges(b: &Box2, look: &Look, side: Align, inset: f32) -> Vec<(Vec<(f32, f32)>, bool)> {
    let r = radii(b, look, inset);
    match look.border {
        Border::Side => {
            let (x, top, bottom) = if side == Align::Right { (b.w - inset, r[1], r[2]) } else { (inset, r[0], r[3]) };
            vec![(vec![(x, inset + top), (x, b.h - inset - bottom)], false)]
        }
        Border::Corners => {
            let arm = (b.w.min(b.h) * 0.2).max(6.0);
            let long = |all: f32, p: f32, q: f32| arm.min((all - p - q) / 2.0 - 3.0).max(2.0);
            (0..4)
                .map(|i| {
                    let mut pts = corner(b, look, r[i], i, inset);
                    let (a, z) = (pts[0], pts[pts.len() - 1]);
                    // Clockwise: into the corner along one side, out along the next.
                    let (before, after) = (r[(i + 3) % 4], r[(i + 1) % 4]);
                    let up = i % 2 == 0;
                    let (from, to) = if up { (long(b.h, before, r[i]), long(b.w, r[i], after)) } else { (long(b.w, before, r[i]), long(b.h, r[i], after)) };
                    let dirs = [((0.0, 1.0), (1.0, 0.0)), ((-1.0, 0.0), (0.0, 1.0)), ((0.0, -1.0), (-1.0, 0.0)), ((1.0, 0.0), (0.0, -1.0))][i];
                    pts.insert(0, (a.0 + dirs.0.0 * from, a.1 + dirs.0.1 * from));
                    pts.push((z.0 + dirs.1.0 * to, z.1 + dirs.1.1 * to));
                    (pts, false)
                })
                .collect()
        }
        _ => vec![(outline(b, look, inset), true)],
    }
}

/// The wallpaper glass is cut from, softened, and how to find a spot on it.
pub struct Glass<'a> {
    pub bitmap: &'a ID2D1Bitmap1,
    /// While the wallpaper changes: the new one's, and how far in.
    pub next: Option<(&'a ID2D1Bitmap1, f32)>,
    /// A pixel of it on the screen, in screen pixels.
    pub per: f32,
}

/// Everything a skin is drawn with besides its look.
pub struct Under<'a> {
    pub size: Box2,
    pub side: Align,
    /// From the box to the window, in DIPs.
    pub to: Matrix3x2,
    /// Where the window is on its screen, in pixels.
    pub at: (f32, f32),
    pub glass: Option<Glass<'a>>,
    /// The picture its panel is filled with, and its size.
    pub picture: Option<(&'a ID2D1Bitmap1, f32, f32)>,
}

/// How far a skin reaches past its box, in DIPs.
pub fn reach(look: &Look, tone: Option<&Tone>, unit: f32, em: f32) -> f32 {
    let shadow = if look.filled() && look.shadow > 0.0 { (look.shadow_far * 60.0 + 3.0 * (2.0 + look.shadow_soft * 50.0)) * unit } else { 0.0 };
    let shade = if tone.is_none_or(|t| t.back > 0.0) { (BLOB.0 + 3.0 * BLOB.1) * em } else { 0.0 };
    shadow.max(shade).max(2.0)
}

/// A soft shade reaches this far past the text and is this soft, in ems.
const BLOB: (f32, f32) = (0.8, 0.42);

/// Turns `m` round: from there back to here.
pub fn back(m: &Matrix3x2) -> Matrix3x2 {
    let d = m.M11 * m.M22 - m.M12 * m.M21;
    let d = if d.abs() < 1e-9 { 1e-9 } else { d };
    Matrix3x2 { M11: m.M22 / d, M12: -m.M12 / d, M21: -m.M21 / d, M22: m.M11 / d, M31: (m.M21 * m.M32 - m.M22 * m.M31) / d, M32: (m.M12 * m.M31 - m.M11 * m.M32) / d }
}

/// Draws what's under a widget's content: `em` is its font size in DIPs.
pub fn draw(g: &Gfx, look: &Look, t: &Tone, u: &Under, em: f32) {
    let b = &u.size;
    let shape = outline(b, look, 0.0);
    let filled = look.filled();
    if filled && look.shadow > 0.0 {
        shadow(g, look, u, &shape);
    }
    g.transform(u.to);
    if filled && let Some(path) = g.polygon(&shape) {
        if look.back == Back::Glass && let Some(glass) = &u.glass {
            wallpaper(g, &path, u, glass.bitmap, glass.per, 1.0);
            if let Some((next, k)) = glass.next {
                wallpaper(g, &path, u, next, glass.per, k);
            }
        }
        if look.back == Back::Picture && let Some((p, w, h)) = u.picture {
            // Covers the box, its middle in the middle.
            let k = (b.w / w.max(1.0)).max(b.h / h.max(1.0));
            brushed(g, &path, p, place(k, k, 0.0, (b.w - w * k) / 2.0, (b.h - h * k) / 2.0), 1.0);
        }
        // Glass with nothing to cut from is its colour, strong enough alone.
        let strength = if look.back == Back::Glass && u.glass.is_none() { look.strength.max(0.85) } else { look.strength };
        if look.back == Back::Two {
            let (a, z) = slant(b, look.angle);
            if let Some(brush) = blend(g, a, z, &[(0.0, packed(t.fill), strength), (1.0, packed(t.fill2), strength)]) {
                // SAFETY: drawing between begin and end.
                unsafe { g.dc.FillGeometry(path.raw(), &brush, None) };
            }
        } else {
            g.fill(&path, packed(t.fill), strength);
        }
    }
    if t.back > 0.0 {
        let (far, soft) = (BLOB.0 * em, BLOB.1 * em);
        let room = far + 3.0 * soft;
        let (w, h) = (b.w + 2.0 * room, b.h + 2.0 * room);
        let blob = g.blurred(w, h, soft, |g| g.fill_round(rect(room - far, room - far, b.w + 2.0 * far, b.h + 2.0 * far), (b.h / 2.0 + far).min(3.0 * em), packed(t.shade), t.back));
        g.transform(u.to);
        if let Some(p) = blob {
            g.picture(&p, rect(-room, -room, w, h), 1.0);
        }
    }
    border(g, look, t, u);
}

/// The two ends of a blend across a box, `degrees` clockwise from upwards,
/// as far apart as the box is that way.
fn slant(b: &Box2, degrees: f32) -> ((f32, f32), (f32, f32)) {
    let (s, c) = degrees.to_radians().sin_cos();
    let half = (b.w * s.abs() + b.h * c.abs()) / 2.0;
    let (x, y) = (b.w / 2.0, b.h / 2.0);
    ((x - s * half, y + c * half), (x + s * half, y - c * half))
}

fn blend(g: &Gfx, a: (f32, f32), z: (f32, f32), stops: &[(f32, u32, f32)]) -> Option<ID2D1Brush> {
    let stops: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|&(at, rgb, alpha)| D2D1_GRADIENT_STOP { position: at, color: color(rgb, alpha) }).collect();
    let target: &ID2D1RenderTarget = &g.dc;
    // SAFETY: plain resource creation for this draw.
    unsafe {
        let set = target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
        let p = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: a.0, Y: a.1 }, endPoint: Vector2 { X: z.0, Y: z.1 } };
        g.dc.CreateLinearGradientBrush(&p, None, &set).ok()?.cast().ok()
    }
}

/// Fills `path` from a picture, `m` taking its pixels to the box.
fn brushed(g: &Gfx, path: &crate::island::gfx::Geometry, bitmap: &ID2D1Bitmap1, m: Matrix3x2, alpha: f32) {
    let p = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR };
    // SAFETY: a brush made and used on this context while it draws.
    unsafe {
        if let Ok(brush) = g.dc.CreateBitmapBrush(bitmap, Some(&p), Some(&D2D1_BRUSH_PROPERTIES { opacity: alpha, transform: m })) {
            g.dc.FillGeometry(path.raw(), &brush, None);
        }
    }
}

/// The wallpaper as it lies behind the box, however the box is turned.
fn wallpaper(g: &Gfx, path: &crate::island::gfx::Geometry, u: &Under, bitmap: &ID2D1Bitmap1, per: f32, alpha: f32) {
    // Its pixel → the screen's → the window's DIPs → the box's own.
    let k = per / g.scale;
    let window = place(k, k, 0.0, -u.at.0 / g.scale, -u.at.1 / g.scale);
    brushed(g, path, bitmap, then(window, back(&u.to)), alpha);
}

/// A shadow under the box, not seen through it.
fn shadow(g: &Gfx, look: &Look, u: &Under, shape: &[(f32, f32)]) {
    let b = &u.size;
    let (far, soft) = (look.shadow_far * 60.0 * b.unit, ((2.0 + look.shadow_soft * 50.0) * b.unit / 2.0).max(0.5));
    let room = far + 3.0 * soft + 1.0;
    let (w, h) = (b.w + 2.0 * room, b.h + 2.0 * room);
    let Some(blur) = g.blurred(w, h, soft, |g| {
        g.transform(Matrix3x2::translation(room, room + far));
        if let Some(p) = g.polygon(shape) {
            g.fill(&p, 0, look.shadow);
        }
    }) else {
        return;
    };
    let hole = g.offscreen(w, h, |g| {
        g.transform(Matrix3x2::translation(room, room));
        if let Some(p) = g.polygon(shape) {
            g.fill(&p, 0, 1.0);
        }
    });
    let cut = g.offscreen(w, h, |g| {
        g.picture(&blur, rect(0.0, 0.0, w, h), 1.0);
        if let Some(hole) = &hole {
            // SAFETY: drawing between begin and end, a picture of the same renderer.
            unsafe { g.dc.DrawImage(hole, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_DESTINATION_OUT) };
        }
    });
    g.transform(u.to);
    if let Some(p) = cut {
        g.picture(&p, rect(-room, -room, w, h), 1.0);
    }
}

fn border(g: &Gfx, look: &Look, t: &Tone, u: &Under) {
    if look.border == Border::None {
        return;
    }
    let b = &u.size;
    let width = (look.border_width * b.unit).max(0.5);
    let rgb = packed(t.border);
    let dash = look.border == Border::Dash;
    let quiet = look.border_colour == Pick::Auto && matches!(look.border, Border::Line | Border::Dash);
    let cap = if dash { D2D1_CAP_STYLE_FLAT } else { D2D1_CAP_STYLE_ROUND };
    let p = D2D1_STROKE_STYLE_PROPERTIES1 {
        startCap: cap,
        endCap: cap,
        dashCap: cap,
        lineJoin: if look.corner == Corner::Cut { D2D1_LINE_JOIN_MITER } else { D2D1_LINE_JOIN_ROUND },
        miterLimit: 4.0,
        dashStyle: if dash { D2D1_DASH_STYLE_CUSTOM } else { D2D1_DASH_STYLE_SOLID },
        ..Default::default()
    };
    // In line widths.
    let dashes = [3.0 + 3.0 * b.unit / width, 2.0 + 4.0 * b.unit / width];
    let light = (look.border == Border::Light).then(|| blend(g, (0.0, 0.0), (b.w * 0.6, b.h), &[(0.0, rgb, 0.8), (0.45, rgb, 0.12), (1.0, rgb, 0.5)])).flatten();
    g.transform(u.to);
    // SAFETY: geometry and a stroke style of the renderer's own factory, drawn between begin and end.
    unsafe {
        let style = g.factory.CreateStrokeStyle(&p, dash.then_some(&dashes[..])).ok().and_then(|s| s.cast::<ID2D1StrokeStyle>().ok());
        for (points, closed) in edges(b, look, u.side, width / 2.0) {
            let Ok(path) = g.factory.CreatePathGeometry() else { continue };
            let Ok(sink) = path.Open() else { continue };
            let pts: Vec<Vector2> = points.iter().map(|&(x, y)| Vector2 { X: x, Y: y }).collect();
            sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddLines(&pts[1..]);
            sink.EndFigure(if closed { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
            if sink.Close().is_err() {
                continue;
            }
            match &light {
                Some(l) => g.dc.DrawGeometry(&path, l, width, style.as_ref()),
                None => g.dc.DrawGeometry(&path, g.brush(rgb, if quiet { 0.45 } else { 1.0 }), width, style.as_ref()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightsky_widgets::options::Own;

    fn look(v: serde_json::Value) -> Look {
        Look::of(&Own::new(), v.as_object().unwrap(), false)
    }

    #[test]
    fn corners_fit_the_box_and_the_outline_stays_in_it() {
        for (w, h) in [(300.0, 120.0), (40.0, 200.0), (12.0, 9.0)] {
            let b = Box2 { w, h, unit: 1.3 };
            for kind in ["round", "cut", "scoop"] {
                for corners in [serde_json::json!([18, 18, 18, 18]), serde_json::json!([200, 0, 90, 4]), serde_json::json!([0, 0, 0, 0])] {
                    let l = look(serde_json::json!({ "corners": corners, "corner": kind }));
                    for inset in [0.0, 1.5] {
                        for (x, y) in outline(&b, &l, inset) {
                            assert!(x >= -0.01 && y >= -0.01 && x <= w + 0.01 && y <= h + 0.01, "{kind} {corners} in {w} × {h}: {x}, {y}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn brackets_are_four_open_lines_and_a_side_line_is_on_its_side() {
        let b = Box2 { w: 300.0, h: 120.0, unit: 1.0 };
        let l = look(serde_json::json!({ "border": "corners", "corner_size": 0 }));
        let e = edges(&b, &l, Align::Left, 1.0);
        assert_eq!((e.len(), e.iter().all(|(p, closed)| !closed && p.len() == 3)), (4, true));
        assert_eq!(e[0].0, [(1.0, 25.0), (1.0, 1.0), (25.0, 1.0)]);
        let l = look(serde_json::json!({ "border": "side", "corner_size": 0 }));
        assert_eq!(edges(&b, &l, Align::Right, 2.0)[0].0[0].0, 298.0);
        assert_eq!(edges(&b, &l, Align::Centre, 2.0)[0].0[0].0, 2.0);
    }

    #[test]
    fn there_and_back_is_where_it_was() {
        let m = then(place(1.4, 1.4, 33.0, 12.0, -7.0), Matrix3x2::translation(4.0, 9.0));
        let i = then(m, back(&m));
        assert!((i.M11 - 1.0).abs() < 1e-4 && i.M12.abs() < 1e-4 && i.M31.abs() < 1e-3 && i.M32.abs() < 1e-3, "{i:?}");
    }
}
