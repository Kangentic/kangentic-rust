//! What macOS and Linux share.

use crate::process_tag::readers::Signals;
use crate::process_tag::scan::KillStrength;

/// Signals to processes of this computer.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemSignals;

impl Signals for SystemSignals {
    fn send(&self, pid: u32, strength: KillStrength) -> bool {
        let signal = match strength {
            KillStrength::Graceful => libc::SIGTERM,
            KillStrength::Force => libc::SIGKILL,
        };
        // 0 and the negative numbers name whole groups of processes.
        let one_process = i32::try_from(pid).ok().filter(|pid| *pid > 0);
        // SAFETY: `kill` takes two numbers and touches no memory of this program.
        one_process.is_some_and(|pid| unsafe { libc::kill(pid, signal) } == 0)
    }
}

/// The user this program runs as.
pub(super) fn own_user() -> u32 {
    // SAFETY: `getuid` takes nothing and cannot fail.
    unsafe { libc::getuid() }
}
