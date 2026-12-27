//! What macOS and Linux share.

use kangentic_run_guard::{Fence, ProcessSignal};

use crate::process_tag::readers::Signals;
use crate::process_tag::scan::KillStrength;

/// Signals to processes of this computer.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemSignals;

impl Signals for SystemSignals {
    fn send(&self, pid: u32, strength: KillStrength, is_it: &dyn Fn() -> bool) -> bool {
        let signal = match strength {
            KillStrength::Graceful => ProcessSignal::Terminate,
            KillStrength::Force => ProcessSignal::Kill,
        };
        Fence::here().signal(pid, signal, is_it).is_ok()
    }
}

/// The user this program runs as.
pub(super) fn own_user() -> u32 {
    // SAFETY: `getuid` takes nothing and cannot fail.
    unsafe { libc::getuid() }
}
