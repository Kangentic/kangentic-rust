//! `mcp-connection-watch.ts`: checks, as an agent starts, that agents of its place reach the app's MCP server.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{McpConnectionCheck, StoredCliTarget};
use kangentic_workflows::agent::agent_app::Background;

use crate::app::{Failure, HANDLER_STEP, Reports, Sessions};

/// What the watch asks of the MCP server.
pub trait McpConnections {
    /// `isEnabled`: the server runs.
    fn is_enabled(&self) -> bool;

    /// `check`: whether an agent of the project reaches it, from this computer and these distros.
    fn check(
        &self,
        project_id: &str,
        distros: &[String],
    ) -> LocalBoxFuture<'static, Result<McpConnectionCheck, Failure>>;

    /// `notify`: shows the user why it cannot be reached.
    fn notify(&self, error: &str);

    /// `isDefectOrEnvironmentFailure`
    fn is_defect_or_environment_failure(&self, error: &Failure) -> bool;
}

/// `McpConnectionWatchDeps`
#[derive(Clone)]
pub struct McpConnectionWatchParts {
    pub sessions: Rc<dyn Sessions>,
    pub connections: Rc<dyn McpConnections>,
    pub background: Rc<dyn Background>,
    pub reports: Rc<dyn Reports>,
}

/// `McpConnectionWatch`. Whoever has the sessions calls [`first_output`](Self::first_output) for each.
pub struct McpConnectionWatch {
    parts: McpConnectionWatchParts,
    /// The places that reached the server.
    answered: RefCell<HashSet<String>>,
    checking: RefCell<HashSet<String>>,
    is_notified: Cell<bool>,
}

impl McpConnectionWatch {
    #[must_use]
    pub fn new(parts: McpConnectionWatchParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            answered: RefCell::default(),
            checking: RefCell::default(),
            is_notified: Cell::new(false),
        })
    }

    /// The listener of `first-output`: checks each place until it answered once, and says so once when it does not.
    pub fn first_output(self: &Rc<Self>, session_id: &str) {
        let sessions = &self.parts.sessions;
        if self.is_notified.get() || !self.parts.connections.is_enabled() {
            return;
        }
        // A plain shell has no agent.
        if sessions
            .agent_name(session_id)
            .is_none_or(|name| name.is_empty())
        {
            return;
        }
        let Some(session) = sessions.get(session_id) else {
            return;
        };
        let distro = match sessions.cli_target(session_id) {
            // The agent of a host reaches the server through the app itself.
            Some(StoredCliTarget::StoredSshCliTarget(_)) => return,
            Some(StoredCliTarget::StoredWslCliTarget(target)) => {
                Some(target.distro).filter(|distro| !distro.is_empty())
            }
            None => None,
        };
        let place = distro.as_ref().map_or_else(
            || "local".to_owned(),
            |distro| format!("wsl:{}", distro.to_lowercase()),
        );
        if self.answered.borrow().contains(&place)
            || !self.checking.borrow_mut().insert(place.clone())
        {
            return;
        }
        let distros: Vec<String> = distro.into_iter().collect();
        let check = self.parts.connections.check(&session.project_id, &distros);
        let watch = self.clone();
        self.parts.background.spawn(Box::pin(async move {
            let result = check.await;
            watch.checked(&place, result);
            watch.checking.borrow_mut().remove(&place);
        }));
    }

    fn checked(&self, place: &str, result: Result<McpConnectionCheck, Failure>) {
        match result {
            Ok(McpConnectionCheck::Connected { .. }) => {
                self.answered.borrow_mut().insert(place.to_owned());
            }
            Ok(McpConnectionCheck::NotConnected { error, .. }) => {
                if !self.is_notified.replace(true) {
                    self.parts.connections.notify(&error);
                }
            }
            Err(error) => {
                if self
                    .parts
                    .connections
                    .is_defect_or_environment_failure(&error)
                {
                    let tags = [("area", "mcp_watch"), ("step", "session_start_check")];
                    self.parts.reports.report(HANDLER_STEP, &*error, &tags, &[]);
                }
                tracing::warn!("[MCP] Connection check at session start failed to run: {error}");
            }
        }
    }
}

impl fmt::Debug for McpConnectionWatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpConnectionWatch")
            .finish_non_exhaustive()
    }
}
