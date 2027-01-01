//! `src/main/remote/remote-report.ts`: the three places an error report of a remote host comes from.

use std::sync::Arc;

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, RanForBucket,
};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_error_reporting::user_configuration_error::UserConfigurationError;
use kangentic_remote_link::error::RemoteError;

use crate::error::{ErrorKind, HostError};

/// The `stage` of a host that could not be connected because of something of this app's own.
pub const CONNECT_INSTALL_STAGE: &str = "connect_install";

/// The `source` of a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReportSource {
    /// The relay, which carries a host agent's hooks, prompts and transcript to this computer.
    SessionRelay,
    /// A host itself and its projects.
    Host,
    /// An update of the program on a host that could not finish.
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

/// Where a handled error goes. It leaves out what is no defect, such as a refusal.
pub trait Reporter: Send + Sync {
    /// Reports an error that happened at a `stage`. `ran_for` says how long the work had run, and does not
    /// tell two reports apart.
    ///
    /// Returns `wasSentToErrorReporting`: whether a report of this failure left this computer, now or before.
    fn report(
        &self,
        source: ReportSource,
        error: &HostError,
        stage: &str,
        ran_for: Option<RanForBucket>,
    ) -> bool;
}

/// The tags that tell one failure from another.
pub(crate) fn tags_of(error: &HostError, stage: &str) -> Tags {
    let mut tags = Tags::from_iter([("stage".to_owned(), stage.to_owned())]);
    // A request that waited for the connection fails with the same error, and its report does not have this.
    if let Some(problem) = error
        .program_problem
        .filter(|_| stage == CONNECT_INSTALL_STAGE)
    {
        tags.insert("program_problem".to_owned(), problem.as_str().to_owned());
    }
    tags
}

/// The three reporters of the original. Each sends a failure once a run.
pub struct RemoteReporters {
    relay: ChokepointReporter,
    host: ChokepointReporter,
    program_update: ChokepointReporter,
}

impl RemoteReporters {
    #[must_use]
    pub fn new(reports: &Arc<dyn ErrorReports>) -> Self {
        let reporter =
            |source: ReportSource| ChokepointReporter::new(source.as_str(), reports.clone());
        Self {
            relay: reporter(ReportSource::SessionRelay),
            host: reporter(ReportSource::Host),
            program_update: reporter(ReportSource::ProgramUpdate),
        }
    }
}

impl Reporter for RemoteReporters {
    fn report(
        &self,
        source: ReportSource,
        error: &HostError,
        stage: &str,
        ran_for: Option<RanForBucket>,
    ) -> bool {
        let reporter = match source {
            ReportSource::SessionRelay => &self.relay,
            ReportSource::Host => &self.host,
            ReportSource::ProgramUpdate => &self.program_update,
        };
        let detail = |ran_for: RanForBucket| ("ran_for".to_owned(), ran_for.as_str().to_owned());
        let details = ChokepointDetails {
            tags: tags_of(error, stage),
            detail_tags: ran_for.map(detail).into_iter().collect(),
            ..ChokepointDetails::default()
        };
        let caught = caught(error);
        reporter.report(&caught, details);
        caught.was_sent()
    }
}

/// The error as a report reads it.
fn caught(error: &HostError) -> Caught {
    let cause = error.error.cause.as_deref().map(|cause| {
        // What wraps an error keeps its words, and not whether it was a refusal.
        let is_refusal =
            [RefusalError::NAME, UserConfigurationError::NAME].contains(&cause.name.as_str());
        Caught::new(facts(cause, None, is_refusal), None)
    });
    let facts = facts(
        &error.error,
        error.syscall.clone(),
        error.kind != ErrorKind::Plain,
    );
    Caught::new(facts, cause)
}

fn facts(error: &RemoteError, syscall: Option<String>, is_user_configuration: bool) -> Facts {
    Facts {
        error: CaughtError {
            name: Some(error.name.clone()),
            message: error.message.clone(),
            code: error.code.clone().map(ErrorCode::Text),
            errno: error.errno,
            syscall,
            ..CaughtError::default()
        },
        is_user_configuration,
        ..Facts::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    use kangentic_analytics::analytics::handled_report::ReportDetails;

    use crate::files::host_assets::HostProgramProblem;
    use crate::lock;

    #[derive(Default)]
    struct Sent(Mutex<Vec<(String, Tags)>>);

    impl ErrorReports for Sent {
        fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
            lock(&self.0).push((error.error().message.clone(), details.tags));
            true
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    /// The words are `remote-report.ts`'s and `handled-report.ts`'s own.
    #[test]
    fn sends_a_defect_once_and_a_refusal_never() {
        let sent = Arc::new(Sent::default());
        let reports: Arc<dyn ErrorReports> = sent.clone();
        let reporters = RemoteReporters::new(&reports);
        let report =
            |source, error: &HostError, ran_for| reporters.report(source, error, "stop", ran_for);
        let mut failed =
            HostError::new("cannot open /home/dev/app").with_cause(HostError::new("inner"));
        failed.error.code = Some("EACCES".to_owned());

        assert!(!report(ReportSource::Host, &HostError::refusal("no"), None));
        assert!(!report(
            ReportSource::Host,
            &HostError::user_configuration("no"),
            None
        ));
        assert!(!report(
            ReportSource::Host,
            &HostError::new("outer").with_cause(HostError::refusal("no")),
            None
        ));
        assert!(lock(&sent.0).is_empty());

        assert!(report(
            ReportSource::ProgramUpdate,
            &failed,
            Some(RanForBucket::OneToFiveSeconds)
        ));
        assert!(report(
            ReportSource::ProgramUpdate,
            &failed,
            Some(RanForBucket::ThirtySecondsUp)
        ));
        assert!(report(ReportSource::Host, &failed, None));
        let sent = lock(&sent.0);
        let of = |index: usize, name: &str| sent[index].1.get(name).map(String::as_str);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].0, "Handled remote_program_update failure: Error");
        assert_eq!(of(0, "source"), Some("remote_program_update"));
        assert_eq!(of(0, "stage"), Some("stop"));
        assert_eq!(of(0, "ran_for"), Some("1-5s"));
        assert_eq!(of(0, "errno"), Some("EACCES"));
        assert_eq!(of(0, "cause_name"), Some("Error"));
        assert_eq!(of(1, "source"), Some("remote_host"));
        assert_eq!(of(1, "ran_for"), None);
    }

    /// From `error-reporting-remote-behavior.test.ts`.
    #[test]
    fn a_missing_host_program_is_told_with_what_was_wrong() {
        let sent = Arc::new(Sent::default());
        let reports: Arc<dyn ErrorReports> = sent.clone();
        let reporters = RemoteReporters::new(&reports);
        let missing = HostError::program_missing(Some(HostProgramProblem::FileMissing));
        reporters.report(ReportSource::Host, &missing, CONNECT_INSTALL_STAGE, None);
        reporters.report(ReportSource::Host, &missing, "connect_retry", None);
        let sent = lock(&sent.0);
        let problem = |index: usize| sent[index].1.get("program_problem").map(String::as_str);
        assert_eq!((problem(0), problem(1)), (Some("file_missing"), None));
    }

    #[test]
    fn a_failure_of_the_relay_is_told_as_the_relays() {
        let sent = Arc::new(Sent::default());
        let reports: Arc<dyn ErrorReports> = sent.clone();
        let reporters = RemoteReporters::new(&reports);
        let failed = HostError::new("lost");
        assert!(reporters.report(ReportSource::SessionRelay, &failed, "hooks", None));
        let sent = lock(&sent.0);
        let source = sent[0].1.get("source").map(String::as_str);
        assert_eq!(source, Some("remote_session_relay"));
    }
}
