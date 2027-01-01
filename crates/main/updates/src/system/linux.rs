pub use super::unix::{can_write, is_program, is_read_only, signer_of, user};

pub const fn is_translated() -> bool {
    false
}
