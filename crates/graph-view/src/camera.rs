//! The camera.
//!
//! Follows `PerspectiveCamera.js`, `Camera.js` and the parts of `Object3D.js` they use, of three.js.
//! Copyright (c) 2010-2026 three.js authors. MIT License.

use std::f64::consts::PI;

use crate::math::{Matrix4, Quaternion, Ray, Vector3};

/// The part of a larger picture that is drawn, all in the same unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewOffset {
    pub full_width: f64,
    pub full_height: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// `position` and `rotation` say where it is. The matrices follow only when they are told to, and what reads one
/// before that sees the place it had.
#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    /// The angle from the top of the view to its bottom, in degrees.
    pub fov: f64,
    /// Over 1 shows less of the world, and so larger.
    pub zoom: f64,
    pub aspect: f64,
    pub near: f64,
    pub far: f64,
    pub position: Vector3,
    pub rotation: Quaternion,
    pub matrix: Matrix4,
    /// From the world to what the camera sees.
    pub view: Matrix4,
    pub projection: Matrix4,
    pub projection_inverse: Matrix4,
    offset: Option<ViewOffset>,
}

impl Camera {
    #[must_use]
    pub fn new(fov: f64, aspect: f64, near: f64, far: f64) -> Self {
        let mut camera = Self {
            fov,
            zoom: 1.0,
            aspect,
            near,
            far,
            position: Vector3::ZERO,
            rotation: Quaternion::IDENTITY,
            matrix: Matrix4::IDENTITY,
            view: Matrix4::IDENTITY,
            projection: Matrix4::IDENTITY,
            projection_inverse: Matrix4::IDENTITY,
            offset: None,
        };
        camera.update_projection();
        camera
    }

    pub fn set_view_offset(&mut self, offset: ViewOffset) {
        self.aspect = offset.full_width / offset.full_height;
        self.offset = Some(offset);
        self.update_projection();
    }

    pub fn clear_view_offset(&mut self) {
        self.offset = None;
        self.update_projection();
    }

    #[must_use]
    pub const fn view_offset(&self) -> Option<ViewOffset> {
        self.offset
    }

    /// The angle that `zoom` leaves of `fov`, in degrees.
    #[must_use]
    pub fn effective_fov(&self) -> f64 {
        (180.0 / PI) * 2.0 * (half_tangent(self.fov) / self.zoom).atan()
    }

    /// After a change of `fov`, `zoom`, `aspect`, `near` or `far`.
    pub fn update_projection(&mut self) {
        let mut top = self.near * half_tangent(self.fov) / self.zoom;
        let mut height = 2.0 * top;
        let mut width = self.aspect * height;
        let mut left = -0.5 * width;
        if let Some(offset) = self.offset {
            left += offset.x * width / offset.full_width;
            top -= offset.y * height / offset.full_height;
            width *= offset.width / offset.full_width;
            height *= offset.height / offset.full_height;
        }
        self.projection = Matrix4::perspective(left, left + width, top, top - height, self.near, self.far);
        self.projection_inverse = self.projection.inverted();
    }

    /// `matrix` alone, and `view` still sees the place from before.
    pub fn update_matrix(&mut self) {
        self.matrix = Matrix4::placed(self.position, self.rotation);
    }

    pub fn update_matrices(&mut self) {
        self.update_matrix();
        self.view = self.matrix.inverted();
    }

    /// Turns to `target`. The matrices then hold the new place with the turn from before, as three.js leaves them.
    pub fn look_at(&mut self, target: Vector3) {
        self.update_matrices();
        self.rotation = Quaternion::from_rotation(&Matrix4::looking_at(self.position, target, Vector3::UP));
    }

    /// Where it looks, with length 1.
    #[must_use]
    pub fn direction(&mut self) -> Vector3 {
        self.update_matrices();
        -self.matrix.axis(2).normalized()
    }

    /// `point` in the picture: x and y from -1 to 1, and a z over 1 for what lies behind the far plane.
    #[must_use]
    pub fn project(&self, point: Vector3) -> Vector3 {
        point.transformed(&self.view).transformed(&self.projection)
    }

    /// The ray through a place in the picture, x and y from -1 to 1.
    #[must_use]
    pub fn ray(&self, x: f64, y: f64) -> Ray {
        let origin = self.matrix.position();
        let through = Vector3::new(x, y, 0.5)
            .transformed(&self.projection_inverse)
            .transformed(&self.matrix);
        Ray {
            origin,
            direction: (through - origin).normalized(),
        }
    }
}

/// The tangent of half of `fov`, which is in degrees.
#[must_use]
pub fn half_tangent(fov: f64) -> f64 {
    ((PI / 180.0) * 0.5 * fov).tan()
}
