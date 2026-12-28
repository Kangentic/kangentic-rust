//! Stand-ins several tests share.

use std::sync::Arc;

use kangentic_agent_common::process::{Child, ChildHandle, ExitStatus, Signal};
use tokio::sync::mpsc;

struct SilentChild;

impl ChildHandle for SilentChild {
    fn pid(&self) -> Option<u32> {
        None
    }

    fn exit_status(&self) -> ExitStatus {
        ExitStatus::default()
    }

    fn write_stdin(&self, _: &[u8]) {}

    fn end_stdin(&self) {}

    fn kill(&self, _: Signal) -> bool {
        false
    }
}

/// A program that never says anything, and that nobody started.
pub(crate) fn silent_child() -> Child {
    Child {
        handle: Arc::new(SilentChild),
        events: mpsc::unbounded_channel().1,
    }
}
