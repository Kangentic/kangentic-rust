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

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt as _;
    use std::process::Command;

    use super::*;

    #[test]
    #[ignore = "needs the VM"]
    fn a_process_is_signalled_only_while_it_is_the_one_that_is_meant() {
        for (strength, signal) in [
            (KillStrength::Graceful, libc::SIGTERM),
            (KillStrength::Force, libc::SIGKILL),
        ] {
            let mut child = Command::new("sleep").arg("30").spawn().unwrap();
            let was_sent = SystemSignals.send(child.id(), strength, &|| false);
            assert!(!was_sent);
            assert!(child.try_wait().unwrap().is_none());
            assert!(SystemSignals.send(child.id(), strength, &|| true));
            assert_eq!(child.wait().unwrap().signal(), Some(signal));
        }
    }
}
