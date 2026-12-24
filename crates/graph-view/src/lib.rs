//! A 3D point cloud with lines between its points: the camera, the controls that turn it, the picking and the
//! drawing.
//!
//! It holds what the knowledge graph needs of three.js 0.188.0 and camera-controls 3.1.2, and nothing more. Both
//! work in 64-bit numbers and hand 32-bit ones to the graphics card, and so does this.

pub mod camera;
pub mod color;
pub mod controls;
pub mod draw;
pub mod math;
pub mod pick;
#[cfg(feature = "page")]
pub mod web;
