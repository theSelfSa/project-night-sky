//! Depth from the pointer: near things move more than far
//! things. Lively, with the pointer over the sheet, each module moves as a
//! whole toward the pointer at its tier's rate (posts and beam back the other
//! way, stations and pylons not at all, wings 2, the main screen 5, the crown
//! 6 DIPs at full throw across), its shadow the other way, as if the light
//! followed. What belongs to a module rides with it: its parts (its group)
//! and the ends of the leaders that join it, which follow it standing forward
//! too.
//!
//! Words never travel at rest: when the pointer's springs land, every offset
//! is whole device pixels, so text lands sharp. Each tier's is built on the
//! one behind it, a step of whole pixels toward none, so no two tiers move
//! apart or together further than their rates say: a gap never closes.
//! Calm has none.

use super::module::{ModId, Module, Tier, stand};
use super::parts::{Look, PartId};
use super::rig::{Leader, Ride, Rig, leader_spans};

/// How far a shadow moves against the pointer at full throw (DIPs), by tier.
pub(crate) fn shadow_rate(tier: Tier) -> f32 {
    match tier {
        Tier::Rig => 0.0,
        Tier::Station => 1.0,
        Tier::Wing => 2.0,
        Tier::Main | Tier::Crown => 3.0,
    }
}

/// Up and down moves this share of across, for the shadows as for the modules.
const UPRIGHT: f32 = 0.6;

/// Where `tier` stands at `throw` (the pointer, -1 to 1 across and up and
/// down from the sheet's middle), in DIPs; cut to whole pixels at `scale`
/// once the springs have landed.
pub(crate) fn offset(tier: Tier, throw: (f32, f32), landed: bool, scale: f32) -> (f32, f32) {
    let rate = |t: Tier| t.depth().parallax;
    if !landed || tier == Tier::Rig || tier == Tier::Station {
        let (rx, ry) = rate(tier);
        return round((rx * throw.0, ry * throw.1), landed, scale);
    }
    // Back to front from the stations, which stand still: each tier a whole
    // number of pixels on from the one behind it, never more than their
    // rates differ by.
    let mut at = (0.0, 0.0);
    let mut behind = rate(Tier::Station);
    for t in [Tier::Wing, Tier::Main, Tier::Crown] {
        let r = rate(t);
        let step = round(((r.0 - behind.0) * throw.0, (r.1 - behind.1) * throw.1), true, scale);
        at = (at.0 + step.0, at.1 + step.1);
        if t == tier {
            break;
        }
        behind = r;
    }
    at
}

/// Cut to whole pixels at `scale`, toward none, once landed.
fn round((x, y): (f32, f32), landed: bool, scale: f32) -> (f32, f32) {
    if landed { ((x * scale).trunc() / scale, (y * scale).trunc() / scale) } else { (x, y) }
}

/// How far point `p` of module `m` has moved: the module's parallax, and,
/// when it's `stood` (out of Calm), its lift and grow while it stands forward.
fn follow(m: &Module, stood: Option<Look>, p: (f32, f32), throw: (f32, f32), landed: bool, scale: f32) -> (f32, f32) {
    let (x, y) = if throw == (0.0, 0.0) { (0.0, 0.0) } else { offset(m.tier, throw, landed, scale) };
    let Some(l) = stood else {
        return (x, y);
    };
    let (cx, cy) = (m.rect.x + m.rect.w / 2.0, m.rect.y + m.rect.h / 2.0);
    // A point on an edge stays on it as the module grows: an end on its top
    // or foot moves only as that edge does (up or down), one on a side only
    // as the side does (across), so a leader keeps to its gap.
    let on_side = (p.0 - m.rect.x).abs() < 1.0 || (p.0 - m.rect.right()).abs() < 1.0;
    let on_end = (p.1 - m.rect.y).abs() < 1.0 || (p.1 - m.rect.bottom()).abs() < 1.0;
    let gx = if on_end && !on_side { 0.0 } else { (p.0 - cx) * (l.scale - 1.0) };
    let gy = if on_side && !on_end { 0.0 } else { (p.1 - cy) * (l.scale - 1.0) };
    (x + gx + l.dx, y + gy + l.dy)
}

/// The looks parallax lays over the sheet at `throw`: each module's offset,
/// its shadow's against it, the rig pieces riding as they ride, and each
/// leader's segments moved and cut so their ends stay on their modules
/// (standing forward too, when `standing`). With no throw only the riding
/// pieces and the leaders' cuts.
pub(crate) fn looks(mods: &[Module], rig: &Rig, throw: (f32, f32), landed: bool, scale: f32, standing: bool) -> Vec<(PartId, Look)> {
    let find = |m| mods.iter().find(|x| x.id == m);
    let stood: Vec<(ModId, Look)> = if standing { stand(mods) } else { Vec::new() };
    let stood = |m: &Module| stood.iter().find(|(id, _)| *id == m.id).map(|(_, l)| *l);
    let mut out = Vec::new();
    if throw != (0.0, 0.0) {
        for m in mods {
            let (x, y) = offset(m.tier, throw, landed, scale);
            out.push((PartId::Module(m.id), Look::moved(x, y)));
            let s = shadow_rate(m.tier);
            // Against the pointer, and against its module, whose group carries it.
            let (sx, sy) = round((-s * throw.0, -s * throw.1 * UPRIGHT), landed, scale);
            out.push((PartId::Shadow(m.id), Look::moved(sx, sy)));
        }
    }
    for p in &rig.pieces {
        let (x, y) = match p.ride {
            Ride::Back if throw != (0.0, 0.0) => offset(Tier::Rig, throw, landed, scale),
            _ => (0.0, 0.0),
        };
        if (x, y) != (0.0, 0.0) {
            out.push((PartId::Rig(p.id), Look::moved(x, y)));
        }
    }
    for l in &rig.leaders {
        let pts = l.route.points();
        let end = |m: Option<_>, p: Option<&(f32, f32)>| m.and_then(find).zip(p).map_or((0.0, 0.0), |(m, p)| follow(m, stood(m), *p, throw, landed, scale));
        out.extend(leader(l, end(l.from, pts.first()), end(l.to, pts.last())));
    }
    out
}

/// A leader's segments with its first end on `from`'s offset and its last on
/// `to`'s: each moved with the end it's anchored at and cut to meet the next.
fn leader(l: &Leader, from: (f32, f32), to: (f32, f32)) -> Vec<(PartId, Look)> {
    leader_spans(l, from, to).into_iter().enumerate().map(|(s, (moved, clip))| (PartId::Lead(l.first.saturating_add(s as u8)), Look { dx: moved.0, dy: moved.1, clip, ..Look::default() })).collect()
}

/// As the modules show at `throw` (landed, at `scale`), each standing as its
/// stance says (Lively): the tightest gap between any two of them, and how far
/// the furthest stands outside `frame` (riding with the rig), in DIPs. A test's
/// measure of the spacing in every state.
#[cfg(test)]
pub(crate) fn tightest(mods: &[Module], rig: &Rig, frame: super::place::Rect, throw: (f32, f32), scale: f32) -> (f32, f32) {
    use std::collections::HashMap;
    let mut at: HashMap<PartId, Look> = HashMap::new();
    for (id, l) in super::react::standing(mods) {
        at.insert(id, l);
    }
    for (id, l) in looks(mods, rig, throw, true, scale, true) {
        let e = at.entry(id).or_default();
        *e = e.then(l);
    }
    let shown: Vec<(f32, f32, f32, f32)> = mods
        .iter()
        .map(|m| {
            let o = m.outline_at(at.get(&PartId::Module(m.id)).copied().unwrap_or_default());
            o.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(l, t, r, b), p| (l.min(p.0), t.min(p.1), r.max(p.0), b.max(p.1)))
        })
        .collect();
    let mut gap = f32::MAX;
    for (i, a) in shown.iter().enumerate() {
        for b in &shown[i + 1..] {
            gap = gap.min((b.0 - a.2).max(a.0 - b.2).max(b.1 - a.3).max(a.1 - b.3));
        }
    }
    let (fx, fy) = offset(Tier::Rig, throw, true, scale);
    let (l, t, r, b) = (frame.x + fx, frame.y + fy, frame.right() + fx, frame.bottom() + fy);
    let outside = shown.iter().fold(f32::MIN, |o, s| o.max(l - s.0).max(t - s.1).max(s.2 - r).max(s.3 - b));
    (gap, outside)
}
