pub use super::unix::{can_write, is_program, is_read_only, signer_of, user};

/// An update always asks for a password here, so none begins by itself, and nobody asks for this.
pub const fn idle_seconds() -> f64 {
    0.0
}

pub const fn is_translated() -> bool {
    false
}
