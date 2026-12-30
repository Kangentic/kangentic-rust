//! What the running app asks of the tool server and of the tools for developers, its reports, and the thin types that ask
//! this computer.

use std::env;
use std::error::Error;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportDetails, ReportLevel,
};
use kangentic_analytics::analytics::machine_id::{MachineFacts, ProgramOutput};
use kangentic_config::databases::OpenError;
use kangentic_config::outside::{self as app_config, HandledReport, ReportTags, caught_error};
use kangentic_database::{DatabaseKind, OpenFailure};
use kangentic_db_repositories::RepositoryError;
use kangentic_remote_hosts::remote_hosting::system_host_name;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;

use crate::lock;
use crate::program::{Later, Program, ToolServerAddress};
use crate::quit::clean_up::StepError;

/// The server that gives agents their tools (`mcp-http-server.ts`).
/// [`AgentToolServer`](super::tool_server::AgentToolServer) is the real one.
pub trait ToolServer {
    /// `startMcpHttpServer`. It answers for a project as long as
    /// [`serves_tools`](crate::program::serves_tools) says so.
    fn start(&self, program: &Rc<Program>, address: ToolServerAddress) -> Later<()>;

    /// `recordMcpServerStartFailure`
    fn note_start_failure(&self, error: &StepError);

    fn close(&self);
}

/// What only a build for developers has (`src/devtools/main/`).
/// [`ToolsForDevelopers`](super::developer::ToolsForDevelopers) is the real one.
pub trait DeveloperTools {
    /// `installDevtools`
    ///
    /// # Errors
    /// When the inspection server cannot be made.
    fn install(&self, program: &Rc<Program>) -> Result<(), StepError>;

    /// The messages that fill a preview with made-up data.
    ///
    /// # Errors
    /// When one cannot be registered.
    fn register_preview_tools(&self, folder: &str) -> Result<(), StepError>;

    /// What `installDevtools` does at each `before-quit`.
    fn quit(&self);
}

/// An error as a report takes it.
#[must_use]
pub fn caught(error: &(dyn Error + 'static)) -> Caught {
    if let Some(caught) = error.downcast_ref::<Caught>() {
        return caught.clone();
    }
    caught_from(caught_error(error))
}

/// The global database's last failure to open, as it was reported. Who asked for the database gets the failure too,
/// often inside an error of its own, and the original knows it again by the mark on the error object.
#[derive(Default)]
pub struct GlobalOpenFailure(Mutex<Option<Caught>>);

impl GlobalOpenFailure {
    /// The error for the first report of it.
    #[must_use]
    pub fn first(&self, error: &OpenError) -> Caught {
        let caught = caught(error);
        if is_global_open_failure(error) {
            *lock(&self.0) = Some(caught.clone());
        }
        caught
    }

    /// The error for a later report, which is the first one again when the database did not open.
    #[must_use]
    pub fn again(&self, error: &(dyn Error + 'static)) -> Caught {
        let first = lock(&self.0).clone();
        first
            .filter(|_| is_global_open_failure(error))
            .unwrap_or_else(|| caught(error))
    }
}

fn is_global_open_failure(error: &(dyn Error + 'static)) -> bool {
    std::iter::successors(Some(error), |&error| error.source()).any(|error| {
        let failure = match (error.downcast_ref(), error.downcast_ref()) {
            (Some(OpenError::Open(failure)), _) | (_, Some(RepositoryError::Open(failure))) => {
                Some(failure)
            }
            _ => error.downcast_ref::<OpenFailure>(),
        };
        failure.is_some_and(|failure| failure.database == DatabaseKind::Global)
    })
}

fn caught_from(error: CaughtError) -> Caught {
    let facts = Facts {
        error,
        ..Facts::default()
    };
    Caught::new(facts, None)
}

fn owned(tags: ReportTags) -> impl Iterator<Item = (String, String)> {
    tags.into_iter()
        .map(|(name, value)| (name.to_owned(), value))
}

/// The reports of `kangentic-config`, sent through the app's own. Each source has one reporter for the whole run,
/// which drops what it said before.
pub struct SettingsReports {
    reports: Arc<dyn ErrorReports>,
    reporters: Mutex<Vec<(&'static str, Arc<ChokepointReporter>)>>,
}

impl SettingsReports {
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>) -> Self {
        Self {
            reports,
            reporters: Mutex::default(),
        }
    }

    fn reporter(&self, source: &'static str) -> Arc<ChokepointReporter> {
        let mut reporters = lock(&self.reporters);
        if let Some((_, reporter)) = reporters.iter().find(|(name, _)| *name == source) {
            return reporter.clone();
        }
        let reporter = Arc::new(ChokepointReporter::new(source, self.reports.clone()));
        reporters.push((source, reporter.clone()));
        reporter
    }
}

impl app_config::ErrorReports for SettingsReports {
    fn report(
        &self,
        source: &'static str,
        error: &CaughtError,
        tags: ReportTags,
        level: ReportLevel,
    ) {
        let details = ChokepointDetails {
            tags: owned(tags).collect(),
            level,
            ..ChokepointDetails::default()
        };
        self.reporter(source)
            .report(&caught_from(error.clone()), details);
    }

    fn send(&self, report: HandledReport) {
        let details = ReportDetails {
            tags: owned(report.tags).collect(),
            fingerprint: Some(report.fingerprint),
            ..ReportDetails::default()
        };
        self.reports
            .report_handled_error(&Caught::named("Error", &report.message), details);
    }
}

/// This computer, for its id.
pub struct ThisMachine(pub Arc<OffMain>);

impl MachineFacts for ThisMachine {
    fn run<'a>(
        &'a self,
        program: &'a str,
        arguments: &'a [&'a str],
        timeout: Duration,
    ) -> ProgramOutput<'a> {
        let arguments: Vec<String> = arguments
            .iter()
            .map(|&argument| argument.to_owned())
            .collect();
        let options = ExecOptions {
            timeout: Some(timeout),
            windows_hide: true,
            ..ExecOptions::default()
        };
        Box::pin(async move {
            Ok(self
                .0
                .exec_file_async(program, &arguments, options)
                .await?
                .stdout)
        })
    }

    fn system_root(&self) -> Option<String> {
        env::var("SystemRoot").or_else(|_| env::var("windir")).ok()
    }

    fn host_name(&self) -> String {
        system_host_name().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::DatabaseFailures;
    use app_config::ErrorReports as _;
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::process::SystemProcesses;
    use kangentic_config::databases::OpenStep;
    use kangentic_database::OpenStage;

    #[derive(Default)]
    struct Sent(Mutex<Vec<(String, ReportDetails)>>);

    impl ErrorReports for Sent {
        fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
            lock(&self.0).push((error.error().message.clone(), details));
            true
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    #[test]
    fn each_source_drops_only_what_it_said_itself() {
        let sent = Arc::new(Sent::default());
        let reports = SettingsReports::new(sent.clone());
        let stage = |stage: &str| ReportTags::from([("stage", stage.to_owned())]);
        let error = || caught_error(&std::io::Error::other("the disk is gone"));
        reports.report("app_nap", &error(), stage("begin"), ReportLevel::Error);
        reports.report("app_nap", &error(), stage("begin"), ReportLevel::Error);
        reports.report("app_nap", &error(), stage("end"), ReportLevel::Error);
        reports.report("stay_awake", &error(), stage("begin"), ReportLevel::Warning);
        let told: Vec<_> = lock(&sent.0)
            .iter()
            .map(|(_, details)| {
                (
                    details.tags["source"].clone(),
                    details.tags["stage"].clone(),
                )
            })
            .collect();
        let expected = [
            ("app_nap", "begin"),
            ("app_nap", "end"),
            ("stay_awake", "begin"),
        ];
        assert_eq!(
            told,
            expected.map(|(source, stage)| (source.to_owned(), stage.to_owned()))
        );
    }

    #[test]
    fn an_error_that_was_reported_is_not_taken_for_a_new_one() {
        let first = Caught::named("Error", "the disk is gone");
        first.mark_reported();
        assert!(caught(&first).is_reported());
    }

    /// Windows says where it is installed, and the lookup of the computer's id needs it there.
    #[test]
    fn only_windows_has_a_system_folder() {
        let off_main = OffMain::new(Arc::new(SystemProcesses), Platform::current(), None);
        let machine = ThisMachine(Arc::new(off_main));
        assert_eq!(machine.system_root().is_some(), cfg!(windows));
    }

    #[cfg(unix)]
    #[tokio::test]
    #[ignore = "needs the VM"]
    async fn asks_this_computer_for_its_name_and_runs_a_program() {
        let off_main = OffMain::new(Arc::new(SystemProcesses), Platform::current(), None);
        let machine = ThisMachine(Arc::new(off_main));
        let asked = machine.run("echo", &["one two"], Duration::from_secs(30));
        assert_eq!(asked.await.ok().as_deref(), Some("one two\n"));
        assert!(!machine.host_name().is_empty());
    }

    #[test]
    fn a_finished_report_goes_out_as_it_is() {
        let sent = Arc::new(Sent::default());
        SettingsReports::new(sent.clone()).send(HandledReport {
            message: "Handled db failure".to_owned(),
            tags: ReportTags::from([("operation", "projects.list".to_owned())]),
            fingerprint: vec!["db".to_owned()],
        });
        let sent = lock(&sent.0);
        let (message, details) = &sent[0];
        assert_eq!(message, "Handled db failure");
        assert_eq!(details.tags["operation"], "projects.list");
        assert_eq!(
            details.fingerprint.as_deref(),
            Some(["db".to_owned()].as_slice())
        );
    }

    #[test]
    fn a_database_that_did_not_open_is_reported_once() {
        let failure = |database| OpenFailure {
            database,
            stage: OpenStage::Pragma,
            error: rusqlite::Error::InvalidQuery.into(),
        };
        let sent = Arc::new(Sent::default());
        let failures = DatabaseFailures::new(sent.clone());
        let seen = GlobalOpenFailure::default();
        let open = OpenError::Open(failure(DatabaseKind::Global));
        failures.open_failed(&seen.first(&open), DatabaseKind::Global, OpenStep::Pragma);
        assert_eq!(lock(&sent.0).len(), 1);
        // The one who asked for the database gets the same failure in an error of its own.
        failures.global_read_failed(&seen.again(&RepositoryError::from(open)), "projects.list");
        assert_eq!(lock(&sent.0).len(), 1);

        // A read that fails in an open database is another failure, and so is a project's database.
        let read = RepositoryError::Sqlite(rusqlite::Error::InvalidQuery);
        assert!(!seen.again(&read).is_reported());
        let project = RepositoryError::Open(failure(DatabaseKind::Project));
        assert!(!seen.again(&project).is_reported());
        failures.global_read_failed(&seen.again(&read), "projects.list");
        assert_eq!(lock(&sent.0)[1].1.tags["source"], "global_db_read");
    }
}
