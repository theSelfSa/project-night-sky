//! Start's rig: the quiet structure that carries the modules, and the lines
//! that connect them.
//!
//! - **Pieces:** posts, the beam, hangers, pylons, collars and clamps, in dark
//!   metal with a hairline channel and bolts. Each is drawn once,
//!   and lies just under or just over a module it names.
//! - **Routes:** polylines from node to node, through the gaps between the
//!   modules, never over a face: [`check`] rejects one that crosses a face.
//! - **Tracers:** a small glow moved along a route by a cue
//!   ([`super::style::Cue::along`]), power arriving or a notice running.
//! - **Leaders:** a lit line along a route, one sprite per straight segment,
//!   revealed segment by segment by one cue ([`leader_cues`]).

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::super::gfx::{Gfx, rect};
use super::body::box_key;
use super::module::{ModId, Module, inside};
use super::parts::{Look, PartId, Parts, key_of};
use super::place::{Rect, SheetBox};
use super::style::Cue;
use super::super::motion::Preset;

/// Where a rig piece lies: just under module `at`'s shadow, or just over its
/// face (`over`). `n` tells pieces at one place apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RigId {
    pub at: ModId,
    pub over: bool,
    pub n: u8,
}

/// What a piece is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    /// A metal bar: a post, the beam, a hanger, a pylon. Its channel runs along it.
    Bar,
    /// A collar or a clamp: a short block gripping a module's edge.
    Collar,
}

/// How a piece follows the pointer: with the back of the rig (posts, beam,
/// hangers: away from it), or still (it stands on the dock: pylons, collars).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Ride {
    Back,
    Still,
}

/// One rig piece, as a style describes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Piece {
    pub id: RigId,
    pub rect: Rect,
    pub kind: Kind,
    pub ride: Ride,
}

impl Piece {
    pub(crate) fn new(id: RigId, rect: Rect, kind: Kind) -> Self {
        Self { id, rect, kind, ride: Ride::Back }
    }

    /// Following the pointer as `ride` says.
    pub(crate) fn riding(self, ride: Ride) -> Self {
        Self { ride, ..self }
    }
}

/// Most points a route has.
const MOST: usize = 8;

/// A polyline from node to node, its corners in order (DIPs on the sheet).
/// Fixed in size, so a cue can carry one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Route {
    points: [(f32, f32); MOST],
    n: u8,
}

impl Route {
    /// Through `points`, the first `MOST` of them.
    pub(crate) fn new(points: &[(f32, f32)]) -> Self {
        let mut p = [(0.0, 0.0); MOST];
        let n = points.len().min(MOST);
        p[..n].copy_from_slice(&points[..n]);
        Self { points: p, n: n as u8 }
    }

    pub(crate) fn points(&self) -> &[(f32, f32)] {
        &self.points[..usize::from(self.n)]
    }

    /// Its straight pieces, in order.
    pub(crate) fn segments(&self) -> impl Iterator<Item = ((f32, f32), (f32, f32))> + '_ {
        self.points().windows(2).map(|w| (w[0], w[1]))
    }

    pub(crate) fn length(&self) -> f32 {
        self.segments().map(|(a, b)| (b.0 - a.0).hypot(b.1 - a.1)).sum()
    }

    /// Where it is `t` (0 to 1) of the way along, by length.
    pub(crate) fn at(&self, t: f32) -> (f32, f32) {
        let mut left = self.length() * t.clamp(0.0, 1.0);
        let mut last = self.points().first().copied().unwrap_or_default();
        for (a, b) in self.segments() {
            let len = (b.0 - a.0).hypot(b.1 - a.1);
            if left <= len && len > 0.0 {
                let f = left / len;
                return (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
            }
            left -= len;
            last = b;
        }
        last
    }

    /// Each segment's share of the way: where along the whole it starts and ends (0 to 1).
    pub(crate) fn spans(&self) -> Vec<(f32, f32)> {
        let total = self.length().max(f32::EPSILON);
        let mut from = 0.0;
        self.segments()
            .map(|(a, b)| {
                let to = from + (b.0 - a.0).hypot(b.1 - a.1) / total;
                let span = (from, to);
                from = to;
                span
            })
            .collect()
    }
}

/// A lit line along a route, drawn as one part a segment, from `Lead(first)`
/// on, joining module `from` (its first end) to `to` (its last): under
/// parallax each end stays on its module.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Leader {
    pub route: Route,
    pub first: u8,
    /// In signal, for something that needs you; else accent.
    pub warn: bool,
    pub from: Option<ModId>,
    pub to: Option<ModId>,
}

/// A style's rig: its pieces, leaders and the routes its tracers run.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Rig {
    pub pieces: Vec<Piece>,
    pub leaders: Vec<Leader>,
    /// The routes tracers run, `Tracer(k)` along the k-th.
    pub tracers: Vec<Route>,
}

/// The posts' width, at the sheet's ends.
pub(crate) const POST: f32 = 6.0;

/// The rig's frame: inside the posts at the sheet's ends, down to the
/// sheet's foot, and up to the window's top, the margin over the sheet where
/// the crown may rise. A module standing forward stays inside it.
pub(crate) fn frame(b: &SheetBox) -> Rect {
    Rect::new(POST, -super::MARGIN, b.sheet.w - 2.0 * POST, b.sheet.h + super::MARGIN)
}

/// How far a route's ends may lie on a module: where it meets it.
const END: f32 = 1.5;

/// The first module whose face a route crosses: a route runs only through
/// the gaps, touching a module only at its ends.
pub(crate) fn crosses(route: &Route, mods: &[Module]) -> Option<ModId> {
    let total = route.length();
    let steps = (total / 1.0).ceil().max(1.0) as usize;
    for k in 0..=steps {
        let along = total * k as f32 / steps as f32;
        if along < END || along > total - END {
            continue;
        }
        let p = route.at(along / total.max(f32::EPSILON));
        if let Some(m) = mods.iter().find(|m| !m.is_whole() && inside(&m.outline, p)) {
            return Some(m.id);
        }
    }
    None
}

/// Every route in `rig` (leaders' and tracers') that crosses a module's face,
/// with the module.
pub(crate) fn check(rig: &Rig, mods: &[Module]) -> Vec<(Route, ModId)> {
    rig.leaders.iter().map(|l| l.route).chain(rig.tracers.iter().copied()).filter_map(|r| crosses(&r, mods).map(|m| (r, m))).collect()
}

/// A tracer's size: a soft dot of light.
pub(crate) const TRACER: f32 = 12.0;
/// A leader's width, and its end dots.
const LEAD_W: f32 = 1.5;
const DOT: f32 = 2.6;

/// How far a leader's segment moves, and how it's cut (left, top, right, bottom).
pub(crate) type Span = ((f32, f32), (f32, f32, f32, f32));

/// How much longer a leader's segment is drawn than it stands, at each end:
/// room for its ends to follow modules apart, under parallax (7 DIPs at most
/// between tiers) and while one stands forward (a wide module grown 4% moves
/// a point well off its middle by up to about 20).
const SLACK: f32 = 28.0;

fn across(a: (f32, f32), z: (f32, f32)) -> bool {
    (z.0 - a.0).abs() >= (z.1 - a.1).abs()
}

/// The box a leader's segment is drawn in: its line and end dots, and slack
/// along it.
pub(crate) fn segment_box(a: (f32, f32), z: (f32, f32)) -> Rect {
    let pad = DOT + 1.0;
    let (ax, ay) = if across(a, z) { (pad + SLACK, pad) } else { (pad, pad + SLACK) };
    let (l, t) = (a.0.min(z.0) - ax, a.1.min(z.1) - ay);
    Rect::new(l, t, (a.0.max(z.0) + ax) - l, (a.1.max(z.1) + ay) - t)
}

/// Each segment of `l` with its first end on offset `from` (DIPs) and its
/// last on `to`: how far its part moves, and the cut that leaves just the
/// line between its ends as they stand, end dots and all. A corner takes its
/// across place from the upright segment it joins and its upright place from
/// the one across; the last segment moves with `to`, the others with `from`.
pub(crate) fn leader_spans(l: &Leader, from: (f32, f32), to: (f32, f32)) -> Vec<Span> {
    let pts = l.route.points();
    let n = pts.len();
    if n < 2 {
        return Vec::new();
    }
    let segs = n - 1;
    let owner = |k: usize| if k + 1 == segs { to } else { from };
    // Where each point stands now.
    let moved: Vec<(f32, f32)> = (0..n)
        .map(|i| {
            if i == 0 {
                return (pts[0].0 + from.0, pts[0].1 + from.1);
            }
            if i + 1 == n {
                return (pts[i].0 + to.0, pts[i].1 + to.1);
            }
            let (before, after) = (i - 1, i);
            let (x_from, y_from) = if across(pts[before], pts[i]) { (owner(after), owner(before)) } else { (owner(before), owner(after)) };
            (pts[i].0 + x_from.0, pts[i].1 + y_from.1)
        })
        .collect();
    (0..segs)
        .map(|k| {
            let (a, z) = (pts[k], pts[k + 1]);
            let at = segment_box(a, z);
            let t = owner(k);
            let (ma, mz) = (moved[k], moved[k + 1]);
            let end = |i: usize| if i == 0 || i + 1 == n { DOT + 1.0 } else { LEAD_W / 2.0 };
            let clip = if across(a, z) {
                let (lo, hi) = if ma.0 <= mz.0 { (ma.0 - end(k), mz.0 + end(k + 1)) } else { (mz.0 - end(k + 1), ma.0 + end(k)) };
                ((lo - (at.x + t.0)).max(0.0), 0.0, ((at.right() + t.0) - hi).max(0.0), 0.0)
            } else {
                let (lo, hi) = if ma.1 <= mz.1 { (ma.1 - end(k), mz.1 + end(k + 1)) } else { (mz.1 - end(k + 1), ma.1 + end(k)) };
                (0.0, (lo - (at.y + t.1)).max(0.0), 0.0, ((at.bottom() + t.1) - hi).max(0.0))
            };
            (t, clip)
        })
        .collect()
}

fn d2d(r: Rect) -> D2D_RECT_F {
    rect(r.x, r.y, r.w, r.h)
}

/// Draws the rig's pieces, its leaders segment by segment and its tracers'
/// dots, each once. Routes that cross a face are left out, and said so.
pub(crate) fn draw(parts: &mut Parts, g: &Gfx, b: &SheetBox, rig: &Rig, mods: &[Module]) -> bool {
    let k = box_key(g, b);
    let tk = g.theme.clone();
    let mut drawn = false;
    let bad = check(rig, mods);
    if !bad.is_empty() {
        crate::log::warn(format!("Start's rig: routes over a module's face left out: {bad:?}"));
    }
    let fine = |r: &Route| !bad.iter().any(|(x, _)| x == r);
    for p in &rig.pieces {
        let r = p.rect;
        drawn |= parts.set(g, PartId::Rig(p.id), r, key_of(&(k, p.kind, r.x.to_bits(), r.y.to_bits(), r.w.to_bits(), r.h.to_bits())), |g| match p.kind {
            Kind::Bar => {
                g.fill_round(d2d(r), 0.0, tk.machine, 1.0);
                g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, tk.line_strong, 1.0, 1.0);
                // The hairline channel along it, accent at 22%, and its bolts.
                let along = r.h >= r.w;
                let (from, to) = if along { ((r.x + r.w / 2.0, r.y + 3.0), (r.x + r.w / 2.0, r.bottom() - 3.0)) } else { ((r.x + 3.0, r.y + r.h / 2.0), (r.right() - 3.0, r.y + r.h / 2.0)) };
                g.line(from, to, tk.accent, 0.22, 1.0);
                let len = if along { r.h } else { r.w };
                let mut at = 11.0;
                while at < len - 6.0 && r.w.min(r.h) >= 8.0 {
                    let (x, y) = if along { (r.x + r.w / 2.0 - 3.0, r.y + at) } else { (r.x + at, r.y + r.h / 2.0 - 3.0) };
                    g.circle(x, y, 1.6, tk.bolt, 1.0);
                    at += 22.0;
                }
            }
            Kind::Collar => {
                g.fill_round(d2d(r), 1.0, tk.raise, 1.0);
                g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 1.0, tk.line_strong, 1.0, 1.0);
                g.line((r.x + 4.0, r.y + r.h / 2.0), (r.right() - 4.0, r.y + r.h / 2.0), tk.accent, 0.22, 1.0);
            }
        });
    }
    for l in rig.leaders.iter().filter(|l| fine(&l.route)) {
        let ink = if l.warn { tk.signal } else { tk.accent };
        let last = l.route.segments().count().saturating_sub(1);
        for (s, (a, z)) in l.route.segments().enumerate() {
            let at = segment_box(a, z);
            let id = PartId::Lead(l.first.saturating_add(s as u8));
            drawn |= parts.set(g, id, at, key_of(&(k, ink, a.0.to_bits(), a.1.to_bits(), z.0.to_bits(), z.1.to_bits(), s == 0, s == last)), |g| {
                // The whole length of its box, slack and all: cut to its ends as they stand.
                let (p, q) = if across(a, z) { ((at.x, a.1), (at.right(), a.1)) } else { ((a.0, at.y), (a.0, at.bottom())) };
                g.line(p, q, ink, 1.0, LEAD_W);
                if s == 0 {
                    g.circle(a.0, a.1, DOT, ink, 1.0);
                }
                if s == last {
                    g.circle(z.0, z.1, DOT, ink, 1.0);
                }
            });
        }
    }
    for (n, route) in rig.tracers.iter().enumerate().filter(|(_, r)| fine(r)) {
        let (x, y) = route.at(0.0);
        let at = Rect::new(x - TRACER / 2.0, y - TRACER / 2.0, TRACER, TRACER);
        drawn |= parts.set(g, PartId::Tracer(n as u8), at, key_of(&(k, n)), |g| {
            for (radius, alpha) in [(6.0, 0.18), (4.0, 0.35), (2.2, 1.0)] {
                g.circle(x, y, radius, tk.accent, alpha);
            }
            g.circle(x, y, 1.1, 0xFFFFFF, 0.9);
        });
    }
    drawn
}

/// How leader `l` is revealed: segment by segment, each only once the one
/// before it is all shown, on one spring from `delay` ms. Light: in Calm it
/// is simply there.
pub(crate) fn leader_cues(l: &Leader, preset: Preset, delay: f32) -> Vec<Cue> {
    l.route
        .segments()
        .zip(l.route.spans())
        .enumerate()
        .map(|(s, ((a, z), span))| {
            let at = segment_box(a, z);
            let hidden = Look { clip: hide_from(a, z, at), ..Look::default() };
            Cue::new(PartId::Lead(l.first.saturating_add(s as u8)), hidden, Look::default(), preset).after(delay).span(span).light()
        })
        .collect()
}

/// The cut that hides a segment from `a` to `z` drawn in `at`: everything
/// but its start, so revealing runs from `a` toward `z`.
fn hide_from(a: (f32, f32), z: (f32, f32), at: Rect) -> (f32, f32, f32, f32) {
    if across(a, z) {
        if z.0 >= a.0 { (0.0, 0.0, at.w, 0.0) } else { (at.w, 0.0, 0.0, 0.0) }
    } else if z.1 >= a.1 {
        (0.0, 0.0, 0.0, at.h)
    } else {
        (0.0, at.h, 0.0, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_is_measured_and_walked_by_length() {
        let r = Route::new(&[(0.0, 0.0), (30.0, 0.0), (30.0, 10.0)]);
        assert_eq!(r.length(), 40.0);
        assert_eq!(r.at(0.0), (0.0, 0.0));
        assert_eq!(r.at(0.5), (20.0, 0.0));
        assert_eq!(r.at(0.875), (30.0, 5.0));
        assert_eq!(r.at(1.0), (30.0, 10.0));
        assert_eq!(r.spans(), vec![(0.0, 0.75), (0.75, 1.0)]);
    }
}
