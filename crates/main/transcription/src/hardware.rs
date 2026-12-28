//! What the computer can run.

mod detect;
mod system;
mod tier;

pub use detect::{
    Computer, HardwareDetector, Processors, clean_gl_renderer, processor_name, windows_card_name,
};
pub use system::{RunProgram, SystemComputer};
pub use tier::select_tier;
