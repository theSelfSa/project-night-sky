//! The few 3D types the hand and the collection need, written for the
//! picker so it takes no new crate: what skwd-wall used from `glam`, with
//! the same meaning (column vectors, `a * b` applies `b` first, rotations
//! right-handed about a unit axis).

use std::ops::{Mul, MulAssign};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    #[cfg(test)]
    pub const X: Self = Self::new(1.0, 0.0, 0.0);
    #[cfg(test)]
    pub const Y: Self = Self::new(0.0, 1.0, 0.0);

    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub fn splat(v: f32) -> Self {
        Self::new(v, v, v)
    }

    pub fn from_array(a: [f32; 3]) -> Self {
        Self::new(a[0], a[1], a[2])
    }

    pub fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }

    fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }

    pub fn normalize_or_zero(self) -> Self {
        let l = self.length();
        if l > 1e-12 && l.is_finite() { Self::new(self.x / l, self.y / l, self.z / l) } else { Self::ZERO }
    }
}

/// A 4 × 4 matrix, columns first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4 {
    /// `c[col][row]`.
    c: [[f32; 4]; 4],
}

impl Mat4 {
    pub const IDENTITY: Self = Self { c: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] };

    pub fn from_translation(t: Vec3) -> Self {
        let mut m = Self::IDENTITY;
        m.c[3] = [t.x, t.y, t.z, 1.0];
        m
    }

    pub fn from_scale(s: Vec3) -> Self {
        let mut m = Self::IDENTITY;
        m.c[0][0] = s.x;
        m.c[1][1] = s.y;
        m.c[2][2] = s.z;
        m
    }

    /// A rotation by `angle` radians about the unit `axis`.
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Self {
        let (s, c) = angle.sin_cos();
        let (x, y, z) = (axis.x, axis.y, axis.z);
        let t = 1.0 - c;
        Self {
            c: [
                [t * x * x + c, t * x * y + s * z, t * x * z - s * y, 0.0],
                [t * x * y - s * z, t * y * y + c, t * y * z + s * x, 0.0],
                [t * x * z + s * y, t * y * z - s * x, t * z * z + c, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    pub fn from_rotation_x(angle: f32) -> Self {
        Self::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), angle)
    }

    pub fn transform_point3(&self, p: Vec3) -> Vec3 {
        let m = &self.c;
        Vec3::new(
            m[0][0] * p.x + m[1][0] * p.y + m[2][0] * p.z + m[3][0],
            m[0][1] * p.x + m[1][1] * p.y + m[2][1] * p.z + m[3][1],
            m[0][2] * p.x + m[1][2] * p.y + m[2][2] * p.z + m[3][2],
        )
    }

    #[cfg(test)]
    pub fn abs_diff_eq(&self, other: Self, eps: f32) -> bool {
        self.c.iter().flatten().zip(other.c.iter().flatten()).all(|(a, b)| (a - b).abs() <= eps)
    }
}

impl Mul for Mat4 {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        let mut out = [[0.0f32; 4]; 4];
        for (col, o) in out.iter_mut().enumerate() {
            for (row, v) in o.iter_mut().enumerate() {
                *v = (0..4).map(|k| self.c[k][row] * rhs.c[col][k]).sum();
            }
        }
        Self { c: out }
    }
}

impl MulAssign for Mat4 {
    fn mul_assign(&mut self, rhs: Self) {
        *self = *self * rhs;
    }
}

/// A rotation as a unit quaternion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quat {
    x: f32,
    y: f32,
    z: f32,
    w: f32,
}

impl Quat {
    pub const IDENTITY: Self = Self { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };

    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Self {
        let (s, c) = (angle * 0.5).sin_cos();
        Self { x: axis.x * s, y: axis.y * s, z: axis.z * s, w: c }
    }

    fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z + self.w * o.w
    }

    fn scaled(self, k: f32) -> Self {
        Self { x: self.x * k, y: self.y * k, z: self.z * k, w: self.w * k }
    }

    fn plus(self, o: Self) -> Self {
        Self { x: self.x + o.x, y: self.y + o.y, z: self.z + o.z, w: self.w + o.w }
    }

    fn normalized(self) -> Self {
        let l = self.dot(self).sqrt();
        if l > 1e-12 { self.scaled(1.0 / l) } else { Self::IDENTITY }
    }

    /// The shortest way from `self` to `end`, `t` of the way.
    pub fn slerp(self, end: Self, t: f32) -> Self {
        let mut end = end;
        let mut dot = self.dot(end);
        if dot < 0.0 {
            end = end.scaled(-1.0);
            dot = -dot;
        }
        if dot > 0.9995 {
            return self.scaled(1.0 - t).plus(end.scaled(t)).normalized();
        }
        let theta = dot.clamp(-1.0, 1.0).acos();
        let (a, b) = (((1.0 - t) * theta).sin(), (t * theta).sin());
        self.scaled(a).plus(end.scaled(b)).scaled(1.0 / theta.sin()).normalized()
    }

    pub fn to_axis_angle(self) -> (Vec3, f32) {
        let q = self.normalized();
        let s = (1.0 - q.w * q.w).max(0.0).sqrt();
        let angle = 2.0 * q.w.clamp(-1.0, 1.0).acos();
        if s < 1e-6 { (Vec3::new(1.0, 0.0, 0.0), angle) } else { (Vec3::new(q.x / s, q.y / s, q.z / s), angle) }
    }
}

impl Mul for Quat {
    type Output = Self;
    fn mul(self, r: Self) -> Self {
        Self {
            w: self.w * r.w - self.x * r.x - self.y * r.y - self.z * r.z,
            x: self.w * r.x + self.x * r.w + self.y * r.z - self.z * r.y,
            y: self.w * r.y - self.x * r.z + self.y * r.w + self.z * r.x,
            z: self.w * r.z + self.x * r.y - self.y * r.x + self.z * r.w,
        }
    }
}

impl MulAssign for Quat {
    fn mul_assign(&mut self, rhs: Self) {
        *self = *self * rhs;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        (a.x - b.x).abs() < 1e-5 && (a.y - b.y).abs() < 1e-5 && (a.z - b.z).abs() < 1e-5
    }

    #[test]
    fn a_quaternion_turns_as_its_matrix() {
        let axis = Vec3::new(0.4, 1.0, 0.3).normalize_or_zero();
        let (q, m) = (Quat::from_axis_angle(axis, 1.1), Mat4::from_axis_angle(axis, 1.1));
        let (back, angle) = q.to_axis_angle();
        assert!(near(back, axis) && (angle - 1.1).abs() < 1e-5);
        let p = Vec3::new(3.0, -2.0, 5.0);
        let two = Mat4::from_axis_angle(axis, 2.2);
        assert!(near((m * m).transform_point3(p), two.transform_point3(p)));
        let (a2, ang2) = (q * q).to_axis_angle();
        assert!(near(a2, axis) && (ang2 - 2.2).abs() < 1e-4);
        let (a3, ang3) = Quat::IDENTITY.slerp(q * q, 0.5).to_axis_angle();
        assert!(near(a3, axis) && (ang3 - 1.1).abs() < 1e-4);
    }
}
