// Adapted from skwd-wall by liixini (MIT), src/app/scene/core/{view_hand,
// hand_state}.rs at commit 79fdbd6bc43084b38d4388280468c8f4d6f052cc.
//! The hand: a few cards held in a fan in 3D, the focus lifted to the
//! middle; stepping past its ends deals the next hand (the cards leave and the next ones arrive, one
//! of five moves, with ghost trails and, for the ribbon move, cut strips).
//!
//! Left out from skwd-wall: card flips, the reveal and its slats, the
//! tilt toward the pointer, the blurred backdrop and the idle bob (the picker is still at rest).

use super::anim::Tier;
use super::geom::{Mat4, Vec3};
use super::hand::{self, Axis, CARD_STAGGER_MS, CROP_ZOOM, Camera, EASE_DEAL_IN, EASE_DEAL_OUT, EASE_RIBBON_IN, EASE_RIBBON_OUT, GHOST_LEVELS, IN_MS, Move, OUT_MS, PAD, Pose, PoseTween, Quad, RIBBON_CARD_STAGGER_MS, RIBBON_STAGGER_MS, SWAP_GAP_MS};
use super::instance::{GHOST, InstanceRaw, PROJECTED, RIBBON_COLUMNS};
use super::layout::{CardCorners, HexShape, Hit, Mode};
use super::scene::{CardAnim, Ctx, DealPhase, Frame, HandDeal, Mark, Scene, with_alpha};

const DEAL_KICK_Y: f32 = 620.0;
const DEAL_KICK_X: f32 = 280.0;

pub(super) struct Stage {
    hw: f32,
    hh: f32,
    corners: CardCorners,
    skew: f32,
    cam: Camera,
    rig: (f32, f32),
    parallax: (f32, f32),
    viewport: (f32, f32),
}

impl Stage {
    fn fitted(&self, hw: f32, hh: f32) -> CardCorners {
        self.corners.clamped(hw.min(hh) - 1.0)
    }
}

struct Draw {
    depth: f32,
    inst: InstanceRaw,
    hit: Option<Hit>,
}

impl Scene {
    fn hand_stage_scale(&self) -> f32 {
        hand::stage_scale(self.viewport.0, self.viewport.1)
    }

    fn hand_push(&self) -> f32 {
        let len = self.hand.shown.len();
        (0..len).map(|slot| self.hand_sel_t(self.hand.offset + slot)).sum::<f32>().clamp(0.0, 1.0)
    }

    fn hand_sel_t(&self, idx: usize) -> f32 {
        self.card.selection.get(&idx).map_or(if idx == self.current { 1.0 } else { 0.0 }, |s| s.value.clamp(0.0, 1.0))
    }

    fn hand_rest_pose(&self, slot: usize, len: usize, push: f32) -> Pose {
        let hp = self.xp.hand;
        let k = self.hand_stage_scale();
        let idx = self.hand.offset + slot;
        let base = hand::fan_slot(slot, len, None);
        let mut n = base;
        for other in (0..len).filter(|other| *other != slot) {
            let t = self.hand_sel_t(self.hand.offset + other);
            if t > 0.0 {
                n += t * (hand::fan_slot(slot, len, Some(other)) - base);
            }
        }
        let sel_t = self.hand_sel_t(idx);
        let fan = hand::fan_pose(n, &hp.fan(k), k, 1.0 + 0.24 * push, -150.0 * k * push, 1.0);
        Pose::mix(&fan, &hand::sel_pose(k), sel_t)
    }

    fn hand_slot_n(slot: usize, len: usize) -> f32 {
        slot as f32 - (len.max(1) as f32 - 1.0) * 0.5
    }

    pub(super) fn hand_select(&mut self, idx: usize, count: usize) {
        let size = self.xp.hand.count;
        let len = hand::hand_len(self.hand.offset, count, size);
        let inside = idx >= self.hand.offset && idx < self.hand.offset + len;
        if inside && self.hand.deal.is_none() {
            let ms = self.motion_ms(Tier::Standard);
            self.swap_selection(self.current, idx, ms);
            return;
        }
        if inside {
            return;
        }
        let new_offset = hand::hand_window(idx, count, size);
        self.current = idx;
        self.hand_deal(new_offset);
    }

    fn hand_deal(&mut self, new_offset: usize) {
        let hp = self.xp.hand;
        let k = self.hand_stage_scale();
        let ss = hp.speed_scale();
        let mv = hand::pick_move(hp.moves, self.hand.cycle);
        self.hand.cycle = mv;
        self.hand.deals += 1;
        let seed = hand::rnd(self.hand.deals as f32, 1.0, 2.0, 3.0);
        let (nr, axis) = (hp.ribbons, hp.axis);
        let push = self.hand_push();
        let len = self.hand.shown.len();
        let ribbon_out = |slot: usize, r: usize| (slot as f32 * RIBBON_CARD_STAGGER_MS + r as f32 * RIBBON_STAGGER_MS) * ss;
        let cards = match self.hand.deal.take() {
            Some(deal) => {
                let now = deal.t;
                let mut cards = deal.cards;
                for card in &mut cards {
                    let to = hand::move_pose(mv, card.n, 1.0, k);
                    let delay = card.slot as f32 * CARD_STAGGER_MS * ss;
                    card.pose.retarget(now, to, delay, OUT_MS * ss, EASE_DEAL_OUT);
                    for (level, ghost) in card.ghosts.iter_mut().enumerate() {
                        ghost.retarget(now, to, delay, OUT_MS * GHOST_LEVELS[level].2 * ss, EASE_DEAL_OUT);
                    }
                    if mv == Move::Ribbon {
                        card.ribbons.resize(nr, PoseTween::new(Pose::REST, Pose::REST, 0.0, 1.0, EASE_RIBBON_OUT));
                        for (r, ribbon) in card.ribbons.iter_mut().enumerate() {
                            ribbon.retarget(now, hand::ribbon_deal_pose(r, 1.0, k, axis), ribbon_out(card.slot, r), OUT_MS * ss, EASE_RIBBON_OUT);
                        }
                    } else {
                        for ribbon in &mut card.ribbons {
                            ribbon.retarget(now, Pose::REST, 0.0, OUT_MS * ss, EASE_RIBBON_OUT);
                        }
                    }
                }
                cards
            }
            None => (0..len)
                .map(|slot| {
                    let n = Self::hand_slot_n(slot, len);
                    let from = self.hand_rest_pose(slot, len, push);
                    let to = hand::move_pose(mv, n, 1.0, k);
                    let delay = slot as f32 * CARD_STAGGER_MS * ss;
                    let ribbons = if mv == Move::Ribbon { (0..nr).map(|r| PoseTween::new(Pose::REST, hand::ribbon_deal_pose(r, 1.0, k, axis), ribbon_out(slot, r), OUT_MS * ss, EASE_RIBBON_OUT)).collect() } else { Vec::new() };
                    CardAnim { index: self.hand.shown[slot], slot, n, pose: PoseTween::new(from, to, delay, OUT_MS * ss, EASE_DEAL_OUT), ribbons, ghosts: GHOST_LEVELS.map(|(_, _, mult)| PoseTween::new(from, to, delay, OUT_MS * mult * ss, EASE_DEAL_OUT)) }
                })
                .collect(),
        };
        let end = Self::deal_end(&cards) + SWAP_GAP_MS * ss / 1000.0;
        self.hand.deal = Some(HandDeal { phase: DealPhase::Out, t: 0.0, mv, cards, end });
        self.hand.offset = new_offset;
        self.card.selection.clear();
        self.hover = None;
        if !crate::island::motion::feel().calm() {
            self.hand.rig_y.velocity += (hand::rnd(seed, 1.0, 2.0, 3.0) - 0.5) * DEAL_KICK_Y;
            self.hand.rig_x.velocity += (hand::rnd(seed, 3.0, 2.0, 1.0) - 0.5) * DEAL_KICK_X;
        }
        self.needs_frame = true;
    }

    fn deal_end(cards: &[CardAnim]) -> f32 {
        cards.iter().map(|card| card.ribbons.iter().map(PoseTween::end).fold(card.pose.end(), f32::max)).fold(0.0, f32::max)
    }

    fn hand_swap(&mut self, count: usize) {
        let hp = self.xp.hand;
        let k = self.hand_stage_scale();
        let ss = hp.speed_scale();
        let offset = self.hand.offset;
        let Some(deal) = self.hand.deal.as_mut() else { return };
        let len = hand::hand_len(offset, count, hp.count);
        let mv = deal.mv;
        deal.cards = (0..len)
            .map(|slot| {
                let n = Self::hand_slot_n(slot, len);
                let from = hand::move_pose(mv, n, -1.0, k);
                let to = hand::fan_pose(n, &hp.fan(k), k, 1.0, 0.0, 1.0);
                let delay = slot as f32 * CARD_STAGGER_MS * ss;
                let ribbons = if mv == Move::Ribbon {
                    (0..hp.ribbons).map(|r| PoseTween::new(hand::ribbon_deal_pose(r, -1.0, k, hp.axis), Pose::REST, (slot as f32 * RIBBON_CARD_STAGGER_MS + (hp.ribbons - 1 - r) as f32 * RIBBON_STAGGER_MS) * ss, IN_MS * ss, EASE_RIBBON_IN)).collect()
                } else {
                    Vec::new()
                };
                CardAnim { index: offset + slot, slot, n, pose: PoseTween::new(from, to, delay, IN_MS * ss, EASE_DEAL_IN), ribbons, ghosts: GHOST_LEVELS.map(|(_, _, mult)| PoseTween::new(from, to, delay, IN_MS * mult * ss, EASE_DEAL_IN)) }
            })
            .collect();
        deal.end = Self::deal_end(&deal.cards);
        deal.phase = DealPhase::In;
        deal.t = 0.0;
    }

    fn hand_land(&mut self) {
        self.hand.deal = None;
        let mut on = super::anim::unit_ms(0.0, self.motion_ms(Tier::Standard));
        on.to(1.0);
        self.card.selection.insert(self.current, on);
        self.needs_frame = true;
    }

    pub(super) fn tick_hand(&mut self, ctx: &Ctx<'_>, dt: f32) {
        if self.mode != Mode::Hand {
            return;
        }
        self.hand.rig_x.step(dt);
        self.hand.rig_y.step(dt);
        let count = ctx.cards.len();
        if let Some(deal) = self.hand.deal.as_mut() {
            deal.t += dt.min(0.05);
            if deal.t >= deal.end {
                match deal.phase {
                    DealPhase::Out => {
                        if count == 0 {
                            self.hand.deal = None;
                        } else {
                            self.hand_swap(count);
                        }
                    }
                    DealPhase::In => self.hand_land(),
                }
            }
        }
    }

    pub(super) fn hand_animating(&self) -> bool {
        self.mode == Mode::Hand && (self.hand.deal.is_some() || !self.hand.rig_x.settled() || !self.hand.rig_y.settled())
    }

    pub(super) fn hand_reset(&mut self, count: usize) {
        if self.hand.deal.is_none() {
            self.hand.offset = hand::hand_window(self.current, count, self.xp.hand.count);
        }
        self.hand.deal = None;
        self.needs_frame = true;
    }

    fn hand_stage(&self) -> Stage {
        let (vw, vh) = self.viewport;
        let hp = self.xp.hand;
        let k = self.hand_stage_scale();
        let rig = (self.hand.rig_x.value, self.hand.rig_y.value);
        let (hw, hh) = (hp.card_w * k * 0.5, hp.card_h * k * 0.5);
        let mut stage = Stage {
            hw,
            hh,
            corners: hp.corners.scaled(k),
            skew: hp.skew * k,
            cam: Camera { d: hp.perspective * k, origin: [self.center_x() + hp.offset_x * vw * 0.5, vh * hand::ANCHOR_Y + hp.offset_y * vh * 0.5], shift: [0.0, hand::PERSPECTIVE_DROP * vh] },
            rig,
            parallax: hand::parallax(rig.0, rig.1, k),
            viewport: (vw, vh),
        };
        stage.corners = stage.fitted(hw, hh);
        stage
    }

    pub(super) fn rebuild_hand(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, entrance: f32) {
        let count = ctx.cards.len();
        if count == 0 {
            self.hand.shown.clear();
            return;
        }
        self.current = self.current.min(count - 1);
        let hp = self.xp.hand;
        let stage = self.hand_stage();
        let mut draws: Vec<Draw> = Vec::with_capacity(48);
        let size = hp.count.max(1);
        if let Some(deal) = self.hand.deal.take() {
            self.hand.shown = deal.cards.iter().map(|card| card.index).collect();
            for card in &deal.cards {
                if card.index >= count {
                    continue;
                }
                let pose = card.pose.at(deal.t);
                let m = Self::hand_card_matrix(&stage, &pose);
                if hp.ghosts {
                    for (level, ghost) in card.ghosts.iter().enumerate() {
                        let gm = Self::hand_card_matrix(&stage, &ghost.at(deal.t));
                        self.hand_ghost(ctx, out, &mut draws, &stage, card.index, &gm, level, self.staggered(entrance, card.index));
                    }
                }
                if card.ribbons.is_empty() {
                    self.hand_plain(ctx, out, &mut draws, &stage, card.index, card.n, &m, self.staggered(entrance, card.index), false, 0.0);
                } else {
                    let poses: Vec<Pose> = card.ribbons.iter().map(|r| r.at(deal.t)).collect();
                    self.hand_ribbons(ctx, out, &mut draws, &stage, card.index, card.n, &m, &poses, self.staggered(entrance, card.index));
                }
            }
            self.hand.deal = Some(deal);
        } else {
            let len = hand::hand_len(self.hand.offset, count, size);
            if self.current < self.hand.offset || self.current >= self.hand.offset + len {
                self.hand.offset = hand::hand_window(self.current, count, size);
            }
            let offset = self.hand.offset;
            let len = hand::hand_len(offset, count, size);
            self.hand.shown = (offset..offset + len).collect();
            let push = self.hand_push();
            for slot in 0..len {
                let idx = offset + slot;
                let n = Self::hand_slot_n(slot, len);
                let sel_t = self.hand_sel_t(idx);
                let pose = self.hand_rest_pose(slot, len, push);
                let m = Self::hand_card_matrix(&stage, &pose);
                self.hand_plain(ctx, out, &mut draws, &stage, idx, n, &m, self.staggered(entrance, idx), true, sel_t);
            }
        }
        draws.sort_by(|a, b| a.depth.total_cmp(&b.depth));
        for draw in draws {
            if let Some(hit) = draw.hit {
                out.hits.push(hit);
            }
            out.instances.push(draw.inst);
        }
        let len = hand::hand_len(self.hand.offset, count, size);
        self.vis_lo = self.hand.offset;
        self.vis_hi = (self.hand.offset + len).saturating_sub(1).max(self.vis_lo);
    }

    fn hand_card_matrix(stage: &Stage, pose: &Pose) -> Mat4 {
        hand::rot(hand::X, stage.rig.0) * hand::rot(hand::Y, stage.rig.1) * pose.matrix()
    }

    #[allow(clippy::too_many_arguments, reason = "skwd-wall's card placement, kept whole")]
    fn hand_quad(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, idx: usize, quad: &Quad, locals: [f32; 4], stage: &Stage, columns: bool, shift: (f32, f32)) -> InstanceRaw {
        let (hw, hh) = (stage.hw, stage.hh);
        let [cx, cy, _, _] = quad.bounds();
        let mut inst = self.body_instance(ctx, out, idx, [cx, cy, hw, hh], stage.fitted(hw, hh), stage.skew, 0.0, true);
        inst.shape[1] = stage.skew.abs() * 0.5;
        if inst.misc[0] > 0 {
            let [x, y, w, h] = inst.crop;
            let (nw, nh) = (w / CROP_ZOOM, h / CROP_ZOOM);
            let sx = shift.0 / (hw * 2.0).max(1.0) * nw;
            let sy = shift.1 / (hh * 2.0).max(1.0) * nh;
            inst.crop = [(x + (w - nw) * 0.5 + sx).clamp(x, x + w - nw), (y + (h - nh) * 0.5 + sy).clamp(y, y + h - nh), nw, nh];
        }
        inst.misc[3] |= PROJECTED | if columns { RIBBON_COLUMNS } else { 0 };
        inst.border = [0.0, 0.0, 0.0, 0.5];
        inst.params[1] = 1.0;
        set_quad(&mut inst, quad, locals);
        inst
    }

    #[allow(clippy::too_many_arguments, reason = "skwd-wall's card placement, kept whole")]
    fn hand_plain(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, draws: &mut Vec<Draw>, stage: &Stage, idx: usize, n: f32, m: &Mat4, opacity: f32, held: bool, sel_t: f32) {
        let quad = hand::project_quad(&stage.cam, m, &hand::card_corners(stage.hw, stage.hh, PAD + stage.skew.abs() * 0.5, PAD));
        if !quad.facing() || !quad.visible(stage.viewport.0, stage.viewport.1) {
            return;
        }
        let depth_factor = 1.0 - 0.16 * n.abs();
        let shift = (stage.parallax.0 * depth_factor, stage.parallax.1 * depth_factor);
        let mut inst = self.hand_quad(ctx, out, idx, &quad, hand::card_locals(stage.hh, PAD), stage, false, shift);
        inst.params[2] = opacity;
        let prim = ctx.outline;
        if held {
            let base = [0.0, 0.0, 0.0, 0.5];
            let cur = with_alpha(prim, 1.0);
            inst.border = std::array::from_fn(|k| base[k] + (cur[k] - base[k]) * sel_t);
            inst.params[1] = 1.0 + 2.0 * sel_t;
        }
        let [cx, cy, hw, hh] = quad.bounds();
        let hit = held.then_some(Hit { index: idx, cx, cy, hw, hh, skew: 0.0, edge_tilt: 0.0, hex: false, hex_shape: HexShape::Hexagon, triangle_direction: 0, quad: Some(quad.pts.map(|p| [p[0], p[1]])) });
        let card = ctx.cards[idx];
        if held && idx == self.current && (card.live || card.favourite) {
            out.marks.push(Mark { index: idx, cx, cy, hw, hh, skew: 0.0, opacity, live: card.live, favourite: card.favourite });
        }
        let dot = if card.ticked { super::scene::tick_dot(&inst, prim) } else { None };
        draws.push(Draw { depth: quad.depth, inst, hit });
        if let Some(dot) = dot {
            // Right after its card, whatever comes between in depth.
            draws.push(Draw { depth: quad.depth + 1e-4, inst: dot, hit: None });
        }
    }

    #[allow(clippy::too_many_arguments, reason = "skwd-wall's card placement, kept whole")]
    fn hand_ribbons(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, draws: &mut Vec<Draw>, stage: &Stage, idx: usize, n: f32, m_card: &Mat4, poses: &[Pose], opacity: f32) {
        let hp = self.xp.hand;
        let axis = hp.axis;
        let columns = axis == Axis::Columns;
        let total = if columns { stage.hw * 2.0 } else { stage.hh * 2.0 };
        let pad_x = PAD + stage.skew.abs() * 0.5;
        let (pad_along, pad_cross) = if columns { (pad_x, PAD) } else { (PAD, pad_x) };
        let cuts = hand::ribbon_cuts(poses.len(), total, pad_along);
        let depth_factor = 1.0 - 0.16 * n.abs();
        let shift = (stage.parallax.0 * depth_factor, stage.parallax.1 * depth_factor);
        for (cut, pose) in cuts.iter().zip(poses) {
            let origin = hand::ribbon_origin(cut, axis);
            let back = match axis {
                Axis::Rows => Mat4::from_translation(Vec3::new(0.0, -cut.mid, 0.0)),
                Axis::Columns => Mat4::from_translation(Vec3::new(-cut.mid, 0.0, 0.0)),
            };
            let m = *m_card * origin * pose.matrix() * back;
            let quad = hand::project_quad(&stage.cam, &m, &hand::ribbon_corners(cut, axis, stage.hw, stage.hh, pad_cross));
            if !quad.visible(stage.viewport.0, stage.viewport.1) || !quad.facing() {
                continue;
            }
            let mut inst = self.hand_quad(ctx, out, idx, &quad, hand::ribbon_locals(cut, axis), stage, columns, shift);
            inst.params[2] = opacity;
            draws.push(Draw { depth: quad.depth, inst, hit: None });
        }
    }

    #[allow(clippy::too_many_arguments, reason = "skwd-wall's card placement, kept whole")]
    fn hand_ghost(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, draws: &mut Vec<Draw>, stage: &Stage, idx: usize, m: &Mat4, level: usize, entrance: f32) {
        let quad = hand::project_quad(&stage.cam, m, &hand::card_corners(stage.hw, stage.hh, PAD + stage.skew.abs() * 0.5, PAD));
        if !quad.visible(stage.viewport.0, stage.viewport.1) {
            return;
        }
        let (alpha, blur, _) = GHOST_LEVELS[level];
        let mut inst = self.hand_quad(ctx, out, idx, &quad, hand::card_locals(stage.hh, PAD), stage, false, (0.0, 0.0));
        if inst.misc[0] == 0 {
            return;
        }
        inst.misc[3] |= GHOST;
        inst.flip[3] = blur;
        inst.border = [0.0; 4];
        inst.params[1] = 0.0;
        inst.params[2] = alpha * entrance;
        draws.push(Draw { depth: quad.depth, inst, hit: None });
    }
}

fn set_quad(inst: &mut InstanceRaw, quad: &Quad, locals: [f32; 4]) {
    let [tl, tr, br, bl] = quad.pts;
    inst.quad_a = [tl[0], tl[1], tr[0], tr[1]];
    inst.quad_b = [br[0], br[1], bl[0], bl[1]];
    inst.quad_w = [tl[2], tr[2], br[2], bl[2]];
    inst.quad_l = locals;
}
