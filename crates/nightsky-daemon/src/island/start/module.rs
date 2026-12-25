//! Start's modules: the separate pieces a style's sheet is made of. Each
//! stands at a depth (its tier), in a material, and holds its own parts. On
//! screen a module is a group in Windows' compositor, so one look moves, scales, fades or cuts all its parts together, and the
//! blurred glass behind is cut to the modules' outlines: the gaps between
//! them show the desktop sharp.
//!
//! A style that describes no modules is one module as large as the sheet,
//! [`Module::whole`]: today's slab, drawn exactly as before.

use nightsky_theme::Form;

use super::super::gfx::Mat;
use super::body;
use super::parts::{Look, PartId};
use super::place::{Rect, SheetBox};

/// A module's number in its style. Its face is [`PartId::Face`] of the same
/// number, and a look on [`PartId::Module`] of it moves the whole module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct ModId(pub u8);

/// How far back a module stands, back to front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Tier {
    /// The rig: posts, beam, hangers, pylons and clamps. Opaque metal, no glass.
    Rig,
    /// Tier 1, furthest back of the faces: the stations along the dock.
    Station,
    /// Tier 2: the wings.
    Wing,
    /// Tier 3, the hero: the main screen.
    Main,
    /// Tier 3, in front of everything: the crown.
    Crown,
}

/// Windows' own blur behind a window (σ, DIPs): the host backdrop blurs this
/// much and no less (measured).
pub(crate) const FLOOR_BLUR: f32 = 23.7;

/// What makes a tier read near or far, at rest and in motion: the token table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Depth {
    /// Size by distance: the module's draw scale.
    pub scale: f32,
    /// The glass's blur behind the face (σ, DIPs), never under [`FLOOR_BLUR`].
    pub blur: f32,
    /// The haze laid on the face under its words, as a share.
    pub haze: f32,
    /// Decoration's saturation and brightness, against the main screen's.
    pub decoration: (f32, f32),
    /// The bevel showing the slab's lower and inner sides (DIPs).
    pub bevel: f32,
    /// Shadow drop, blur (DIPs) and strength.
    pub shadow: (f32, f32, f32),
    /// How far the shadow's shape is drawn in from the face's sides (its top
    /// too, by 4): a hero's shadow sits under it, not round it.
    pub cast: f32,
    /// Rim width (DIPs), and the top-lit edge's white (a share).
    pub rim: f32,
    pub top_edge: f32,
    /// How far the module follows the pointer at full throw, across and up and
    /// down (DIPs).
    pub parallax: (f32, f32),
}

impl Tier {
    /// Its tokens (with the main screen's blur at Windows' floor: the design's
    /// 18/28/36 became 23.7/28/36).
    pub(crate) const fn depth(self) -> Depth {
        match self {
            Tier::Rig => Depth { scale: 1.0, blur: 0.0, haze: 0.0, decoration: (1.0, 1.0), bevel: 0.0, shadow: (0.0, 0.0, 0.0), cast: 0.0, rim: 1.0, top_edge: 0.0, parallax: (-1.0, -0.6) },
            Tier::Station => Depth { scale: 0.95, blur: 36.0, haze: 0.09, decoration: (0.55, 0.78), bevel: 1.5, shadow: (8.0, 12.0, 0.6), cast: 0.0, rim: 1.0, top_edge: 0.025, parallax: (0.0, 0.0) },
            Tier::Wing => Depth { scale: 0.97, blur: 28.0, haze: 0.045, decoration: (0.72, 0.88), bevel: 2.0, shadow: (16.0, 20.0, 0.8), cast: 0.0, rim: 1.0, top_edge: 0.045, parallax: (2.0, 1.2) },
            Tier::Main => Depth { scale: 1.0, blur: FLOOR_BLUR, haze: 0.0, decoration: (1.0, 1.0), bevel: 3.0, shadow: (22.0, 18.0, 0.95), cast: 10.0, rim: 1.5, top_edge: 0.07, parallax: (5.0, 3.0) },
            Tier::Crown => Depth { scale: 1.0, blur: FLOOR_BLUR, haze: 0.0, decoration: (1.0, 1.0), bevel: 2.5, shadow: (10.0, 8.0, 0.85), cast: 10.0, rim: 1.0, top_edge: 0.045, parallax: (6.0, 3.6) },
        }
    }

    /// Which blurred pane its glass is cut into: 0 is Windows' own backdrop
    /// (the main screen and the crown), 1 and 2 are more blurred (the wings,
    /// the stations). The rig has none.
    pub(crate) const fn pane(self) -> Option<usize> {
        match self {
            Tier::Rig => None,
            Tier::Main | Tier::Crown => Some(0),
            Tier::Wing => Some(1),
            Tier::Station => Some(2),
        }
    }

    /// The blur its pane adds over Windows' own (σ, DIPs): Gaussian blurs add
    /// in quadrature, so √(blur² − floor²).
    pub(crate) fn extra_blur(self) -> f32 {
        let blur = self.depth().blur;
        (blur * blur - FLOOR_BLUR * FLOOR_BLUR).max(0.0).sqrt()
    }
}

/// How a module stands: at rest, forward (it has the focus) or forward for a
/// call. Standing forward is told two ways. Its light, which Calm keeps too:
/// the rim and chip turn accent (signal for a call), the haze clears and the
/// shadow falls further and softer, all drawn once into the module's face and
/// shadow. And its travel, Lively only: a lift on the module, as far as its
/// neighbours leave room ([`stand_as`]). It no longer grows (nothing that holds
/// words is scaled, so its words stay sharp).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Stance {
    #[default]
    Rest,
    Forward,
    Call,
}

impl Stance {
    /// How far it lifts (DIPs) and how much it grows: focus 6, a call 8, which
    /// keeps 24 DIPs under the main screen; neither grows (no scale on anything
    /// with words).
    pub(crate) const fn lift(self) -> (f32, f32) {
        match self {
            Stance::Rest => (0.0, 1.0),
            Stance::Forward => (6.0, 1.0),
            Stance::Call => (8.0, 1.0),
        }
    }
}

/// What a module's face is made of. The face's look is the style's to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Material {
    /// Today's slab: the whole sheet in the theme's armour ([`Module::whole`]).
    Slab,
    /// The darkest glass, with a faint grid and scanlines.
    Screen,
    /// Frosted glass, lighter than the screen.
    Frost,
    /// An opaque lit bezel over a darker body, like hardware, on glass.
    Console,
    /// The island's own material (the crown).
    Island,
}

/// One module of a style's sheet.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Module {
    pub id: ModId,
    /// Its box on the sheet (DIPs): where its face stands, and what a look on
    /// it scales about.
    pub rect: Rect,
    /// Its cut shape on the sheet (DIPs), clockwise: the glass behind it is
    /// cut to this.
    pub outline: Vec<(f32, f32)>,
    pub tier: Tier,
    pub material: Material,
    pub stance: Stance,
    /// The parts it holds, which move with it; its shadow and face first.
    pub parts: Vec<PartId>,
    /// The rig's frame it stays inside standing forward (DIPs on the sheet),
    /// if it has one.
    pub frame: Option<Rect>,
    /// Parts that ride it but lie in front of everything, in no module's
    /// group (the cursor): each frame each takes the module's look over its own.
    pub riders: Vec<PartId>,
    /// Its lean (degrees): turned in perspective about its inner edge, its
    /// right edge for a lean above none (a slab on the left leaning in),
    /// its left below none. Its face, parts and glass all turn. Only a
    /// module that leans turns on screen (a look's lean on one that doesn't
    /// is left out): its group alone has the container that turns.
    pub lean: f32,
}

/// How far away a lean is seen from (DIPs), for Tribunal's slabs.
pub(crate) const PERSPECTIVE: f32 = 1500.0;

/// A turn of `degrees` about `rect`'s inner edge (its right for a turn above
/// none), at its middle height, in perspective: in pixels at `scale`.
pub(crate) fn lean_mat(rect: Rect, degrees: f32, scale: f32) -> Mat {
    let px = if degrees > 0.0 { rect.right() } else { rect.x } * scale;
    let py = (rect.y + rect.h / 2.0) * scale;
    Mat::translation(-px, -py, 0.0).then(Mat::rotation_y(degrees)).then(Mat::perspective(PERSPECTIVE * scale)).then(Mat::translation(px, py, 0.0))
}

impl Module {
    /// A module `id` at `rect`, square-cornered, holding its face.
    pub(crate) fn new(id: u8, rect: Rect, tier: Tier, material: Material) -> Self {
        Self { id: ModId(id), rect, outline: corners(rect).to_vec(), tier, material, stance: Stance::Rest, parts: vec![PartId::Shadow(ModId(id)), PartId::Face(ModId(id))], frame: None, riders: Vec::new(), lean: 0.0 }
    }

    /// The whole sheet as one module: what a style without modules is. Its
    /// outline is the body's, its parts every part on the sheet, flat on it.
    pub(crate) fn whole(b: &SheetBox) -> Self {
        let (w, h) = body::body_size(b);
        let rect = Rect::new(0.0, 0.0, w, h);
        Self { id: ModId(0), rect, outline: body::outline(b.form, w, h), tier: Tier::Main, material: Material::Slab, stance: Stance::Rest, parts: Vec::new(), frame: None, riders: Vec::new(), lean: 0.0 }
    }

    /// Its corners cut off: top left, top right, bottom right, bottom left
    /// (DIPs, 0 for square). Round in the elbow form, diagonal in the others.
    pub(crate) fn cut(self, corners: [f32; 4], form: Form) -> Self {
        Self { outline: cut_outline(self.rect, corners, form == Form::Elbow), ..self }
    }

    /// Kept inside the rig's `frame` as it stands forward.
    pub(crate) fn framed(self, frame: Rect) -> Self {
        Self { frame: Some(frame), ..self }
    }

    /// Leaning `degrees` about its inner edge (see [`Module::lean`]).
    pub(crate) fn leaning(self, degrees: f32) -> Self {
        Self { lean: degrees, ..self }
    }

    /// Ridden by these parts, in front of everything.
    pub(crate) fn ridden_by(mut self, parts: impl IntoIterator<Item = PartId>) -> Self {
        self.riders.extend(parts);
        self
    }

    /// Holding these parts too.
    pub(crate) fn holding(mut self, parts: impl IntoIterator<Item = PartId>) -> Self {
        self.parts.extend(parts);
        self
    }

    /// Size by distance: the scale it's drawn at. Its parts are laid out in
    /// [`Module::layout`], at 1/scale, and drawn at this scale onto its box,
    /// sharp: nothing is resampled.
    pub(crate) fn scale(&self) -> f32 {
        if self.is_whole() { 1.0 } else { self.tier.depth().scale }
    }

    /// The box its parts are laid out in: its box at 1/scale, from the same corner.
    pub(crate) fn layout(&self) -> Rect {
        let k = self.scale();
        Rect::new(self.rect.x, self.rect.y, self.rect.w / k, self.rect.h / k)
    }

    /// Where `r`, laid out in [`Module::layout`], is drawn on the sheet.
    pub(crate) fn to_drawn(&self, r: Rect) -> Rect {
        let (k, o) = (self.scale(), self.rect);
        Rect::new(o.x + (r.x - o.x) * k, o.y + (r.y - o.y) * k, r.w * k, r.h * k)
    }

    /// Its outline in its layout.
    pub(crate) fn layout_outline(&self) -> Vec<(f32, f32)> {
        let (k, o) = (self.scale(), self.rect);
        self.outline.iter().map(|&(x, y)| (o.x + (x - o.x) / k, o.y + (y - o.y) / k)).collect()
    }

    /// Which way its inner side shows, toward the middle of a sheet `width`
    /// across: 1 at the left, -1 at the right, 0 in the middle, in halves.
    pub(crate) fn side(&self, width: f32) -> f32 {
        let off = (width / 2.0 - (self.rect.x + self.rect.w / 2.0)) / (width / 2.0);
        ((off * 1.6).clamp(-1.0, 1.0) * 2.0).round() / 2.0
    }

    /// Whether it's the whole sheet: a style with no modules of its own.
    pub(crate) fn is_whole(&self) -> bool {
        self.material == Material::Slab
    }

    /// Where its outline stands with `look` on it (DIPs on the sheet): scaled
    /// about its box's middle (upright by `sy` too), moved, and cut in from
    /// its box's edges by the look's clip.
    pub(crate) fn outline_at(&self, look: Look) -> Vec<(f32, f32)> {
        let (cx, cy) = (self.rect.x + self.rect.w / 2.0, self.rect.y + self.rect.h / 2.0);
        let (sx, sy) = (look.scale, look.scale * look.sy);
        let moved = |(x, y): (f32, f32)| (cx + (x - cx) * sx + look.dx, cy + (y - cy) * sy + look.dy);
        let (l, t, r, b) = look.clip;
        let points: Vec<(f32, f32)> = if (l, t, r, b) == (0.0, 0.0, 0.0, 0.0) {
            self.outline.clone()
        } else {
            let keep = Rect::new(self.rect.x + l, self.rect.y + t, (self.rect.w - l - r).max(0.0), (self.rect.h - t - b).max(0.0));
            clip_to(&self.outline, keep)
        };
        // Turned first, as the group's inner container turns its parts.
        let lean = if self.lean == 0.0 { 0.0 } else { self.lean + look.lean };
        let turned: Vec<(f32, f32)> = if lean == 0.0 {
            points
        } else {
            let m = lean_mat(self.rect, lean, 1.0);
            points.into_iter().map(|(x, y)| m.apply(x, y)).collect()
        };
        turned.into_iter().map(moved).collect()
    }
}

/// The least gap between two modules in any state: at rest, standing
/// forward, under parallax and for a call (DIPs).
pub(crate) const LEAST_GAP: f32 = 12.0;

/// What landing parallax on whole pixels may take from a gap, at most (DIPs):
/// half a pixel on each side, at 100% or more.
const ROUNDING: f32 = 1.0;

/// How every module standing forward stands (Lively), as [`stand_as`] says.
pub(crate) fn stand(mods: &[Module]) -> Vec<(ModId, Look)> {
    mods.iter().filter(|m| m.stance != Stance::Rest && !m.is_whole()).map(|m| (m.id, stand_as(mods, m.id, m.stance))).collect()
}

/// How module `id` stands as `stance` (Lively): it lifts and grows as the
/// stance says, as far as its neighbours and the rig's frame leave room.
/// Each gap keeps [`LEAST_GAP`] after what parallax may take from it; a gap
/// between two modules both standing forward is shared between them. It
/// grows away from a neighbour too close to grow toward, and less when it
/// has no room either way; it lifts only as far as the room above.
pub(crate) fn stand_as(mods: &[Module], id: ModId, stance: Stance) -> Look {
    let Some(m) = mods.iter().find(|m| m.id == id) else { return Look::default() };
    let (lift, grow) = stance.lift();
    if stance == Stance::Rest || m.is_whole() {
        return Look::default();
    }
    let r = m.rect;
    let par = |t: Tier| t.depth().parallax;
    let (px, py) = par(m.tier);
    // Room on each side: left, up, right, down.
    let mut room = [f32::MAX; 4];
    if let Some(f) = m.frame {
        let (fx, fy) = par(Tier::Rig);
        let (ax, ay) = ((px - fx).abs(), (py - fy).abs());
        room = [r.x - f.x - ax, r.y - f.y - ay, f.right() - r.right() - ax, f.bottom() - r.bottom() - ay];
    }
    for o in mods.iter().filter(|o| o.id != id && !o.is_whole()) {
        let q = o.rect;
        let (ox, oy) = par(o.tier);
        let share = if o.stance == Stance::Rest { 1.0 } else { 0.5 };
        let spare = |gap: f32, rel: f32| (gap - LEAST_GAP - rel - ROUNDING) * share;
        // How far apart they are across and up and down (less than nothing
        // where they overlap that way). Their gap is the larger: it holds
        // the side it's measured on, beside, above, below or across a corner.
        let across = (q.x - r.right()).max(r.x - q.right());
        let upright = (q.y - r.bottom()).max(r.y - q.bottom());
        if across >= upright {
            let side = if q.x >= r.right() { 2 } else { 0 };
            room[side] = room[side].min(spare(across, (px - ox).abs()));
        } else {
            let side = if q.y >= r.bottom() { 3 } else { 1 };
            room[side] = room[side].min(spare(upright, (py - oy).abs()));
        }
    }
    let [left, up, right, down] = room.map(|v| v.max(0.0));
    let lift = lift.min(up);
    let s = grow.min(1.0 + (left + right) / r.w).min(1.0 + (up + down) / r.h).max(1.0);
    let (gw, gh) = (r.w * (s - 1.0), r.h * (s - 1.0));
    // Half each way where there's room, else what the tighter side leaves.
    let gl = (gw / 2.0).max(gw - right).min(left);
    let gt = (gh / 2.0).max(gh - (down + lift)).min((up - lift).max(0.0));
    // Scaled about its middle, then moved so it grows as worked out.
    Look { dx: gw / 2.0 - gl, dy: -lift + gh / 2.0 - gt, scale: s, ..Look::default() }
}

/// Points round an outline (DIPs or pixels).
pub(crate) type Outline = Vec<(f32, f32)>;

/// A blurred pane's cut: the outlines it shows through, and how strongly.
pub(crate) type PaneCut = (Vec<Outline>, f32);

/// Modules of one blurred pane whose outlines overlap, at rest, or with either
/// standing forward or as it stands now (a call): they would share glass and
/// narrow a gap that must stay. None, for a sound style.
pub(crate) fn overlaps(mods: &[Module]) -> Vec<(ModId, ModId)> {
    let mut out = Vec::new();
    for (i, a) in mods.iter().enumerate() {
        for b in &mods[i + 1..] {
            if a.is_whole() || b.is_whole() || a.tier.pane().is_none() || a.tier.pane() != b.tier.pane() {
                continue;
            }
            let (sa, sb) = ([Stance::Rest, Stance::Forward, a.stance], [Stance::Rest, Stance::Forward, b.stance]);
            let hit = sa.iter().any(|x| sb.iter().any(|y| (*x == Stance::Rest || *y == Stance::Rest) && crosses(&a.outline_at(stand_as(mods, a.id, *x)), &b.outline_at(stand_as(mods, b.id, *y)))));
            if hit {
                out.push((a.id, b.id));
            }
        }
    }
    out
}

/// Whether two outlines overlap: an edge of one crosses an edge of the other,
/// or one lies inside the other. Touching isn't overlapping.
fn crosses(a: &[(f32, f32)], b: &[(f32, f32)]) -> bool {
    let side = |p: (f32, f32), q: (f32, f32), r: (f32, f32)| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    let edges = |o: &[(f32, f32)]| (0..o.len()).map(|i| (o[i], o[(i + 1) % o.len()])).collect::<Vec<_>>();
    let (ea, eb) = (edges(a), edges(b));
    let cut = ea.iter().any(|&(p, q)| eb.iter().any(|&(r, t)| side(p, q, r) * side(p, q, t) < 0.0 && side(r, t, p) * side(r, t, q) < 0.0));
    let mid = |o: &[(f32, f32)]| (o.iter().map(|p| p.0).sum::<f32>() / o.len() as f32, o.iter().map(|p| p.1).sum::<f32>() / o.len() as f32);
    cut || (!a.is_empty() && !b.is_empty() && (inside(b, mid(a)) || inside(a, mid(b))))
}

/// The modules a style without any is: the whole sheet.
pub(crate) fn whole(mods: &[Module]) -> bool {
    mods.len() == 1 && mods[0].is_whole()
}

fn corners(r: Rect) -> [(f32, f32); 4] {
    [(r.x, r.y), (r.right(), r.y), (r.right(), r.bottom()), (r.x, r.bottom())]
}

/// `r`'s outline, clockwise from the top left, its corners cut by `cut`
/// (top left, top right, bottom right, bottom left): round or diagonal.
fn cut_outline(r: Rect, cut: [f32; 4], round: bool) -> Vec<(f32, f32)> {
    let most = r.w.min(r.h) / 2.0;
    let mut points = Vec::new();
    // Each corner: where it is, and the way in along each of its two edges.
    let at = [((r.x, r.y), (0.0, 1.0), (1.0, 0.0)), ((r.right(), r.y), (-1.0, 0.0), (0.0, 1.0)), ((r.right(), r.bottom()), (0.0, -1.0), (-1.0, 0.0)), ((r.x, r.bottom()), (1.0, 0.0), (0.0, -1.0))];
    for (k, ((x, y), (ax, ay), (bx, by))) in at.into_iter().enumerate() {
        let c = cut[k].clamp(0.0, most);
        if c <= 0.0 {
            points.push((x, y));
            continue;
        }
        let steps = if round { 8 } else { 1 };
        // From the edge coming in to the edge going out, round the corner.
        for s in 0..=steps {
            let t = s as f32 / steps as f32 * std::f32::consts::FRAC_PI_2;
            let (u, v) = if round { (1.0 - t.sin(), 1.0 - t.cos()) } else { (1.0 - s as f32, s as f32) };
            points.push((x + (ax * u + bx * v) * c, y + (ay * u + by * v) * c));
        }
    }
    points
}

/// `points` (an outline) cut to the rectangle `keep`: Sutherland and
/// Hodgman's clipping against each of its four edges.
fn clip_to(points: &[(f32, f32)], keep: Rect) -> Vec<(f32, f32)> {
    type Inside = fn((f32, f32), Rect) -> bool;
    type Cross = fn((f32, f32), (f32, f32), Rect) -> (f32, f32);
    let edges: [(Inside, Cross); 4] = [
        (|p, r| p.0 >= r.x, |a, b, r| cross_x(a, b, r.x)),
        (|p, r| p.0 <= r.right(), |a, b, r| cross_x(a, b, r.right())),
        (|p, r| p.1 >= r.y, |a, b, r| cross_y(a, b, r.y)),
        (|p, r| p.1 <= r.bottom(), |a, b, r| cross_y(a, b, r.bottom())),
    ];
    let mut out = points.to_vec();
    for (inside, cross) in edges {
        let input = std::mem::take(&mut out);
        let Some(&last) = input.last() else { break };
        let mut prev = last;
        for &p in &input {
            match (inside(p, keep), inside(prev, keep)) {
                (true, true) => out.push(p),
                (true, false) => {
                    out.push(cross(prev, p, keep));
                    out.push(p);
                }
                (false, true) => out.push(cross(prev, p, keep)),
                (false, false) => {}
            }
            prev = p;
        }
    }
    out
}

fn cross_x(a: (f32, f32), b: (f32, f32), x: f32) -> (f32, f32) {
    let t = if b.0 == a.0 { 0.0 } else { (x - a.0) / (b.0 - a.0) };
    (x, a.1 + (b.1 - a.1) * t)
}

fn cross_y(a: (f32, f32), b: (f32, f32), y: f32) -> (f32, f32) {
    let t = if b.1 == a.1 { 0.0 } else { (y - a.1) / (b.1 - a.1) };
    (a.0 + (b.0 - a.0) * t, y)
}

/// Whether (`x`, `y`) is inside the outline (even-odd).
pub(crate) fn inside(points: &[(f32, f32)], (x, y): (f32, f32)) -> bool {
    let mut odd = false;
    let n = points.len();
    for i in 0..n {
        let (a, b) = (points[i], points[(i + n - 1) % n]);
        if (a.1 > y) != (b.1 > y) && x < a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1) {
            odd = !odd;
        }
    }
    odd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_outline_keeps_its_box_and_cuts_only_the_corners_asked() {
        let r = Rect::new(10.0, 20.0, 200.0, 100.0);
        let o = cut_outline(r, [16.0, 16.0, 0.0, 0.0], false);
        assert_eq!(o, vec![(10.0, 36.0), (26.0, 20.0), (194.0, 20.0), (210.0, 36.0), (210.0, 120.0), (10.0, 120.0)]);
        let round = cut_outline(r, [0.0, 20.0, 0.0, 0.0], true);
        assert_eq!(round.first(), Some(&(10.0, 20.0)));
        assert!(round.iter().all(|p| p.0 >= r.x - 1e-3 && p.0 <= r.right() + 1e-3 && p.1 >= r.y - 1e-3 && p.1 <= r.bottom() + 1e-3));
        // The rounded corner passes through the arc's middle.
        let mid = (210.0 - 20.0 + 20.0 * std::f32::consts::FRAC_1_SQRT_2, 20.0 + 20.0 - 20.0 * std::f32::consts::FRAC_1_SQRT_2);
        assert!(round.iter().any(|p| (p.0 - mid.0).abs() < 0.5 && (p.1 - mid.1).abs() < 0.5), "{round:?}");
    }

    #[test]
    fn a_leaning_module_turns_about_its_inner_edge() {
        let r = Rect::new(100.0, 100.0, 300.0, 400.0);
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01;
        // Leaning in from the left: it turns about its right edge, which stays.
        let left = Module::new(0, r, Tier::Wing, Material::Frost).leaning(20.0);
        let o = left.outline_at(Look::default());
        assert!(near(o[1], (400.0, 100.0)) && near(o[2], (400.0, 500.0)), "the inner edge stays: {o:?}");
        assert!(o[3].1 - o[0].1 > 400.0 + 20.0, "the outer edge comes nearer and stands taller: {o:?}");
        // Turned, it narrows by the cosine; nearer, it grows by more: it reaches a little out.
        assert!(o[0].0 > 90.0 && o[0].0 < 100.0, "its outer edge a little past where it was: {o:?}");
        // From the right: about its left edge.
        let right = Module::new(1, r, Tier::Wing, Material::Frost).leaning(-20.0);
        let o = right.outline_at(Look::default());
        assert!(near(o[0], (100.0, 100.0)) && near(o[3], (100.0, 500.0)), "{o:?}");
        assert!(o[2].1 - o[1].1 > 420.0, "{o:?}");
        // A look turning it back by its lean lays it flat: a swing's start.
        let flat = left.outline_at(Look { lean: -20.0, ..Look::default() });
        assert!(flat.iter().zip(corners(r)).all(|(a, b)| near(*a, b)), "{flat:?}");
    }

    #[test]
    fn an_outline_follows_its_modules_look() {
        let m = Module::new(1, Rect::new(100.0, 100.0, 200.0, 100.0), Tier::Wing, Material::Frost);
        assert_eq!(m.outline_at(Look::default()), m.outline);
        let moved = m.outline_at(Look::moved(10.0, -4.0));
        assert_eq!(moved[0], (110.0, 96.0));
        // Scaled about its middle (200, 150), squashed upright.
        let squashed = m.outline_at(Look { scale: 0.5, sy: 0.2, ..Look::default() });
        assert_eq!(squashed[0], (150.0, 145.0));
        assert_eq!(squashed[2], (250.0, 155.0));
        // Cut in from the left by 50: the glass goes with the face.
        let cut = m.outline_at(Look { clip: (50.0, 0.0, 0.0, 0.0), ..Look::default() });
        assert!(cut.iter().all(|p| p.0 >= 150.0) && cut.iter().any(|p| p.0 == 150.0), "{cut:?}");
    }

    #[test]
    fn deeper_tiers_blur_more_and_the_main_screen_rests_on_windows_own_blur() {
        assert_eq!(Tier::Main.extra_blur(), 0.0);
        assert_eq!(Tier::Crown.extra_blur(), 0.0);
        assert!((Tier::Wing.extra_blur() - 14.9).abs() < 0.05, "{}", Tier::Wing.extra_blur());
        assert!((Tier::Station.extra_blur() - 27.1).abs() < 0.05, "{}", Tier::Station.extra_blur());
        assert_eq!([Tier::Main, Tier::Crown, Tier::Wing, Tier::Station].map(Tier::pane), [Some(0), Some(0), Some(1), Some(2)]);
        assert_eq!(Tier::Rig.pane(), None);
    }

    #[test]
    fn inside_reads_an_outline_as_the_glass_is_cut() {
        let o = cut_outline(Rect::new(0.0, 0.0, 100.0, 50.0), [20.0, 0.0, 0.0, 0.0], false);
        assert!(inside(&o, (50.0, 25.0)));
        assert!(!inside(&o, (2.0, 2.0)), "the cut corner is outside");
        assert!(!inside(&o, (150.0, 25.0)));
    }
}
