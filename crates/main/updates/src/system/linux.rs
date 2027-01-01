pub use super::unix::{can_write, free_space, is_program, is_read_only, signer_of, user};

pub const fn is_translated() -> bool {
    false
}

/// The version of the C library that runs, such as `2.35`.
#[cfg(target_env = "gnu")]
pub fn glibc() -> Option<String> {
    // SAFETY: it answers a text of the library itself, which ends in a zero and is never freed.
    let version = unsafe { std::ffi::CStr::from_ptr(libc::gnu_get_libc_version()) };
    version.to_str().ok().map(str::to_owned)
}

/// A Linux with another C library.
#[cfg(not(target_env = "gnu"))]
pub const fn glibc() -> Option<String> {
    None
}
