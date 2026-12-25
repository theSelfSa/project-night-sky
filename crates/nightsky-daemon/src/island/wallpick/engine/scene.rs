// Adapted from skwd-wall by liixini (MIT), src/app/scene/core/{model,selection,
// lifecycle,tick,render_model,layout_helpers}.rs at commit
// 79fdbd6bc43084b38d4388280468c8f4d6f052cc.
//! The picker's scene: which card is the focus, where the camera is, every
//! spring under way, and each frame's cards for the card shader.
//!
//! What skwd-wall's scene had for its own app and the picker doesn't use is
//! left out: the details panel, card flips and their effects, the filter
//! storm, the sand view, tags, the favourite fill and the hand's reveal. The
//! springs are Project Night Sky's (the theme's feel and Calm apply); see `anim`.
//!
//! The list is the picker's, sorted and filtered already: `Card` index `i` is
//! the i-th card shown, and its `key` names its picture in the atlas.

use std::collections::HashMap;

use crate::island::spring::Spring;

use super::anim::{self, Tier, follow, land, lap, rebase};
use super::atlas::{AtlasMap, FAR_W};
use super::hand::{Move, PoseTween};
use super::instance::{BACKFACE, CHAMFER, CIRCLE, HEX, INSTANCE_FLAGS, InstanceRaw, PROJECTED, SHAPE_SHIFT, SOURCE_FAR, SOURCE_FULL, SOURCE_NEAR, SOURCE_NONE};
use super::layout::{self, CardCorners, ExtraParams, GridParams, HexParams, Hit, Mode, SliceParams};

/// Above this (cards a second, decaying) the scene is skimming: no near
/// pictures are asked for, only far ones.
pub(super) const STORM_CUTOFF: f32 = 15.0;
const SCROLL_DECAY: f32 = 8.0;
const RING_DRIFT: f32 = 0.5;
pub(super) const TOP_BAR: f32 = 50.0;

/// Project Night Sky: the open, and its stagger from the focus outward (see `Scene::staggered`).
pub const ENTRANCE_MS: f32 = 180.0;
pub const STAGGER_MS: f32 = 12.0;
pub const STAGGER_STEPS: usize = 6;

/// A card the picker shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Card {
    /// Its picture's key in the atlas (the path, hashed).
    pub key: u64,
    /// The picture's own size, for its cover crop (0 when not known yet).
    pub w: u32,
    pub h: u32,
    /// Its average colour, straight RGBA: what shows before the picture.
    pub colour: [f32; 4],
    pub live: bool,
    pub favourite: bool,
    /// Ticked for the wallpaper changing on its own: a small dot shows it.
    pub ticked: bool,
}

/// A rectangle on screen.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn union(&self, o: &Rect) -> Rect {
        let (x0, y0) = (self.x.min(o.x), self.y.min(o.y));
        let (x1, y1) = ((self.x + self.width).max(o.x + o.width), (self.y + self.height).max(o.y + o.height));
        Rect { x: x0, y: y0, width: x1 - x0, height: y1 - y0 }
    }
}

/// What the overlay draws over a card: its marks (LIVE, ★) and, on the
/// focus, the name pill.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub index: usize,
    pub cx: f32,
    pub cy: f32,
    pub hw: f32,
    pub hh: f32,
    pub skew: f32,
    pub opacity: f32,
    pub live: bool,
    pub favourite: bool,
}

/// What a frame asks of the rest of the picker.
#[derive(Debug, Default)]
pub struct Frame {
    pub instances: Vec<InstanceRaw>,
    /// Top first: the first that contains the pointer is under it.
    pub hits: Vec<Hit>,
    pub marks: Vec<Mark>,
    /// Pictures to load into slots taken for them: (card index, slot).
    pub near_jobs: Vec<(usize, u32)>,
    pub far_jobs: Vec<(usize, u32)>,
    /// The grid's clip (left, top, right, bottom), when it has one.
    pub clip: Option<[f32; 4]>,
    /// The whole picker's visibility, 0 to 1.
    pub vis: f32,
}

/// What a rebuild reads: the cards, the atlas, the outline colour.
pub struct Ctx<'a> {
    pub cards: &'a [Card],
    pub atlas: Option<&'a mut AtlasMap>,
    /// The theme's outline colour, straight RGBA.
    pub outline: [f32; 4],
    /// The card that shows the full-size picture (the shader's own texture
    /// for it) instead of its atlas slot, and that picture's size.
    pub full: Option<(usize, u32, u32)>,
}

/// Per-card springs.
#[derive(Default)]
pub(super) struct CardState {
    /// Slices: each card's width on its way between narrow and open.
    pub(super) widths: HashMap<usize, Spring>,
    /// A picture that just arrived fading in, by key.
    pub(super) fades: HashMap<u64, Spring>,
    /// Hexagons: each column's scale.
    pub(super) hex_scales: HashMap<usize, Spring>,
    /// Each card's way into and out of being the focus.
    pub(super) selection: HashMap<usize, Spring>,
}

/// A style change under way: the last frame's cards fade out over the new.
pub(super) struct Crossfade {
    pub(super) old: Vec<InstanceRaw>,
    pub(super) progress: Spring,
}

/// The hand's state: what it shows, its tilt rig, a deal under way.
pub(super) struct HandState {
    pub(super) offset: usize,
    pub(super) shown: Vec<usize>,
    pub(super) rig_x: Spring,
    pub(super) rig_y: Spring,
    pub(super) deal: Option<HandDeal>,
    pub(super) cycle: Move,
    pub(super) deals: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum DealPhase {
    Out,
    In,
}

pub(super) struct HandDeal {
    pub(super) phase: DealPhase,
    pub(super) t: f32,
    pub(super) mv: Move,
    pub(super) cards: Vec<CardAnim>,
    pub(super) end: f32,
}

pub(super) struct CardAnim {
    pub(super) index: usize,
    pub(super) slot: usize,
    pub(super) n: f32,
    pub(super) pose: PoseTween,
    pub(super) ribbons: Vec<PoseTween>,
    pub(super) ghosts: [PoseTween; 2],
}

impl HandState {
    fn new() -> Self {
        let rig = || Spring::new(0.0, anim::preset(450.0, 0.75));
        Self { offset: 0, shown: Vec::new(), rig_x: rig(), rig_y: rig(), deal: None, cycle: Move::Corkscrew, deals: 0 }
    }
}

/// One card for `place_card`.
pub(super) struct CardSpec {
    pub(super) index: usize,
    pub(super) cx: f32,
    pub(super) cy: f32,
    pub(super) hw: f32,
    pub(super) hh: f32,
    pub(super) skew: f32,
    pub(super) edge_tilt: f32,
    pub(super) corners: CardCorners,
    pub(super) hex: bool,
    pub(super) opacity: f32,
    pub(super) mark_opacity: f32,
    pub(super) near_ok: bool,
}

pub struct Scene {
    pub mode: Mode,
    pub sp: SliceParams,
    pub gp: GridParams,
    pub hp: HexParams,
    pub xp: ExtraParams,
    pub(super) sp_target: SliceParams,
    pub(super) gp_target: GridParams,
    pub(super) hp_target: HexParams,
    pub(super) xp_target: ExtraParams,
    pub current: usize,
    pub hex_row: usize,
    pub hover: Option<usize>,
    /// Moving by keys or the dial (the grid follows the focus then).
    pub kb_nav: bool,
    pub(super) user_engaged: bool,
    pub(super) camera: Spring,
    pub(super) collection_open: Spring,
    pub(super) collection_card: Option<usize>,
    pub(super) layout_camera_anchor: bool,
    pub(super) camera_jump: bool,
    /// The list goes round: past the last card is the first.
    pub loop_around: bool,
    pub(super) period: Option<f32>,
    pub(super) ring: Option<(f32, usize)>,
    pub(super) scroll_vel: f32,
    pub(super) grid_max_scroll: f32,
    pub(super) vis_lo: usize,
    pub(super) vis_hi: usize,
    pub(super) card: CardState,
    pub(super) hand: HandState,
    pub(super) entrance: Spring,
    pub(super) visibility: Spring,
    pub(super) crossfade: Option<Crossfade>,
    pub(super) needs_frame: bool,
    pub viewport: (f32, f32),
    pub(super) out: Frame,
}

impl Scene {
    pub fn new(mode: Mode, sp: SliceParams, gp: GridParams, hp: HexParams, xp: &ExtraParams) -> Self {
        let mut visibility = anim::unit(1.0, Tier::Standard);
        visibility.snap(1.0);
        Self {
            mode,
            sp,
            gp,
            hp,
            xp: *xp,
            sp_target: sp,
            gp_target: gp,
            hp_target: hp,
            xp_target: *xp,
            current: 0,
            hex_row: 0,
            hover: None,
            kb_nav: false,
            user_engaged: false,
            camera: Self::camera_for(mode, xp),
            collection_open: anim::unit(0.0, Tier::Standard),
            collection_card: None,
            layout_camera_anchor: true,
            camera_jump: false,
            loop_around: false,
            period: None,
            ring: None,
            scroll_vel: 0.0,
            grid_max_scroll: 0.0,
            vis_lo: 0,
            vis_hi: 0,
            card: CardState::default(),
            hand: HandState::new(),
            entrance: anim::unit(1.0, Tier::Fast),
            visibility,
            crossfade: None,
            needs_frame: true,
            viewport: (0.0, 0.0),
            out: Frame::default(),
        }
    }

    /// The camera's spring for `mode`: the grid scrolls slower, depth and
    /// the collection move in card units (so they must come much closer).
    fn camera_for(mode: Mode, xp: &ExtraParams) -> Spring {
        match mode {
            Mode::Grid => anim::spring(0.0, Tier::Slow),
            Mode::Depth => anim::unit_ms(0.0, xp.depth.navigation_ms),
            Mode::Collection => anim::unit_ms(0.0, Tier::Standard.ms() * 100.0 / xp.collection.speed.max(1.0)),
            _ => anim::spring(0.0, Tier::Standard),
        }
    }

    pub(super) fn motion_ms(&self, tier: Tier) -> f32 {
        tier.ms().max(35.0)
    }

    // ── what the picker sets ─────────────────────────────────────────

    pub fn set_viewport(&mut self, w: f32, h: f32) {
        if self.viewport != (w, h) {
            self.viewport = (w, h);
            self.layout_camera_anchor = true;
            self.needs_frame = true;
        }
    }

    /// New looks for the styles. `animate`: morph there (the same view), or
    /// cross-fade when the cards would change places outright.
    pub fn set_params(&mut self, sp: SliceParams, gp: GridParams, hp: HexParams, xp: &ExtraParams, animate: bool) {
        let topology_changed = match self.mode {
            Mode::Slices => self.sp_target.topology_differs(&sp),
            Mode::Grid => self.gp_target.topology_differs(&gp),
            Mode::Hex => self.hp_target.topology_differs(&hp),
            // Turned covers and the flat tunnel: cards in other places.
            Mode::Depth => (self.xp_target.depth.turn > 0.0) != (xp.depth.turn > 0.0),
            Mode::Hand | Mode::Collection => false,
        };
        if animate && topology_changed {
            self.begin_crossfade();
        }
        if (self.mode == Mode::Slices && !self.sp_target.settled_to(&sp)) || (self.mode == Mode::Hex && !self.hp_target.settled_to(&hp)) {
            self.layout_camera_anchor = true;
        }
        self.sp_target = sp;
        self.gp_target = gp;
        self.hp_target = hp;
        self.xp_target = *xp;
        if !animate {
            self.sp = sp;
            self.gp = gp;
            self.hp = hp;
            self.xp = *xp;
        }
        self.needs_frame = true;
    }

    /// Another view. skwd-wall snaps here (its morph works within a view);
    /// the last frame cross-fades out over the new one.
    pub fn set_mode(&mut self, mode: Mode, animate: bool) {
        if mode == self.mode {
            return;
        }
        if animate {
            self.begin_crossfade();
        }
        self.mode = mode;
        self.collection_open.snap(0.0);
        self.collection_card = None;
        self.camera = Self::camera_for(mode, &self.xp);
        self.card.widths.clear();
        self.card.hex_scales.clear();
        self.hover = None;
        self.camera_jump = false;
        self.period = None;
        self.ring = None;
        self.layout_camera_anchor = true;
        self.hand.deal = None;
        self.needs_frame = true;
    }

    fn begin_crossfade(&mut self) {
        if self.crossfade.is_some() || self.out.instances.is_empty() {
            return;
        }
        let mut progress = anim::unit(0.0, Tier::Standard);
        progress.to(1.0);
        self.crossfade = Some(Crossfade { old: self.out.instances.clone(), progress });
    }

    /// Shown or not: the whole picker fades over `ms` (0: at once).
    pub fn set_visible(&mut self, visible: bool, ms: f32) {
        let target = if visible { 1.0 } else { 0.0 };
        if (self.visibility.target - target).abs() > f32::EPSILON {
            if ms <= 0.0 {
                self.visibility.snap(target);
            } else {
                let mut s = anim::unit_ms(self.visibility.value, ms.max(35.0));
                s.to(target);
                self.visibility = s;
            }
            self.needs_frame = true;
        }
    }

    /// Project Night Sky: the open's stagger. With `entrance` the whole open's
    /// progress, card `idx` comes in [`STAGGER_MS`] after the one a place
    /// nearer the focus (at most [`STAGGER_STEPS`] places out), all within
    /// [`ENTRANCE_MS`].
    pub(super) fn staggered(&self, entrance: f32, idx: usize) -> f32 {
        if entrance >= 0.999 {
            return entrance;
        }
        let d = idx.abs_diff(self.current).min(STAGGER_STEPS) as f32;
        let own = ENTRANCE_MS - STAGGER_MS * STAGGER_STEPS as f32;
        ((entrance * ENTRANCE_MS - STAGGER_MS * d) / own).clamp(0.0, 1.0)
    }

    /// A picture arrived for `key`: it fades in over the colour.
    pub fn on_decoded(&mut self, key: u64) {
        let mut s = anim::unit(0.0, Tier::Fast);
        s.to(1.0);
        self.card.fades.insert(key, s);
        self.needs_frame = true;
    }

    pub fn touch(&mut self) {
        self.needs_frame = true;
    }

    // ── moving the focus ─────────────────────────────────────────────

    pub fn set_current(&mut self, idx: usize, count: usize) {
        if count == 0 {
            return;
        }
        self.user_engaged = true;
        let idx = idx.min(count - 1);
        if idx == self.current {
            return;
        }
        self.close_collection();
        self.hover = None;
        if self.mode == Mode::Slices {
            self.slice_select(idx);
        }
        if matches!(self.mode, Mode::Hex | Mode::Depth) {
            if self.mode == Mode::Hex {
                self.hex_row = idx % self.hp.rows.max(1);
            }
            let ms = if self.mode == Mode::Depth { self.xp.depth.navigation_ms } else { self.motion_ms(Tier::Standard) };
            self.swap_selection(self.current, idx, ms);
        }
        if self.mode == Mode::Grid && self.kb_nav {
            self.grid_follow(idx);
        }
        if self.mode == Mode::Hand {
            self.hand_select(idx, count);
        }
        self.camera_jump |= self.travel(self.current, idx, count).unsigned_abs() > self.step_span() as u64 && (self.mode != Mode::Grid || self.kb_nav);
        self.current = idx;
        self.needs_frame = true;
    }

    /// `old` stops being the focus and `idx` starts, over `ms`, each from
    /// where it is.
    pub(super) fn swap_selection(&mut self, old: usize, idx: usize, ms: f32) {
        let mut off = anim::unit_ms(self.card.selection.get(&old).map_or(1.0, |s| s.value), ms);
        off.to(0.0);
        self.card.selection.insert(old, off);
        let mut on = anim::unit_ms(self.card.selection.get(&idx).map_or(0.0, |s| s.value), ms);
        on.to(1.0);
        self.card.selection.insert(idx, on);
    }

    fn step_span(&self) -> usize {
        match self.mode {
            Mode::Grid => self.gp.cols.max(1),
            Mode::Hex => self.hp.rows.max(1),
            _ => 1,
        }
    }

    pub(super) fn aim_camera(&mut self, target: f32, reach: f32) {
        let (target, _) = self.near(target, self.camera.target);
        if self.camera_jump {
            land(&mut self.camera, target, reach);
        } else {
            self.camera.to(target);
        }
        if let Some(period) = self.period {
            rebase(&mut self.camera, period);
        }
    }

    pub fn connected(&self) -> bool {
        self.period.is_some()
    }

    pub(super) fn set_period(&mut self, period: f32, rest: f32, window: f32, count: usize) {
        self.period = (self.loop_around && period > window).then_some(period);
        let moved = self.ring.is_some_and(|(prev, was)| self.period.is_none() || count != was || (prev - rest).abs() > RING_DRIFT);
        self.layout_camera_anchor |= moved;
        self.ring = self.period.map(|_| (rest, count));
    }

    pub(super) fn near(&self, pos: f32, around: f32) -> (f32, i64) {
        self.period.map_or((pos, 0), |period| {
            let turns = lap(pos, around, period);
            (pos + turns * period, turns as i64)
        })
    }

    pub(super) fn travel(&self, from: usize, to: usize, count: usize) -> i64 {
        let delta = to as i64 - from as i64;
        if !self.connected() {
            return delta;
        }
        let half = count as i64 / 2;
        (delta + half).rem_euclid(count as i64) - half
    }

    pub(super) fn slot_window(&self, center: f32, reach: f32, count: usize) -> (i64, i64) {
        let lo = (center - reach).floor() as i64;
        let hi = (center + reach).ceil() as i64;
        if self.connected() { (lo, hi) } else { (lo.max(0), hi.min(count as i64 - 1)) }
    }

    pub(super) fn scroll_bounds(&self, max: f32) -> std::ops::RangeInclusive<f32> {
        if self.connected() { f32::MIN..=f32::MAX } else { 0.0..=max }
    }

    fn slice_select(&mut self, idx: usize) {
        let old = self.current;
        let sp = self.sp;
        let ms = self.motion_ms(Tier::Standard);
        let zeta = if sp.wobble { 0.5 } else { 1.0 };
        let w_old = self.card.widths.entry(old).or_insert_with(|| anim::spring_ms(sp.expanded_w, ms));
        anim::rezeta(w_old, ms, zeta);
        w_old.to(sp.slice_w);
        let w_new = self.card.widths.entry(idx).or_insert_with(|| anim::spring_ms(sp.slice_w, ms));
        anim::rezeta(w_new, ms, zeta);
        w_new.to(sp.expanded_w);
        self.card.selection.entry(old).or_insert_with(|| anim::unit_ms(1.0, ms)).to(0.0);
        self.card.selection.entry(idx).or_insert_with(|| anim::unit_ms(0.0, ms)).to(1.0);
    }

    fn grid_follow(&mut self, idx: usize) {
        let gp = self.gp;
        let cell_h = gp.cell_h();
        let view_h = gp.total_h();
        let row_top = (idx / gp.cols.max(1)) as f32 * cell_h;
        let (mid, _) = self.near(row_top + cell_h * 0.5, self.camera.target + view_h * 0.5);
        let bounds = self.scroll_bounds(f32::MAX);
        follow(&mut self.camera, mid - cell_h * 0.5, cell_h, view_h, bounds);
    }

    pub(super) fn start_camera(&self) -> f32 {
        match self.mode {
            Mode::Slices => self.sp.expanded_w * 0.5,
            Mode::Hex => self.hp.r,
            _ => 0.0,
        }
    }

    /// The focus is `idx`, at once: the picker opening on the wallpaper up.
    pub fn reset_to_index(&mut self, idx: usize, count: usize) {
        self.collection_open.snap(0.0);
        self.collection_card = None;
        self.card.widths.clear();
        self.card.hex_scales.clear();
        self.card.selection.clear();
        self.current = idx.min(count.saturating_sub(1));
        self.hex_row = self.current % self.hp.rows.max(1);
        self.hover = None;
        if self.mode == Mode::Hand {
            self.hand_reset(count);
        } else {
            self.camera.snap(self.start_camera());
            self.layout_camera_anchor = true;
        }
        self.needs_frame = true;
    }

    pub fn width_of(&self, idx: usize) -> f32 {
        if let Some(s) = self.card.widths.get(&idx) {
            s.value
        } else if idx == self.current {
            self.sp.expanded_w
        } else {
            self.sp.slice_w
        }
    }

    pub(super) fn target_width_of(&self, idx: usize) -> f32 {
        if idx == self.current { self.sp.expanded_w } else { self.sp.slice_w }
    }

    /// The first and last card drawn (wrapping when the list goes round).
    pub fn visible_range(&self) -> (usize, usize) {
        (self.vis_lo, self.vis_hi)
    }

    pub fn close_collection(&mut self) -> bool {
        if self.collection_open.target <= 0.5 {
            return false;
        }
        self.collection_open.to(0.0);
        self.needs_frame = true;
        true
    }

    // ── layout helpers ───────────────────────────────────────────────

    pub(super) fn center_x(&self) -> f32 {
        self.viewport.0 * 0.5
    }

    pub(super) fn avail_w(&self) -> f32 {
        self.viewport.0.max(1.0)
    }

    pub(super) fn center_inset_px(&self) -> f32 {
        0.0
    }

    pub(super) fn wall_composition_center(&self) -> (f32, f32) {
        (self.viewport.0 * 0.5, self.viewport.1 * 0.5)
    }

    // ── each frame ───────────────────────────────────────────────────

    fn camera_settled(&self) -> bool {
        self.camera.settled()
    }

    /// Anything still moving: a frame is due.
    pub fn is_animating(&self) -> bool {
        self.needs_frame
            || !self.card.fades.is_empty()
            || !self.visibility.settled()
            || !self.entrance.settled()
            || self.crossfade.is_some()
            || !self.camera_settled()
            || !self.collection_open.settled()
            || self.card.widths.values().any(|s| !s.settled())
            || self.card.hex_scales.values().any(|s| !s.settled())
            || !self.card.selection.is_empty()
            || !self.sp.settled_to(&self.sp_target)
            || !self.gp.settled_to(&self.gp_target)
            || !self.hp.settled_to(&self.hp_target)
            || !self.xp.settled_to(&self.xp_target)
            || self.hand_animating()
    }

    /// Advances every spring by `dt` seconds and, when anything moved,
    /// builds the frame. Returns it when it changed.
    pub fn tick(&mut self, dt: f32, mut ctx: Ctx<'_>) -> Option<&Frame> {
        let rebuild = self.is_animating();
        self.scroll_vel *= (-dt * SCROLL_DECAY).exp();
        if self.scroll_vel < 0.05 {
            self.scroll_vel = 0.0;
        }
        self.tick_springs(dt);
        self.tick_hand(&ctx, dt);
        if let Some(c) = self.crossfade.as_mut() {
            c.progress.step(dt);
            if c.progress.settled() {
                self.crossfade = None;
            }
        }
        self.needs_frame = false;
        if !rebuild {
            return None;
        }
        self.rebuild(&mut ctx);
        Some(&self.out)
    }

    /// The last frame built.
    pub fn frame(&self) -> &Frame {
        &self.out
    }

    fn morph_params(&mut self, dt: f32) {
        let amt = anim::approach_k(dt, Tier::Standard.tau());
        if !self.sp.settled_to(&self.sp_target) {
            self.sp.morph_toward(&self.sp_target, amt);
            if self.sp.settled_to(&self.sp_target) {
                self.sp = self.sp_target;
            }
        }
        if !self.gp.settled_to(&self.gp_target) {
            self.gp.morph_toward(&self.gp_target, amt);
            if self.gp.settled_to(&self.gp_target) {
                self.gp = self.gp_target;
            }
        }
        if !self.hp.settled_to(&self.hp_target) {
            self.hp.morph_toward(&self.hp_target, amt);
            if self.hp.settled_to(&self.hp_target) {
                self.hp = self.hp_target;
            }
        }
        if !self.xp.settled_to(&self.xp_target) {
            self.xp.morph_toward(&self.xp_target, amt);
            if self.xp.settled_to(&self.xp_target) {
                self.xp = self.xp_target;
            }
        }
    }

    fn tick_springs(&mut self, dt: f32) {
        self.entrance.step(dt);
        self.visibility.step(dt);
        self.morph_params(dt);
        self.camera.step(dt);
        self.collection_open.step(dt);
        if self.collection_open.target == 0.0 && self.collection_open.settled() {
            self.collection_card = None;
        }
        for s in self.card.widths.values_mut() {
            s.step(dt);
        }
        let (slice_w, current) = (self.sp.slice_w, self.current);
        self.card.widths.retain(|&idx, s| !(s.settled() && s.target == slice_w && idx != current));
        for s in self.card.fades.values_mut() {
            s.step(dt);
        }
        self.card.fades.retain(|_, s| !s.settled());
        for s in self.card.hex_scales.values_mut() {
            s.step(dt);
        }
        self.card.hex_scales.retain(|_, s| !(s.settled() && s.target == 0.0));
        for s in self.card.selection.values_mut() {
            s.step(dt);
        }
        self.card.selection.retain(|_, s| !s.settled());
    }

    fn rebuild(&mut self, ctx: &mut Ctx<'_>) {
        let (vw, vh) = self.viewport;
        let mut out = std::mem::take(&mut self.out);
        out.instances.clear();
        out.hits.clear();
        out.marks.clear();
        out.near_jobs.clear();
        out.far_jobs.clear();
        out.clip = None;
        out.vis = self.visibility.value.clamp(0.0, 1.0);
        if vw <= 0.0 || vh <= 0.0 {
            self.out = out;
            return;
        }
        if let Some(atlas) = ctx.atlas.as_deref_mut() {
            atlas.begin_frame();
        }
        let entrance = self.entrance.value.clamp(0.0, 1.0);
        self.period = None;
        match self.mode {
            Mode::Slices => {
                self.rebuild_slices(ctx, &mut out, entrance);
            }
            Mode::Depth => {
                self.rebuild_depth(ctx, &mut out, entrance);
            }
            Mode::Collection => {
                self.rebuild_collection(ctx, &mut out, entrance);
            }
            Mode::Grid => out.clip = self.rebuild_grid(ctx, &mut out, entrance),
            Mode::Hex => {
                self.rebuild_hex(ctx, &mut out, entrance);
            }
            Mode::Hand => self.rebuild_hand(ctx, &mut out, entrance),
        }
        self.camera_jump = false;
        self.prefetch_ring(ctx, &mut out);
        // Nearest the focus first: what the eye is on fills in first.
        let (current, count) = (self.current, ctx.cards.len());
        let dist = |&(idx, _): &(usize, u32)| self.travel(current, idx, count).unsigned_abs();
        out.near_jobs.sort_by_key(dist);
        out.far_jobs.sort_by_key(dist);
        out.hits.reverse();
        if let Some(c) = &self.crossfade {
            let p = c.progress.value.clamp(0.0, 1.0);
            for inst in &mut out.instances {
                inst.params[2] *= p;
            }
            let old = c.old.iter().map(|i| {
                let mut i = *i;
                i.params[2] *= 1.0 - p;
                i
            });
            out.instances.splice(0..0, old);
        }
        self.out = out;
    }

    /// A card's body: its picture from the atlas when it's there (the near
    /// tier when it's drawn big), else its average colour; takes slots for
    /// what is missing.
    #[allow(clippy::too_many_arguments, reason = "skwd-wall's card body, kept whole")]
    pub(super) fn body_instance(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, idx: usize, rect: [f32; 4], corners: CardCorners, skew: f32, edge_tilt: f32, near_ok: bool) -> InstanceRaw {
        let card = ctx.cards[idx];
        let is_cur = idx == self.current;
        let is_hover = self.hover == Some(idx);
        let mut inst = InstanceRaw { rect, fill: [card.colour[0], card.colour[1], card.colour[2], 1.0], params: [skew, 0.0, 1.0, 0.0], shape: [edge_tilt, 0.0, 0.0, 0.0], ..Default::default() };
        corners.stamp(&mut inst);
        let Some(atlas) = ctx.atlas.as_deref_mut() else { return inst };
        let storm = self.scroll_vel > STORM_CUTOFF;
        let near_want = near_ok && (is_cur || is_hover || near_qualifies(storm, rect[2] * 2.0, rect[3] * 2.0));
        let known = !atlas.failed.contains(&card.key);
        if near_want {
            atlas.near.pin(card.key);
            if known && !atlas.near.is_known(card.key)
                && let Some(slot) = atlas.near.acquire(card.key)
            {
                out.near_jobs.push((idx, slot));
            }
        }
        atlas.far.pin(card.key);
        if known && !atlas.far.is_known(card.key)
            && let Some(slot) = atlas.far.acquire(card.key)
        {
            out.far_jobs.push((idx, slot));
        }
        let (source, uv_o, uv_s, layer) = if ctx.full.is_some_and(|f| f.0 == idx) {
            (SOURCE_FULL, [0.0, 0.0], [1.0, 1.0], 0)
        } else if let Some(id) = near_want.then(|| atlas.near.ready(card.key)).flatten() {
            let (o, s, l) = AtlasMap::near_uv(id);
            (SOURCE_NEAR, o, s, l)
        } else if let Some(id) = atlas.far.ready(card.key) {
            let (o, s, l) = AtlasMap::far_uv(id);
            (SOURCE_FAR, o, s, l)
        } else if let Some(id) = atlas.near.ready(card.key) {
            // Project Night Sky: drawn small, its far slot not filled yet (the style
            // just changed): the near one it has, never its bare colour.
            atlas.near.pin(card.key);
            let (o, s, l) = AtlasMap::near_uv(id);
            (SOURCE_NEAR, o, s, l)
        } else {
            (SOURCE_NONE, [0.0; 2], [1.0; 2], 0)
        };
        if source != SOURCE_NONE {
            let fade = self.card.fades.get(&card.key).map_or(1.0, |s| s.value);
            let (tw, th) = if let Some((_, w, h)) = ctx.full.filter(|f| f.0 == idx) {
                (w.max(1) as f32, h.max(1) as f32)
            } else if card.w > 0 && card.h > 0 { (card.w as f32, card.h as f32) } else { (16.0, 10.0) };
            let (co, cs) = layout::cover_crop(rect[2] * 2.0, rect[3] * 2.0, tw, th);
            inst.misc = [source, layer, 0, inst.misc[INSTANCE_FLAGS] & CHAMFER];
            inst.uv = [uv_o[0], uv_o[1], uv_s[0], uv_s[1]];
            inst.crop = [co[0], co[1], cs[0], cs[1]];
            inst.params[3] = fade.clamp(0.0, 1.0);
        }
        inst
    }

    /// A flat card: its body, its hit box and its marks.
    pub(super) fn place_card(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, spec: &CardSpec) -> (InstanceRaw, Hit) {
        let mut body = self.body_instance(ctx, out, spec.index, [spec.cx, spec.cy, spec.hw, spec.hh], spec.corners, spec.skew, spec.edge_tilt, spec.near_ok);
        body.params[2] = spec.opacity;
        if spec.hex {
            body.misc[3] |= 1;
        }
        let card = ctx.cards[spec.index];
        if card.live || card.favourite {
            out.marks.push(Mark { index: spec.index, cx: spec.cx, cy: spec.cy, hw: spec.hw, hh: spec.hh, skew: spec.skew, opacity: spec.mark_opacity, live: card.live, favourite: card.favourite });
        }
        let hit = Hit { index: spec.index, cx: spec.cx, cy: spec.cy, hw: spec.hw, hh: spec.hh, skew: spec.skew, edge_tilt: spec.edge_tilt, hex: spec.hex, hex_shape: layout::HexShape::Hexagon, triangle_direction: 0, quad: None };
        (body, hit)
    }

    /// Takes far slots for the cards just past each edge, so a step shows a
    /// picture rather than its colour.
    fn prefetch_ring(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame) {
        let count = ctx.cards.len();
        if count == 0 || self.scroll_vel > STORM_CUTOFF {
            return;
        }
        let Some(atlas) = ctx.atlas.as_deref_mut() else { return };
        let (lo, hi) = (self.vis_lo, self.vis_hi);
        let looped = self.connected();
        let span = if lo <= hi { hi - lo + 1 } else { hi + count - lo + 1 };
        let look = if looped { span.max(1).min(count.saturating_sub(span) / 2) } else { span.max(1) };
        for step in 1..=look {
            let ring = if looped { [Some((lo + count - step) % count), Some((hi + step) % count)] } else { [lo.checked_sub(step), Some(hi + step).filter(|&c| c < count)] };
            for idx in ring.into_iter().flatten() {
                let key = ctx.cards[idx].key;
                if !atlas.failed.contains(&key) && !atlas.far.is_known(key)
                    && let Some(slot) = atlas.far.acquire(key)
                {
                    out.far_jobs.push((idx, slot));
                }
            }
        }
    }
}

/// Worth the near tier: drawn wider than a far slot holds well (and not
/// skimming past).
pub(in super::super) fn near_qualifies(storm: bool, display_width: f32, display_height: f32) -> bool {
    !storm && display_width.max(display_height * 1.6) >= FAR_W as f32 * 1.3
}

pub(super) fn widen(seen: Option<(i64, i64)>, slot: i64) -> (i64, i64) {
    seen.map_or((slot, slot), |(lo, hi)| (lo.min(slot), hi.max(slot)))
}

pub(super) fn vis_range(seen: Option<(i64, i64)>, current: usize, count: usize) -> (usize, usize) {
    let Some((lo, hi)) = seen else {
        return (current, current);
    };
    let len = count as i64;
    if hi - lo + 1 >= len {
        return (0, count.saturating_sub(1));
    }
    (lo.rem_euclid(len) as usize, hi.rem_euclid(len) as usize)
}

/// `body` and, when its card is ticked, the dot on it, in drawing order.
pub(super) fn with_tick(body: InstanceRaw, ticked: bool, outline: [f32; 4]) -> impl Iterator<Item = InstanceRaw> {
    std::iter::once(body).chain(if ticked { tick_dot(&body, outline) } else { None })
}

/// A small round dot inside the card's top right corner, in the outline
/// colour with a thin dark ring: the card is ticked for the wallpaper
/// changing on its own. No words; it leans and turns with the card.
pub(super) fn tick_dot(body: &InstanceRaw, outline: [f32; 4]) -> Option<InstanceRaw> {
    let flags = body.misc[INSTANCE_FLAGS];
    if flags & BACKFACE != 0 || body.params[2] <= 0.003 {
        return None;
    }
    let size = |w: f32, h: f32| (w.min(h) * 0.045).clamp(4.0, 11.0);
    let (x, y, r) = if flags & PROJECTED != 0 {
        let (tl, tr, br) = ([body.quad_a[0], body.quad_a[1]], [body.quad_a[2], body.quad_a[3]], [body.quad_b[0], body.quad_b[1]]);
        let along = |a: [f32; 2], b: [f32; 2]| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = dx.hypot(dy).max(1.0);
            (dx / len, dy / len, len)
        };
        let (lx, ly, w) = along(tr, tl);
        let (dx, dy, h) = along(tr, br);
        let r = size(w, h);
        let m = r * 2.0;
        (tr[0] + (lx + dx) * m, tr[1] + (ly + dy) * m, r)
    } else {
        let [cx, cy, hw, hh] = body.rect;
        if flags & HEX != 0 {
            let r = size(hw * 2.0, hh * 2.0);
            (cx, cy - hh * 0.55, r)
        } else {
            let r = size(hw * 2.0, hh * 2.0);
            let m = r * 2.0;
            // The right edge at that height, as the shader leans it.
            let sx = body.params[0] * 0.5;
            let edge = hw - sx.abs() + sx * (hh - m) / hh.max(1.0);
            (cx + edge - m, cy - hh + m, r)
        }
    };
    let mut dot = InstanceRaw { rect: [x, y, r, r], fill: with_alpha(outline, 1.0), border: [0.0, 0.0, 0.0, 0.45], params: [0.0, 1.5, body.params[2], 0.0], ..Default::default() };
    dot.misc = [SOURCE_NONE, 0, body.misc[2], HEX | (CIRCLE << SHAPE_SHIFT)];
    Some(dot)
}

pub(super) fn with_alpha(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

/// skwd-wall's position parallax: the picture zoomed 1.4× and slid by where
/// the card is across the screen (−1 to 1).
pub(super) fn apply_position_parallax(body: &mut InstanceRaw, position: f32) {
    let [_, _, w, h] = body.crop;
    let (nw, nh) = (w / 1.4, h / 1.4);
    body.crop = [(1.0 - nw) * (0.5 + position.clamp(-1.0, 1.0) * 0.5), (1.0 - nh) * 0.5, nw, nh];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_ranges_wrap_and_cover() {
        assert_eq!(vis_range(None, 3, 10), (3, 3));
        assert_eq!(vis_range(Some((-2, 1)), 0, 10), (8, 1));
        assert_eq!(vis_range(Some((-5, 6)), 0, 10), (0, 9));
        assert_eq!(widen(Some(widen(None, 4)), -1), (-1, 4));
    }

    #[test]
    fn pictures_are_asked_for_nearest_the_focus_first() {
        crate::island::motion::set_feel(nightsky_theme::Motion::Snap, false);
        let cards: Vec<Card> = (0..30).map(|i| Card { key: i, w: 1920, h: 1200, colour: [0.5; 4], live: false, favourite: false, ticked: false }).collect();
        let mut atlas = AtlasMap::new(cards.len());
        let mut s = Scene::new(Mode::Slices, test_sp(), GridParams::default(), HexParams::default(), &test_xp());
        s.set_viewport(2560.0, 1600.0);
        s.reset_to_index(12, cards.len());
        s.tick(1.0 / 60.0, Ctx { cards: &cards, atlas: Some(&mut atlas), outline: [1.0; 4], full: None });
        let far: Vec<u64> = s.frame().far_jobs.iter().map(|&(i, _)| (i as i64 - 12).unsigned_abs()).collect();
        assert!(far.len() > 5 && far[0] == 0);
        assert!(far.windows(2).all(|w| w[0] <= w[1]), "{far:?}");
        assert_eq!(s.frame().near_jobs.first().map(|j| j.0), Some(12));
    }

    pub(super) fn test_sp() -> SliceParams {
        SliceParams { parallax: false, shadows: false, offset_x: 0.0, offset_y: 0.0, slice_w: 135.0, expanded_w: 924.0, slice_h: 520.0, spacing: -30.0, skew: -28.0, edge_tilt: 0.0, visible_count: 12, corners: CardCorners::default(), wobble: false, wobble_strength: 0.0 }
    }

    pub(super) fn test_xp() -> ExtraParams {
        ExtraParams { depth: Default::default(), collection: Default::default(), hand: Default::default() }
    }
}
