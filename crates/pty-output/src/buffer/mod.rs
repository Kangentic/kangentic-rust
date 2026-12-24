//! A terminal's output between the program that writes it and the windows that show it.

pub mod backpressure;
pub mod grid;
pub mod headless_frame;
pub mod mode_reset;
pub mod output_peek;
mod serialize;
pub mod spawn_handoff;
