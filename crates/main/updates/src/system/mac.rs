pub use super::unix::{can_write, free_space, is_program, is_read_only, signer_of, user};

/// Whether Rosetta runs this program.
pub fn is_translated() -> bool {
    let mut is_translated: libc::c_int = 0;
    let mut size = size_of::<libc::c_int>();
    // SAFETY: the name ends in a zero, and the answer is a number of the size that is named. All live through the call.
    let asked = unsafe {
        libc::sysctlbyname(
            c"sysctl.proc_translated".as_ptr(),
            (&raw mut is_translated).cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    asked == 0 && is_translated == 1
}

/// This system has another C library.
pub const fn glibc() -> Option<String> {
    None
}
