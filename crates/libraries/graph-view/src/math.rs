//! Vectors, rotations and matrices.
//!
//! Follows `Vector3.js`, `Quaternion.js`, `Matrix4.js`, `Spherical.js` and `Ray.js` of three.js, in the same order
//! of operations, so that both round alike.
//! Copyright (c) 2010-2026 three.js authors. MIT License.

use std::f64::consts::PI;
use std::ops::{Add, Mul, Neg, Sub};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vector3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vector3 {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    pub const UP: Self = Self::new(0.0, 1.0, 0.0);

    #[must_use]
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    #[must_use]
    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    #[must_use]
    pub fn cross(self, other: Self) -> Self {
        Self::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    #[must_use]
    pub fn length_squared(self) -> f64 {
        self.dot(self)
    }

    #[must_use]
    pub fn length(self) -> f64 {
        self.length_squared().sqrt()
    }

    #[must_use]
    pub fn distance_squared(self, other: Self) -> f64 {
        (self - other).length_squared()
    }

    #[must_use]
    pub fn distance(self, other: Self) -> f64 {
        self.distance_squared(other).sqrt()
    }

    /// The same direction with length 1. A vector of length 0 stays as it is.
    #[must_use]
    pub fn normalized(self) -> Self {
        let length = self.length();
        self * (1.0 / if length == 0.0 { 1.0 } else { length })
    }

    #[must_use]
    pub fn lerp(self, other: Self, share: f64) -> Self {
        Self::new(
            self.x + (other.x - self.x) * share,
            self.y + (other.y - self.y) * share,
            self.z + (other.z - self.z) * share,
        )
    }

    /// With the matrix's perspective divide.
    #[must_use]
    pub fn transformed(self, matrix: &Matrix4) -> Self {
        let e = &matrix.0;
        let Self { x, y, z } = self;
        let w = 1.0 / (e[3] * x + e[7] * y + e[11] * z + e[15]);
        Self::new(
            (e[0] * x + e[4] * y + e[8] * z + e[12]) * w,
            (e[1] * x + e[5] * y + e[9] * z + e[13]) * w,
            (e[2] * x + e[6] * y + e[10] * z + e[14]) * w,
        )
    }

    #[must_use]
    pub fn rotated(self, by: Quaternion) -> Self {
        let Self { x, y, z } = self;
        let tx = 2.0 * (by.y * z - by.z * y);
        let ty = 2.0 * (by.z * x - by.x * z);
        let tz = 2.0 * (by.x * y - by.y * x);
        Self::new(
            x + by.w * tx + by.y * tz - by.z * ty,
            y + by.w * ty + by.z * tx - by.x * tz,
            z + by.w * tz + by.x * ty - by.y * tx,
        )
    }
}

impl Add for Vector3 {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for Vector3 {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl Mul<f64> for Vector3 {
    type Output = Self;
    fn mul(self, by: f64) -> Self {
        Self::new(self.x * by, self.y * by, self.z * by)
    }
}

impl Neg for Vector3 {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quaternion {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub w: f64,
}

impl Quaternion {
    pub const IDENTITY: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };

    /// The rotation of a matrix that does not scale.
    #[must_use]
    pub fn from_rotation(matrix: &Matrix4) -> Self {
        let e = &matrix.0;
        let (m11, m12, m13) = (e[0], e[4], e[8]);
        let (m21, m22, m23) = (e[1], e[5], e[9]);
        let (m31, m32, m33) = (e[2], e[6], e[10]);
        let trace = m11 + m22 + m33;
        if trace > 0.0 {
            let s = 0.5 / (trace + 1.0).sqrt();
            Self {
                w: 0.25 / s,
                x: (m32 - m23) * s,
                y: (m13 - m31) * s,
                z: (m21 - m12) * s,
            }
        } else if m11 > m22 && m11 > m33 {
            let s = 2.0 * (1.0 + m11 - m22 - m33).sqrt();
            Self {
                w: (m32 - m23) / s,
                x: 0.25 * s,
                y: (m12 + m21) / s,
                z: (m13 + m31) / s,
            }
        } else if m22 > m33 {
            let s = 2.0 * (1.0 + m22 - m11 - m33).sqrt();
            Self {
                w: (m13 - m31) / s,
                x: (m12 + m21) / s,
                y: 0.25 * s,
                z: (m23 + m32) / s,
            }
        } else {
            let s = 2.0 * (1.0 + m33 - m11 - m22).sqrt();
            Self {
                w: (m21 - m12) / s,
                x: (m13 + m31) / s,
                y: (m23 + m32) / s,
                z: 0.25 * s,
            }
        }
    }
}

/// Sixteen numbers, column by column, as WebGL takes them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Matrix4(pub [f64; 16]);

impl Matrix4 {
    pub const IDENTITY: Self = Self([
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]);

    /// The rotation of something at `eye` that looks at `target`.
    #[must_use]
    pub fn looking_at(eye: Vector3, target: Vector3, up: Vector3) -> Self {
        let mut z = eye - target;
        if z.length_squared() == 0.0 {
            z.z = 1.0;
        }
        z = z.normalized();
        let mut x = up.cross(z);
        if x.length_squared() == 0.0 {
            // `up` and the view are parallel.
            if up.z.abs() == 1.0 {
                z.x += 0.0001;
            } else {
                z.z += 0.0001;
            }
            z = z.normalized();
            x = up.cross(z);
        }
        x = x.normalized();
        let y = z.cross(x);
        Self([
            x.x, x.y, x.z, 0.0, y.x, y.y, y.z, 0.0, z.x, z.y, z.z, 0.0, 0.0, 0.0, 0.0, 1.0,
        ])
    }

    /// Something at `position`, turned by `rotation`.
    #[must_use]
    pub fn placed(position: Vector3, rotation: Quaternion) -> Self {
        let Quaternion { x, y, z, w } = rotation;
        let (x2, y2, z2) = (x + x, y + y, z + z);
        let (xx, xy, xz) = (x * x2, x * y2, x * z2);
        let (yy, yz, zz) = (y * y2, y * z2, z * z2);
        let (wx, wy, wz) = (w * x2, w * y2, w * z2);
        Self([
            1.0 - (yy + zz),
            xy + wz,
            xz - wy,
            0.0,
            xy - wz,
            1.0 - (xx + zz),
            yz + wx,
            0.0,
            xz + wy,
            yz - wx,
            1.0 - (xx + yy),
            0.0,
            position.x,
            position.y,
            position.z,
            1.0,
        ])
    }

    /// The projection of a view whose near plane has these edges.
    #[must_use]
    pub fn perspective(left: f64, right: f64, top: f64, bottom: f64, near: f64, far: f64) -> Self {
        Self([
            2.0 * near / (right - left),
            0.0,
            0.0,
            0.0,
            0.0,
            2.0 * near / (top - bottom),
            0.0,
            0.0,
            (right + left) / (right - left),
            (top + bottom) / (top - bottom),
            -(far + near) / (far - near),
            -1.0,
            0.0,
            0.0,
            (-2.0 * far * near) / (far - near),
            0.0,
        ])
    }

    #[must_use]
    pub fn times(&self, other: &Self) -> Self {
        let (a, b) = (&self.0, &other.0);
        Self(std::array::from_fn(|at| {
            let (column, row) = (at / 4 * 4, at % 4);
            a[row] * b[column]
                + a[row + 4] * b[column + 1]
                + a[row + 8] * b[column + 2]
                + a[row + 12] * b[column + 3]
        }))
    }

    /// All zeros when there is none.
    #[must_use]
    pub fn inverted(&self) -> Self {
        let [
            n11,
            n21,
            n31,
            n41,
            n12,
            n22,
            n32,
            n42,
            n13,
            n23,
            n33,
            n43,
            n14,
            n24,
            n34,
            n44,
        ] = self.0;
        let t1 = n11 * n22 - n21 * n12;
        let t2 = n11 * n32 - n31 * n12;
        let t3 = n11 * n42 - n41 * n12;
        let t4 = n21 * n32 - n31 * n22;
        let t5 = n21 * n42 - n41 * n22;
        let t6 = n31 * n42 - n41 * n32;
        let t7 = n13 * n24 - n23 * n14;
        let t8 = n13 * n34 - n33 * n14;
        let t9 = n13 * n44 - n43 * n14;
        let t10 = n23 * n34 - n33 * n24;
        let t11 = n23 * n44 - n43 * n24;
        let t12 = n33 * n44 - n43 * n34;
        let determinant = t1 * t12 - t2 * t11 + t3 * t10 + t4 * t9 - t5 * t8 + t6 * t7;
        if determinant == 0.0 {
            return Self([0.0; 16]);
        }
        let share = 1.0 / determinant;
        Self([
            (n22 * t12 - n32 * t11 + n42 * t10) * share,
            (n31 * t11 - n21 * t12 - n41 * t10) * share,
            (n24 * t6 - n34 * t5 + n44 * t4) * share,
            (n33 * t5 - n23 * t6 - n43 * t4) * share,
            (n32 * t9 - n12 * t12 - n42 * t8) * share,
            (n11 * t12 - n31 * t9 + n41 * t8) * share,
            (n34 * t3 - n14 * t6 - n44 * t2) * share,
            (n13 * t6 - n33 * t3 + n43 * t2) * share,
            (n12 * t11 - n22 * t9 + n42 * t7) * share,
            (n21 * t9 - n11 * t11 - n41 * t7) * share,
            (n14 * t5 - n24 * t3 + n44 * t1) * share,
            (n23 * t3 - n13 * t5 - n43 * t1) * share,
            (n22 * t8 - n12 * t10 - n32 * t7) * share,
            (n11 * t10 - n21 * t8 + n31 * t7) * share,
            (n24 * t2 - n14 * t4 - n34 * t1) * share,
            (n13 * t4 - n23 * t2 + n33 * t1) * share,
        ])
    }

    /// Column 0, 1 or 2: where the thing's own x, y or z axis points.
    #[must_use]
    pub fn axis(&self, column: usize) -> Vector3 {
        let at = column * 4;
        Vector3::new(self.0[at], self.0[at + 1], self.0[at + 2])
    }

    #[must_use]
    pub const fn position(&self) -> Vector3 {
        Vector3::new(self.0[12], self.0[13], self.0[14])
    }

    #[must_use]
    pub fn to_f32(&self) -> [f32; 16] {
        self.0.map(|value| value as f32)
    }
}

/// A place around a center. `phi` is measured from straight up, `theta` around that axis.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spherical {
    pub radius: f64,
    pub phi: f64,
    pub theta: f64,
}

impl Spherical {
    #[must_use]
    pub fn from_vector(vector: Vector3) -> Self {
        let radius = vector.length();
        if radius == 0.0 {
            return Self::default();
        }
        Self {
            radius,
            theta: vector.x.atan2(vector.z),
            phi: (vector.y / radius).clamp(-1.0, 1.0).acos(),
        }
    }

    #[must_use]
    pub fn to_vector(self) -> Vector3 {
        let across = self.phi.sin() * self.radius;
        Vector3::new(
            across * self.theta.sin(),
            self.phi.cos() * self.radius,
            across * self.theta.cos(),
        )
    }

    /// Never straight up or down, where "around" means nothing.
    pub const fn make_safe(&mut self) {
        const EDGE: f64 = 0.000_001;
        self.phi = self.phi.clamp(EDGE, PI - EDGE);
    }
}

/// `direction` has length 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub origin: Vector3,
    pub direction: Vector3,
}

impl Ray {
    #[must_use]
    pub fn at(&self, distance: f64) -> Vector3 {
        self.origin + self.direction * distance
    }

    /// The place on the ray nearest to `point`.
    #[must_use]
    pub fn closest_to(&self, point: Vector3) -> Vector3 {
        let along = (point - self.origin).dot(self.direction);
        if along < 0.0 {
            self.origin
        } else {
            self.at(along)
        }
    }

    #[must_use]
    pub fn distance_squared(&self, point: Vector3) -> f64 {
        self.closest_to(point).distance_squared(point)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sphere {
    pub center: Vector3,
    pub radius: f64,
}

impl Sphere {
    /// Around the middle of the points' box, as `BufferGeometry.computeBoundingSphere` does it. `points` are x, y
    /// and z one after the other.
    #[must_use]
    pub fn around(points: &[f32]) -> Self {
        let mut low = Vector3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut high = -low;
        for point in vectors(points) {
            low = Vector3::new(low.x.min(point.x), low.y.min(point.y), low.z.min(point.z));
            high = Vector3::new(
                high.x.max(point.x),
                high.y.max(point.y),
                high.z.max(point.z),
            );
        }
        let center = if points.is_empty() {
            Vector3::ZERO
        } else {
            (low + high) * 0.5
        };
        let radius = vectors(points)
            .map(|point| center.distance_squared(point))
            .fold(0.0, f64::max)
            .sqrt();
        Self { center, radius }
    }
}

/// `numbers` are x, y and z one after the other.
pub fn vectors(numbers: &[f32]) -> impl Iterator<Item = Vector3> + '_ {
    numbers
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[x, y, z]| Vector3::new(f64::from(x), f64::from(y), f64::from(z)))
}
