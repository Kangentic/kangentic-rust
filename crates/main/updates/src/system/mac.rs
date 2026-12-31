pub use super::unix::{can_write, is_program, is_read_only, signer_of, user};

/// Of the session of the user, whichever program sent the input.
const COMBINED_SESSION: i32 = 0;
const ANY_INPUT: u32 = u32::MAX;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(source: i32, event: u32) -> f64;
}

pub fn idle_seconds() -> f64 {
    // SAFETY: it takes two numbers, which are constants of the system, and gives one.
    unsafe { CGEventSourceSecondsSinceLastEventType(COMBINED_SESSION, ANY_INPUT) }
}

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
