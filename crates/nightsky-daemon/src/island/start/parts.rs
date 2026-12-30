//! The sheet's parts: each one a picture of its own, drawn once and again only
//! when what it shows changes, and moved, scaled, faded and cut every frame.
//!
//! On screen each part is a sprite on the sheet in Windows' compositor, which
//! does the moving: a frame costs a few numbers, not a drawing. Off screen
//! (previews, tests, the cost run) the same pictures are kept and laid over one
//! another the way the compositor would, so what's checked is what's shown.
//!
//! A style's modules (see `module.rs`) each hold some of the parts: on screen
//! those parts' sprites are in the module's own group, which a look on the
//! module moves, scales, fades and cuts as one, and the blurred glass behind
//! is cut to the modules' outlines, tier by tier. Off screen the same group
//! look is laid over its parts. Everything lies in rank order: a part by its
//! own rank, a module's parts together where its lowest part lies.

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows_numerics::Matrix3x2;

use super::super::gfx::{Gfx, Glass, Group, Sprite};
use super::module::{ModId, Module, PaneCut, Tier, whole};
use super::rig::RigId;
use super::place::Rect;

/// A part of the sheet. The shared ones every style has, and a style's own,
/// numbered by the style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PartId {
    Body,
    Crown,
    Line,
    Caret,
    Results,
    Now,
    Clock,
    Around,
    /// A style's own part. Its number is also where it lies: see [`PartId::rank`].
    Own(u8),
    /// A module's face: its panel, under everything else it holds.
    Face(ModId),
    /// A module's shadow and bevel, under its face: the engine draws it.
    Shadow(ModId),
    /// The glow round a module's rim, shown only while a reaction lights it.
    Glow(ModId),
    /// A rig piece, just under or just over the module it names.
    Rig(RigId),
    /// A leader's segment, and a tracer: over the modules, under the cursor.
    Lead(u8),
    Tracer(u8),
    /// A part an act shows while it runs (a sheen), unseen at rest: over its
    /// module's words.
    Act(u8),
    /// The same, lying under its module's words, just over its face and
    /// marks (a scan band down a screen).
    Beneath(u8),
    /// A part that lives only through a move (a flap's leaf, a shutter's
    /// leaf, a speed line): on the sheet itself, under the acts, its sprite
    /// lent from the sheet's pool while it shows and handed back as it goes.
    Brief(u8),
    /// A machine part on the sheet itself: a gear, its lit tips, its
    /// catch-light. They lie over the stations and the pylons and under the
    /// wings and the main screen (just over station 05's front rig), in the
    /// order they're first set.
    Mech(u8),
    /// Not a part but a whole module: a look on it moves, scales, fades and
    /// cuts every part the module holds, about the module's middle.
    Module(ModId),
    /// The menu open on an item: the core's, over everything.
    Menu,
    /// The dial strip: the core's, at the centre's foot where each style puts
    /// it, among the centre's words.
    Strip,
}

impl PartId {
    /// Where it lies, bottom to top: a style's own part `Own(n)` lies at `n`,
    /// among the shared ones at these heights, so a style puts its screens under
    /// the search line and its cursor over what's found. A module's shadow and
    /// face lie just over the body, in the module's order, so the modules lie
    /// back to front as a style lists them, each shadow under its face; a rig
    /// piece just under the module it names, or just over it.
    pub(crate) fn rank(self) -> u16 {
        match self {
            PartId::Body | PartId::Module(_) => 0,
            PartId::Rig(r) => 4 * u16::from(r.at.0) + if r.over { 4 } else { 1 },
            PartId::Shadow(m) => 4 * u16::from(m.0) + 2,
            // Just under its face: only the part past its edge shows.
            PartId::Glow(m) | PartId::Face(m) => 4 * u16::from(m.0) + 3,
            PartId::Act(_) => 227,
            PartId::Brief(_) => 226,
            PartId::Mech(_) => 17,
            PartId::Beneath(_) => 48,
            PartId::Lead(_) => 228,
            PartId::Tracer(_) => 229,
            PartId::Now => 60,
            PartId::Clock => 61,
            PartId::Around => 62,
            PartId::Results => 110,
            PartId::Line => 120,
            PartId::Caret => 121,
            PartId::Crown => 250,
            PartId::Menu => 300,
            PartId::Strip => 106,
            PartId::Own(n) => u16::from(n),
        }
    }
}

/// A look's move `d` (DIPs) on whole device pixels at `scale`: every
/// translation, moving or held, lands on a pixel, so nothing is drawn half a
/// pixel off and no move creeps a pixel late.
pub(crate) fn on_pixels(d: f32, scale: f32) -> f32 {
    if d == 0.0 { 0.0 } else { (d * scale).round() / scale }
}

/// How a part looks this frame against where it stands: moved by (`dx`, `dy`)
/// DIPs, scaled about its middle (and squashed upright by `sy`, as a screen
/// opening from a line), turned about its middle, faded, and cut in from its
/// edges by `clip` (left, top, right, bottom, DIPs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    /// Upright only, on top of `scale`.
    pub sy: f32,
    pub opacity: f32,
    pub clip: (f32, f32, f32, f32),
    /// On a whole module: turned further about its inner edge in
    /// perspective (degrees, on top of its own lean), as a swing animates it.
    pub lean: f32,
    /// On a part: turned about its middle in the sheet's plane (degrees,
    /// clockwise), as a gear steps. Only the machine's parts turn: a part with
    /// words on it never does ("text never rotates"). Not on a whole module,
    /// which only leans.
    pub turn: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self { dx: 0.0, dy: 0.0, scale: 1.0, sy: 1.0, opacity: 1.0, clip: (0.0, 0.0, 0.0, 0.0), lean: 0.0, turn: 0.0 }
    }
}

impl Look {
    /// Part of the way from this look to `to`, `t` 0 to 1 (or past it, on a spring's overshoot).
    pub(crate) fn mix(self, to: Look, t: f32) -> Look {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Look {
            dx: m(self.dx, to.dx),
            dy: m(self.dy, to.dy),
            scale: m(self.scale, to.scale),
            sy: m(self.sy, to.sy),
            opacity: m(self.opacity, to.opacity).clamp(0.0, 1.0),
            clip: (m(self.clip.0, to.clip.0).max(0.0), m(self.clip.1, to.clip.1).max(0.0), m(self.clip.2, to.clip.2).max(0.0), m(self.clip.3, to.clip.3).max(0.0)),
            lean: m(self.lean, to.lean),
            turn: m(self.turn, to.turn),
        }
    }

    /// This look with `other` laid over it: moves and turns add, scales and
    /// fades multiply, and the deeper cut on each edge wins.
    pub(crate) fn then(self, other: Look) -> Look {
        Look {
            dx: self.dx + other.dx,
            dy: self.dy + other.dy,
            scale: self.scale * other.scale,
            sy: self.sy * other.sy,
            opacity: self.opacity * other.opacity,
            clip: (self.clip.0.max(other.clip.0), self.clip.1.max(other.clip.1), self.clip.2.max(other.clip.2), self.clip.3.max(other.clip.3)),
            lean: self.lean + other.lean,
            turn: self.turn + other.turn,
        }
    }

    /// Turned by `degrees`, clockwise about its middle.
    pub(crate) fn turned(degrees: f32) -> Look {
        Look { turn: degrees, ..Look::default() }
    }

    /// Faded to `opacity`.
    pub(crate) fn faded(opacity: f32) -> Look {
        Look { opacity, ..Look::default() }
    }

    /// Moved by (`dx`, `dy`).
    pub(crate) fn moved(dx: f32, dy: f32) -> Look {
        Look { dx, dy, ..Look::default() }
    }

    /// Its light alone (its fade), standing as drawn, uncut: what a light
    /// cue shows in Calm.
    pub(crate) fn light_only(self) -> Look {
        Look { opacity: self.opacity, ..Look::default() }
    }
}

/// A part's loop, run by the compositor: a value going from `from` to `to` over
/// `period` seconds and round again, forever, begun `phase` (0 to 1) of the
/// way; with a period of 0, held there. With `steps`, in that many held steps a
/// period rather than smoothly: a ring or a gear going round on twos. Held
/// steps are nearly free on the graphics card at rest, where a smooth turn is
/// not (30 turning smoothly took 10% of it, in held steps under 1%). The same
/// `key` keeps it running; a new one starts it again from its phase (the minute
/// line, each minute, from the wall clock: the compositor's clock runs a few
/// percent slow).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Loop {
    pub channel: Channel,
    pub from: f32,
    pub to: f32,
    pub period: f32,
    pub phase: f32,
    pub key: u64,
    /// Held steps a period; 0 runs smoothly.
    pub steps: u16,
}

/// What a loop moves: its part's width, scaled from its left edge, its
/// picture across inside it (DIPs), under its place and clip, which stay (a
/// crawl in its window), or its turn about its middle (degrees, clockwise),
/// on top of its look's: a ring going round. Never what a look sets, so a
/// look never ends it. A part that turns never has a `ScaleX` loop: on
/// screen both are its transform matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Channel {
    ScaleX,
    OffsetX,
    Turn,
}

impl Channel {
    /// What the compositor calls it: on the sprite's visual, or (`OffsetX`) its brush.
    pub(crate) fn property(self) -> &'static str {
        match self {
            Channel::ScaleX => "TransformMatrix._11",
            Channel::OffsetX => "Offset.X",
            Channel::Turn => "RotationAngleInDegrees",
        }
    }
}

impl Loop {
    /// Its value `t` seconds after it was started.
    pub(crate) fn at(&self, t: f32) -> f32 {
        let f = if self.period > 0.0 { (self.phase + t / self.period).rem_euclid(1.0) } else { self.phase };
        let f = if self.steps > 0 { (f * f32::from(self.steps)).floor() / f32::from(self.steps) } else { f };
        self.from + (self.to - self.from) * f
    }
}

/// Things lent out for a while and handed back, never more at once than
/// `cap`: the sprites of parts that live only through a move, so the sheet's
/// visuals stay bounded however many moves run. What's handed back is kept
/// for the next to borrow.
pub(crate) struct Pool<T> {
    free: Vec<T>,
    lent: usize,
    peak: usize,
    cap: usize,
}

impl<T> Pool<T> {
    pub(crate) const fn new(cap: usize) -> Self {
        Self { free: Vec::new(), lent: 0, peak: 0, cap }
    }

    /// One to use: a kept one, else a new one from `make`, unless `cap` are
    /// out already (or `make` can't).
    pub(crate) fn lend(&mut self, make: impl FnOnce() -> Option<T>) -> Option<T> {
        let one = match self.free.pop() {
            Some(one) => one,
            None if self.lent < self.cap => make()?,
            None => return None,
        };
        self.lent += 1;
        self.peak = self.peak.max(self.lent);
        Some(one)
    }

    /// One lent is done with, and kept.
    pub(crate) fn give_back(&mut self, one: T) {
        self.lent = self.lent.saturating_sub(1);
        self.free.push(one);
    }

    /// How many are out now, the most that ever were at once, and how many
    /// there are in all (out and kept).
    #[cfg(test)]
    pub(crate) fn counts(&self) -> (usize, usize, usize) {
        (self.lent, self.peak, self.lent + self.free.len())
    }
}

/// The most visuals a sheet may hold (measured on the build PC, 2560 x 1600 at
/// 125%): Flight Deck's 90 and 30 gears, 120 in all, opened at 8 to 10% of the
/// graphics card against 8% alone, and cost nothing more at rest while the
/// gears stood still or turned only by looks. What costs at rest is turning
/// smoothly on the compositor (30 gears 12%, one 0.5%), so at rest only a few
/// parts turn, in held steps.
#[cfg(test)]
pub(crate) const VISUALS: usize = 128;

/// The most sprites the sheet's short-lived parts have at once.
pub(crate) const BRIEF_SPRITES: usize = 16;

/// A turn of `degrees` clockwise about (`cx`, `cy`), flat.
fn turn_about(degrees: f32, cx: f32, cy: f32) -> Matrix3x2 {
    let (s, c) = degrees.to_radians().sin_cos();
    Matrix3x2 { M11: c, M12: s, M21: -s, M22: c, M31: cx - cx * c + cy * s, M32: cy - cx * s - cy * c }
}

/// A flat transform as a 4 × 4 one (rows, as Direct2D and the compositor take them).
fn flat(m: Matrix3x2) -> super::super::gfx::Mat {
    super::super::gfx::Mat([[m.M11, m.M12, 0.0, 0.0], [m.M21, m.M22, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [m.M31, m.M32, 0.0, 1.0]])
}

/// How the whole sheet stands: its top left in the window (DIPs), its width
/// scaled about its middle, and faded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stand {
    pub x: f32,
    pub y: f32,
    pub wide: f32,
    /// How tall it's scaled, about its top (the put-away).
    pub sy: f32,
    pub width: f32,
    pub opacity: f32,
}

struct Part {
    id: PartId,
    /// Where its picture stands on the sheet, as drawn.
    at: Rect,
    /// Where it was asked to stand: in its module's layout, when its module is
    /// drawn smaller for its distance (else as drawn).
    asked: Rect,
    /// What it showed when it was drawn.
    key: u64,
    sprite: Option<Sprite>,
    /// Kept only off screen, to lay the parts together.
    picture: Option<ID2D1Bitmap1>,
    look: Look,
    told: Option<Look>,
    /// Set since `begin`: a part not set again goes at `end`.
    seen: bool,
    /// The module that holds it; on screen, its sprite is in that module's group.
    held: Option<ModId>,
    /// Its loop, if it has one, and what the compositor was last told of it.
    looped: Option<Loop>,
    loop_told: Option<Loop>,
}

/// A module as the sheet holds it.
struct Held {
    module: Module,
    /// Its look this frame, and what its group was told last.
    look: Look,
    told: Option<Look>,
    /// Its group on screen, made with its first sprite.
    group: Option<Group>,
    /// Where it lies among the sheet's parts: where its lowest part lies.
    rank: u16,
}

/// What lies directly on the sheet, in order: a part held by no module, or a
/// module with its parts.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Item {
    Part(usize),
    Module(usize),
}

#[cfg(test)]
thread_local! {
    /// For the tests: how long each part's picture took to draw (ms), in turn.
    pub(crate) static DRAW_MS: std::cell::RefCell<Vec<(PartId, f64)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[derive(Default)]
pub(crate) struct Parts {
    parts: Vec<Part>,
    /// The style's modules, unless it's the whole sheet as one.
    held: Vec<Held>,
    /// The theme's surface is blurred glass, so the modules' glass shows.
    glassy: bool,
    /// What lands on each module from those in front, and what it was made from.
    landed: Vec<(ModId, u64, Option<ID2D1Bitmap1>)>,
    /// Each module's blurred shadow as last made, and what it was made for:
    /// what lands on the modules behind and its own shadow part share it.
    shadow_pictures: Vec<(ModId, u64, ID2D1Bitmap1)>,
    /// While an open draws its first frames: the modules drawn so far. The
    /// others' parts wait, unseen, until they're let in (none: all drawn).
    letting: Option<Vec<ModId>>,
    /// Modules of one pane that overlap, as last warned of.
    overlapping: Vec<(ModId, ModId)>,
    /// Off screen, how long the loops have run (s): what the compose shows of them.
    clock: f32,
    /// The parts drawn again since `begin` for something new to show (not
    /// those made for the first time): a value that changed.
    redrawn: Vec<PartId>,
    /// How many times a part was drawn: the test that nothing is drawn twice.
    pub drawn: u32,
    /// Which parts were drawn, in order, for the tests.
    #[cfg(test)]
    pub drawn_ids: Vec<PartId>,
    /// The sprites of the short-lived parts.
    brief: Option<Pool<Sprite>>,
}

impl Parts {
    /// The modules from now on, and whether their glass shows (the theme's
    /// surface is blurred). The whole sheet as one module holds nothing: its
    /// parts lie on the sheet as they always have. A part that moves into
    /// another module, or out of one, is drawn again where it now belongs.
    pub(crate) fn hold(&mut self, mods: &[Module], glassy: bool) {
        self.glassy = glassy;
        let mods = if whole(mods) { &[] } else { mods };
        let overlapping = super::module::overlaps(mods);
        if !overlapping.is_empty() && overlapping != self.overlapping {
            crate::log::warn(format!("Start's modules overlap in one pane of glass: {overlapping:?}"));
        }
        self.overlapping = overlapping;
        self.landed.retain(|(m, ..)| mods.iter().any(|h| h.id == *m));
        let mut old = std::mem::take(&mut self.held);
        self.held = mods
            .iter()
            .map(|m| {
                let rank = m.parts.iter().map(|p| p.rank()).min().unwrap_or(u16::MAX);
                match old.iter().position(|h| h.module.id == m.id).map(|i| old.swap_remove(i)) {
                    // A group that now lies elsewhere is made again there.
                    Some(h) => Held { told: h.told.filter(|_| h.module.rect == m.rect && h.rank == rank), group: h.group.filter(|_| h.rank == rank), module: m.clone(), look: h.look, rank },
                    None => Held { module: m.clone(), look: Look::default(), told: None, group: None, rank },
                }
            })
            .collect();
        for i in 0..self.parts.len() {
            let now = self.holder(self.parts[i].id).map(|k| self.held[k].module.id);
            let homeless = now.is_some_and(|m| self.held.iter().any(|h| h.module.id == m && h.group.is_none()));
            let p = &mut self.parts[i];
            if p.sprite.is_some() && (p.held != now || homeless) {
                p.sprite = None;
                p.told = None;
            }
            p.held = now;
        }
    }

    /// Which of the modules holds `id`.
    fn holder(&self, id: PartId) -> Option<usize> {
        self.held.iter().position(|h| h.module.parts.contains(&id))
    }

    /// How `id` is drawn smaller for its module's distance: the scale, and
    /// the module's top left it's scaled from. None at full size, and for the
    /// shadows, which are drawn as they fall.
    fn distance(&self, id: PartId) -> Option<(f32, (f32, f32))> {
        if matches!(id, PartId::Shadow(_)) {
            return None;
        }
        let m = &self.held[self.holder(id)?].module;
        let k = m.scale();
        (k != 1.0).then_some((k, (m.rect.x, m.rect.y)))
    }

    /// What lands on module `m` from those in front, as last made.
    pub(crate) fn landed(&self, m: ModId) -> Option<ID2D1Bitmap1> {
        self.landed.iter().find(|(id, ..)| *id == m).and_then(|(_, _, p)| p.clone())
    }

    /// What it was last made from.
    pub(crate) fn landed_key(&self, m: ModId) -> Option<u64> {
        self.landed.iter().find(|(id, ..)| *id == m).map(|(_, k, _)| *k)
    }

    /// Module `m`'s shadow picture made for `key`, if it's kept.
    pub(crate) fn shadow_picture(&self, m: ModId, key: u64) -> Option<ID2D1Bitmap1> {
        self.shadow_pictures.iter().find(|(id, k, _)| *id == m && *k == key).map(|(.., p)| p.clone())
    }

    pub(crate) fn keep_shadow_picture(&mut self, m: ModId, key: u64, picture: ID2D1Bitmap1) {
        self.shadow_pictures.retain(|(id, ..)| *id != m);
        self.shadow_pictures.push((m, key, picture));
    }

    /// Only `modules`' parts are drawn from now on, the others waiting; none: all.
    pub(crate) fn let_in(&mut self, modules: Option<Vec<ModId>>) {
        self.letting = modules;
    }

    /// The modules let in so far, while an open draws its first frames.
    pub(crate) fn letting(&self) -> Option<&[ModId]> {
        self.letting.as_deref()
    }

    /// Whether `id` waits to be drawn: its module isn't let in yet.
    pub(crate) fn waits(&self, id: PartId) -> bool {
        let Some(ok) = &self.letting else { return false };
        // The line's glow shows only as a key lights it: it waits for all.
        if matches!(id, PartId::Glow(_)) {
            return true;
        }
        // The machine on the sheet (gears, struts) isn't drawn on the open's
        // first frames, unless it was drawn before: the line and what's found
        // come first. The boot brings it in later anyway.
        if matches!(id, PartId::Mech(_)) {
            return !self.parts.iter().any(|p| p.id == id && (p.sprite.is_some() || p.picture.is_some()));
        }
        let owner = match id {
            PartId::Rig(r) => Some(r.at),
            _ => self.holder(id).map(|k| self.held[k].module.id),
        };
        owner.is_some_and(|m| !ok.contains(&m))
    }

    pub(crate) fn set_landed(&mut self, m: ModId, key: u64, picture: Option<ID2D1Bitmap1>) {
        self.landed.retain(|(id, ..)| *id != m);
        self.landed.push((m, key, picture));
    }

    /// Makes sure `id` stands at `at` showing what `key` names, drawing it with
    /// `draw` (in the sheet's coordinates) only when either changed. True when
    /// it was drawn.
    pub(crate) fn set(&mut self, g: &Gfx, id: PartId, at: Rect, key: u64, draw: impl FnOnce(&Gfx)) -> bool {
        // Its module isn't let in yet: kept as it was, drawn when it is.
        if self.waits(id) {
            if let Some(p) = self.parts.iter_mut().find(|p| p.id == id) {
                p.seen = true;
            }
            return false;
        }
        let fresh = !self.parts.iter().any(|p| p.id == id);
        let i = match self.parts.iter().position(|p| p.id == id) {
            Some(i) => i,
            None => {
                // Parts go on in their order, so each lies over the ones before it.
                let place = self.parts.iter().position(|p| p.id.rank() > id.rank()).unwrap_or(self.parts.len());
                let held = self.holder(id).map(|k| self.held[k].module.id);
                self.parts.insert(place, Part { id, at, asked: at, key: !key, sprite: None, picture: None, look: Look::default(), told: None, seen: true, held, looped: None, loop_told: None });
                place
            }
        };
        self.parts[i].seen = true;
        if !self.stale(g, id, at, key) {
            return false;
        }
        // A module further back is drawn smaller: laid out at `at`, drawn at `drawn`.
        let asked = at;
        let (k, o) = self.distance(id).unwrap_or((1.0, (0.0, 0.0)));
        #[cfg(test)]
        super::style::HELD.with(|h| h.set(self.parts[i].held));
        let at = if k == 1.0 { at } else { Rect::new(o.0 + (at.x - o.0) * k, o.1 + (at.y - o.1) * k, at.w * k, at.h * k) };
        #[cfg(test)]
        let started = std::time::Instant::now();
        let picture = g.offscreen(at.w, at.h, |g| {
            g.transform(Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: -asked.x * k, M32: -asked.y * k });
            #[cfg(test)]
            super::style::DRAWN_AT.with(|d| d.set((k, at.x - asked.x * k, at.y - asked.y * k)));
            #[cfg(test)]
            super::style::DRAWING.with(|d| d.set(Some(id)));
            draw(g);
            #[cfg(test)]
            super::style::DRAWING.with(|d| d.set(None));
            #[cfg(test)]
            super::style::DRAWN_AT.with(|d| d.set((1.0, 0.0, 0.0)));
        });
        #[cfg(test)]
        DRAW_MS.with(|d| d.borrow_mut().push((id, started.elapsed().as_secs_f64() * 1000.0)));
        let Some(picture) = picture else {
            return false;
        };
        self.drawn += 1;
        if !fresh {
            self.redrawn.push(id);
        }
        #[cfg(test)]
        self.drawn_ids.push(id);
        if let Some(glass) = g.glass.as_ref() {
            let (w, h) = ((at.w * g.scale).ceil() as u32, (at.h * g.scale).ceil() as u32);
            let kept = self.parts[i].sprite.take().and_then(|mut s| s.resize(w, h).is_ok().then_some(s));
            let sprite = kept.or_else(|| self.new_sprite(glass, i, w, h));
            let part = &mut self.parts[i];
            part.sprite = sprite;
            if let Some(sprite) = &part.sprite {
                if let Err(e) = g.paint_soon(sprite, &picture) {
                    crate::log::warn(format!("a part of Start: {e}"));
                }
            }
            part.told = None;
            part.loop_told = None;
            // Kept on screen too in tests, to read what was painted.
            #[cfg(test)]
            {
                part.picture = Some(picture);
            }
        } else {
            self.parts[i].picture = Some(picture);
        }
        let part = &mut self.parts[i];
        part.at = at;
        part.asked = asked;
        part.key = key;
        true
    }

    /// A sprite for part `i`, `w` × `h` pixels, in its module's group if it
    /// has one (made now if it isn't yet), under whatever lies over it there.
    fn new_sprite(&mut self, glass: &Glass, i: usize, w: u32, h: u32) -> Option<Sprite> {
        let home = self.parts[i].held.and_then(|m| self.held.iter().position(|h| h.module.id == m));
        // A short-lived part on the sheet: lent one, put where it lies now.
        if matches!(self.parts[i].id, PartId::Brief(_)) && home.is_none() {
            let below = self.over(self.key(Item::Part(i)));
            let pool = self.brief.get_or_insert_with(|| Pool::new(BRIEF_SPRITES));
            let mut lent = pool.lend(|| glass.sprite_in(None, w, h, below.as_ref()).map_err(|e| crate::log::warn(format!("a part of Start: {e}"))).ok());
            if let Some(s) = lent.as_mut() {
                if s.resize(w, h).is_err() || glass.reput(s, below.as_ref()).is_err() {
                    crate::log::warn("a short-lived part of Start couldn't be put in place");
                }
            }
            return lent;
        }
        if let Some(k) = home.filter(|&k| self.held[k].group.is_none()) {
            let below = self.over(self.key(Item::Module(k)));
            // Only a module that leans needs the inner container that turns it.
            let group = glass.group(below.as_ref(), self.held[k].module.lean != 0.0).map_err(|e| crate::log::warn(format!("a module of Start: {e}"))).ok()?;
            self.held[k].group = Some(group);
            self.held[k].told = None;
        }
        let below = match home {
            // In its group: under the next of the group's parts that has a sprite.
            Some(k) => {
                let m = self.held[k].module.id;
                self.parts[i + 1..].iter().filter(|p| p.held == Some(m)).find_map(|p| p.sprite.as_ref().and_then(Sprite::handle))
            }
            None => self.over(self.key(Item::Part(i))),
        };
        let group = home.and_then(|k| self.held[k].group.as_ref());
        glass.sprite_in(group, w, h, below.as_ref()).map_err(|e| crate::log::warn(format!("a part of Start: {e}"))).ok()
    }

    /// Where an item lies on the sheet: by rank, a part before a module of
    /// the same rank, then in the order they're kept.
    fn key(&self, item: Item) -> (u16, u8, usize) {
        match item {
            Item::Part(i) => (self.parts[i].id.rank(), 0, i),
            Item::Module(k) => (self.held[k].rank, 1, k),
        }
    }

    /// What lies directly on the sheet, bottom to top.
    fn items(&self) -> Vec<Item> {
        let flat = (0..self.parts.len()).filter(|&i| self.parts[i].held.is_none()).map(Item::Part);
        let mut items: Vec<Item> = flat.chain((0..self.held.len()).map(Item::Module)).collect();
        items.sort_by_key(|&item| self.key(item));
        items
    }

    /// The lowest visual on the sheet that lies over `key`, to go just under.
    fn over(&self, key: (u16, u8, usize)) -> Option<windows::UI::Composition::Visual> {
        self.items().into_iter().filter(|&item| self.key(item) > key).find_map(|item| match item {
            Item::Part(i) => self.parts[i].sprite.as_ref().and_then(Sprite::handle),
            Item::Module(k) => self.held[k].group.as_ref().and_then(Group::handle),
        })
    }

    /// Whether `id` would be drawn by [`Parts::set`] with this rect and key: a
    /// style that makes a picture first (a tilted station) asks before making it.
    pub(crate) fn stale(&self, g: &Gfx, id: PartId, at: Rect, key: u64) -> bool {
        let on_screen = g.glass.is_some();
        self.parts.iter().find(|p| p.id == id).is_none_or(|p| p.key != key || p.asked != at || (on_screen && p.sprite.is_none()) || (!on_screen && p.picture.is_none()))
    }

    /// What `id` was last drawn showing (its key), if the sheet has it.
    #[cfg(test)]
    pub(crate) fn drawn_key(&self, id: PartId) -> Option<u64> {
        self.parts.iter().find(|p| p.id == id).map(|p| p.key)
    }

    /// Where `id` stands on the sheet, if the sheet has it.
    pub(crate) fn at(&self, id: PartId) -> Option<Rect> {
        self.parts.iter().find(|p| p.id == id).map(|p| p.at)
    }

    /// Every part the sheet has now.
    pub(crate) fn ids(&self) -> impl Iterator<Item = PartId> + '_ {
        self.parts.iter().map(|p| p.id)
    }

    /// `id`'s loop from now on (none: still). The compositor is told only
    /// when it changes, so a loop runs undisturbed while its key holds.
    pub(crate) fn set_loop(&mut self, id: PartId, looped: Option<Loop>) {
        if let Some(part) = self.parts.iter_mut().find(|p| p.id == id) {
            // While its key holds, the loop running is left alone.
            if part.looped.zip(looped).is_none_or(|(was, now)| was.key != now.key) {
                part.looped = looped;
            }
        }
    }

    /// Off screen: show the loops as they stand `seconds` after they started.
    pub(crate) fn set_clock(&mut self, seconds: f32) {
        self.clock = seconds;
    }

    /// Every module it holds now.
    pub(crate) fn modules(&self) -> impl Iterator<Item = ModId> + '_ {
        self.held.iter().map(|h| h.module.id)
    }

    /// How `id` looks from the next frame. A look on a whole module goes to
    /// the module.
    pub(crate) fn look(&mut self, id: PartId, look: Look) {
        if let PartId::Module(m) = id {
            if let Some(h) = self.held.iter_mut().find(|h| h.module.id == m) {
                h.look = look;
            }
        } else if let Some(part) = self.parts.iter_mut().find(|p| p.id == id) {
            part.look = look;
        }
    }

    /// A round of setting the parts begins: whichever isn't set again before
    /// `end` is no longer on the sheet (a band once nothing needs you, or the
    /// parts of another style).
    pub(crate) fn begin(&mut self) {
        self.redrawn.clear();
        for p in &mut self.parts {
            p.seen = false;
        }
    }

    /// The parts drawn again since `begin` for something new to show.
    pub(crate) fn redrawn(&self) -> &[PartId] {
        &self.redrawn
    }

    /// The modules as the parts hold them (none for the whole sheet).
    pub(crate) fn held_modules(&self) -> Vec<Module> {
        self.held.iter().map(|h| h.module.clone()).collect()
    }

    /// How each module stands, as the parts were last drawn.
    pub(crate) fn stances(&self) -> Vec<(ModId, super::module::Stance)> {
        self.held.iter().map(|h| (h.module.id, h.module.stance)).collect()
    }

    pub(crate) fn end(&mut self) {
        let (gone, kept): (Vec<Part>, Vec<Part>) = std::mem::take(&mut self.parts).into_iter().partition(|p| !p.seen);
        self.parts = kept;
        self.hand_back(gone);
    }

    /// Takes away a part the sheet no longer has (a side on a narrow sheet).
    pub(crate) fn drop_part(&mut self, id: PartId) {
        let (gone, kept): (Vec<Part>, Vec<Part>) = std::mem::take(&mut self.parts).into_iter().partition(|p| p.id == id);
        self.parts = kept;
        self.hand_back(gone);
    }

    /// Parts gone from the sheet: the short-lived ones' sprites go back to
    /// the pool, unseen, and the rest with their parts.
    fn hand_back(&mut self, gone: Vec<Part>) {
        for part in gone {
            if let (PartId::Brief(_), None, Some(sprite), Some(pool)) = (part.id, part.held, part.sprite, self.brief.as_mut()) {
                sprite.look(0.0, 0.0, (1.0, 1.0), 0.0, 0.0, 0.0, (0.0, 0.0, 0.0, 0.0));
                sprite.turn(0.0, 0.0, 0.0);
                for channel in [Channel::ScaleX, Channel::OffsetX, Channel::Turn] {
                    sprite.run_loop(channel.property(), 0.0, 0.0, 0.0, 0.0, 0);
                }
                sprite.run_loop(Channel::ScaleX.property(), 1.0, 1.0, 0.0, 0.0, 0);
                pool.give_back(sprite);
            }
        }
    }

    /// The short-lived parts' sprites: (lent now, the most at once, in all).
    #[cfg(test)]
    pub(crate) fn brief_counts(&self) -> (usize, usize, usize) {
        self.brief.as_ref().map_or((0, 0, 0), Pool::counts)
    }

    /// The picture `id` was drawn as, off screen.
    #[cfg(test)]
    pub(crate) fn picture(&self, id: PartId) -> Option<ID2D1Bitmap1> {
        self.parts.iter().find(|p| p.id == id).and_then(|p| p.picture.clone())
    }

    /// Whether the sheet has `id`.
    #[cfg(test)]
    pub(crate) fn has(&self, id: PartId) -> bool {
        self.parts.iter().any(|p| p.id == id)
    }

    /// How `id` looks from the next frame.
    #[cfg(test)]
    pub(crate) fn look_of(&self, id: PartId) -> Option<Look> {
        self.parts.iter().find(|p| p.id == id).map(|p| p.look)
    }

    /// `id`'s loop, if it has one.
    #[cfg(test)]
    pub(crate) fn loop_of(&self, id: PartId) -> Option<Loop> {
        self.parts.iter().find(|p| p.id == id).and_then(|p| p.looped)
    }

    /// Where a module lies among the sheet's parts (its lowest part's rank).
    #[cfg(test)]
    pub(crate) fn module_rank(&self, m: ModId) -> Option<u16> {
        self.held.iter().find(|h| h.module.id == m).map(|h| h.rank)
    }

    /// The module that holds `id`, if one does.
    #[cfg(test)]
    pub(crate) fn held_by(&self, id: PartId) -> Option<ModId> {
        self.parts.iter().find(|p| p.id == id).and_then(|p| p.held)
    }

    /// Every part with a sprite in the order the off-screen compose lays them,
    /// bottom to top: a module's parts after `PartId::Module` of it.
    #[cfg(test)]
    pub(crate) fn preview_order(&self) -> Vec<PartId> {
        let mut out = Vec::new();
        for item in self.items() {
            match item {
                Item::Part(i) => out.extend(self.parts[i].sprite.as_ref().map(|_| self.parts[i].id)),
                Item::Module(k) => {
                    let m = self.held[k].module.id;
                    if self.held[k].group.is_some() {
                        out.push(PartId::Module(m));
                    }
                    out.extend(self.parts.iter().filter(|p| p.held == Some(m) && p.sprite.is_some()).map(|p| p.id));
                }
            }
        }
        out
    }

    /// The same, read from the compositor: what the sheet `sheet` really holds,
    /// bottom to top, its groups opened.
    #[cfg(test)]
    pub(crate) fn screen_order(&self, sheet: &windows::UI::Composition::Visual) -> Vec<PartId> {
        use windows::core::{IUnknown, Interface};
        let same = |a: &windows::UI::Composition::Visual, b: Option<windows::UI::Composition::Visual>| b.is_some_and(|b| a.cast::<IUnknown>().ok() == b.cast::<IUnknown>().ok());
        let mut out = Vec::new();
        for v in Glass::children(sheet) {
            if let Some(p) = self.parts.iter().find(|p| same(&v, p.sprite.as_ref().and_then(Sprite::handle))) {
                out.push(p.id);
            } else if let Some(h) = self.held.iter().find(|h| same(&v, h.group.as_ref().and_then(Group::handle))) {
                out.push(PartId::Module(h.module.id));
                // Its parts, in it or in the inner container that turns it.
                for c in Glass::children(&v) {
                    match self.parts.iter().find(|p| same(&c, p.sprite.as_ref().and_then(Sprite::handle))) {
                        Some(p) => out.push(p.id),
                        None => {
                            for cc in Glass::children(&c) {
                                out.extend(self.parts.iter().find(|p| same(&cc, p.sprite.as_ref().and_then(Sprite::handle))).map(|p| p.id));
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// Module `m`'s group as the compositor has it: (offset x, y, scale x, y, opacity).
    #[cfg(test)]
    pub(crate) fn group_placed(&self, m: ModId) -> Option<(f32, f32, f32, f32, f32)> {
        self.held.iter().find(|h| h.module.id == m)?.group.as_ref().map(Group::placed)
    }

    /// Each part on screen: where it stands on the sheet (DIPs), how it looks
    /// this frame, its sprite's place and size as the compositor has them
    /// (pixels), and its picture.
    #[cfg(test)]
    pub(crate) fn placed(&self) -> Vec<(PartId, Rect, Look, ((f32, f32), (f32, f32)), Option<ID2D1Bitmap1>)> {
        self.parts.iter().filter_map(|p| p.sprite.as_ref().map(|s| (p.id, p.at, p.look, s.placed(), p.picture.clone()))).collect()
    }

    /// The blurred glass behind the modules, pane by pane (0: Windows' own
    /// blur, for the main screen and the crown; 1: the wings'; 2: the
    /// stations'): each module's outline as its look has it now (DIPs on the
    /// sheet), and how strongly the pane shows. A module that is all faded out
    /// leaves its glass out; the pane shows as strongly as its strongest
    /// module, and not at all where the theme's surface isn't glass.
    pub(crate) fn cuts(&self) -> [PaneCut; 3] {
        let mut out: [PaneCut; 3] = Default::default();
        for h in &self.held {
            let (Some(pane), true) = (h.module.tier.pane(), h.look.opacity > 0.0) else { continue };
            out[pane].0.push(h.module.outline_at(h.look));
            out[pane].1 = out[pane].1.max(if self.glassy { h.look.opacity } else { 0.0 });
        }
        out
    }

    /// Hands each sprite and module group its look, where it changed (its
    /// move on whole pixels: [`on_pixels`]), and
    /// cuts the glass to the modules (on screen, pixels at `scale`).
    pub(crate) fn show(&mut self, glass: Option<&Glass>, scale: f32) {
        for part in &mut self.parts {
            if let (Some(sprite), true) = (&part.sprite, part.loop_told != part.looped) {
                match part.looped {
                    Some(l) => {
                        let (from, to) = if l.channel == Channel::OffsetX { (l.from * scale, l.to * scale) } else { (l.from, l.to) };
                        sprite.run_loop(l.channel.property(), from, to, l.period, l.phase, l.steps);
                    }
                    None => {
                        sprite.run_loop(Channel::ScaleX.property(), 1.0, 1.0, 0.0, 0.0, 0);
                        sprite.run_loop(Channel::OffsetX.property(), 0.0, 0.0, 0.0, 0.0, 0);
                        if part.loop_told.is_some_and(|t| t.channel == Channel::Turn) {
                            sprite.run_loop(Channel::Turn.property(), 0.0, 0.0, 0.0, 0.0, 0);
                        }
                    }
                }
                part.loop_told = part.looped;
            }
            if part.told == Some(part.look) {
                continue;
            }
            if let Some(sprite) = &part.sprite {
                let l = part.look;
                let (w, h) = (part.at.w * scale, part.at.h * scale);
                sprite.look((part.at.x + on_pixels(l.dx, scale)) * scale, (part.at.y + on_pixels(l.dy, scale)) * scale, (l.scale, l.scale * l.sy), w / 2.0, h / 2.0, l.opacity, (l.clip.0 * scale, l.clip.1 * scale, l.clip.2 * scale, l.clip.3 * scale));
                // Only a part that turns, or did, has its transform set: a
                // width loop runs on the same matrix.
                if l.turn != 0.0 || part.told.is_some_and(|t| t.turn != 0.0) {
                    sprite.turn(l.turn, w / 2.0, h / 2.0);
                }
                part.told = Some(l);
            }
        }
        for h in &mut self.held {
            let (Some(group), false) = (&mut h.group, h.told == Some(h.look)) else { continue };
            let (l, r) = (h.look, h.module.rect);
            let cut = (l.clip != (0.0, 0.0, 0.0, 0.0)).then(|| ((r.x + l.clip.0) * scale, (r.y + l.clip.1) * scale, (r.right() - l.clip.2) * scale, (r.bottom() - l.clip.3) * scale));
            let lean = if h.module.lean == 0.0 { 0.0 } else { h.module.lean + l.lean };
            let turn = (lean != 0.0).then(|| super::module::lean_mat(r, lean, scale).0);
            group.look(on_pixels(l.dx, scale) * scale, on_pixels(l.dy, scale) * scale, (l.scale, l.scale * l.sy), (r.x + r.w / 2.0) * scale, (r.y + r.h / 2.0) * scale, l.opacity, cut, turn);
            h.told = Some(l);
        }
        let Some(glass) = glass else { return };
        if self.held.is_empty() {
            // The whole sheet: the body cuts pane 0 itself; the deeper panes rest.
            for tier in 1..3 {
                glass.tier(tier, 0.0, &[], 0.0);
            }
            return;
        }
        for (pane, (outlines, opacity)) in self.cuts().into_iter().enumerate() {
            let extra = [Tier::Main, Tier::Wing, Tier::Station][pane].extra_blur() * scale;
            let pixels: Vec<Vec<(f32, f32)>> = outlines.iter().map(|o| o.iter().map(|&(x, y)| (x * scale, y * scale)).collect()).collect();
            glass.tier(pane, extra, &pixels, opacity);
        }
    }

    /// For the tests: each module on screen, the opacity its group was last
    /// told, and whether its content is laid together in a layer of its own.
    #[cfg(test)]
    pub(crate) fn groups(&self) -> Vec<(ModId, f32, bool)> {
        self.held.iter().filter_map(|h| h.group.as_ref().map(|g| (h.module.id, h.told.map_or(1.0, |l| l.opacity), g.is_layered()))).collect()
    }

    /// Lays the parts' pictures together into the frame being drawn, as the
    /// compositor would lay the sprites and the modules' groups (off screen).
    pub(crate) fn compose(&self, g: &Gfx, stand: Stand) {
        use super::super::gfx::{rect, then};
        let sheet = then(
            Matrix3x2 { M11: stand.wide, M12: 0.0, M21: 0.0, M22: stand.sy, M31: stand.width / 2.0 * (1.0 - stand.wide), M32: 0.0 },
            Matrix3x2::translation(stand.x, stand.y),
        );
        let clock = self.clock;
        let lay = |part: &Part, over: Matrix3x2| {
            let Some(picture) = &part.picture else { return };
            let l = part.look;
            let (w, h) = (part.at.w, part.at.h);
            // A loop on the transform matrix: after the look's own scale,
            // before its place. A scroll moves the picture under the clip.
            let (looped, scrolled, turn) = match part.looped {
                Some(lp) if lp.channel == Channel::ScaleX => (Matrix3x2 { M11: lp.at(clock), M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 }, 0.0, l.turn),
                Some(lp) if lp.channel == Channel::Turn => (Matrix3x2::identity(), 0.0, l.turn + lp.at(clock)),
                Some(lp) => (Matrix3x2::identity(), lp.at(clock), l.turn),
                None => (Matrix3x2::identity(), 0.0, l.turn),
            };
            // Turned about its middle, after its scale, as the compositor turns a sprite.
            let looped = if turn == 0.0 { looped } else { then(looped, turn_about(turn, w / 2.0, h / 2.0)) };
            let own = then(
                then(Matrix3x2 { M11: l.scale, M12: 0.0, M21: 0.0, M22: l.scale * l.sy, M31: w / 2.0 * (1.0 - l.scale), M32: h / 2.0 * (1.0 - l.scale * l.sy) }, looped),
                Matrix3x2::translation(part.at.x + on_pixels(l.dx, g.scale), part.at.y + on_pixels(l.dy, g.scale)),
            );
            g.transform(then(own, over));
            let (cl, ct, cr, cb) = l.clip;
            g.push_clip(rect(cl, ct, (w - cl - cr).max(0.0), (h - ct - cb).max(0.0)));
            g.picture(picture, rect(scrolled, 0.0, w, h), l.opacity * stand.opacity);
            g.pop_clip();
        };
        for item in self.items() {
            match item {
                Item::Part(i) => lay(&self.parts[i], sheet),
                Item::Module(k) => {
                    let (hm, l, r) = (&self.held[k], self.held[k].look, self.held[k].module.rect);
                    let (sx, sy, cx, cy) = (l.scale, l.scale * l.sy, r.x + r.w / 2.0, r.y + r.h / 2.0);
                    let group = then(Matrix3x2 { M11: sx, M12: 0.0, M21: 0.0, M22: sy, M31: cx * (1.0 - sx) + on_pixels(l.dx, g.scale), M32: cy * (1.0 - sy) + on_pixels(l.dy, g.scale) }, sheet);
                    let cut = l.clip != (0.0, 0.0, 0.0, 0.0);
                    if cut {
                        g.transform(group);
                        g.push_clip(rect(r.x + l.clip.0, r.y + l.clip.1, (r.w - l.clip.0 - l.clip.2).max(0.0), (r.h - l.clip.1 - l.clip.3).max(0.0)));
                    }
                    // Laid together, then faded as one, as the compositor fades a group.
                    let faded = l.opacity < 1.0;
                    if faded {
                        g.push_faded(l.opacity);
                    }
                    // A leaning module: each picture through its turn in
                    // perspective, as the compositor's inner container turns them.
                    let lean = if hm.module.lean == 0.0 { 0.0 } else { hm.module.lean + l.lean };
                    #[cfg(test)]
                    let lean = if super::UPRIGHT.with(std::cell::Cell::get) { 0.0 } else { lean };
                    for part in self.parts.iter().filter(|p| p.held == Some(hm.module.id)) {
                        if lean == 0.0 {
                            lay(part, group);
                            continue;
                        }
                        let Some(picture) = &part.picture else { continue };
                        let pl = part.look;
                        let (w, h) = (part.at.w, part.at.h);
                        let own = then(
                            Matrix3x2 { M11: pl.scale, M12: 0.0, M21: 0.0, M22: pl.scale * pl.sy, M31: w / 2.0 * (1.0 - pl.scale), M32: h / 2.0 * (1.0 - pl.scale * pl.sy) },
                            Matrix3x2::translation(part.at.x + pl.dx, part.at.y + pl.dy),
                        );
                        let m = flat(own).then(super::module::lean_mat(r, lean, 1.0)).then(flat(group));
                        g.transform(Matrix3x2::identity());
                        g.draw_tilted(picture, rect(0.0, 0.0, w, h), None, pl.opacity * stand.opacity, m);
                    }
                    if faded {
                        g.pop_shape();
                    }
                    if cut {
                        g.pop_clip();
                    }
                }
            }
        }
        g.transform(Matrix3x2::identity());
    }

    /// Lets every part go; they're drawn again when next set.
    pub(crate) fn clear(&mut self) {
        self.parts.clear();
        self.brief = None;
        self.held.clear();
        self.landed.clear();
        self.shadow_pictures.clear();
    }
}

/// A key for what a part shows, from everything that goes into it.
pub(crate) fn key_of(parts: &impl std::hash::Hash) -> u64 {
    use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
    BuildHasherDefault::<DefaultHasher>::default().hash_one(parts)
}
