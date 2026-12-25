// Adapted from skwd-wall by liixini (MIT), src/frontend/scene/hand.rs (and its
// tests) at commit 79fdbd6bc43084b38d4388280468c8f4d6f052cc.
//! The hand: cards held in a fan, a row or a deck, posed in 3D and seen
//! through a perspective camera. Deals (a card's way out and back in, one of
//! five moves), flips and reveals, their stagger times and curves, and the
//! ribbons a card can be cut into. Pure maths: the hand view places cards
//! with it.

use super::anim::lerp;
use super::geom::{Mat4, Quat, Vec3};
use super::layout::{CardCorners, feq};

pub const DESIGN_W: f32 = 1440.0;
pub const DESIGN_H: f32 = 900.0;
pub const ANCHOR_Y: f32 = 0.48;
pub const PERSPECTIVE_DROP: f32 = 0.018;
pub const PAD: f32 = 2.0;
pub const RIBBON_OVERLAP: f32 = 0.6;
pub const CROP_ZOOM: f32 = 1.10;
pub const OUT_MS: f32 = 620.0;
pub const IN_MS: f32 = 900.0;
pub const CARD_STAGGER_MS: f32 = 40.0;
pub const RIBBON_CARD_STAGGER_MS: f32 = 26.0;
pub const RIBBON_STAGGER_MS: f32 = 34.0;
pub const SWAP_GAP_MS: f32 = 80.0;
pub const GHOST_LEVELS: [(f32, f32, f32); 2] = [(0.46, 0.65, 1.22), (0.26, 1.5, 1.5)];

pub const X: [f32; 3] = [1.0, 0.0, 0.0];
pub const Y: [f32; 3] = [0.0, 1.0, 0.0];
pub const Z: [f32; 3] = [0.0, 0.0, 1.0];

/// How a hand's cards leave and arrive when it deals the next ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Corkscrew,
    Cascade,
    Shuffle,
    Ribbon,
    Spiral,
}

impl Move {
    pub const ALL: [Move; 5] = [Move::Corkscrew, Move::Cascade, Move::Shuffle, Move::Ribbon, Move::Spiral];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|mv| *mv == self).unwrap_or(0)
    }
}

/// Which way a card's ribbons run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Rows,
    Columns,
}

/// The next of the moves that are on, in turn.
pub fn pick_move(enabled: [bool; 5], last: Move) -> Move {
    let pool: Vec<Move> = Move::ALL.iter().copied().filter(|mv| enabled[mv.index()]).collect();
    let pool = if pool.is_empty() { Move::ALL.to_vec() } else { pool };
    let at = pool.iter().position(|mv| *mv == last).map_or(0, |at| (at + 1) % pool.len());
    pool[at]
}

#[derive(Debug, Clone, Copy)]
pub struct HandParams {
    pub offset_x: f32,
    pub offset_y: f32,
    pub count: usize,
    pub card_w: f32,
    pub card_h: f32,
    pub spread: f32,
    pub ribbons: usize,
    pub fan_angle: f32,
    pub fan_roll: f32,
    pub arch: f32,
    pub corners: CardCorners,
    pub skew: f32,
    pub blur: f32,
    pub axis: Axis,
    pub moves: [bool; 5],
    pub speed: f32,
    pub perspective: f32,
    pub ghosts: bool,
    pub bob: bool,
    pub backdrop: bool,
    pub reveal_fill: bool,
}

impl Default for HandParams {
    fn default() -> Self {
        Self {
            offset_x: 0.0,
            offset_y: 0.0,
            count: 5,
            card_w: 168.0,
            card_h: 432.0,
            spread: 126.0,
            ribbons: 6,
            fan_angle: 12.0,
            fan_roll: 8.5,
            arch: 20.0,
            corners: CardCorners::default(),
            skew: 0.0,
            blur: 1.0,
            axis: Axis::Rows,
            moves: [true; 5],
            speed: 1.0,
            perspective: 1700.0,
            ghosts: true,
            bob: false,
            backdrop: true,
            reveal_fill: true,
        }
    }
}

impl HandParams {
    pub fn morph_toward(&mut self, target: &Self, amount: f32) {
        self.offset_x = lerp(self.offset_x, target.offset_x, amount);
        self.offset_y = lerp(self.offset_y, target.offset_y, amount);
        self.card_w = lerp(self.card_w, target.card_w, amount);
        self.card_h = lerp(self.card_h, target.card_h, amount);
        self.spread = lerp(self.spread, target.spread, amount);
        self.perspective = lerp(self.perspective, target.perspective, amount);
        self.fan_angle = lerp(self.fan_angle, target.fan_angle, amount);
        self.fan_roll = lerp(self.fan_roll, target.fan_roll, amount);
        self.arch = lerp(self.arch, target.arch, amount);
        self.corners.morph_toward(&target.corners, amount);
        self.skew = lerp(self.skew, target.skew, amount);
        self.blur = lerp(self.blur, target.blur, amount);
        self.count = target.count;
        self.ribbons = target.ribbons;
        self.axis = target.axis;
        self.moves = target.moves;
        self.speed = target.speed;
        self.ghosts = target.ghosts;
        self.bob = target.bob;
        self.backdrop = target.backdrop;
        self.reveal_fill = target.reveal_fill;
    }

    pub fn settled_to(&self, target: &Self) -> bool {
        feq(self.offset_x, target.offset_x)
            && feq(self.offset_y, target.offset_y)
            && feq(self.card_w, target.card_w)
            && feq(self.card_h, target.card_h)
            && feq(self.spread, target.spread)
            && feq(self.perspective, target.perspective)
            && feq(self.fan_angle, target.fan_angle)
            && feq(self.fan_roll, target.fan_roll)
            && feq(self.arch, target.arch)
            && self.corners.settled_to(&target.corners)
            && feq(self.skew, target.skew)
            && feq(self.blur, target.blur)
            && self.count == target.count
            && self.ribbons == target.ribbons
            && self.axis == target.axis
            && self.moves == target.moves
            && self.speed == target.speed
            && self.ghosts == target.ghosts
            && self.bob == target.bob
            && self.backdrop == target.backdrop
            && self.reveal_fill == target.reveal_fill
    }

    pub fn speed_scale(&self) -> f32 {
        1.0 / self.speed.max(0.35)
    }

    pub fn fan(&self, k: f32) -> Fan {
        Fan {
            spread: self.spread * k,
            angle: self.fan_angle,
            roll: self.fan_roll,
            arch: self.arch * k,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fan {
    pub spread: f32,
    pub angle: f32,
    pub roll: f32,
    pub arch: f32,
}

#[cfg(test)]
pub const DESIGN_FAN: Fan = Fan { spread: 126.0, angle: 12.0, roll: 8.5, arch: 20.0 };

pub fn stage_scale(viewport_width: f32, viewport_height: f32) -> f32 {
    (viewport_height / DESIGN_H).min(viewport_width / DESIGN_W).max(0.2)
}

pub fn rnd(a: f32, b: f32, c: f32, d: f32) -> f32 {
    let x = (a * 127.1 + b * 311.7 + c * 74.7 + d * 269.5 + 17.3).sin() * 43_758.547;
    x - x.floor()
}

pub use super::anim::Bezier;

pub const EASE_DEAL_OUT: Bezier = Bezier(0.62, 0.0, 0.86, 0.24);
pub const EASE_DEAL_IN: Bezier = Bezier(0.16, 1.06, 0.28, 1.0);
pub const EASE_RIBBON_OUT: Bezier = Bezier(0.42, 0.0, 0.7, 0.2);
pub const EASE_RIBBON_IN: Bezier = Bezier(0.2, 0.92, 0.26, 1.0);
#[cfg(test)]
pub const EASE_LINEAR: Bezier = Bezier(0.25, 0.25, 0.75, 0.75);

pub fn rot(axis: [f32; 3], deg: f32) -> Mat4 {
    let axis = Vec3::from_array(axis).normalize_or_zero();
    if axis == Vec3::ZERO || deg.abs() < 1e-6 {
        return Mat4::IDENTITY;
    }
    Mat4::from_axis_angle(axis, deg.to_radians())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rot {
    pub axis: [f32; 3],
    pub deg: f32,
}

impl Rot {
    pub const fn new(axis: [f32; 3], deg: f32) -> Self {
        Self { axis, deg }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub t: [f32; 3],
    pub rots: [Rot; 3],
    pub n: usize,
    pub s: f32,
}

impl Pose {
    pub const REST: Pose = Pose {
        t: [0.0; 3],
        rots: [Rot::new(Z, 0.0), Rot::new(Z, 0.0), Rot::new(Z, 0.0)],
        n: 0,
        s: 1.0,
    };

    pub fn new(t: [f32; 3], rots: &[Rot], s: f32) -> Self {
        let mut pose = Pose { t, s, ..Pose::REST };
        for (slot, rot) in pose.rots.iter_mut().zip(rots) {
            *slot = *rot;
        }
        pose.n = rots.len().min(3);
        pose
    }

    pub fn matrix(&self) -> Mat4 {
        let mut m = Mat4::from_translation(Vec3::from_array(self.t));
        for r in &self.rots[..self.n] {
            m *= rot(r.axis, r.deg);
        }
        if (self.s - 1.0).abs() > 1e-6 {
            m *= Mat4::from_scale(Vec3::splat(self.s));
        }
        m
    }

    fn orders_match(a: &Pose, b: &Pose) -> bool {
        a.rots[..a.n.min(b.n)]
            .iter()
            .zip(&b.rots[..a.n.min(b.n)])
            .all(|(ra, rb)| axis_eq(ra.axis, rb.axis))
    }

    fn quat(&self) -> Quat {
        let mut q = Quat::IDENTITY;
        for r in &self.rots[..self.n] {
            let axis = Vec3::from_array(r.axis).normalize_or_zero();
            if axis != Vec3::ZERO {
                q *= Quat::from_axis_angle(axis, r.deg.to_radians());
            }
        }
        q
    }

    pub fn mix(a: &Pose, b: &Pose, u: f32) -> Pose {
        let t = [lerp(a.t[0], b.t[0], u), lerp(a.t[1], b.t[1], u), lerp(a.t[2], b.t[2], u)];
        let s = lerp(a.s, b.s, u);
        if Pose::orders_match(a, b) {
            let n = a.n.max(b.n);
            let mut rots = Pose::REST.rots;
            for (i, slot) in rots.iter_mut().enumerate().take(n) {
                let axis = if i < b.n { b.rots[i].axis } else { a.rots[i].axis };
                let da = if i < a.n { a.rots[i].deg } else { 0.0 };
                let db = if i < b.n { b.rots[i].deg } else { 0.0 };
                *slot = Rot::new(axis, lerp(da, db, u));
            }
            return Pose { t, rots, n, s };
        }
        let (axis, angle) = a.quat().slerp(b.quat(), u).to_axis_angle();
        if angle.abs() < 1e-5 {
            return Pose::new(t, &[Rot::new(Z, 0.0)], s);
        }
        Pose::new(t, &[Rot::new(axis.to_array(), angle.to_degrees())], s)
    }
}

fn axis_eq(a: [f32; 3], b: [f32; 3]) -> bool {
    (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4 && (a[2] - b[2]).abs() < 1e-4
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PoseTween {
    pub from: Pose,
    pub to: Pose,
    pub delay: f32,
    pub dur: f32,
    pub ease: Bezier,
}

impl PoseTween {
    pub fn new(from: Pose, to: Pose, delay_ms: f32, dur_ms: f32, ease: Bezier) -> Self {
        Self { from, to, delay: delay_ms / 1000.0, dur: (dur_ms / 1000.0).max(0.001), ease }
    }

    pub fn at(&self, t: f32) -> Pose {
        let u = self.ease.at(((t - self.delay) / self.dur).clamp(0.0, 1.0));
        Pose::mix(&self.from, &self.to, u)
    }

    pub fn end(&self) -> f32 {
        self.delay + self.dur
    }

    pub fn retarget(&mut self, now: f32, to: Pose, delay_ms: f32, dur_ms: f32, ease: Bezier) {
        *self = PoseTween::new(self.at(now), to, delay_ms, dur_ms, ease);
    }
}

pub fn fan_pose(n: f32, fan: &Fan, k: f32, push: f32, zback: f32, s: f32) -> Pose {
    Pose::new(
        [n * fan.spread * push, n.abs().powf(1.7) * fan.arch, -n.abs() * 55.0 * k + zback],
        &[Rot::new(Y, n * -fan.angle), Rot::new(Z, n * fan.roll)],
        s,
    )
}

pub fn sel_pose(k: f32) -> Pose {
    Pose::new([0.0, -40.0 * k, 170.0 * k], &[Rot::new(Y, 0.0), Rot::new(Z, 0.0)], 1.02)
}

pub fn move_pose(mv: Move, n: f32, s: f32, k: f32) -> Pose {
    match mv {
        Move::Corkscrew => Pose::new(
            [n * 95.0 * k, s * -780.0 * k, s * 560.0 * k],
            &[Rot::new(Y, s * (940.0 + n * 90.0)), Rot::new(Z, s * (210.0 + n * 55.0))],
            0.08,
        ),
        Move::Shuffle => Pose::new(
            [(s * 1010.0 + n * 130.0) * k, s * n * 70.0 * k, n * 110.0 * k],
            &[Rot::new(Z, s * (72.0 + n * 26.0)), Rot::new(Y, s * 200.0)],
            0.7,
        ),
        Move::Cascade => Pose::new(
            [n * 150.0 * k, s * 720.0 * k, s * 260.0 * k],
            &[Rot::new(X, s * -64.0), Rot::new(Z, n * 8.5)],
            0.44,
        ),
        Move::Ribbon => {
            Pose::new([n * 138.0 * k, s * -34.0 * k, s * 40.0 * k], &[Rot::new(Z, n * 8.5)], 1.04)
        }
        Move::Spiral => {
            let a2 = 1.15 * n + 0.5;
            Pose::new(
                [a2.cos() * 520.0 * s * k, a2.sin() * 430.0 * s * k, -560.0 * k],
                &[Rot::new([0.4, 1.0, 0.3], s * (520.0 + n * 120.0))],
                0.24,
            )
        }
    }
}

fn along_cross(axis: Axis, along: f32, cross: f32, z: f32) -> [f32; 3] {
    match axis {
        Axis::Rows => [cross, along, z],
        Axis::Columns => [along, cross, z],
    }
}

fn hinge(axis: Axis, deg: f32) -> Rot {
    match axis {
        Axis::Rows => Rot::new(X, deg),
        Axis::Columns => Rot::new(Y, deg),
    }
}

pub fn ribbon_deal_pose(r: usize, s: f32, k: f32, axis: Axis) -> Pose {
    let d = if r % 2 == 1 { s } else { -s };
    let rf = r as f32;
    Pose::new(
        along_cross(axis, 0.0, d * (420.0 + rf * 64.0) * k, (90.0 + rf * 26.0) * k),
        &[hinge(axis, d * (72.0 + rf * 8.0)), Rot::new(Z, d * 9.0)],
        0.92,
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RibbonCut {
    pub a0: f32,
    pub a1: f32,
    pub b0: f32,
    pub b1: f32,
    pub mid: f32,
}

pub fn ribbon_cuts(nr: usize, total: f32, pad: f32) -> Vec<RibbonCut> {
    let nr = nr.clamp(1, 14);
    let band = total / nr as f32;
    let half = total * 0.5;
    let far = half + pad + total;
    (0..nr)
        .map(|kk| {
            let a = kk as f32 * band - half;
            let b = (kk + 1) as f32 * band - half;
            let from = if kk == 0 { -far } else { a - RIBBON_OVERLAP };
            let to = if kk == nr - 1 { far } else { b + RIBBON_OVERLAP };
            RibbonCut { a0: from, a1: from, b0: to, b1: to, mid: (a + b) * 0.5 }
        })
        .collect()
}

pub fn ribbon_corners(cut: &RibbonCut, axis: Axis, hw: f32, hh: f32, pad: f32) -> [[f32; 3]; 4] {
    match axis {
        Axis::Rows => [
            [-hw - pad, cut.a0, 0.0],
            [hw + pad, cut.a1, 0.0],
            [hw + pad, cut.b1, 0.0],
            [-hw - pad, cut.b0, 0.0],
        ],
        Axis::Columns => [
            [cut.a0, -hh - pad, 0.0],
            [cut.b0, -hh - pad, 0.0],
            [cut.b1, hh + pad, 0.0],
            [cut.a1, hh + pad, 0.0],
        ],
    }
}

pub fn ribbon_locals(cut: &RibbonCut, axis: Axis) -> [f32; 4] {
    match axis {
        Axis::Rows => [cut.a0, cut.a1, cut.b1, cut.b0],
        Axis::Columns => [cut.a0, cut.b0, cut.b1, cut.a1],
    }
}

pub fn card_corners(hw: f32, hh: f32, pad_x: f32, pad_y: f32) -> [[f32; 3]; 4] {
    [
        [-hw - pad_x, -hh - pad_y, 0.0],
        [hw + pad_x, -hh - pad_y, 0.0],
        [hw + pad_x, hh + pad_y, 0.0],
        [-hw - pad_x, hh + pad_y, 0.0],
    ]
}

pub fn card_locals(hh: f32, pad: f32) -> [f32; 4] {
    [-hh - pad, -hh - pad, hh + pad, hh + pad]
}

pub fn ribbon_origin(cut: &RibbonCut, axis: Axis) -> Mat4 {
    match axis {
        Axis::Rows => Mat4::from_translation(Vec3::new(0.0, cut.mid, 0.0)),
        Axis::Columns => Mat4::from_translation(Vec3::new(cut.mid, 0.0, 0.0)),
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub d: f32,
    pub origin: [f32; 2],
    pub shift: [f32; 2],
}

impl Camera {
    pub fn project(&self, p: [f32; 3]) -> [f32; 3] {
        let w = ((self.d - p[2]) / self.d.max(1.0)).max(0.05);
        [
            self.origin[0] + self.shift[0] + (p[0] - self.shift[0]) / w,
            self.origin[1] + self.shift[1] + (p[1] - self.shift[1]) / w,
            w,
        ]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Quad {
    pub pts: [[f32; 3]; 4],
    pub depth: f32,
}

pub fn project_quad(cam: &Camera, m: &Mat4, corners: &[[f32; 3]; 4]) -> Quad {
    let mut pts = [[0.0; 3]; 4];
    let mut depth = 0.0;
    for (slot, corner) in pts.iter_mut().zip(corners) {
        let world = m.transform_point3(Vec3::from_array(*corner)).to_array();
        depth += world[2] * 0.25;
        *slot = cam.project(world);
    }
    Quad { pts, depth }
}

impl Quad {
    pub fn facing(&self) -> bool {
        let [tl, tr, _, bl] = self.pts;
        let ax = tr[0] - tl[0];
        let ay = tr[1] - tl[1];
        let bx = bl[0] - tl[0];
        let by = bl[1] - tl[1];
        ax * by - ay * bx > 0.0
    }

    pub fn bounds(&self) -> [f32; 4] {
        let mut min = [f32::MAX, f32::MAX];
        let mut max = [f32::MIN, f32::MIN];
        for p in &self.pts {
            min[0] = min[0].min(p[0]);
            min[1] = min[1].min(p[1]);
            max[0] = max[0].max(p[0]);
            max[1] = max[1].max(p[1]);
        }
        [
            (min[0] + max[0]) * 0.5,
            (min[1] + max[1]) * 0.5,
            (max[0] - min[0]) * 0.5,
            (max[1] - min[1]) * 0.5,
        ]
    }

    pub fn visible(&self, viewport_width: f32, viewport_height: f32) -> bool {
        let [cx, cy, hw, hh] = self.bounds();
        cx + hw >= -8.0
            && cx - hw <= viewport_width + 8.0
            && cy + hh >= -8.0
            && cy - hh <= viewport_height + 8.0
    }
}

pub fn parallax(rig_x: f32, rig_y: f32, k: f32) -> (f32, f32) {
    ((rig_y / 4.0).clamp(-1.0, 1.0) * 40.0 * k, (-rig_x / 3.0).clamp(-1.0, 1.0) * 30.0 * k)
}

pub fn fan_slot(slot: usize, len: usize, excluded: Option<usize>) -> f32 {
    match excluded {
        Some(ex) if ex != slot && len > 1 => {
            let j = if slot > ex { slot - 1 } else { slot };
            j as f32 - (len as f32 - 2.0) * 0.5
        }
        _ => slot as f32 - (len.max(1) as f32 - 1.0) * 0.5,
    }
}

pub fn hand_window(current: usize, count: usize, size: usize) -> usize {
    let size = size.max(1);
    if count <= size {
        return 0;
    }
    ((current / size) * size).min(count - size)
}

pub fn hand_len(offset: usize, count: usize, size: usize) -> usize {
    count.saturating_sub(offset).min(size.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::geom::{Mat4, Vec3};

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn bezier_endpoints_and_monotone_linear() {
        assert_eq!(EASE_DEAL_OUT.at(0.0), 0.0);
        assert_eq!(EASE_DEAL_OUT.at(1.0), 1.0);
        for step in 0..=10 {
            let x = step as f32 / 10.0;
            assert!(close(EASE_LINEAR.at(x), x), "{x}");
        }
        assert!(EASE_DEAL_IN.at(0.5) > 0.9);
    }

    #[test]
    fn css_rotation_handedness() {
        let p = rot(Y, 90.0).transform_point3(Vec3::X);
        assert!(close(p.x, 0.0) && close(p.z, -1.0));
        let p = rot(X, 90.0).transform_point3(Vec3::Y);
        assert!(close(p.y, 0.0) && close(p.z, 1.0));
        let p = rot(Z, 90.0).transform_point3(Vec3::X);
        assert!(close(p.x, 0.0) && close(p.y, 1.0));
    }

    #[test]
    fn matrix_product_applies_right_first() {
        let m = Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0)) * Mat4::from_scale(Vec3::splat(2.0));
        assert_eq!(m.transform_point3(Vec3::new(1.0, 1.0, 0.0)), Vec3::new(12.0, 2.0, 0.0));
    }

    #[test]
    fn pose_mix_matching_orders_keeps_multi_turn() {
        let from = fan_pose(1.0, &DESIGN_FAN, 1.0, 1.0, 0.0, 1.0);
        let to = move_pose(Move::Corkscrew, 1.0, 1.0, 1.0);
        let half = Pose::mix(&from, &to, 0.5);
        assert_eq!(half.n, 2);
        assert!(close(half.rots[0].deg, (-12.0 + 1030.0) * 0.5));
        assert!(close(half.s, 0.54));
        assert_eq!(Pose::mix(&from, &to, 0.0), from);
    }

    #[test]
    fn pose_mix_mismatched_orders_slerps_shortest_path() {
        let from = fan_pose(0.0, &DESIGN_FAN, 1.0, 1.0, 0.0, 1.0);
        let to = move_pose(Move::Shuffle, 0.0, 1.0, 1.0);
        let half = Pose::mix(&from, &to, 0.5);
        assert_eq!(half.n, 1);
        assert!(half.rots[0].deg.abs() < 180.0);
        let start = Pose::mix(&from, &to, 0.0);
        let p = start.matrix().transform_point3(Vec3::new(10.0, 0.0, 0.0));
        assert!(close(p.x, 10.0) && close(p.y, 0.0));
    }

    #[test]
    fn pose_tween_respects_delay_and_end() {
        let tween = PoseTween::new(Pose::REST, sel_pose(1.0), 100.0, 400.0, EASE_LINEAR);
        assert!(tween.at(0.05).matrix().abs_diff_eq(Mat4::IDENTITY, 1e-5));
        assert!(close(tween.at(0.3).t[2], 85.0));
        assert!(close(tween.end(), 0.5));
        assert!(close(tween.at(1.0).t[1], -40.0));
    }

    #[test]
    fn ribbon_cuts_partition_the_card() {
        let cuts = ribbon_cuts(6, 432.0, 2.0);
        assert_eq!(cuts.len(), 6);
        assert!(cuts[0].a0 < -218.0 && cuts[0].a1 == cuts[0].a0);
        assert!(cuts[5].b1 > 218.0 && cuts[5].b0 == cuts[5].b1);
        for pair in cuts.windows(2) {
            assert!(close(pair[0].b0 - pair[1].a0, 2.0 * RIBBON_OVERLAP));
            assert!(close(pair[0].b1 - pair[1].a1, 2.0 * RIBBON_OVERLAP));
        }
    }

    #[test]
    fn ribbon_locals_follow_corner_order() {
        let cut = RibbonCut { a0: 1.0, a1: 2.0, b0: 3.0, b1: 4.0, mid: 2.5 };
        assert_eq!(ribbon_locals(&cut, Axis::Rows), [1.0, 2.0, 4.0, 3.0]);
        assert_eq!(ribbon_locals(&cut, Axis::Columns), [1.0, 3.0, 4.0, 2.0]);
        let rows = ribbon_corners(&cut, Axis::Rows, 84.0, 216.0, 0.0);
        assert_eq!(rows[1], [84.0, 2.0, 0.0]);
        let cols = ribbon_corners(&cut, Axis::Columns, 84.0, 216.0, 0.0);
        assert_eq!(cols[3], [2.0, 216.0, 0.0]);
    }

    #[test]
    fn projection_identity_on_the_anchor_plane() {
        let cam = Camera { d: 1700.0, origin: [800.0, 400.0], shift: [0.0, 16.0] };
        let p = cam.project([50.0, -30.0, 0.0]);
        assert!(close(p[0], 850.0) && close(p[1], 370.0) && close(p[2], 1.0));
        let near = cam.project([50.0, 16.0, 850.0]);
        assert!(close(near[0], 900.0) && close(near[2], 0.5));
    }

    #[test]
    fn quad_facing_flips_with_rotation() {
        let cam = Camera { d: 1700.0, origin: [0.0, 0.0], shift: [0.0, 0.0] };
        let front = project_quad(&cam, &Mat4::IDENTITY, &card_corners(84.0, 216.0, 0.0, 0.0));
        assert!(front.facing());
        let back = project_quad(&cam, &rot(Y, 180.0), &card_corners(84.0, 216.0, 0.0, 0.0));
        assert!(!back.facing());
        let edge_on = project_quad(&cam, &rot(X, 90.0), &card_corners(84.0, 216.0, 0.0, 0.0));
        let [_, _, _, hh] = edge_on.bounds();
        assert!(hh < 1.0);
    }

    #[test]
    fn hand_window_centres_and_clamps() {
        assert_eq!(hand_window(0, 20, 5), 0);
        assert_eq!(hand_window(4, 20, 5), 0);
        assert_eq!(hand_window(5, 20, 5), 5);
        assert_eq!(hand_window(7, 20, 5), 5);
        assert_eq!(hand_window(19, 20, 5), 15);
        assert_eq!(hand_window(11, 12, 5), 7);
        assert_eq!(hand_window(2, 3, 5), 0);
        assert_eq!(hand_len(15, 20, 5), 5);
        assert_eq!(hand_len(0, 3, 5), 3);
    }

    #[test]
    fn move_cycle_wraps() {
        assert_eq!(Move::Spiral.index(), 4);
        assert_eq!(Move::ALL[Move::Cascade.index()], Move::Cascade);
        assert_ne!(Axis::Columns, Axis::Rows);
    }

    #[test]
    fn params_settle_only_when_equal() {
        let base = HandParams::default();
        let mut moving = HandParams { spread: 90.0, ..base };
        assert!(!moving.settled_to(&base));
        for _ in 0..200 {
            moving.morph_toward(&base, 0.2);
        }
        assert!(moving.settled_to(&base));
        let topo = HandParams { ribbons: 9, ..base };
        assert!(!topo.settled_to(&base));
    }

    #[test]
    fn stage_scale_prefers_the_tighter_axis() {
        assert!(close(stage_scale(1440.0, 900.0), 1.0));
        assert!(close(stage_scale(2560.0, 1440.0), 1.6));
        assert!(close(stage_scale(1024.0, 900.0), 1024.0 / 1440.0));
        // skwd-wall's smallest window.
        let (min_w, min_h) = (1366.0, 768.0);
        assert!(close(stage_scale(min_w, min_h), min_h / 900.0));
    }

    #[test]
    fn selected_card_flies_to_the_middle() {
        let sel = sel_pose(1.0);
        assert_eq!(sel.t, [0.0, -40.0, 170.0]);
        assert_eq!(sel.rots[0].deg, 0.0);
        assert_eq!(sel.rots[1].deg, 0.0);
        let half = Pose::mix(&fan_pose(2.0, &DESIGN_FAN, 1.0, 1.24, -150.0, 1.0), &sel, 0.5);
        assert!((half.t[0] - 2.0 * 126.0 * 1.24 * 0.5).abs() < 1e-3);
    }

    #[test]
    fn fan_knobs_shape_the_hand() {
        let wide = Fan { spread: 200.0, angle: 30.0, roll: 0.0, arch: 0.0 };
        let pose = fan_pose(2.0, &wide, 1.0, 1.0, 0.0, 1.0);
        assert_eq!(pose.t[0], 400.0);
        assert_eq!(pose.t[1], 0.0);
        assert_eq!(pose.rots[0].deg, -60.0);
        assert_eq!(pose.rots[1].deg, 0.0);
        let params = HandParams { skew: 30.0, ..HandParams::default() };
        assert_eq!(params.fan(2.0).spread, 252.0);
        assert_eq!(params.fan(2.0).arch, 40.0);
        assert_eq!(hand_window(15, 16, 16), 0);
        assert_eq!(hand_len(0, 3, 2), 2);
    }

    #[test]
    fn fan_slots_close_the_gap_around_a_lifted_card() {
        assert_eq!(fan_slot(2, 5, None), 0.0);
        assert_eq!(fan_slot(0, 5, None), -2.0);
        assert_eq!(fan_slot(2, 5, Some(3)), 0.5);
        assert_eq!(fan_slot(4, 5, Some(3)), 1.5);
        assert_eq!(fan_slot(0, 5, Some(3)), -1.5);
        assert_eq!(fan_slot(3, 5, Some(3)), 1.0);
        assert_eq!(fan_slot(0, 1, Some(0)), 0.0);
    }

    #[test]
    fn deal_moves_come_from_the_enabled_pool() {
        let only_two = [false, true, true, false, false];
        assert_eq!(pick_move(only_two, Move::Cascade), Move::Shuffle);
        assert_eq!(pick_move(only_two, Move::Shuffle), Move::Cascade);
        assert_eq!(pick_move(only_two, Move::Spiral), Move::Cascade);
        assert_eq!(pick_move([false; 5], Move::Spiral), Move::Corkscrew);
    }
}
