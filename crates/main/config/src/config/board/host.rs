//! The team's file of a project on another computer, as the board's manager needs it
//! (`src/main/remote/remote-board-config.ts` and `host-paths.ts`, which another crate ports).
//!
//! That file is read and written on the host. This computer has only an empty folder that stands in for the
//! project, and the user's own `kangentic.local.json` in it.

use std::path::Path;
use std::time::Duration;

use kangentic_i18n::{Text, text};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;

use crate::outside::Later;

/// How often an open project's file is read again, for changes others make there.
pub const HOST_TEAM_POLL: Duration = Duration::from_secs(2);

/// The same for a file that is too large, of which each read fetches all that is allowed.
pub const HOST_TEAM_TOO_LARGE_POLL: Duration = Duration::from_secs(30);

/// The longest wait before a change is sent again whose write keeps failing.
pub const HOST_TEAM_RESEND_MAX: Duration = Duration::from_mins(1);

/// Which file, and on which host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostTeamFile {
    pub host_id: String,
    /// Its whole path there, with `/`.
    pub file: String,
}

/// What a read found (`HostTeamSnapshot`).
#[derive(Debug, Clone, PartialEq)]
pub enum HostTeamRead {
    /// The host itself says that there is none.
    Missing,
    Present(String),
    /// 1 MB or more, so the text may have been cut.
    TooLarge,
    /// The host could not be asked, which says nothing of the file. The error is for a report.
    Unreachable(Option<CaughtError>),
}

/// How a write went (`HostTeamWriteResult`).
#[derive(Debug, Clone, PartialEq)]
pub enum HostTeamWrite {
    Written,
    /// The file held another text than was expected, and is as it was.
    Conflict,
    Failed(Option<CaughtError>),
}

/// The team's files on the hosts. A call answers at once, and the work is in the future.
pub trait HostTeamFiles: Send + Sync {
    /// Where a project's file is, or None for a project on this computer.
    ///
    /// # Errors
    /// When the projects cannot be read, which says nothing of where this one is.
    fn place_of(&self, project: &Path) -> Result<Option<HostTeamFile>, Box<CaughtError>>;

    fn read(&self, place: &HostTeamFile) -> Later<HostTeamRead>;

    /// `expected` is the text that has to be there now. None is no file.
    fn write(
        &self,
        place: &HostTeamFile,
        content: String,
        expected: Option<String>,
    ) -> Later<HostTeamWrite>;
}

/// Why the file on the host cannot be used at the moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostTeamProblem {
    Unreachable,
    TooLarge,
    /// It was not read yet.
    Pending,
    WriteFailed,
}

impl HostTeamProblem {
    #[must_use]
    pub fn reason(self) -> Text {
        match self {
            Self::Unreachable => text!("The host is not connected."),
            Self::TooLarge => {
                text!("kangentic.json is 1 MB or larger, more than Kangentic reads from a host.")
            }
            Self::Pending => text!("kangentic.json has not been read from the host yet."),
            Self::WriteFailed => {
                text!("Writing kangentic.json to the host failed. The log has the details.")
            }
        }
    }
}

/// The reason for [`team_not_applied_warning`] when there is an error (`LOG_HAS_DETAILS_REASON`).
#[must_use]
pub fn log_has_details_reason() -> Text {
    text!("The log has the details.")
}

/// What the board says when its file could not be applied. The reason is in the reader's language already.
#[must_use]
pub fn team_not_applied_warning(reason: &str) -> Text {
    text!(
        "kangentic.json could not be applied, so the board loaded from the local database. {reason}",
        reason = reason
    )
}
