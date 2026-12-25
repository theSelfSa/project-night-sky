// Adapted from skwd-wall by liixini (MIT), src/frontend/scene/layout.rs (and its
// tests) at commit 79fdbd6bc43084b38d4388280468c8f4d6f052cc.
//! The layouts' maths: each view's parameters (slices, hex, grid, the stage,
//! depth, collection), how one set glides to another (`morph_toward`, so a
//! style change moves the cards rather than swapping screens), card
//! corners, cover crops, and pointer hits on sheared and hex shapes.

use super::anim::lerp;
use super::instance::{CHAMFER, INSTANCE_FLAGS, InstanceRaw};

/// skwd-wall's default card corner radius.
pub const DEFAULT_CORNER: f64 = 12.0;

/// The views the cards can be laid out in (skwd-wall's modes, less Sandy).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Slices,
    Depth,
    Grid,
    Hex,
    Hand,
    Collection,
}

#[derive(Debug, Clone, Copy)]
pub struct ExtraParams {
    pub depth: DepthParams,
    pub collection: CollectionParams,
    pub hand: super::hand::HandParams,
}

impl ExtraParams {
    pub fn morph_toward(&mut self, target: &ExtraParams, amt: f32) {
        self.depth.morph_toward(&target.depth, amt);
        self.collection.morph_toward(&target.collection, amt);
        self.hand.morph_toward(&target.hand, amt);
    }

    pub fn settled_to(&self, target: &ExtraParams) -> bool {
        self.depth.settled_to(&target.depth)
            && self.collection.settled_to(&target.collection)
            && self.hand.settled_to(&target.hand)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DepthParams {
    pub selection_frame: bool,
    pub width: f32,
    pub spacing: f32,
    pub falloff: f32,
    pub navigation_ms: f32,
    /// Project Night Sky's Coverflow: how far the cards beside the focus turn, in
    /// degrees (0: skwd-wall's flat depth), and how far from the middle the
    /// first of them stands (the others `spacing` apart after it).
    pub turn: f32,
    pub first: f32,
}
impl Default for DepthParams {
    fn default() -> Self {
        Self {
            selection_frame: false,
            width: 280.0,
            spacing: 280.0,
            falloff: 0.05,
            navigation_ms: 1000.0,
            turn: 0.0,
            first: 0.0,
        }
    }
}
impl DepthParams {
    fn morph_toward(&mut self, target: &Self, amt: f32) {
        self.selection_frame = target.selection_frame;
        self.width = lerp(self.width, target.width, amt);
        self.spacing = lerp(self.spacing, target.spacing, amt);
        self.falloff = lerp(self.falloff, target.falloff, amt);
        self.navigation_ms = lerp(self.navigation_ms, target.navigation_ms, amt);
        // Turned or flat at once: the two cross-fade.
        self.turn = target.turn;
        self.first = lerp(self.first, target.first, amt);
    }
    fn settled_to(&self, target: &Self) -> bool {
        self.turn == target.turn
            && feq(self.first, target.first)
            && self.selection_frame == target.selection_frame
            && feq(self.width, target.width)
            && feq(self.spacing, target.spacing)
            && (self.falloff - target.falloff).abs() < 0.00001
            && feq(self.navigation_ms, target.navigation_ms)
    }
}
#[derive(Debug, Clone, Copy)]
pub struct CollectionParams {
    pub size: f32,
    pub spacing: f32,
    pub count: f32,
    pub tilt: f32,
    pub corners: CardCorners,
    pub speed: f32,
}
impl Default for CollectionParams {
    fn default() -> Self {
        Self {
            size: 42.0,
            spacing: 17.0,
            count: 7.0,
            tilt: 52.0,
            corners: CardCorners::round(2.0),
            speed: 100.0,
        }
    }
}
impl CollectionParams {
    fn morph_toward(&mut self, target: &Self, amt: f32) {
        self.size = lerp(self.size, target.size, amt);
        self.spacing = lerp(self.spacing, target.spacing, amt);
        self.count = lerp(self.count, target.count, amt);
        self.tilt = lerp(self.tilt, target.tilt, amt);
        self.corners.morph_toward(&target.corners, amt);
        self.speed = lerp(self.speed, target.speed, amt);
    }
    fn settled_to(&self, target: &Self) -> bool {
        feq(self.size, target.size)
            && feq(self.spacing, target.spacing)
            && feq(self.count, target.count)
            && feq(self.tilt, target.tilt)
            && self.corners.settled_to(&target.corners)
            && feq(self.speed, target.speed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HexCurve {
    Flat,
    Arc,
    Cylinder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HexShape {
    #[default]
    Hexagon,
    Triangle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridLayout {
    Uniform,
    Brick,
    Cylinder,
}

#[derive(Debug, Clone, Copy)]
pub struct StageParams {
    pub offset_x: f32,
    pub offset_y: f32,
    pub scale: f32,
    pub rotation: f32,
    pub perspective: f32,
    pub shear_x: f32,
    pub shear_y: f32,
    pub depth_angle: f32,
}

impl Default for StageParams {
    fn default() -> Self {
        Self {
            offset_x: 0.0,
            offset_y: 0.0,
            scale: 1.0,
            rotation: 0.0,
            perspective: 0.0,
            shear_x: 0.0,
            shear_y: 0.0,
            depth_angle: 0.0,
        }
    }
}

impl StageParams {
    pub fn morph_toward(&mut self, target: &Self, amt: f32) {
        self.offset_x = lerp(self.offset_x, target.offset_x, amt);
        self.offset_y = lerp(self.offset_y, target.offset_y, amt);
        self.scale = lerp(self.scale, target.scale, amt);
        self.rotation = lerp(self.rotation, target.rotation, amt);
        self.perspective = lerp(self.perspective, target.perspective, amt);
        self.shear_x = lerp(self.shear_x, target.shear_x, amt);
        self.shear_y = lerp(self.shear_y, target.shear_y, amt);
        self.depth_angle = lerp(self.depth_angle, target.depth_angle, amt);
    }

    pub fn settled_to(&self, target: &Self) -> bool {
        feq(self.offset_x, target.offset_x)
            && feq(self.offset_y, target.offset_y)
            && feq(self.scale, target.scale)
            && feq(self.rotation, target.rotation)
            && feq(self.perspective, target.perspective)
            && feq(self.shear_x, target.shear_x)
            && feq(self.shear_y, target.shear_y)
            && feq(self.depth_angle, target.depth_angle)
    }

    pub fn transform(
        &self,
        x: f32,
        y: f32,
        origin: (f32, f32),
        viewport: (f32, f32),
    ) -> (f32, f32, f32) {
        let (ox, oy) = origin;
        let radians = self.rotation.to_radians();
        let (sin, cos) = radians.sin_cos();
        let lx = (x - ox) * self.scale;
        let ly = (y - oy) * self.scale;
        let sheared_x = lx + self.shear_x * ly;
        let sheared_y = ly + self.shear_y * lx;
        let rx = sheared_x * cos - sheared_y * sin;
        let ry = sheared_x * sin + sheared_y * cos;
        let depth_radians = self.depth_angle.to_radians();
        let depth_axis = rx * depth_radians.sin() + ry * depth_radians.cos();
        let depth =
            (1.0 + self.perspective * depth_axis / (viewport.1 * 0.5).max(1.0)).clamp(0.35, 2.0);
        (
            ox + self.offset_x * viewport.0 * 0.5 + rx * depth,
            oy + self.offset_y * viewport.1 * 0.5 + ry,
            self.scale * depth,
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HexParams {
    pub parallax: bool,
    pub r: f32,
    pub rows: usize,
    pub cols: usize,
    pub scroll_step: usize,
    pub curve: HexCurve,
    pub shape: HexShape,
    pub curve_strength: f32,
    pub gap_x: f32,
    pub gap_y: f32,
    pub aspect: f32,
    pub stagger: f32,
    pub lens: f32,
    pub lens_radius: f32,
    pub orbit: f32,
    pub orbit_radius: f32,
    pub twist: f32,
    pub scatter: f32,
    pub stage: StageParams,
}

impl Default for HexParams {
    fn default() -> Self {
        Self {
            parallax: false,
            r: 140.0,
            rows: 3,
            cols: 7,
            scroll_step: 1,
            curve: HexCurve::Arc,
            shape: HexShape::Hexagon,
            curve_strength: 1.2,
            gap_x: 6.0,
            gap_y: 6.0,
            aspect: 1.0,
            stagger: 0.5,
            lens: 0.0,
            lens_radius: 620.0,
            orbit: 0.0,
            orbit_radius: 620.0,
            twist: 0.0,
            scatter: 0.0,
            stage: StageParams::default(),
        }
    }
}

impl HexParams {
    pub fn topology_differs(&self, target: &HexParams) -> bool {
        self.rows != target.rows
            || self.cols != target.cols
            || self.scroll_step != target.scroll_step
            || self.curve != target.curve
            || self.shape != target.shape
    }

    pub fn morph_toward(&mut self, target: &HexParams, amt: f32) {
        self.parallax = target.parallax;
        self.r = lerp(self.r, target.r, amt);
        self.rows = target.rows;
        self.cols = target.cols;
        self.scroll_step = target.scroll_step;
        self.curve = target.curve;
        self.shape = target.shape;
        self.curve_strength = lerp(self.curve_strength, target.curve_strength, amt);
        self.gap_x = lerp(self.gap_x, target.gap_x, amt);
        self.gap_y = lerp(self.gap_y, target.gap_y, amt);
        self.aspect = lerp(self.aspect, target.aspect, amt);
        self.stagger = lerp(self.stagger, target.stagger, amt);
        self.lens = lerp(self.lens, target.lens, amt);
        self.lens_radius = lerp(self.lens_radius, target.lens_radius, amt);
        self.orbit = lerp(self.orbit, target.orbit, amt);
        self.orbit_radius = lerp(self.orbit_radius, target.orbit_radius, amt);
        self.twist = lerp(self.twist, target.twist, amt);
        self.scatter = lerp(self.scatter, target.scatter, amt);
        self.stage.morph_toward(&target.stage, amt);
    }

    pub fn settled_to(&self, target: &HexParams) -> bool {
        self.parallax == target.parallax
            && feq(self.r, target.r)
            && self.rows == target.rows
            && self.cols == target.cols
            && self.scroll_step == target.scroll_step
            && self.curve == target.curve
            && self.shape == target.shape
            && feq(self.curve_strength, target.curve_strength)
            && feq(self.gap_x, target.gap_x)
            && feq(self.gap_y, target.gap_y)
            && feq(self.aspect, target.aspect)
            && feq(self.stagger, target.stagger)
            && feq(self.lens, target.lens)
            && feq(self.lens_radius, target.lens_radius)
            && feq(self.orbit, target.orbit)
            && feq(self.orbit_radius, target.orbit_radius)
            && feq(self.twist, target.twist)
            && feq(self.scatter, target.scatter)
            && self.stage.settled_to(&target.stage)
    }

    pub fn hex_h(&self) -> f32 {
        (self.r * 1.73205).ceil()
    }

    pub fn item_half_w(&self) -> f32 {
        self.r * self.aspect
    }

    pub fn item_half_h(&self) -> f32 {
        self.hex_h() / 2.0
    }

    pub fn step_x(&self) -> f32 {
        match self.shape {
            HexShape::Triangle => self.r * self.aspect + self.gap_x,
            HexShape::Hexagon => 1.5 * self.r * self.aspect + self.gap_x,
        }
    }

    pub fn step_y(&self) -> f32 {
        self.item_half_h() * 2.0 + self.gap_y
    }

    pub fn content_h(&self) -> f32 {
        let stagger_tail = if self.shape == HexShape::Hexagon { self.step_y() * self.stagger } else { 0.0 };
        (self.rows.saturating_sub(1)) as f32 * self.step_y()
            + self.item_half_h() * 2.0
            + stagger_tail
    }

    pub fn visible_band(&self) -> f32 {
        self.column_x(self.cols.saturating_sub(1)) + self.item_half_w()
    }

    pub fn column_x(&self, col: usize) -> f32 {
        col as f32 * self.step_x() + self.item_half_w()
    }

    pub fn row_y(&self, row: usize) -> f32 {
        row as f32 * self.step_y() + self.item_half_h()
    }

    pub fn stagger_offset(&self, col: usize) -> f32 {
        if col.is_multiple_of(2) || self.shape != HexShape::Hexagon {
            0.0
        } else {
            self.step_y() * self.stagger
        }
    }

    pub fn deform(&self, index: usize, x: f32, y: f32, origin: (f32, f32)) -> (f32, f32) {
        let mut lx = x - origin.0;
        let mut ly = y - origin.1;
        let radius = self.orbit_radius.max(1.0);
        let orbit = if self.curve == HexCurve::Cylinder {
            self.curve_strength.clamp(-1.0, 1.0)
        } else {
            self.orbit
        };
        let orbit_mix = orbit.abs().clamp(0.0, 1.0);
        if orbit_mix > 0.0 {
            let angle = lx / radius * orbit.signum();
            let ring = (radius + ly).max(radius * 0.08);
            lx = lerp(lx, angle.sin() * ring, orbit_mix);
            ly = lerp(ly, radius - angle.cos() * ring, orbit_mix);
        }
        if self.twist.abs() > 0.001 {
            let angle = self.twist.to_radians() * lx.hypot(ly) / radius;
            let (sin, cos) = angle.sin_cos();
            (lx, ly) = (lx * cos - ly * sin, lx * sin + ly * cos);
        }
        if self.scatter > 0.001 {
            lx += signed_hash(index, 0x4f1b_bcdd) * self.scatter;
            ly += signed_hash(index, 0x9e37_79b9) * self.scatter;
        }
        (origin.0 + lx, origin.1 + ly)
    }
}

pub(crate) fn feq(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

pub(crate) fn signed_hash(index: usize, salt: u32) -> f32 {
    let mut value = (index as u32).wrapping_add(salt);
    value ^= value >> 16;
    value = value.wrapping_mul(0x7feb_352d);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846c_a68b);
    value ^= value >> 16;
    value as f32 / u32::MAX as f32 * 2.0 - 1.0
}

#[derive(Debug, Clone, Copy)]
pub struct SliceParams {
    pub parallax: bool,
    pub shadows: bool,
    pub offset_x: f32,
    pub offset_y: f32,
    pub slice_w: f32,
    pub expanded_w: f32,
    pub slice_h: f32,
    pub spacing: f32,
    pub skew: f32,
    pub edge_tilt: f32,
    pub visible_count: usize,
    pub corners: CardCorners,
    pub wobble: bool,
    pub wobble_strength: f32,
}

pub fn wobble_pad(strength: f32) -> f32 {
    1.05 + 0.30 * strength.max(1.0)
}

pub fn wobble_bend(vel: f32, scale: f32) -> f32 {
    (vel / (scale * 2.2).max(1.0)).clamp(-1.35, 1.35)
}

pub fn slice_midline_width(width: f32, skew: f32) -> f32 {
    (width - skew.abs()).max(1.0)
}

impl SliceParams {
    pub fn topology_differs(&self, target: &SliceParams) -> bool {
        self.visible_count != target.visible_count || self.wobble != target.wobble
    }

    pub fn layout_width(&self, width: f32) -> f32 {
        slice_midline_width(width, self.skew)
    }

    pub fn slice_stride(&self) -> f32 {
        self.layout_width(self.slice_w) + self.spacing
    }

    pub fn morph_toward(&mut self, target: &SliceParams, amt: f32) {
        self.parallax = target.parallax;
        self.shadows = target.shadows;
        self.offset_x = lerp(self.offset_x, target.offset_x, amt);
        self.offset_y = lerp(self.offset_y, target.offset_y, amt);
        self.slice_w = lerp(self.slice_w, target.slice_w, amt);
        self.expanded_w = lerp(self.expanded_w, target.expanded_w, amt);
        self.slice_h = lerp(self.slice_h, target.slice_h, amt);
        self.spacing = lerp(self.spacing, target.spacing, amt);
        self.skew = lerp(self.skew, target.skew, amt);
        self.edge_tilt = lerp(self.edge_tilt, target.edge_tilt, amt);
        self.visible_count = target.visible_count;
        self.wobble = target.wobble;
        self.wobble_strength = lerp(self.wobble_strength, target.wobble_strength, amt);
        self.corners.morph_toward(&target.corners, amt);
    }

    pub fn settled_to(&self, target: &SliceParams) -> bool {
        self.parallax == target.parallax
            && self.shadows == target.shadows
            && feq(self.offset_x, target.offset_x)
            && feq(self.offset_y, target.offset_y)
            && feq(self.slice_w, target.slice_w)
            && feq(self.expanded_w, target.expanded_w)
            && feq(self.slice_h, target.slice_h)
            && feq(self.spacing, target.spacing)
            && feq(self.skew, target.skew)
            && feq(self.edge_tilt, target.edge_tilt)
            && self.visible_count == target.visible_count
            && self.wobble == target.wobble
            && feq(self.wobble_strength, target.wobble_strength)
            && self.corners.settled_to(&target.corners)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct GridParams {
    pub cols: usize,
    pub rows: usize,
    pub thumb_w: f32,
    pub thumb_h: f32,
    pub gap_x: f32,
    pub gap_y: f32,
    pub corners: CardCorners,
    pub border_width: f32,
    pub layout: GridLayout,
    pub stagger: f32,
    pub selected_scale: f32,
    pub flow_wave: f32,
    pub flow_frequency: f32,
    pub scatter: f32,
    pub scale_variance: f32,
    pub cylinder_bend: f32,
    pub cylinder_radius: f32,
    pub stage: StageParams,
}

const GRID_FIT_EPSILON: f32 = 0.01;

impl Default for GridParams {
    fn default() -> Self {
        Self {
            cols: 6,
            rows: 3,
            thumb_w: 300.0,
            thumb_h: 169.0,
            gap_x: 16.0,
            gap_y: 16.0,
            corners: CardCorners::round(DEFAULT_CORNER as f32),
            border_width: 1.0,
            layout: GridLayout::Uniform,
            stagger: 0.5,
            selected_scale: 1.0,
            flow_wave: 0.0,
            flow_frequency: 1.0,
            scatter: 0.0,
            scale_variance: 0.0,
            cylinder_bend: 0.65,
            cylinder_radius: 720.0,
            stage: StageParams::default(),
        }
    }
}

impl GridParams {
    pub fn topology_differs(&self, target: &GridParams) -> bool {
        self.cols != target.cols || self.rows != target.rows || self.layout != target.layout
    }

    pub fn morph_toward(&mut self, target: &GridParams, amt: f32) {
        self.cols = target.cols;
        self.rows = target.rows;
        self.thumb_w = lerp(self.thumb_w, target.thumb_w, amt);
        self.thumb_h = lerp(self.thumb_h, target.thumb_h, amt);
        self.gap_x = lerp(self.gap_x, target.gap_x, amt);
        self.gap_y = lerp(self.gap_y, target.gap_y, amt);
        self.corners.morph_toward(&target.corners, amt);
        self.border_width = lerp(self.border_width, target.border_width, amt);
        self.layout = target.layout;
        self.stagger = lerp(self.stagger, target.stagger, amt);
        self.selected_scale = lerp(self.selected_scale, target.selected_scale, amt);
        self.flow_wave = lerp(self.flow_wave, target.flow_wave, amt);
        self.flow_frequency = lerp(self.flow_frequency, target.flow_frequency, amt);
        self.scatter = lerp(self.scatter, target.scatter, amt);
        self.scale_variance = lerp(self.scale_variance, target.scale_variance, amt);
        self.cylinder_bend = lerp(self.cylinder_bend, target.cylinder_bend, amt);
        self.cylinder_radius = lerp(self.cylinder_radius, target.cylinder_radius, amt);
        self.stage.morph_toward(&target.stage, amt);
    }

    pub fn settled_to(&self, target: &GridParams) -> bool {
        self.cols == target.cols
            && self.rows == target.rows
            && feq(self.thumb_w, target.thumb_w)
            && feq(self.thumb_h, target.thumb_h)
            && feq(self.gap_x, target.gap_x)
            && feq(self.gap_y, target.gap_y)
            && self.corners.settled_to(&target.corners)
            && feq(self.border_width, target.border_width)
            && self.layout == target.layout
            && feq(self.stagger, target.stagger)
            && feq(self.selected_scale, target.selected_scale)
            && feq(self.flow_wave, target.flow_wave)
            && feq(self.flow_frequency, target.flow_frequency)
            && feq(self.scatter, target.scatter)
            && feq(self.scale_variance, target.scale_variance)
            && feq(self.cylinder_bend, target.cylinder_bend)
            && feq(self.cylinder_radius, target.cylinder_radius)
            && self.stage.settled_to(&target.stage)
    }
}

impl GridParams {
    pub fn cylinder_transform(&self, x: f32, y: f32, origin: (f32, f32)) -> (f32, f32, f32) {
        let bend = self.cylinder_bend.clamp(-1.0, 1.0);
        if self.layout != GridLayout::Cylinder || bend.abs() <= 0.001 {
            return (x, y, 1.0);
        }
        let radius = self.cylinder_radius.max(1.0);
        let local_x = x - origin.0;
        let angle = (local_x / radius).clamp(-1.35, 1.35);
        let projected_x = angle.sin() * radius;
        let mix = bend.abs();
        let curved_x = lerp(local_x, projected_x, mix);
        let edge_depth = 1.0 - angle.cos();
        let scale = (1.0 - bend * edge_depth).clamp(0.35, 2.0);
        (origin.0 + curved_x, y, scale)
    }

    pub fn cell_w(&self) -> f32 {
        self.thumb_w + self.gap_x
    }

    pub fn cell_h(&self) -> f32 {
        self.thumb_h + self.gap_y
    }

    pub fn total_w(&self) -> f32 {
        self.span_w(self.cols)
    }

    pub fn total_h(&self) -> f32 {
        self.span_h(self.rows)
    }

    pub fn span_w(&self, columns: usize) -> f32 {
        self.thumb_w * columns as f32 + self.gap_x * columns.saturating_sub(1) as f32
    }

    pub fn span_h(&self, rows: usize) -> f32 {
        self.thumb_h * rows as f32 + self.gap_y * rows.saturating_sub(1) as f32
    }

    pub fn rows_in(&self, height: f32) -> usize {
        ((height + self.gap_y + GRID_FIT_EPSILON) / self.cell_h().max(1.0)).floor().max(1.0)
            as usize
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub index: usize,
    pub cx: f32,
    pub cy: f32,
    pub hw: f32,
    pub hh: f32,
    pub skew: f32,
    pub edge_tilt: f32,
    pub hex: bool,
    pub hex_shape: HexShape,
    pub triangle_direction: u8,
    pub quad: Option<[[f32; 2]; 4]>,
}

impl Hit {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        if let Some(quad) = self.quad {
            let mut positive = false;
            let mut negative = false;
            for i in 0..4 {
                let a = quad[i];
                let b = quad[(i + 1) % 4];
                let cross = (b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0]);
                positive |= cross > 0.0;
                negative |= cross < 0.0;
            }
            return positive != negative;
        }
        if self.hex {
            let qx = (px - self.cx).abs();
            let qy = (py - self.cy).abs();
            if self.hw <= 0.0 || self.hh <= 0.0 {
                return false;
            }
            if self.hex_shape == HexShape::Triangle {
                let mut x = (px - self.cx) / self.hw;
                let mut y = (py - self.cy) / self.hh;
                match self.triangle_direction {
                    1 => y = -y,
                    2 => (x, y) = (y, x),
                    3 => (x, y) = (y, -x),
                    _ => {}
                }
                let side = |a: (f32, f32), b: (f32, f32)| {
                    (x - b.0) * (a.1 - b.1) - (a.0 - b.0) * (y - b.1)
                };
                let d1 = side((0.0, -1.0), (1.0, 1.0));
                let d2 = side((1.0, 1.0), (-1.0, 1.0));
                let d3 = side((-1.0, 1.0), (0.0, -1.0));
                let has_negative = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
                let has_positive = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
                return !(has_negative && has_positive);
            }
            return qy <= self.hh && qx / self.hw + 0.5 * qy / self.hh <= 1.0;
        }
        sheared_contains(self.cx, self.cy, self.hw, self.hh, self.skew, self.edge_tilt, px, py)
    }
}

#[allow(clippy::too_many_arguments, reason = "skwd-wall's hit test, kept whole")]
pub fn sheared_contains(
    cx: f32,
    cy: f32,
    hw: f32,
    hh: f32,
    skew: f32,
    edge_tilt: f32,
    px: f32,
    py: f32,
) -> bool {
    if hw <= 0.0 || hh <= 0.0 {
        return false;
    }
    let sx = skew * 0.5;
    let ty = edge_tilt * 0.5;
    let bx = (hw - sx.abs()).max(1.0);
    let by = (hh - ty.abs()).max(1.0);
    let det = bx * by - sx * ty;
    if det.abs() < 1.0 {
        return false;
    }
    let x = px - cx;
    let y = py - cy;
    let u = (by * x + sx * y) / det;
    let v = (ty * x + bx * y) / det;
    u.abs() <= 1.0 && v.abs() <= 1.0
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CardCorners {
    pub sizes: [f32; 4],
    pub cut: bool,
}

impl CardCorners {
    pub fn round(radius: f32) -> Self {
        Self { sizes: [radius; 4], cut: false }
    }

    pub fn scaled(self, factor: f32) -> Self {
        Self { sizes: self.sizes.map(|size| size * factor), ..self }
    }

    pub fn clamped(self, limit: f32) -> Self {
        Self { sizes: self.sizes.map(|size| size.clamp(0.0, limit.max(0.0))), ..self }
    }

    pub fn sheared(self, w: f32, h: f32, skew: f32, edge_tilt: f32) -> Self {
        Self { sizes: slice_clamped_corners(self.sizes, w, h, skew, edge_tilt), ..self }
    }

    pub fn square(&self) -> bool {
        self.sizes.iter().all(|size| feq(*size, 0.0))
    }

    pub fn stamp(self, inst: &mut InstanceRaw) {
        inst.radii = self.sizes;
        if self.cut {
            inst.misc[INSTANCE_FLAGS] |= CHAMFER;
        } else {
            inst.misc[INSTANCE_FLAGS] &= !CHAMFER;
        }
    }

    pub fn morph_toward(&mut self, target: &Self, amt: f32) {
        for (size, goal) in self.sizes.iter_mut().zip(target.sizes) {
            *size = lerp(*size, goal, amt);
        }
        if !target.square() || self.square() {
            self.cut = target.cut;
        }
    }

    pub fn settled_to(&self, target: &Self) -> bool {
        self.cut == target.cut && self.sizes.iter().zip(target.sizes).all(|(a, b)| feq(*a, b))
    }
}

pub fn corner_clamp(corners: [f32; 4], flat_w: f32, slant_len: f32) -> [f32; 4] {
    let rc_max = (flat_w / 2.0 - 1.0).min(slant_len / 2.0 - 1.0).max(0.0);
    corners.map(|r| r.clamp(0.0, rc_max))
}

pub fn slice_clamped_corners(
    corners: [f32; 4],
    w: f32,
    h: f32,
    skew: f32,
    edge_tilt: f32,
) -> [f32; 4] {
    let sk_abs = skew.abs();
    let tilt_abs = edge_tilt.abs();
    let horizontal_edge = ((w - sk_abs).max(0.001).powi(2) + edge_tilt.powi(2)).sqrt();
    let vertical_edge = (skew.powi(2) + (h - tilt_abs).max(0.001).powi(2)).sqrt();
    corner_clamp(corners, horizontal_edge, vertical_edge)
}

pub fn cover_crop(rect_w: f32, rect_h: f32, tex_w: f32, tex_h: f32) -> ([f32; 2], [f32; 2]) {
    let scale = (rect_w / tex_w).max(rect_h / tex_h);
    let vis_w = (rect_w / scale / tex_w).min(1.0);
    let vis_h = (rect_h / scale / tex_h).min(1.0);
    ([(1.0 - vis_w) * 0.5, (1.0 - vis_h) * 0.5], [vis_w, vis_h])
}

pub fn slice_opacity(
    item_center_x: f32,
    view_center_x: f32,
    half_view: f32,
    expanded_layout_w: f32,
    slice_stride: f32,
) -> f32 {
    if half_view <= 0.0 {
        return 1.0;
    }
    let full_zone = (0.6_f32).min((expanded_layout_w / 2.0 + 2.0 * slice_stride) / half_view);
    let norm_dist = (item_center_x - view_center_x).abs() / half_view;
    if norm_dist <= full_zone {
        1.0
    } else {
        (1.0 - (norm_dist - full_zone) / (1.2 - full_zone)).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sp(slice_w: f32, spacing: f32, count: usize) -> SliceParams {
        SliceParams {
            offset_x: 0.0,
            offset_y: 0.0,
            slice_w,
            expanded_w: 600.0,
            slice_h: 400.0,
            spacing,
            skew: 10.0,
            edge_tilt: 0.0,
            visible_count: count,
            corners: CardCorners::round(8.0),
            wobble: false,
            wobble_strength: 1.0,
            parallax: false,
            shadows: true,
        }
    }

    #[test]
    fn wobble_pad_strength() {
        assert!((wobble_pad(1.0) - 1.35).abs() < 0.001);
        assert!(wobble_pad(2.0) > wobble_pad(1.0));
        assert!((wobble_pad(0.2) - 1.35).abs() < 0.001);
    }

    #[test]
    fn wobble_bend_saturates() {
        assert_eq!(wobble_bend(0.0, 900.0), 0.0);
        assert!(wobble_bend(2000.0, 900.0) > 0.5);
        assert_eq!(wobble_bend(1e6, 900.0), 1.35);
        assert_eq!(wobble_bend(-1e6, 900.0), -1.35);
    }

    #[test]
    fn slice_width_midline() {
        assert_eq!(slice_midline_width(235.0, 0.0), 235.0);
        assert_eq!(slice_midline_width(235.0, 80.0), 155.0);
        assert_eq!(slice_midline_width(235.0, -80.0), 155.0);
        assert_eq!(slice_midline_width(50.0, 80.0), 1.0);

        let params = sp(235.0, 0.0, 8);
        assert_eq!(params.slice_stride(), 225.0);
    }

    #[test]
    fn morph_eases_and_snaps() {
        let mut cur = sp(100.0, 10.0, 5);
        let tgt = SliceParams { edge_tilt: 40.0, ..sp(200.0, 30.0, 9) };
        assert!(!cur.settled_to(&tgt));
        cur.morph_toward(&tgt, 0.5);
        assert!((cur.slice_w - 150.0).abs() < 0.01);
        assert!((cur.spacing - 20.0).abs() < 0.01);
        assert!((cur.edge_tilt - 20.0).abs() < 0.01);
        assert_eq!(cur.visible_count, 9);
        assert!(!cur.settled_to(&tgt));
    }

    #[test]
    fn morph_settles() {
        let mut cur = sp(100.0, 10.0, 5);
        let tgt = sp(200.0, 30.0, 9);
        for _ in 0..200 {
            cur.morph_toward(&tgt, 0.5);
        }
        assert!(cur.settled_to(&tgt));
    }

    #[test]
    fn topology_vs_geometry() {
        let slice = sp(100.0, 10.0, 5);
        let mut resized = slice;
        resized.slice_w = 180.0;
        assert!(!slice.topology_differs(&resized));
        resized.visible_count = 7;
        assert!(slice.topology_differs(&resized));

        let grid = GridParams::default();
        let mut spaced = grid;
        spaced.gap_x = 40.0;
        assert!(!grid.topology_differs(&spaced));
        spaced.layout = GridLayout::Brick;
        assert!(grid.topology_differs(&spaced));

        let hex = HexParams::default();
        let mut curved = hex;
        curved.curve_strength = 2.0;
        assert!(!hex.topology_differs(&curved));
        curved.shape = HexShape::Triangle;
        assert!(hex.topology_differs(&curved));
    }

    fn hit(skew: f32, hex: bool) -> Hit {
        Hit {
            index: 0,
            cx: 100.0,
            cy: 100.0,
            hw: 50.0,
            hh: 50.0,
            skew,
            edge_tilt: 0.0,
            hex,
            hex_shape: HexShape::Hexagon,
            triangle_direction: 0,
            quad: None,
        }
    }

    #[test]
    fn contains_plain_rect() {
        let area = hit(0.0, false);
        assert!(area.contains(100.0, 100.0));
        assert!(area.contains(50.5, 50.5));
        assert!(area.contains(149.5, 149.5));
        assert!(!area.contains(49.0, 100.0));
        assert!(!area.contains(151.0, 100.0));
        assert!(!area.contains(100.0, 49.0));
        assert!(!area.contains(100.0, 151.0));
    }

    #[test]
    fn contains_positive_skew() {
        let area = hit(30.0, false);
        assert!(area.contains(85.0, 50.5));
        assert!(!area.contains(75.0, 50.5));
        assert!(area.contains(149.0, 50.5));
        assert!(!area.contains(151.0, 50.5));
        assert!(area.contains(52.0, 149.5));
        assert!(!area.contains(49.0, 149.5));
        assert!(area.contains(115.0, 149.5));
        assert!(!area.contains(125.0, 149.5));
        assert!(area.contains(100.0, 100.0));
    }

    #[test]
    fn contains_negative_skew() {
        let area = hit(-30.0, false);
        assert!(area.contains(75.0, 50.5));
        assert!(!area.contains(125.0, 50.5));
        assert!(area.contains(115.0, 50.5));
        assert!(area.contains(85.0, 149.5));
        assert!(!area.contains(75.0, 149.5));
        assert!(area.contains(149.0, 149.5));
        assert!(!area.contains(100.0, 49.0));
        assert!(!area.contains(100.0, 151.0));
    }

    #[test]
    fn contains_positive_edge_tilt() {
        let area = Hit { edge_tilt: 30.0, ..hit(0.0, false) };
        assert!(!area.contains(50.5, 50.5));
        assert!(area.contains(50.5, 80.5));
        assert!(area.contains(149.5, 50.5));
        assert!(area.contains(50.5, 149.5));
        assert!(area.contains(149.5, 119.5));
        assert!(!area.contains(149.5, 130.0));
        assert!(area.contains(100.0, 100.0));
    }

    #[test]
    fn contains_negative_edge_tilt() {
        let area = Hit { edge_tilt: -30.0, ..hit(0.0, false) };
        assert!(area.contains(50.5, 50.5));
        assert!(!area.contains(149.5, 50.5));
        assert!(area.contains(149.5, 80.5));
        assert!(!area.contains(50.5, 130.0));
        assert!(area.contains(149.5, 149.5));
    }

    #[test]
    fn contains_degenerate() {
        let mut area = hit(0.0, false);
        area.hw = 0.0;
        assert!(!area.contains(100.0, 100.0));
        let mut area = hit(0.0, false);
        area.hh = 0.0;
        assert!(!area.contains(100.0, 100.0));
    }

    #[test]
    fn contains_hex_edges() {
        let a = 50.0 * 0.866_025;
        let area = Hit { hh: a, ..hit(0.0, true) };
        assert!(area.contains(100.0, 100.0));
        assert!(area.contains(100.0 + 50.0, 100.0));
        assert!(!area.contains(100.0 + 50.5, 100.0));
        assert!(area.contains(100.0, 100.0 + a));
        assert!(!area.contains(100.0, 100.0 + 44.0));
        assert!(area.contains(100.0 - 50.0, 100.0));
        assert!(area.contains(100.0, 100.0 - a));
    }

    #[test]
    fn stretched_hex_hit() {
        let area = Hit { hw: 100.0, hh: 50.0, ..hit(0.0, true) };
        assert!(area.contains(199.0, 100.0));
        assert!(area.contains(100.0, 149.0));
        assert!(!area.contains(190.0, 145.0));
    }

    #[test]
    fn triangle_hit_alternates() {
        let up = Hit { hex_shape: HexShape::Triangle, ..hit(0.0, true) };
        assert!(up.contains(100.0, 51.0));
        assert!(!up.contains(55.0, 55.0));

        let down = Hit { triangle_direction: 1, ..up };
        assert!(down.contains(100.0, 149.0));
        assert!(!down.contains(55.0, 145.0));
    }

    #[test]
    fn geometric_cell_footprints() {
        let triangle = HexParams {
            r: 80.0,
            aspect: 1.0,
            gap_x: 0.0,
            gap_y: 0.0,
            shape: HexShape::Triangle,
            ..HexParams::default()
        };
        let hexagon = HexParams { shape: HexShape::Hexagon, ..triangle };
        assert_eq!(triangle.step_x(), 80.0);
        assert_eq!(hexagon.step_x(), 120.0);
        assert_eq!(triangle.content_h(), triangle.hex_h() * 3.0);
        assert_eq!(hexagon.content_h(), hexagon.hex_h() * 3.5);
    }

    #[test]
    fn stage_transform_depth() {
        let stage = StageParams {
            offset_x: 0.1,
            offset_y: -0.2,
            scale: 1.5,
            rotation: 90.0,
            perspective: 0.4,
            ..StageParams::default()
        };
        let (x, y, scale) = stage.transform(600.0, 450.0, (600.0, 400.0), (1200.0, 800.0));
        assert!((x - 585.0).abs() < 0.01);
        assert!((y - 320.0).abs() < 0.01);
        assert!((scale - 1.5).abs() < 0.01);
    }

    #[test]
    fn stage_shear_independent() {
        let stage =
            StageParams { shear_x: 0.5, perspective: 0.4, depth_angle: 90.0, ..StageParams::default() };
        let (x, y, scale) = stage.transform(500.0, 450.0, (400.0, 400.0), (800.0, 800.0));
        assert!((x - 540.625).abs() < 0.01);
        assert!((y - 450.0).abs() < 0.01);
        assert!((scale - 1.125).abs() < 0.01);
    }

    #[test]
    fn hex_deform_identity_stable() {
        let plain = HexParams::default();
        assert_eq!(plain.deform(7, 520.0, 330.0, (400.0, 300.0)), (520.0, 330.0));

        let shaped = HexParams { orbit: 0.75, twist: 35.0, scatter: 24.0, ..HexParams::default() };
        let first = shaped.deform(7, 520.0, 330.0, (400.0, 300.0));
        assert_ne!(first, (520.0, 330.0));
        assert_eq!(first, shaped.deform(7, 520.0, 330.0, (400.0, 300.0)));
        assert_ne!(first, shaped.deform(8, 520.0, 330.0, (400.0, 300.0)));
    }

    #[test]
    fn cylinder_bend_sign() {
        let flat = GridParams::default();
        assert_eq!(flat.cylinder_transform(140.0, 200.0, (640.0, 360.0)), (140.0, 200.0, 1.0));

        let zeroed =
            GridParams { layout: GridLayout::Cylinder, cylinder_bend: 0.0, ..GridParams::default() };
        assert_eq!(zeroed.cylinder_transform(140.0, 200.0, (640.0, 360.0)), (140.0, 200.0, 1.0));

        let recede = GridParams {
            layout: GridLayout::Cylinder,
            cylinder_bend: 0.8,
            cylinder_radius: 600.0,
            ..GridParams::default()
        };
        assert_eq!(recede.cylinder_transform(640.0, 200.0, (640.0, 360.0)), (640.0, 200.0, 1.0));
        let (x, y, scale) = recede.cylinder_transform(140.0, 200.0, (640.0, 360.0));
        assert!(scale < 1.0);
        assert_eq!(y, 200.0);
        assert!((x - 640.0).abs() < 500.0);

        let bow = GridParams { cylinder_bend: -0.8, ..recede };
        let (_, _, scale) = bow.cylinder_transform(140.0, 200.0, (640.0, 360.0));
        assert!(scale > 1.0);
    }

    #[test]
    fn contains_hex_corners() {
        let hexa = hit(0.0, true);
        let rect = hit(0.0, false);
        for (px, py) in [(135.0, 135.0), (65.0, 135.0), (135.0, 65.0), (65.0, 65.0)] {
            assert!(rect.contains(px, py));
            assert!(!hexa.contains(px, py), "corner ({px},{py})");
        }
    }

    #[test]
    fn projected_hit_follows_card_edges_in_both_windings() {
        let quad = [[-50.0, -50.0], [50.0, -50.0], [30.0, 50.0], [-30.0, 50.0]];
        for quad in [quad, [quad[3], quad[2], quad[1], quad[0]]] {
            let area = Hit { quad: Some(quad), ..hit(0.0, false) };
            assert!(area.contains(0.0, 0.0));
            assert!(area.contains(45.0, -40.0));
            assert!(!area.contains(45.0, 40.0));
            assert!(!area.contains(0.0, 51.0));
        }
        assert!(!Hit { quad: Some([[0.0; 2]; 4]), ..hit(0.0, false) }.contains(0.0, 0.0));
    }

    #[test]
    fn cuts_clamp_like_radii() {
        let cut = CardCorners { sizes: [64.0, 4.0, 64.0, 64.0], cut: true };
        let round = CardCorners { cut: false, ..cut };
        let sheared = cut.sheared(40.0, 300.0, 30.0, 6.0);
        assert_eq!(sheared.sizes, round.sheared(40.0, 300.0, 30.0, 6.0).sizes);
        assert!(sheared.cut);
        let edge = ((40.0_f32 - 30.0).powi(2) + 6.0_f32.powi(2)).sqrt();
        assert!(sheared.sizes.iter().all(|size| *size <= edge / 2.0 - 1.0));
        assert_eq!(sheared.sizes[1], 4.0);
        assert_eq!(cut.clamped(20.0).sizes, [20.0, 4.0, 20.0, 20.0]);
        assert_eq!(cut.clamped(-3.0).sizes, [0.0; 4]);
    }

    #[test]
    fn stamp_sets_chamfer() {
        let mut inst = InstanceRaw { misc: [0, 0, 0, CHAMFER | 2], ..InstanceRaw::default() };
        CardCorners::round(9.0).stamp(&mut inst);
        assert_eq!((inst.radii, inst.misc[3]), ([9.0; 4], 2));
        CardCorners { sizes: [3.0; 4], cut: true }.stamp(&mut inst);
        assert_eq!(inst.misc[3], CHAMFER | 2);
    }

    #[test]
    fn cut_holds_until_square() {
        let mut corners = CardCorners { sizes: [20.0; 4], cut: true };
        let square = CardCorners::default();
        corners.morph_toward(&square, 0.5);
        assert!(corners.cut && !corners.settled_to(&square));
        for _ in 0..20 {
            corners.morph_toward(&square, 0.5);
        }
        assert!(!corners.cut && corners.settled_to(&square));
        corners.morph_toward(&CardCorners { sizes: [8.0; 4], cut: true }, 0.1);
        assert!(corners.cut);
    }
}
