pub use super::unix::{can_write, free_space, is_program, is_read_only, signer_of, user};

pub const fn is_translated() -> bool {
    false
}
