//! What the search for programs a dead shell left behind asks of Windows. The search itself is
//! `dead-root-orphans.ts`, which is not part of this crate.

use super::{
    LAST_SYSTEM_PID, OpenProcess, OwnUser, PROCESS_QUERY_LIMITED_INFORMATION, Terminator,
    WindowsApi, WindowsProcessRow, epoch_ms, terminate,
};
use crate::process_tag::scan::{ProcessIdentity, ReaderError};

/// When a process was made, to tell it from a later one with its pid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessStart {
    pub start_key: String,
    pub started_at_ms: i64,
}

/// Looks at single processes, and ends the ones it is told to.
#[derive(Debug)]
pub struct WindowsOrphans<Api, End> {
    api: Api,
    terminator: End,
    own: OwnUser,
}

impl<Api: WindowsApi, End: Terminator> WindowsOrphans<Api, End> {
    /// # Errors
    /// This program's own user or session could not be read, so no process could be told apart from
    /// another user's.
    pub fn new(api: Api, terminator: End) -> Result<Self, ReaderError> {
        let own = OwnUser::read(api)?;
        Ok(Self {
            api,
            terminator,
            own,
        })
    }

    pub fn list_processes(&self) -> Vec<WindowsProcessRow> {
        self.api.list_processes()
    }

    /// When a process of the user, in the user's session, was made.
    pub fn identity_of(&self, pid: u32) -> Option<ProcessStart> {
        if pid <= LAST_SYSTEM_PID || self.api.session_of(pid) != Some(self.own.session) {
            return None;
        }
        let process = OpenProcess::open(self.api, PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
        let creation = process.creation_time();
        let is_own = self.own.owns(&process);
        let creation = creation.filter(|_| is_own)?;
        Some(ProcessStart {
            start_key: creation.to_string(),
            started_at_ms: epoch_ms(creation),
        })
    }

    /// Ends `target` if it is still the same process. Says whether it did.
    pub fn terminate(&self, target: &ProcessIdentity) -> bool {
        terminate(self.api, &self.terminator, target.pid, &target.start_key)
    }

    /// Holds on to a shell this program started, no earlier than `not_before_ms`. Windows does not hand
    /// its pid on while it is held, and still says when it ended.
    pub fn pin_root(&self, pid: u32, not_before_ms: i64) -> Option<RootPin<Api>> {
        if pid <= LAST_SYSTEM_PID {
            return None;
        }
        let process = OpenProcess::open(self.api, PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
        let started_at_ms = epoch_ms(process.creation_time()?);
        let is_child = process.parent_pid()? == u64::from(self.api.own_pid());
        (is_child && started_at_ms >= not_before_ms).then_some(RootPin {
            process,
            started_at_ms,
        })
    }
}

/// A shell that is held on to until this is dropped.
#[derive(Debug)]
pub struct RootPin<Api: WindowsApi> {
    process: OpenProcess<Api>,
    pub started_at_ms: i64,
}

impl<Api: WindowsApi> RootPin<Api> {
    /// When it ended, in milliseconds since 1970, or `None` while it runs.
    pub fn exited_at_ms(&self) -> Option<i64> {
        self.process.exit_time().map(epoch_ms)
    }
}
