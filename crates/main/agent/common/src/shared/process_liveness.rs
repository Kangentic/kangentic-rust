//! `process-liveness.ts`

use crate::process::{Processes, SignalError, SignalTarget};

/// `isProcessAlive(pid)`. One this user may not signal is there all the same.
#[must_use]
pub fn is_process_alive(processes: &dyn Processes, pid: u32) -> bool {
    pid > 0
        && matches!(
            processes.signal(SignalTarget::Process(pid), None),
            Ok(()) | Err(SignalError::NotPermitted)
        )
}

/// The cases of `tests/unit/process-liveness.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::{Child, Signal, SpawnOptions};

    struct Answers(Result<(), SignalError>);

    impl Processes for Answers {
        fn spawn(&self, _: &str, _: &[String], _: &SpawnOptions) -> Child {
            unreachable!("nothing is started here")
        }

        fn signal(&self, _: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
            assert_eq!(signal, None);
            self.0
        }
    }

    #[test]
    fn counts_a_process_it_may_not_signal_as_alive() {
        assert!(is_process_alive(&Answers(Ok(())), 4242));
        assert!(is_process_alive(
            &Answers(Err(SignalError::NotPermitted)),
            4242
        ));
        assert!(!is_process_alive(
            &Answers(Err(SignalError::NoSuchProcess)),
            4242
        ));
        assert!(!is_process_alive(&Answers(Ok(())), 0));
    }
}
