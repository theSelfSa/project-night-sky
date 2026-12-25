// Adapted from skwd-wall by liixini (MIT), src/app/scene/core/{view_slices,
// view_depth,view_hex,view_grid,view_collection}.rs at commit
// 79fdbd6bc43084b38d4388280468c8f4d6f052cc.
//! The flat views: slices (a row of narrow cards, the focus opened), depth
//! (cards shrinking away to each side), hexagons, the grid in its layouts,
//! and the collection (a tilted stack, the focus lifted out).

use super::anim::smoothstep;
use super::geom::Mat4;
use super::hand::{self, Camera, PAD, Quad};
use super::instance::{CHAMFER, INSTANCE_FLAGS, InstanceRaw, PROJECTED, UNFRAMED_RECT, WOBBLE};
use super::layout::{self, CardCorners, CollectionParams, GridLayout, GridParams, HexCurve, HexShape, Hit, Mode, SliceParams, signed_hash};
use super::scene::{CardSpec, Ctx, Frame, Rect, Scene, TOP_BAR, apply_position_parallax, vis_range, widen, with_alpha, with_tick};

const FALLBACK_ASPECT: f32 = 16.0 / 9.0;
/// Coverflow: how far off the eye is, and how far behind the focus the
/// others stand, in card widths.
const COVER_EYE: f32 = 2.6;
const COVER_BACK: f32 = 0.9;

fn aspect_of(ctx: &Ctx<'_>, idx: usize) -> Option<f32> {
    let c = ctx.cards[idx];
    (c.w > 0 && c.h > 0).then_some(c.w as f32 / c.h as f32)
}

impl Scene {
    // ── slices ───────────────────────────────────────────────────────

    pub(super) fn rebuild_slices(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, entrance: f32) -> Option<Rect> {
        let (vw, vh) = self.viewport;
        let sp = self.sp;
        let count = ctx.cards.len();
        let strip_w = (sp.layout_width(sp.expanded_w) + (sp.visible_count.saturating_sub(1)) as f32 * sp.slice_stride()).min(self.avail_w() - 40.0);
        let half_view = strip_w / 2.0;
        let cx = self.center_x() + sp.offset_x * vw * 0.5;
        let cy = vh * 0.5 + sp.offset_y * vh * 0.5;
        let card_h = sp.slice_h + TOP_BAR + 60.0;
        if count == 0 {
            return None;
        }
        self.current = self.current.min(count - 1);

        let mut centers = Vec::with_capacity(count);
        let (mut acc, mut tacc, mut target_center) = (0.0f32, 0.0f32, 0.0f32);
        for idx in 0..count {
            let layout_w = sp.layout_width(self.width_of(idx));
            centers.push(acc + layout_w * 0.5);
            acc += layout_w + sp.spacing;
            let target_layout_w = sp.layout_width(self.target_width_of(idx));
            if idx == self.current {
                target_center = tacc + target_layout_w * 0.5;
            }
            tacc += target_layout_w + sp.spacing;
        }

        let margin = sp.expanded_w;
        self.set_period(acc, tacc, strip_w + 2.0 * margin, count);
        let ms = self.motion_ms(super::anim::Tier::Standard);
        super::anim::rezeta(&mut self.camera, ms, if sp.wobble { 0.45 } else { 1.0 });
        self.position_slice_camera(target_center, strip_w);
        let cam = self.camera.value;
        let bend = layout::wobble_bend(self.camera.velocity, sp.expanded_w);

        let top = cy - card_h * 0.5 + TOP_BAR + 15.0;
        let item_cy = top + sp.slice_h * 0.5;

        let mut seen = None;
        let mut visible: Vec<usize> = (0..count)
            .filter(|&idx| {
                let half_w = self.width_of(idx) * 0.5;
                let (center, turns) = self.near(centers[idx], cam);
                let x0 = center - half_w - (cam - half_view);
                let x1 = center + half_w - (cam - half_view);
                let shown = x1 >= -margin && x0 <= strip_w + margin;
                if shown {
                    seen = Some(widen(seen, idx as i64 + turns * count as i64));
                }
                shown
            })
            .collect();
        (self.vis_lo, self.vis_hi) = vis_range(seen, self.current, count);
        self.slice_order(&mut visible, count);

        for &idx in &visible {
            let w = self.width_of(idx);
            let item_cx = cx - cam + self.near(centers[idx], cam).0;
            let opacity = layout::slice_opacity(item_cx, cx, half_view, sp.layout_width(sp.expanded_w), sp.slice_stride()) * self.staggered(entrance, idx);
            if opacity <= 0.01 {
                continue;
            }
            self.slice_card(ctx, out, idx, w, item_cx, item_cy, opacity, half_view, bend, sp, sp.parallax.then_some((item_cx - cx) / (half_view * 1.2).max(1.0)));
        }
        Some(Rect { x: cx - half_view, y: item_cy - sp.slice_h * 0.5, width: strip_w, height: sp.slice_h })
    }

    pub(super) fn position_slice_camera(&mut self, cur_center: f32, reach: f32) {
        if self.layout_camera_anchor || !self.sp.settled_to(&self.sp_target) {
            self.camera.snap(cur_center);
            self.layout_camera_anchor = false;
        } else {
            self.aim_camera(cur_center, reach);
        }
    }

    /// Far cards first, the pointer's next to last, the focus on top.
    fn slice_order(&self, visible: &mut [usize], count: usize) {
        visible.sort_by_key(|&idx| {
            if idx == self.current {
                i64::MAX
            } else if Some(idx) == self.hover {
                i64::MAX - 1
            } else {
                -self.travel(self.current, idx, count).abs()
            }
        });
    }

    #[allow(clippy::too_many_arguments, reason = "skwd-wall's card placement, kept whole")]
    pub(super) fn slice_card(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, idx: usize, w: f32, item_cx: f32, item_cy: f32, opacity: f32, half_view: f32, bend: f32, sp: SliceParams, parallax: Option<f32>) {
        let cx = self.center_x() + sp.offset_x * self.viewport.0 * 0.5;
        let is_current = idx == self.current;
        let is_hover = Some(idx) == self.hover;
        let corners = sp.corners.sheared(w, sp.slice_h, sp.skew, sp.edge_tilt);
        if sp.shadows {
            let (sh_x, sh_y, sh_a) = if is_current { (4.0, 10.0, 0.5) } else { (2.0, 5.0, 0.3) };
            let mut shadow = InstanceRaw { rect: [item_cx + sh_x, item_cy + sh_y, w * 0.5, sp.slice_h * 0.5], fill: [0.0, 0.0, 0.0, sh_a], params: [sp.skew, 0.0, opacity, 0.0], shape: [sp.edge_tilt, 0.0, 0.0, 0.0], ..Default::default() };
            corners.stamp(&mut shadow);
            out.instances.push(shadow);
        }
        let depth_unframed = self.mode == Mode::Depth && !self.xp.depth.selection_frame;
        let (mut body, hit) = self.place_card(
            ctx,
            out,
            &CardSpec { index: idx, cx: item_cx, cy: item_cy, hw: w * 0.5, hh: sp.slice_h * 0.5, skew: sp.skew, edge_tilt: sp.edge_tilt, corners, hex: false, opacity, mark_opacity: if self.mode == Mode::Depth && !is_current { 0.0 } else { opacity }, near_ok: true },
        );
        let sel = self.sel_of(idx);
        frame_slice(&mut body, ctx.outline, is_hover, sel, if depth_unframed { 0.0 } else { sel });
        if depth_unframed {
            body.border = [0.0; 4];
            body.params[1] = 0.0;
            if sp.skew == 0.0 && sp.edge_tilt == 0.0 && corners.sizes == [0.0; 4] {
                body.misc[3] |= UNFRAMED_RECT;
            }
        }
        if sp.wobble {
            let pad = layout::wobble_pad(sp.wobble_strength);
            body.rect[2] *= pad;
            body.rect[3] *= pad;
            body.flip[2] = pad;
            body.misc[3] |= WOBBLE;
            body.flip[3] = bend * sp.wobble_strength;
            body.flip[1] = ((item_cx - cx) / half_view.max(1.0)).clamp(-1.0, 1.0) * 0.5;
        }
        if let Some(position) = parallax {
            apply_position_parallax(&mut body, position);
        }
        out.instances.extend(with_tick(body, ctx.cards[hit.index].ticked, ctx.outline));
        out.hits.push(hit);
    }

    /// How far card `idx` is the focus, 0 to 1.
    fn sel_of(&self, idx: usize) -> f32 {
        self.card.selection.get(&idx).map_or(if idx == self.current { 1.0 } else { 0.0 }, |s| s.value.clamp(0.0, 1.0))
    }

    // ── depth ────────────────────────────────────────────────────────

    /// Project Night Sky's Coverflow: the focus facing you in the middle, large; the
    /// others stand back on either side, turned in toward it. In true
    /// perspective, on the depth view's own camera, so it glides and goes
    /// round as that does and looks the same with three cards or thousands.
    #[allow(clippy::too_many_arguments, reason = "the depth view's own numbers")]
    fn covers(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, visible: &[i64], center: f32, radius: f32, size: (f32, f32), fit: f32, entrance: f32) {
        let dp = self.xp.depth;
        let (cx, cy) = (self.center_x(), self.viewport.1 * 0.5);
        let camera = Camera { d: size.0 * COVER_EYE, origin: [cx, cy], shift: [0.0, 0.0] };
        let (hw, hh) = (size.0 * 0.5, size.1 * 0.5);
        let count = ctx.cards.len();
        let corners = self.sp.corners.scaled(fit).clamped(hw.min(hh));
        for &slot in visible {
            let idx = slot.rem_euclid(count as i64) as usize;
            let n = slot as f32 - center;
            let opacity = smoothstep((radius + 1.0 - n.abs()).clamp(0.0, 1.0)) * self.staggered(entrance, idx);
            if opacity <= 0.0001 {
                continue;
            }
            let aside = n.abs().min(1.0);
            let x = n.signum() * (aside * dp.first + (n.abs() - 1.0).max(0.0) * dp.spacing) * fit;
            // Set back, its outer edge the nearer one.
            let m = hand::Pose::new([x, 0.0, -COVER_BACK * size.0 * aside], &[hand::Rot::new([0.0, 1.0, 0.0], -n.signum() * aside * dp.turn)], 1.0).matrix();
            let quad = hand::project_quad(&camera, &m, &hand::card_corners(hw, hh, PAD, PAD));
            let is_current = idx == self.current;
            let (mut body, mut hit) = self.place_card(ctx, out, &CardSpec { index: idx, cx: cx + x, cy, hw, hh, skew: 0.0, edge_tilt: 0.0, corners, hex: false, opacity, mark_opacity: if is_current { opacity } else { 0.0 }, near_ok: true });
            let [tl, tr, br, bl] = quad.pts;
            body.misc[3] |= PROJECTED;
            body.quad_a = [tl[0], tl[1], tr[0], tr[1]];
            body.quad_b = [br[0], br[1], bl[0], bl[1]];
            body.quad_w = [tl[2], tr[2], br[2], bl[2]];
            body.quad_l = hand::card_locals(hh, PAD);
            if self.sp.shadows {
                let mut shadow = body;
                shadow.misc = [0, 0, 0, PROJECTED | (body.misc[INSTANCE_FLAGS] & CHAMFER)];
                shadow.fill = [0.0, 0.0, 0.0, if is_current { 0.5 } else { 0.3 }];
                let drop = if is_current { 10.0 } else { 5.0 };
                for pair in [&mut shadow.quad_a, &mut shadow.quad_b] {
                    pair[1] += drop;
                    pair[3] += drop;
                }
                out.instances.push(shadow);
            }
            let sel = self.sel_of(idx);
            frame_slice(&mut body, ctx.outline, Some(idx) == self.hover, sel, sel);
            // Where it is drawn, without the edge's padding.
            let drawn = hand::project_quad(&camera, &m, &hand::card_corners(hw, hh, 0.0, 0.0));
            [hit.cx, hit.cy, hit.hw, hit.hh] = drawn.bounds();
            hit.quad = Some(drawn.pts.map(|p| [p[0], p[1]]));
            out.instances.extend(with_tick(body, ctx.cards[hit.index].ticked, ctx.outline));
            out.hits.push(hit);
        }
    }

    pub(super) fn rebuild_depth(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, entrance: f32) -> Option<Rect> {
        let count = ctx.cards.len();
        if count == 0 {
            return None;
        }
        self.current = self.current.min(count - 1);
        let radius = (self.sp.visible_count.clamp(3, 21) as f32 - 1.0) * 0.5;
        self.set_period(count as f32, count as f32, 2.0 * (radius + 1.0), count);
        super::anim::rezeta(&mut self.camera, self.xp.depth.navigation_ms, 1.0);
        if self.layout_camera_anchor {
            self.camera.snap(self.current as f32);
            self.layout_camera_anchor = false;
        } else {
            self.aim_camera(self.current as f32, 2.0 * radius + 1.0);
        }
        let center = if self.connected() { self.camera.value } else { self.camera.value.clamp(0.0, count.saturating_sub(1) as f32) };
        let falloff = self.xp.depth.falloff;
        let spacing = self.xp.depth.spacing;
        let parallax_extent = depth_offset(radius + 1.0, falloff);
        let height = self.sp.slice_h.max(1.0);
        let width = self.xp.depth.width;
        let turned = self.xp.depth.turn > 0.0;
        let natural_span = if turned { (self.xp.depth.first + (radius - 1.0) * spacing) * COVER_EYE / (COVER_EYE + COVER_BACK) + width * 0.25 } else { depth_offset(radius, falloff) * spacing + width * 0.5 };
        let fit = ((self.avail_w() * 0.5 - 36.0).max(1.0) / natural_span).min(self.viewport.1 * 0.7 / height).min(1.0);
        let width = width * fit;
        let height = height * fit;
        let cx = self.center_x();
        let cy = self.viewport.1 * 0.5;
        let (low, high) = self.slot_window(center, radius + 1.0, count);
        (self.vis_lo, self.vis_hi) = vis_range(Some((low, high)), self.current, count);
        let mut visible: Vec<i64> = (low..=high).collect();
        visible.sort_by(|&a, &b| (b as f32 - center).abs().total_cmp(&(a as f32 - center).abs()));
        if turned {
            self.covers(ctx, out, &visible, center, radius, (width, height), fit, entrance);
            visible.clear();
        }
        for slot in visible {
            let idx = slot.rem_euclid(count as i64) as usize;
            let n = slot as f32 - center;
            let scale = 1.0 / (1.0 + falloff * n.abs());
            let opacity = smoothstep((radius + 1.0 - n.abs()).clamp(0.0, 1.0)) * self.staggered(entrance, idx);
            if opacity <= 0.0001 {
                continue;
            }
            let offset = depth_offset(n, falloff);
            let item_cx = cx + offset * spacing * fit;
            let sp = SliceParams { slice_h: height * scale, skew: (self.sp.skew * fit).clamp(-width * 0.3, width * 0.3) * scale, edge_tilt: 0.0, corners: self.sp.corners.scaled(fit * scale), wobble: false, ..self.sp };
            self.slice_card(ctx, out, idx, width * scale, item_cx, cy, opacity, self.avail_w() * 0.5, 0.0, sp, Some(offset / parallax_extent));
        }
        let half_span = natural_span * fit;
        Some(Rect { x: cx - half_span, y: cy - height * 0.5, width: 2.0 * half_span, height })
    }

    // ── hexagons ─────────────────────────────────────────────────────

    pub(super) fn rebuild_hex(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, entrance: f32) -> Option<Rect> {
        let (vw, vh) = self.viewport;
        let hp = self.hp;
        let count = ctx.cards.len();
        if count == 0 {
            return None;
        }
        let rows = hp.rows.max(1);
        let total_cols = count.div_ceil(rows);
        self.current = self.current.min(count - 1);
        let sel_col = self.current / rows;

        let card_h = hp.content_h() + TOP_BAR + 90.0;
        let cy = vh * 0.5;
        let view_top = cy - card_h * 0.5 + TOP_BAR + 15.0;
        let view_h = card_h - TOP_BAR - 15.0 - 20.0;
        let y_offset = ((view_h - hp.content_h()) / 2.0).max(0.0);

        let rest = total_cols as f32 * self.hp_target.step_x();
        self.set_period(total_cols as f32 * hp.step_x(), rest, vw + 2.0 * hp.step_x(), count);
        let (sel_center, _) = self.near(hp.column_x(sel_col), self.camera.target);
        let cx = self.center_x();
        let inset = self.center_inset_px();
        let fade_zone = ((self.avail_w() - hp.visible_band()) / 2.0).max(0.0);
        let min_cam = hp.r;
        let max_cam = hp.column_x(total_cols.saturating_sub(1));
        let new_target = self.hex_camera(sel_center, cx, inset, fade_zone, vw);
        let new_target = if self.connected() { new_target } else { new_target.clamp(min_cam.min(max_cam), min_cam.max(max_cam)) };
        self.position_hex_camera(new_target, vw);
        let cam = self.camera.value;
        let around = cam + vw * 0.5 - cx;

        let coarse_margin = vw + hp.item_half_w().hypot(hp.item_half_h()) * 2.0;
        let (lens_x, lens_y, _) = hp.stage.transform(cx, cy, (cx, cy), (vw, vh));

        let mut deferred: Vec<(f32, Option<InstanceRaw>, InstanceRaw, Hit)> = Vec::new();
        let mut seen = None;
        for col in 0..total_cols {
            let (col_x, turns) = self.near(hp.column_x(col), around);
            let raw_x = cx - cam + col_x;
            if raw_x < -coarse_margin || raw_x > vw + coarse_margin {
                continue;
            }
            // Project Night Sky: a whole ring shows once round, so the far side doesn't pile up.
            let orbit_window = if hp.orbit.abs() >= 0.999 { hp.orbit_radius * std::f32::consts::PI * 0.96 } else { (hp.orbit_radius * std::f32::consts::PI * 1.25).max(vw * 1.75) };
            if hp.orbit.abs() > 0.001 && (raw_x - cx).abs() > orbit_window {
                continue;
            }
            let (deformed_col_x, deformed_col_y) = hp.deform(col * rows, raw_x, cy, (cx, cy));
            let (screen_col_x, _, _) = hp.stage.transform(deformed_col_x, deformed_col_y, (cx, cy), (vw, vh));
            let scale = self.hex_scale(col, screen_col_x, inset, fade_zone, vw);
            if scale <= 0.01 {
                continue;
            }
            let (curve, odd_offset) = self.hex_offsets(col, raw_x, cx);
            for row in 0..rows {
                let idx = col * rows + row;
                if idx >= count {
                    break;
                }
                let raw_y = view_top + y_offset + hp.row_y(row) + odd_offset + curve;
                let (deformed_x, deformed_y) = hp.deform(idx, raw_x, raw_y, (cx, cy));
                let (item_x, item_cy, stage_scale) = hp.stage.transform(deformed_x, deformed_y, (cx, cy), (vw, vh));
                let distance = ((item_x - lens_x).powi(2) + (item_cy - lens_y).powi(2)).sqrt();
                let lens_t = (1.0 - distance / hp.lens_radius.max(1.0)).clamp(0.0, 1.0);
                let lens_scale = (1.0 + hp.lens * smoothstep(lens_t)).max(0.15);
                let render_scale = scale * stage_scale * lens_scale;
                let card_hw = hp.item_half_w() * render_scale;
                let card_hh = hp.item_half_h() * render_scale;
                let guard = 10.0;
                if item_x + card_hw < -guard || item_x - card_hw > vw + guard || item_cy + card_hh < -guard || item_cy - card_hh > vh + guard {
                    continue;
                }
                seen = Some(widen(seen, idx as i64 + turns * count as i64));
                self.hex_card(ctx, out, &mut deferred, idx, item_x, item_cy, render_scale, entrance);
            }
        }
        deferred.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, shadow, body, hit) in deferred {
            if let Some(sh) = shadow {
                out.instances.push(sh);
            }
            out.instances.extend(with_tick(body, ctx.cards[hit.index].ticked, ctx.outline));
            out.hits.push(hit);
        }
        (self.vis_lo, self.vis_hi) = vis_range(seen, self.current, count);
        let band = hp.visible_band().min(self.avail_w());
        Some(Rect { x: cx - band * 0.5, y: view_top + y_offset, width: band, height: hp.content_h() })
    }

    fn position_hex_camera(&mut self, selected_center: f32, reach: f32) {
        if self.layout_camera_anchor || !self.hp.settled_to(&self.hp_target) {
            self.camera.snap(selected_center);
            self.layout_camera_anchor = false;
        } else {
            self.aim_camera(selected_center, reach);
        }
    }

    fn hex_camera(&self, sel_center: f32, cx: f32, inset: f32, fade_zone: f32, vw: f32) -> f32 {
        let left_bound = inset + fade_zone + self.hp.step_x();
        let right_bound = vw - fade_zone - self.hp.step_x();
        if self.kb_nav || right_bound <= left_bound {
            return sel_center;
        }
        let cam_t = self.camera.target;
        let screen_x = cx - cam_t + sel_center;
        if screen_x < left_bound {
            cam_t + screen_x - left_bound
        } else if screen_x > right_bound {
            cam_t + screen_x - right_bound
        } else {
            cam_t
        }
    }

    fn hex_scale(&mut self, col: usize, col_center: f32, inset: f32, fade_zone: f32, vw: f32) -> f32 {
        let left = inset + fade_zone;
        let right = vw - fade_zone;
        let half_band = ((right - left) * 0.5).max(1.0);
        let dn = (col_center - f32::midpoint(left, right)).abs() / half_band;
        let base = 1.0 - 0.2 * smoothstep((dn - 0.7) / 0.3);
        let over = (left - col_center).max(col_center - right).max(0.0);
        let cut = (1.0 - over / (self.hp.step_x() * 1.2)).clamp(0.0, 1.0);
        let target = if self.hp.curve == HexCurve::Flat { 1.0 } else { base * cut * cut };
        let ms = self.motion_ms(super::anim::Tier::Standard);
        let spring = self.card.hex_scales.entry(col).or_insert_with(|| super::anim::unit_ms(target, ms));
        spring.to(target);
        spring.value.clamp(0.0, 1.0)
    }

    fn hex_offsets(&self, col: usize, col_center: f32, cx: f32) -> (f32, f32) {
        let hp = self.hp;
        let normalized = (col_center - cx) / (cx).max(1.0);
        let curve = match hp.curve {
            HexCurve::Flat | HexCurve::Cylinder => 0.0,
            HexCurve::Arc => -normalized * normalized * hp.r,
        } * hp.curve_strength;
        (curve, hp.stagger_offset(col))
    }

    #[allow(clippy::too_many_arguments, reason = "skwd-wall's card placement, kept whole")]
    fn hex_card(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, deferred: &mut Vec<(f32, Option<InstanceRaw>, InstanceRaw, Hit)>, idx: usize, col_center: f32, item_cy: f32, scale: f32, entrance: f32) {
        let entrance = self.staggered(entrance, idx);
        let hp = self.hp;
        let row = idx % hp.rows.max(1);
        let col = idx / hp.rows.max(1);
        let triangle_direction = match hp.shape {
            HexShape::Hexagon => 0,
            HexShape::Triangle => u8::from(!(row + col).is_multiple_of(2)),
        };
        let shape_code = match hp.shape {
            HexShape::Hexagon => 0,
            HexShape::Triangle => 1 + u32::from(triangle_direction),
        };
        let is_selected = idx == self.current;
        let is_hover = Some(idx) == self.hover && !is_selected;
        let sel_t = self.card.selection.get(&idx).map_or(if is_selected { 1.0 } else { 0.0 }, |s| s.value.clamp(0.0, 1.0));
        let (mut body, mut hit) = self.place_card(
            ctx,
            out,
            &CardSpec { index: idx, cx: col_center, cy: item_cy, hw: hp.item_half_w() * scale, hh: hp.item_half_h() * scale, skew: 0.0, edge_tilt: 0.0, corners: CardCorners::default(), hex: true, opacity: scale.clamp(0.0, 1.0) * entrance, mark_opacity: scale.clamp(0.0, 1.0) * entrance, near_ok: true },
        );
        hit.hex_shape = hp.shape;
        hit.triangle_direction = triangle_direction;
        if hp.parallax {
            let center = self.center_x();
            let span = if col_center < center { center } else { self.viewport.0 - center };
            let position = (col_center - center) / (span + body.rect[2]).max(1.0);
            apply_position_parallax(&mut body, position);
        } else if body.misc[0] > 0 {
            let c = ctx.cards[idx];
            let (tw, th) = if c.w > 0 && c.h > 0 { (c.w as f32, c.h as f32) } else { (16.0, 10.0) };
            let (co, cs) = layout::cover_crop(hp.item_half_w() * 2.6, hp.item_half_h() * 2.6, tw, th);
            let inner = 1.0 / 1.3;
            body.crop = [co[0] + cs[0] * (1.0 - inner) * 0.5, co[1] + cs[1] * (1.0 - inner) * 0.5, cs[0] * inner, cs[1] * inner];
        }
        body.misc[3] |= shape_code << 8;
        if sel_t > 0.01 {
            body.border = with_alpha(ctx.outline, 0.55 + 0.45 * sel_t);
            body.params[1] = 1.5 + 1.5 * sel_t;
        } else if is_hover {
            body.border = with_alpha(ctx.outline, 0.55);
            body.params[1] = 2.0;
        } else {
            body.border = [0.0, 0.0, 0.0, 0.5];
            body.params[1] = 1.5;
        }
        let defer_key = sel_t + if is_hover { 0.3 } else { 0.0 };
        if defer_key > 0.01 {
            let shadow = (sel_t > 0.01).then(|| {
                let mut sh = InstanceRaw { rect: [col_center + 3.0, item_cy + 7.0, hp.item_half_w() * scale, hp.item_half_h() * scale], fill: [0.0, 0.0, 0.0, 0.35 * sel_t * scale * entrance], params: [0.0, 0.0, 1.0, 0.0], ..Default::default() };
                sh.misc[3] |= 1 | (shape_code << 8);
                sh
            });
            deferred.push((defer_key, shadow, body, hit));
        } else {
            out.instances.extend(with_tick(body, ctx.cards[hit.index].ticked, ctx.outline));
            out.hits.push(hit);
        }
    }

    // ── grid ─────────────────────────────────────────────────────────

    pub(super) fn rebuild_grid(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, entrance: f32) -> Option<[f32; 4]> {
        let (vw, vh) = self.viewport;
        let gp = self.gp;
        let count = ctx.cards.len();
        let total_w = gp.total_w();
        let view_h = gp.total_h();
        let (cx, cy) = self.wall_composition_center();
        if count == 0 {
            return None;
        }
        let placements = Self::grid_placements(count, gp);
        let content_h = placements.iter().map(|p| p.2 + p.4).fold(0.0_f32, f32::max);
        let tallest = placements.iter().map(|p| p.4).fold(0.0_f32, f32::max);
        self.set_period(content_h + gp.gap_y, content_h + gp.gap_y, view_h + tallest, count);
        let max_scroll = (content_h - view_h).max(0.0);
        self.grid_max_scroll = max_scroll;
        let (lo, hi) = self.scroll_bounds(max_scroll).into_inner();
        if self.layout_camera_anchor {
            if let Some((_, _, y, _, height)) = placements.iter().find(|p| p.0 == self.current) {
                self.camera.snap((y + height * 0.5 - view_h * 0.5).clamp(lo, hi));
            }
            self.layout_camera_anchor = false;
        }
        let target = self.camera.target.clamp(lo, hi);
        self.aim_camera(target, view_h);
        let cam = self.camera.value;
        let around = cam + view_h * 0.5;
        let left = cx - total_w * 0.5;
        let top = cy - view_h * 0.5;
        let frame = [left.max(0.0), top.max(0.0), (left + total_w).min(vw), (top + view_h).min(vh)];

        let mut seen = None;
        // Project Night Sky: the focus is drawn last, over the neighbours it grows across.
        let mut focused = None;
        for (idx, x, y, width, height) in placements {
            let (mid, turns) = self.near(y + height * 0.5, around);
            let raw_x = left + x + width * 0.5;
            let raw_y = top + mid - cam;
            let (surface_x, surface_y, surface_scale) = gp.cylinder_transform(raw_x, raw_y, (cx, cy));
            let (cell_x, cell_y, stage_scale) = gp.stage.transform(surface_x, surface_y, (cx, cy), self.viewport);
            let draw_w = width * stage_scale * surface_scale;
            let draw_h = height * stage_scale * surface_scale;
            let focus = if idx == self.current && self.user_engaged { gp.selected_scale } else { 1.0 };
            let half_w = draw_w * focus * 0.5;
            let half_h = draw_h * focus * 0.5;
            if cell_x + half_w <= frame[0] || cell_x - half_w >= frame[2] || cell_y + half_h <= frame[1] || cell_y - half_h >= frame[3] {
                continue;
            }
            seen = Some(widen(seen, idx as i64 + turns * count as i64));
            if idx == self.current {
                focused = Some((cell_x, cell_y, draw_w, draw_h));
                continue;
            }
            self.grid_cell(ctx, out, idx, cell_x, cell_y, draw_w, draw_h, entrance);
        }
        if let Some((cell_x, cell_y, draw_w, draw_h)) = focused {
            self.grid_cell(ctx, out, self.current, cell_x, cell_y, draw_w, draw_h, entrance);
        }
        (self.vis_lo, self.vis_hi) = vis_range(seen, self.current, count);
        Some(frame)
    }

    fn grid_placements(count: usize, gp: GridParams) -> Vec<(usize, f32, f32, f32, f32)> {
        let cols = gp.cols.max(1);
        let mut out: Vec<(usize, f32, f32, f32, f32)> = (0..count)
            .map(|idx| {
                let row = idx / cols;
                let col = idx % cols;
                let stagger = if gp.layout == GridLayout::Brick && row % 2 == 1 { gp.cell_w() * gp.stagger } else { 0.0 };
                (idx, col as f32 * gp.cell_w() + stagger, row as f32 * gp.cell_h(), gp.thumb_w, gp.thumb_h)
            })
            .collect();

        let flow_span = gp.span_h(gp.rows.max(1)).max(1.0);
        for (idx, x, y, width, height) in &mut out {
            if gp.flow_wave.abs() > 0.001 {
                let phase = (*y + *height * 0.5) / flow_span * std::f32::consts::TAU * gp.flow_frequency;
                *x += phase.sin() * gp.flow_wave;
            }
            if gp.scatter > 0.001 {
                *x += signed_hash(*idx, 0xc2b2_ae35) * gp.scatter;
                *y += signed_hash(*idx, 0x27d4_eb2f) * gp.scatter;
            }
            if gp.scale_variance > 0.001 {
                let factor = (1.0 + signed_hash(*idx, 0x1656_67b1) * gp.scale_variance).clamp(0.3, 2.0);
                let (next_w, next_h) = (*width * factor, *height * factor);
                *x += (*width - next_w) * 0.5;
                *y += (*height - next_h) * 0.5;
                *width = next_w;
                *height = next_h;
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments, reason = "skwd-wall's card placement, kept whole")]
    fn grid_cell(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, idx: usize, cell_x: f32, cell_y: f32, width: f32, height: f32, entrance: f32) {
        let gp = self.gp;
        let is_hover = Some(idx) == self.hover;
        let is_cur = idx == self.current && self.kb_nav;
        let hover_lift: f32 = if is_hover { 1.0 } else { 0.0 };
        let border_alpha = if is_cur { hover_lift.max(0.8) } else { hover_lift };
        let focus = if idx == self.current && self.user_engaged { gp.selected_scale } else { 1.0 };
        let hw = width * focus * 0.5;
        let hh = height * focus * 0.5;
        let corners = gp.corners.clamped(hw.min(hh));
        let border_width = gp.border_width.clamp(0.0, (hw.min(hh) - 1.0).max(0.0));
        let entrance = self.staggered(entrance, idx);
        let (mut body, hit) = self.place_card(ctx, out, &CardSpec { index: idx, cx: cell_x, cy: cell_y, hw, hh, skew: 0.0, edge_tilt: 0.0, corners, hex: false, opacity: entrance, mark_opacity: entrance, near_ok: true });
        // Clipped to the grid as rows scroll past its edge; Project Night Sky: but not
        // the focus, which grows out over the edge (it was cut off there).
        body.misc[2] = u32::from(idx != self.current);
        if border_alpha > 0.003 {
            body.border = with_alpha(ctx.outline, border_alpha);
            body.params[1] = border_width;
        }
        out.instances.extend(with_tick(body, ctx.cards[hit.index].ticked, ctx.outline));
        out.hits.push(hit);
    }

    // ── collection ───────────────────────────────────────────────────

    pub(super) fn rebuild_collection(&mut self, ctx: &mut Ctx<'_>, out: &mut Frame, entrance: f32) -> Option<Rect> {
        let count = ctx.cards.len();
        if count == 0 {
            self.vis_lo = 0;
            self.vis_hi = 0;
            return None;
        }
        self.current = self.current.min(count - 1);
        let radius = (self.xp.collection.count.round() - 1.0) * 0.5;
        self.set_period(count as f32, count as f32, 2.0 * (radius + 1.0), count);
        if self.layout_camera_anchor {
            self.camera.snap(self.current as f32);
            self.layout_camera_anchor = false;
        } else {
            self.aim_camera(self.current as f32, 2.0 * radius + 1.0);
        }
        // Project Night Sky: the focus is at the front and what comes next behind it (in
        // skwd-wall it's in the middle, three cards over it, until it's
        // lifted out, which Project Night Sky's picker never does). Moving on, it goes
        // off the front; with a few cards it comes in at the back again.
        let deep = (2.0 * radius + 1.0).min(count as f32);
        let front = (deep - 1.0) * 0.5;
        let eye = self.camera.value;
        let (low, high) = ((eye - 1.0).floor() as i64, (eye + deep).ceil() as i64);
        (self.vis_lo, self.vis_hi) = vis_range(Some((low, high)), self.current, count);
        let open = self.collection_open.value.clamp(0.0, 1.0);
        let lifted = self.collection_card;
        let lift = |slot: i64| if Some(slot.rem_euclid(count as i64) as usize) == lifted { open * 12.0 } else { 0.0 };
        let mut visible: Vec<i64> = (low..=high).collect();
        visible.sort_by(|&a, &b| (lift(a) - a as f32).total_cmp(&(lift(b) - b as f32)));
        for slot in visible {
            let idx = slot.rem_euclid(count as i64) as usize;
            let behind = slot as f32 - eye;
            let distance = front - behind;
            let opacity = (1.0 + behind).min(deep - behind).clamp(0.0, 1.0) * self.staggered(entrance, idx);
            if opacity <= 0.001 {
                continue;
            }
            let aspect = aspect_of(ctx, idx).map_or(FALLBACK_ASPECT, |a| a.clamp(0.5, 2.4));
            let selected = Some(idx) == self.collection_card;
            let (quad, hw, hh) = collection_quad(self.viewport.1, self.avail_w(), self.center_x(), distance, open, selected, aspect, self.xp.collection);
            let [cx, cy, hit_hw, hit_hh] = quad.bounds();
            let mark_opacity = if selected && open > 0.99 { opacity } else { 0.0 };
            let corners = self.xp.collection.corners.clamped(hw.min(hh));
            let (mut body, mut hit) = self.place_card(ctx, out, &CardSpec { index: idx, cx, cy, hw, hh, skew: 0.0, edge_tilt: 0.0, corners, hex: false, opacity, mark_opacity, near_ok: true });
            let [tl, tr, br, bl] = quad.pts;
            body.misc[3] |= PROJECTED;
            body.quad_a = [tl[0], tl[1], tr[0], tr[1]];
            body.quad_b = [br[0], br[1], bl[0], bl[1]];
            body.quad_w = [tl[2], tr[2], br[2], bl[2]];
            body.quad_l = hand::card_locals(hh, PAD);
            let mut shadow = body;
            shadow.misc = [0, 0, 0, PROJECTED | (body.misc[INSTANCE_FLAGS] & CHAMFER)];
            shadow.fill = [0.0, 0.0, 0.0, 0.24];
            shadow.quad_a[1] += 5.0;
            shadow.quad_a[3] += 5.0;
            shadow.quad_b[1] += 5.0;
            shadow.quad_b[3] += 5.0;
            out.instances.push(shadow);
            body.border = if idx == self.current { with_alpha(ctx.outline, 0.85 * (1.0 - open)) } else { [1.0, 1.0, 1.0, 0.16] };
            body.params[1] = 1.0;
            body.tint = [0.0, 0.0, 0.0, (-distance * 0.035).clamp(0.0, 0.16) * (1.0 - open)];
            hit.hw = hit_hw;
            hit.hh = hit_hh;
            hit.quad = Some(quad.pts.map(|p| [p[0], p[1]]));
            out.instances.extend(with_tick(body, ctx.cards[hit.index].ticked, ctx.outline));
            out.hits.push(hit);
        }
        let [front, back] = [-radius, radius].map(|distance| {
            let (quad, _, _) = collection_quad(self.viewport.1, self.avail_w(), self.center_x(), distance, 0.0, false, FALLBACK_ASPECT, self.xp.collection);
            let [cx, cy, hw, hh] = quad.bounds();
            Rect { x: cx - hw, y: cy - hh, width: 2.0 * hw, height: 2.0 * hh }
        });
        Some(front.union(&back))
    }
}

/// A slice's frame, skwd-wall's numbers: black at 0.6, the primary at 0.4
/// under the pointer, and whole on the focus, 1 to 3 thick; a shade of 0.4
/// (0.15 under the pointer) that clears on the focus.
fn frame_slice(body: &mut InstanceRaw, primary: [f32; 4], hover: bool, sel: f32, border_sel: f32) {
    let (base, dim) = if hover { (with_alpha(primary, 0.4), 0.15) } else { ([0.0, 0.0, 0.0, 0.6], 0.4) };
    let on = with_alpha(primary, 1.0);
    body.border = std::array::from_fn(|k| base[k] + (on[k] - base[k]) * border_sel);
    body.params[1] = 1.0 + 2.0 * border_sel;
    body.tint = [0.0, 0.0, 0.0, dim * (1.0 - sel)];
}

fn depth_offset(distance: f32, falloff: f32) -> f32 {
    if falloff < 0.0001 { distance } else { distance.signum() * (1.0 + falloff * distance.abs()).ln() / falloff }
}

#[allow(clippy::too_many_arguments, reason = "skwd-wall's projection, kept whole")]
fn collection_quad(vh: f32, available_w: f32, cx: f32, distance: f32, open: f32, selected: bool, aspect: f32, params: CollectionParams) -> (Quad, f32, f32) {
    let size = (vh * params.size / 100.0).min(available_w * 0.64).max(1.0);
    let scale = 1.0 + distance * 0.045;
    let width = size * scale;
    let preview_w = (available_w * 0.76).min(vh * 0.56 * aspect);
    let (target_w, target_h, target_y, target_tilt) = if selected { (preview_w, preview_w / aspect, vh * 0.41, 0.0) } else { (size * 0.43, size * 0.43, vh * 0.86 + distance * size * 0.026, -55.0) };
    let mix = |a: f32, b: f32| a + (b - a) * open;
    let hw = mix(width, target_w) * 0.5;
    let hh = mix(width, target_h) * 0.5;
    let cy = mix(vh * 0.53 + distance * size * params.spacing / 100.0, target_y);
    let tilt = mix(-params.tilt, target_tilt).to_radians();
    let camera = Camera { d: size * 3.5, origin: [cx, cy], shift: [0.0, 0.0] };
    let matrix = Mat4::from_rotation_x(tilt);
    let quad = hand::project_quad(&camera, &matrix, &hand::card_corners(hw, hh, PAD, PAD));
    (quad, hw, hh)
}
