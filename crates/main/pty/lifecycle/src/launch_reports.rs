//! What a start that failed asks of the launch reports, which the session manager's crate keeps.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_remote_link::error::RemoteError;
use kangentic_shared_types::{LaunchStartPath, StoredCliTarget};

use crate::Platform;
use crate::session_row::SessionRow;

/// `LaunchPlace`: where an agent was to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchPlace {
    Local,
    Wsl,
    Ssh,
}

impl LaunchPlace {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Wsl => "wsl",
            Self::Ssh => "ssh",
        }
    }
}

/// `src/main/pty/agent-launch-report.ts`, as far as a start uses it.
pub trait LaunchReports {
    /// `preflightTagsOf(input)`
    fn preflight_tags(
        &self,
        agent: Option<&str>,
        agent_cli_version: Option<&str>,
        start_path: LaunchStartPath,
        place: LaunchPlace,
    ) -> Tags;

    /// `placeTagOf({ hostId: null, cliTarget, shell })`
    fn place_of(&self, cli_target: Option<&StoredCliTarget>, shell: &str) -> LaunchPlace;

    /// `isRemoteLinkRefusal(error)`: the link was not up, which is no defect.
    fn is_remote_link_refusal(&self, error: &RemoteError) -> bool;

    /// `shellLabelOf(shell)`
    fn shell_label(&self, shell: &str) -> String;

    /// `hostRequestWaitTags(error)`
    fn host_request_wait_tags(&self, error: &RemoteError) -> Tags;

    /// `claimLaunchReport({ stage: 'pty_spawn', cause, tags })`: the tags to report with, or `None` when this
    /// cause was reported in this run.
    fn claim_spawn_report(&self, cause: &str, tags: Tags) -> Option<Tags>;

    /// `sendAtOutcome(settled, send)`: calls `send` at once when there is nothing to wait for.
    fn send_at_outcome(
        &self,
        settled: Option<LocalBoxFuture<'static, Tags>>,
        send: Box<dyn FnOnce(Tags)>,
    );

    /// `noteSessionIdCaptureWindowOpened(session)`
    fn note_session_id_capture_window_opened(&self, row: &Rc<dyn SessionRow>);
}

/// Where a start that failed is counted and reported.
#[derive(Clone)]
pub struct FailureReports {
    pub launches: Rc<dyn LaunchReports>,
    pub usage: Arc<dyn UsageEvents>,
    pub errors: Arc<dyn ErrorReports>,
    pub platform: Platform,
    /// `process.arch`, such as `x64`.
    pub arch: &'static str,
}
