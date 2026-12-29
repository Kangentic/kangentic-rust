//! Which points a ray passes near.
//!
//! Follows `Points.raycast` and `Raycaster.js` of three.js.
//! Copyright (c) 2010-2026 three.js authors. MIT License.

use crate::math::{Ray, Sphere, vectors};

/// The points nearer to `ray` than `threshold`, the first along it first. `positions` are x, y and z one after the
/// other, and `around` is their [`Sphere::around`].
#[must_use]
pub fn points_near(ray: &Ray, positions: &[f32], around: &Sphere, threshold: f64) -> Vec<usize> {
    let reach = around.radius + threshold;
    // Asked this way around, a radius that is no number finds nothing, as in three.js.
    let is_near = ray.distance_squared(around.center) <= reach * reach;
    if !is_near {
        return Vec::new();
    }
    let mut hits: Vec<(f64, usize)> = vectors(positions)
        .enumerate()
        .filter(|(_, point)| ray.distance_squared(*point) < threshold * threshold)
        .map(|(index, point)| (ray.origin.distance(ray.closest_to(point)), index))
        .collect();
    hits.sort_by(|first, second| first.0.total_cmp(&second.0));
    hits.into_iter().map(|(_, index)| index).collect()
}
