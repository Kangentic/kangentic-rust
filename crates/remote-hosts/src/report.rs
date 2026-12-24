//! `src/main/remote/remote-report.ts`: the three places an error report of a remote host comes from.

use crate::error::HostError;

/// The `source` of a report. The original has one reporter for each, which sends a failure once a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReportSource {
    SessionRelay,
    Host,
    ProgramUpdate,
}

impl ReportSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SessionRelay => "remote_session_relay",
            Self::Host => "remote_host",
            Self::ProgramUpdate => "remote_program_update",
        }
    }
}

/// `ChokepointReporter`: where a handled error goes. It leaves out what is no defect, such as a refusal.
pub trait Reporter: Send + Sync {
    /// Reports an error that happened at a `stage`. `ran_for` says how long the work had run, in one of the
    /// fixed ranges, and does not tell two reports apart.
    ///
    /// Returns `wasSentToErrorReporting`: whether a report of this failure left this computer, now or before.
    fn report(&self, source: ReportSource, error: &HostError, stage: &str, ran_for: Option<&str>) -> bool;
}

/// Reports nothing, as every build of the port does.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoReports;

impl Reporter for NoReports {
    fn report(
        &self,
        _source: ReportSource,
        _error: &HostError,
        _stage: &str,
        _ran_for: Option<&str>,
    ) -> bool {
        false
    }
}
