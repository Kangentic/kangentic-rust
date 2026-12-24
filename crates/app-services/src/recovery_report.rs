//! `recovery-report.ts`: a pass over a project, as it opens, that failed.

use std::error::Error;

use crate::app::Reports;

/// The source of `recoveryReporter`.
pub const PROJECT_RECOVERY: &str = "project_recovery";

/// `RecoveryPass`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryPass {
    ResourceCleanup,
    SessionRecovery,
    SessionReconcile,
    HostConnected,
    ColdOpen,
    DeferredBoardConfig,
    PtyHostLoss,
    ActivateProject,
    RemoteProjects,
    IssueTitles,
    AttachmentHeal,
}

impl RecoveryPass {
    /// The word the report carries.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ResourceCleanup => "resource_cleanup",
            Self::SessionRecovery => "session_recovery",
            Self::SessionReconcile => "session_reconcile",
            Self::HostConnected => "host_connected",
            Self::ColdOpen => "cold_open",
            Self::DeferredBoardConfig => "deferred_board_config",
            Self::PtyHostLoss => "pty_host_loss",
            Self::ActivateProject => "activate_project",
            Self::RemoteProjects => "remote_projects",
            Self::IssueTitles => "issue_titles",
            Self::AttachmentHeal => "attachment_heal",
        }
    }
}

/// `reportRecoveryPassFailure`
pub fn report_recovery_pass_failure(
    reports: &dyn Reports,
    pass: RecoveryPass,
    error: &(dyn Error + 'static),
) {
    reports.report(PROJECT_RECOVERY, error, &[("pass", pass.as_str())], &[]);
}
