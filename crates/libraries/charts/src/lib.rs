//! The part of Recharts 3.11 that the app's charts use, written by hand. It gives the same
//! elements, and no chart library for Rust draws those.
//!
//! - **[`ticks`]**, **[`shapes`]**, **[`layout`]**, **[`motion`]**, **[`pointing`]**, **[`tips`]** and
//!   **[`number`]** are plain functions.
//! - **[`stage`]** draws what all charts have in common.
//!
//! Whoever draws a chart hands in its data, colors, texts and tooltip.

pub mod layout;
pub mod motion;
pub mod number;
pub mod pointing;
pub mod shapes;
pub mod stage;
pub mod ticks;
pub mod tips;
