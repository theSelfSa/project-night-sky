//! Start's tiers made visible: what makes a module read near or far at a
//! glance, still, in Calm as in Lively.
//!
//! - **Its shadow:** each module casts one, drawn once from its outline into a
//!   part of its own under its face (`PartId::Shadow`). Light falls from above
//!   and a little left, so a shadow drops and drifts right by 0.9 of its drop.
//!   It reaches no further below a module than beside it, and fades from its
//!   edge: over the gap under the main screen it ramps off onto the stations'
//!   tops as softly as it does beside it. In a light theme it's half as strong.
//! - **Where a shadow lands on another module,** that module draws it, into its
//!   own background under its words ([`received`]), and the caster's shadow is
//!   cut where it meets the module behind. So a shadow darkens the face behind
//!   a title, never the title.
//! - **Its body:** the slab's lower side, and its side toward the middle, as a
//!   shaded bevel drawn into the shadow's part, past the face.
//! - **Its face's kit:** the rim, the top-lit edge, corner ticks, the chip and
//!   the haze, each by tier ([`Kit`]), drawn by the style with the helpers in
//!   `style/mod.rs`.
//! - **Size by distance:** a module further back is drawn smaller
//!   ([`Module::scale`]); its parts are laid out at 1/scale and drawn sharp.
//!
//! Standing forward changes light alone here (rim, chip, haze, a longer and
//! softer shadow): the same in Calm. Its lift and grow are a look on the
//! module ([`super::module::stand_as`]), Lively only.

use nightsky_theme::{Theme, mix};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows_numerics::Matrix3x2;

use super::super::gfx::{Gfx, rect};
use super::body::box_key;
use super::module::{Module, Stance, Tier};
use super::parts::{PartId, Parts, key_of};
use super::place::{Rect, SheetBox};

/// Light from above and a little to the left: a shadow drifts right by this
/// much of its drop, so the main screen's lands on stations 03 and 05.
pub(crate) const LIGHT_X: f32 = 0.9;
/// How strongly a shadow lays its colour on at strength 1.
const SHADOW_ALPHA: f32 = 0.78;
/// How round a shadow's corners are.
const SHADOW_ROUND: f32 = 6.0;
/// The thinnest face a module may have over its glass (the frost tint), over a
/// black window: the darkest a light theme's face can be under words.
const THINNEST_FACE: f32 = 0.88;
/// The contrast every run of words keeps against its own face.
const FLOOR: f32 = 4.5;

/// The deepest a shadow may lay itself on a face in `theme` (an alpha), so
/// the theme's words keep their floor over it. Over a dark face a shadow only
/// deepens the contrast of light words: as deep as it comes. Over a light face
/// it would darken the ground under dark words: only as deep as the dimmer of
/// them, the secondary text, can bear at 4.5:1 (or as it reads without the
/// shadow, if that's less).
pub(crate) fn landing_cap(theme: &Theme) -> f32 {
    use nightsky_theme::{contrast, over};
    let face = over(theme.screen, THINNEST_FACE, 0x000000);
    let keeps = |alpha: f32| {
        let ground = over(theme.start_shadow, alpha, face);
        [theme.ink, theme.soft].iter().all(|&w| contrast(w, ground) >= FLOOR.min(contrast(w, face)))
    };
    (0..=100).rev().map(|k| k as f32 / 100.0).find(|&alpha| keeps(alpha)).unwrap_or(0.0)
}

/// How strong a theme's shadows are: half as strong in a light theme, whose
/// faces and desktops a near-black shadow would stain.
fn strength(theme: &Theme) -> f32 {
    if nightsky_theme::luminance(theme.screen) > 0.4 { 0.5 } else { 1.0 }
}

/// What a module of one tier, standing one way, looks like in one theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Kit {
    /// Its rim: width (DIPs as drawn) and colour.
    pub rim: (f32, u32),
    /// Its corner ticks' colour.
    pub tick: u32,
    /// The white over its top edge, as a share.
    pub top_edge: f32,
    /// The haze over its face, under its words: colour and share. None when
    /// it stands forward.
    pub haze: (u32, f32),
    /// Its bevel: width (DIPs) and colour.
    pub bevel: (f32, u32),
    /// Its shadow: colour, drop, blur (DIPs), and how strongly it's laid on.
    pub shadow: Shadow,
    /// What its decoration's colours keep: saturation and brightness.
    pub decoration: (f32, f32),
    /// Its chip: fill, ink, and how strongly the fill is laid on.
    pub chip: (u32, u32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shadow {
    pub rgb: u32,
    pub drop: f32,
    pub blur: f32,
    pub alpha: f32,
}

/// The kit for `tier` standing `stance` in `theme` (the token table).
pub(crate) fn kit(theme: &Theme, tier: Tier, stance: Stance) -> Kit {
    let d = tier.depth();
    // The main screen's rim is the brightest; further back it sinks toward the face.
    let rest_rim = match tier {
        Tier::Main | Tier::Crown => theme.start_rim,
        Tier::Wing => mix(theme.start_rim, theme.screen, 0.45),
        Tier::Station => mix(theme.start_rim, theme.screen, 0.6),
        Tier::Rig => theme.line,
    };
    let lit = match stance {
        Stance::Rest => rest_rim,
        Stance::Forward => theme.accent,
        Stance::Call => theme.signal,
    };
    let (up, grow) = stance.lift();
    let forward = stance != Stance::Rest;
    let chip = match stance {
        Stance::Rest => (theme.raise, theme.soft, 1.0),
        Stance::Forward => (theme.accent, theme.on_accent, 1.0),
        Stance::Call => (theme.signal, nightsky_theme::readable_on(theme.signal), 1.0),
    };
    Kit {
        rim: (d.rim, lit),
        tick: lit,
        top_edge: d.top_edge,
        haze: (theme.soft, if forward { 0.0 } else { d.haze }),
        bevel: (d.bevel, mix(rest_rim, 0x000000, 0.28)),
        // Standing forward, the shadow falls further and softer.
        shadow: Shadow { rgb: theme.start_shadow, drop: d.shadow.0 + up * 1.6, blur: d.shadow.1 + up * 1.6 + (grow - 1.0) * 100.0, alpha: SHADOW_ALPHA * d.shadow.2 * strength(theme) },
        decoration: if forward { (1.0, 1.0) } else { d.decoration },
        chip,
    }
}

/// A decoration colour (a bar, a meter, a lamp, a track) as module `m` shows
/// it: less saturated and darker further back, toward the frost. Words keep
/// their own colours on every tier.
pub(crate) fn decoration(theme: &Theme, m: &Module, rgb: u32) -> u32 {
    let (sat, bright) = kit(theme, m.tier, m.stance).decoration;
    let c = |s: u32| ((rgb >> s) & 0xFF) as f32;
    let (r, g, b) = (c(16), c(8), c(0));
    let grey = 0.299 * r + 0.587 * g + 0.114 * b;
    let ch = |v: f32| ((grey + (v - grey) * sat) * bright).round().clamp(0.0, 255.0) as u32;
    (ch(r) << 16) | (ch(g) << 8) | ch(b)
}

/// The box module `m`'s shadow is cast in, before it's blurred (DIPs on the
/// sheet): its box drawn in at the sides, dropped and drifted, and reaching
/// out below its foot as far as it does past its side, so its edge, and the
/// fall-off from it, starts as near the foot as beside it.
pub(crate) fn cast(m: &Module, k: &Kit) -> Rect {
    let inset = m.tier.depth().cast;
    let r = m.rect;
    let top = if inset > 0.0 { 4.0 } else { 0.0 };
    let (drift, drop) = (k.shadow.drop * LIGHT_X, k.shadow.drop);
    let (y, bottom) = (r.y + top + drop, r.bottom() + (drift - inset));
    Rect::new(r.x + inset + drift, y, (r.w - 2.0 * inset).max(1.0), (bottom - y).max(1.0))
}

/// How much of a shadow `k` cast at `c` (before its blur) lies over the
/// point of `r` nearest to it, 0 to 1: a blurred box's cover there.
fn cover(c: Rect, r: Rect, blur: f32) -> f32 {
    let along = |lo: f32, hi: f32, from: f32, to: f32| {
        // How far the box's edge is past the nearest end of [from, to]: in, or out.
        let inside = (hi.min(to) - lo.max(from)).max(0.0);
        let d = if inside > 0.0 { -(hi.min(to) - lo.max(from)).min(hi - lo) / 2.0 } else { (from - hi).max(lo - to) };
        normal(-d / blur.max(0.01))
    };
    along(c.x, c.right(), r.x, r.right()) * along(c.y, c.bottom(), r.y, r.bottom())
}

/// The standard normal's cumulative share: how much of a Gaussian lies below `x`.
fn normal(x: f32) -> f32 {
    // Abramowitz and Stegun 7.1.26, to within 1.5e-7.
    let t = 1.0 / (1.0 + 0.327_591_1 * (x.abs() / std::f32::consts::SQRT_2));
    let erf = 1.0 - t * (0.254_829_6 + t * (-0.284_496_7 + t * (1.421_413_7 + t * (-1.453_152 + t * 1.061_405_4)))) * (-(x * x) / 2.0).exp();
    0.5 * (1.0 + erf.copysign(x))
}

/// Everything module `m`'s shadow part covers: its shadow blurred, and its bevel.
fn shadow_box(m: &Module, k: &Kit) -> Rect {
    let c = cast(m, k);
    let pad = 3.0 * k.shadow.blur + 2.0;
    let (l, t) = ((c.x - pad).min(m.rect.x - k.bevel.0 - 2.0), (c.y - pad).min(m.rect.y));
    let (r, b) = ((c.right() + pad).max(m.rect.right() + k.bevel.0 + 2.0), (c.bottom() + pad).max(m.rect.bottom() + k.bevel.0 + 2.0));
    Rect::new(l.floor(), t.floor(), (r - l).ceil(), (b - t).ceil())
}

fn meets(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

fn bounds(points: &[(f32, f32)]) -> Rect {
    let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in points {
        (l, t, r, b) = (l.min(x), t.min(y), r.max(x), b.max(y));
    }
    Rect::new(l, t, (r - l).max(0.0), (b - t).max(0.0))
}

/// The modules behind `m` (before it in `behind`) its shadow lands on.
fn landing<'a>(m: &Module, k: &Kit, behind: &'a [Module]) -> Vec<&'a Module> {
    let reach = shadow_box(m, k);
    behind.iter().filter(|o| !o.is_whole() && o.tier != Tier::Rig && meets(reach, bounds(&o.outline))).collect()
}

/// Module `m`'s shadow, blurred, in a picture over `area` (DIPs on the sheet).
fn shadow_picture(g: &Gfx, m: &Module, k: &Kit, area: Rect) -> Option<ID2D1Bitmap1> {
    let c = cast(m, k);
    g.blurred(area.w, area.h, k.shadow.blur, |g| {
        g.transform(Matrix3x2::translation(-area.x, -area.y));
        g.fill_round(rect(c.x, c.y, c.w, c.h), SHADOW_ROUND, k.shadow.rgb, k.shadow.alpha);
    })
}

/// Module `m`'s blurred shadow, made once for what it depends on and kept:
/// what lands on each module behind and its own shadow part use the same.
fn shadow_kept(parts: &mut Parts, g: &Gfx, b: &SheetBox, m: &Module, k: &Kit) -> Option<ID2D1Bitmap1> {
    let (c, area) = (cast(m, k), shadow_box(m, k));
    let key = key_of(&(box_key(g, b), [c.x, c.y, c.w, c.h, area.x, area.y, area.w, area.h, k.shadow.blur, k.shadow.alpha].map(f32::to_bits), k.shadow.rgb));
    if let Some(p) = parts.shadow_picture(m.id, key) {
        return Some(p);
    }
    let p = shadow_picture(g, m, k, area)?;
    parts.keep_shadow_picture(m.id, key, p.clone());
    Some(p)
}

/// Draws every module's shadow part, under its face: its shadow, cut where it
/// meets the modules behind (they draw it themselves), and its bevel. Each is
/// drawn once, and again only when its module stands differently or moves on
/// the sheet. And works out what each module receives from those in front.
pub(crate) fn shadows(parts: &mut Parts, g: &Gfx, b: &SheetBox, mods: &[Module]) -> bool {
    let bk = box_key(g, b);
    let mut drawn = false;
    for (i, m) in mods.iter().enumerate() {
        let id = PartId::Shadow(m.id);
        if m.tier == Tier::Rig {
            parts.drop_part(id);
            continue;
        }
        let k = kit(&g.theme, m.tier, m.stance);
        let area = shadow_box(m, &k);
        let behind = landing(m, &k, &mods[..i]);
        let side = m.side(b.sheet.w);
        let outline_key = |o: &[(f32, f32)]| o.iter().map(|p| (p.0.to_bits(), p.1.to_bits())).collect::<Vec<_>>();
        let key = key_of(&(bk, outline_key(&m.outline), m.stance, side.to_bits(), behind.iter().map(|o| outline_key(&o.outline)).collect::<Vec<_>>()));
        if !parts.stale(g, id, area, key) {
            parts.set(g, id, area, key, |_| {});
            continue;
        }
        if parts.waits(id) {
            parts.set(g, id, area, key, |_| {});
            continue;
        }
        let Some(picture) = shadow_kept(parts, g, b, m, &k) else { continue };
        // Light falls from above: no shadow shows above its module's top edge,
        // where its blur would otherwise bleed up into the gap over it.
        let top = area.y.max(m.rect.y);
        let mut cut = vec![vec![(area.x, top), (area.right(), top), (area.right(), area.bottom()), (area.x, area.bottom())]];
        cut.extend(behind.iter().map(|o| o.outline.clone()));
        let face_out = vec![cut[0].clone(), m.outline.clone()];
        let (t, bevel_rgb) = k.bevel;
        let body: Vec<(f32, f32)> = m.outline.iter().map(|&(x, y)| (x + t * side, y + t)).collect();
        drawn |= parts.set(g, id, area, key, |g| {
            // Cut where it meets a module behind, which draws it itself.
            if let Some(mask) = g.polygons(&cut) {
                g.push_shape(&mask);
                g.picture(&picture, rect(area.x, area.y, area.w, area.h), 1.0);
                g.pop_shape();
            }
            // The slab's lower side and its side toward the middle, in shade, past the face.
            if let (Some(mask), Some(slab)) = (g.polygons(&face_out), g.polygon(&body)) {
                g.push_shape(&mask);
                g.fill(&slab, bevel_rgb, 1.0);
                g.pop_shape();
            }
        });
    }
    drawn
}

/// What lands on module `r` from the modules in front of it (after it in
/// `mods`): their shadows, blurred, over its box (DIPs on the sheet), or
/// none. Each lands just as it falls on the desktop beside, so it runs on
/// without a step, unless that's deeper than the theme's words can bear
/// ([`landing_cap`]): then it's lightened to that, where it's deepest.
/// Made once and kept by the parts while nothing it depends on changes.
pub(crate) fn landed(parts: &mut Parts, g: &Gfx, b: &SheetBox, mods: &[Module]) {
    let bk = box_key(g, b);
    for (i, r) in mods.iter().enumerate() {
        let casters: Vec<(&Module, Kit)> = mods[i + 1..].iter().filter(|c| c.tier != Tier::Rig).map(|c| (c, kit(&g.theme, c.tier, c.stance))).filter(|(c, k)| landing(c, k, std::slice::from_ref(r)).len() == 1).collect();
        let key = key_of(&(bk, r.rect.x.to_bits(), r.rect.y.to_bits(), r.rect.w.to_bits(), r.rect.h.to_bits(), casters.iter().map(|(c, k)| (c.id, cast(c, k).x.to_bits(), cast(c, k).y.to_bits(), cast(c, k).w.to_bits(), cast(c, k).h.to_bits(), k.shadow.blur.to_bits())).collect::<Vec<_>>()));
        // Not yet, for a module the open hasn't let in: it's drawn when it is.
        if parts.landed_key(r.id) == Some(key) || parts.waits(PartId::Face(r.id)) {
            continue;
        }
        let picture = if casters.is_empty() {
            None
        } else {
            let cap = landing_cap(&g.theme);
            let pictures: Vec<(ID2D1Bitmap1, Rect, f32)> = casters
                .iter()
                .filter_map(|(c, k)| {
                    let deepest = k.shadow.alpha * cover(cast(c, k), r.rect, k.shadow.blur);
                    let depth = if deepest > cap { cap / deepest } else { 1.0 };
                    shadow_kept(parts, g, b, c, k).map(|p| (p, shadow_box(c, k), depth))
                })
                .collect();
            let area = r.rect;
            g.offscreen(area.w, area.h, |g| {
                g.transform(Matrix3x2::translation(-area.x, -area.y));
                for (p, at, depth) in &pictures {
                    g.picture(p, rect(at.x, at.y, at.w, at.h), *depth);
                }
            })
        };
        parts.set_landed(r.id, key, picture);
    }
}

/// Draws what lands on module `m` from those in front (`landed`, from
/// [`Parts::landed`]) into its face, in its layout: over its background,
/// under its words, inside its outline.
pub(crate) fn received(g: &Gfx, m: &Module, landed: Option<&ID2D1Bitmap1>) {
    let Some(picture) = landed else { return };
    #[cfg(test)]
    if !RECEIVE.with(std::cell::Cell::get) {
        return;
    }
    let Some(shape) = g.polygon(&m.layout_outline()) else { return };
    let at = m.layout();
    g.push_shape(&shape);
    g.picture(picture, rect(at.x, at.y, at.w, at.h), 1.0);
    g.pop_shape();
}

/// Draws the glow round each module's rim, once: shown only while something
/// lights it (the line's as typing does; every one in the power-on's lock-on
/// pulse).
pub(crate) fn glows(parts: &mut Parts, g: &Gfx, b: &SheetBox, mods: &[Module]) -> bool {
    let bk = box_key(g, b);
    let mut drawn = false;
    // Calm never lights it: never drawn.
    if super::super::motion::calm() {
        for m in mods {
            parts.drop_part(PartId::Glow(m.id));
        }
        return false;
    }
    for m in mods.iter().filter(|m| !m.is_whole()) {
        let pad = 18.0;
        let area = Rect::new(m.rect.x - pad, m.rect.y - pad, m.rect.w + 2.0 * pad, m.rect.h + 2.0 * pad);
        let id = PartId::Glow(m.id);
        let key = key_of(&(bk, m.outline.iter().map(|p| (p.0.to_bits(), p.1.to_bits())).collect::<Vec<_>>()));
        if !parts.stale(g, id, area, key) || parts.waits(id) {
            parts.set(g, id, area, key, |_| {});
            continue;
        }
        let accent = g.theme.accent;
        let Some(picture) = g.blurred(area.w, area.h, 6.0, |g| {
            g.transform(Matrix3x2::translation(-area.x, -area.y));
            if let Some(shape) = g.polygon(&m.outline) {
                g.stroke(&shape, accent, 0.9, 4.0);
            }
        }) else {
            continue;
        };
        drawn |= parts.set(g, id, area, key, |g| g.picture(&picture, rect(area.x, area.y, area.w, area.h), 1.0));
    }
    drawn
}

#[cfg(test)]
thread_local! {
    /// Whether modules draw what lands on them: a test turns it off to see a face without.
    pub(crate) static RECEIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}
