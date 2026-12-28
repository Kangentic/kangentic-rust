//! One timer on the main thread, which gives Chromium its turns.
//!
//! A turn is never work the desk gave the main thread. The app's window library holds a lock while it runs such work,
//! and a turn of Chromium can run a loop of the system, whose events come back to that library. Only the last turns, when
//! the app ends, do not come from here.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::time::Duration;

use objc2_core_foundation::{
    CFAbsoluteTimeGetCurrent, CFRetained, CFRunLoop, CFRunLoopTimer, kCFRunLoopCommonModes,
};

/// A timer that fires once is over after it. This one is set anew, and fires by itself after some 30 years.
const NEVER: f64 = 1e9;

struct Timer(CFRetained<CFRunLoopTimer>);

// SAFETY: it is only ever told its next time, which Core Foundation allows from every thread, and it is never freed.
unsafe impl Send for Timer {}
// SAFETY: as above.
unsafe impl Sync for Timer {}

static TIMER: OnceLock<Option<Timer>> = OnceLock::new();

extern "C-unwind" fn fired(_: *mut CFRunLoopTimer, _: *mut c_void) {
    super::engine::turn();
}

fn make() -> Option<Timer> {
    // SAFETY: `fired` lives as long as the program and is given nothing.
    let timer = unsafe {
        CFRunLoopTimer::new(
            None,
            CFAbsoluteTimeGetCurrent() + NEVER,
            NEVER,
            0,
            0,
            Some(fired),
            std::ptr::null_mut(),
        )
    }?;
    // SAFETY: a constant of the system. The common modes also run while a menu is open or a window is resized.
    let modes = unsafe { kCFRunLoopCommonModes };
    CFRunLoop::main()?.add_timer(Some(&timer), modes);
    Some(Timer(timer))
}

/// Give Chromium a turn on the main thread after this long. Any thread may ask.
pub(super) fn set(delay: Duration) {
    if let Some(timer) = TIMER.get_or_init(make) {
        timer
            .0
            .set_next_fire_date(CFAbsoluteTimeGetCurrent() + delay.as_secs_f64());
        // One that sleeps would only look at its old time.
        if let Some(main) = CFRunLoop::main() {
            main.wake_up();
        }
    }
}

/// Whether anything was ever timed. Nothing of Chromium runs before that.
pub(super) fn is_there() -> bool {
    TIMER.get().is_some()
}
