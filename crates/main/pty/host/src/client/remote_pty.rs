//! `RemotePty`: the terminal of a session, which runs in the host.

use std::cell::Cell;
use std::sync::Arc;

use kangentic_agent_common::clock::Clock;
use kangentic_pty_lifecycle::pty_handle::{PtyExitedError, PtyHandle, PtyId, PtyKillError};

use super::transport::HostTransport;
use crate::protocol::HostCommand;

pub struct RemotePty {
    pty_id: u64,
    /// `None` for a terminal on an SSH host, whose process id means nothing here.
    pid: Option<u32>,
    size: Cell<(u32, u32)>,
    session_id: String,
    host_id: Option<String>,
    has_exited: Cell<bool>,
    /// Somebody has waited for its end at some time.
    pub(super) was_awaited: Cell<bool>,
    first_kill_sent_at_ms: Cell<Option<i64>>,
    clock: Arc<dyn Clock>,
    transport: Arc<dyn HostTransport>,
}

/// What a terminal is made with.
pub(super) struct NewPty {
    pub pty_id: u64,
    pub session_id: String,
    pub host_id: Option<String>,
    pub columns: u32,
    pub rows: u32,
}

impl RemotePty {
    /// `pid` is what the host answered, and counts only for a terminal on this computer.
    pub(super) fn new(
        new: NewPty,
        pid: Option<u32>,
        transport: Arc<dyn HostTransport>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            pty_id: new.pty_id,
            pid: if new.host_id.is_none() { pid } else { None },
            size: Cell::new((new.columns, new.rows)),
            session_id: new.session_id,
            host_id: new.host_id,
            has_exited: Cell::new(false),
            was_awaited: Cell::new(false),
            first_kill_sent_at_ms: Cell::new(None),
            clock,
            transport,
        }
    }

    #[must_use]
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// The SSH host it runs on.
    #[must_use]
    pub fn host_id(&self) -> Option<&str> {
        self.host_id.as_deref()
    }

    #[must_use]
    pub const fn has_exited(&self) -> bool {
        self.has_exited.get()
    }

    /// When the host was first asked to end it, or `None` when it never was. The first, since the host ignores every
    /// kill after it.
    #[must_use]
    pub const fn kill_sent_at_ms(&self) -> Option<i64> {
        self.first_kill_sent_at_ms.get()
    }

    pub(super) fn mark_exited(&self) {
        self.has_exited.set(true);
    }
}

impl PtyHandle for RemotePty {
    fn pty_id(&self) -> PtyId {
        PtyId(self.pty_id)
    }

    fn pid(&self) -> Option<u32> {
        self.pid
    }

    fn columns(&self) -> u32 {
        self.size.get().0
    }

    fn rows(&self) -> u32 {
        self.size.get().1
    }

    fn write(&self, data: &str) {
        if !self.has_exited() {
            self.transport.post(HostCommand::Write {
                pty_id: self.pty_id,
                data: data.to_owned(),
                quoted_session_ids: Vec::new(),
            });
        }
    }

    fn resize(&self, columns: u32, rows: u32) -> Result<(), PtyExitedError> {
        if self.has_exited() {
            return Err(PtyExitedError);
        }
        self.size.set((columns, rows));
        self.transport.post(HostCommand::ResizePty {
            pty_id: self.pty_id,
            cols: columns,
            rows,
        });
        Ok(())
    }

    fn kill(&self) -> Result<(), PtyKillError> {
        if self.has_exited() {
            return Err(PtyKillError {
                code: Some("ESRCH".to_owned()),
                message: "kill ESRCH".to_owned(),
            });
        }
        if self.first_kill_sent_at_ms.get().is_none() {
            self.first_kill_sent_at_ms.set(Some(self.clock.now_ms()));
        }
        self.transport.post(HostCommand::Kill {
            pty_id: self.pty_id,
        });
        Ok(())
    }

    fn seal_user_input(&self) {
        if !self.has_exited() {
            self.transport.post(HostCommand::SealUserInput {
                pty_id: self.pty_id,
            });
        }
    }
}
