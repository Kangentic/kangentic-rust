//! `pr-report.ts`: tells the developers about a defect in the app's own work on pull requests, once a run.

use std::sync::Arc;

use kangentic_agent_common::shared::cli_output_shape::{
    classify_cli_output_shape, cli_output_length_bucket,
};
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    self, ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_boards_shared::error::{BoardError, CommandCode, NetworkFailure};
use kangentic_boards_shared::shared::reports::{HandledReport, ReportLevel, Reporter};
use kangentic_boards_shared::shared::unclassified_defect::DefectReports;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_types::Number;

use crate::shared::errors::PrError;

/// `prReporter`. One for the whole app, because it remembers what it reported.
pub struct PrReporter(ChokepointReporter);

impl PrReporter {
    /// A reporter that sends to `reports`.
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>) -> Self {
        Self(ChokepointReporter::new("pr", reports))
    }

    /// `prReporter.report(error, { tags: { stage } })`
    #[track_caller]
    pub fn report_at(&self, stage: &'static str, error: &Caught) {
        let details = ChokepointDetails {
            tags: tags_of(vec![("stage", stage.to_owned())]),
            ..ChokepointDetails::default()
        };
        self.0.report(error, details);
    }
}

impl Reporter for PrReporter {
    fn report(&self, error: &BoardError, report: HandledReport) {
        let details = ChokepointDetails {
            tags: tags_of(report.tags),
            detail_tags: tags_of(report.detail_tags),
            level: match report.level {
                ReportLevel::Error => handled_report::ReportLevel::Error,
                ReportLevel::Warning => handled_report::ReportLevel::Warning,
            },
            ..ChokepointDetails::default()
        };
        self.0.report(&caught_board(error), details);
    }
}

impl DefectReports for PrReporter {
    fn ran_for_bucket(&self, milliseconds: f64) -> String {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the ranges are whole milliseconds"
        )]
        let elapsed = milliseconds as i64;
        handled_report::ran_for_bucket(elapsed).as_str().to_owned()
    }

    fn output_shape(&self, output: &str) -> String {
        classify_cli_output_shape(output).to_string()
    }

    fn output_length_bucket(&self, output: &str) -> String {
        cli_output_length_bucket(output).to_string()
    }
}

fn tags_of(tags: Vec<(&'static str, String)>) -> Tags {
    tags.into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

/// A failed lookup as a report reads it.
#[must_use]
#[track_caller]
pub fn caught(error: &PrError) -> Caught {
    match error {
        PrError::Board(error) => caught_board(error),
        other => Caught::named(other.name(), &other.to_string()),
    }
}

#[track_caller]
fn caught_board(error: &BoardError) -> Caught {
    let mut facts = Facts {
        error: error.caught(),
        is_user_configuration: error.is_refusal(),
        ..Facts::default()
    };
    let mut cause = None;
    match error {
        BoardError::Command(failure) => {
            facts.killed = Some(failure.killed);
            facts.error.code = failure.code.clone().map(|code| match code {
                CommandCode::Exit(code) => ErrorCode::Number(Number::from(code)),
                CommandCode::Name(name) => ErrorCode::Text(name),
            });
        }
        BoardError::Service(failure) => {
            facts.error.code = failure.code.clone().map(ErrorCode::Text)
        }
        // `fetch` keeps the system's code on the error it wraps.
        BoardError::Network(NetworkFailure::Failed { code: Some(code) }) => {
            let error = CaughtError {
                name: Some("Error".to_owned()),
                code: Some(ErrorCode::Text(code.clone())),
                ..CaughtError::default()
            };
            let facts = Facts {
                error,
                ..Facts::default()
            };
            cause = Some(Caught::new(facts, None));
        }
        _ => {}
    }
    Caught::new(facts, cause)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kangentic_analytics::analytics::handled_report::ReportDetails;
    use kangentic_boards_shared::error::{CommandFailure, DefectKind, ServiceError};
    use kangentic_boards_shared::shared::unclassified_defect::{
        PrLookupCaller, PrReadProvider, PrReadRun, report_unclassified_defect,
    };

    use super::*;

    #[derive(Default)]
    struct Sent(Mutex<Vec<(String, Tags, handled_report::ReportLevel)>>);

    impl ErrorReports for Sent {
        fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
            let name = error.error().name.clone().unwrap();
            self.0
                .lock()
                .unwrap()
                .push((name, details.tags, details.level));
            true
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    fn defect(kind: DefectKind) -> BoardError {
        BoardError::Defect {
            kind,
            message: "a branch of the user".to_owned(),
        }
    }

    /// The table of `unclassified-defect-report.test.ts`, through the app's own reporter.
    #[test]
    fn describes_a_failed_read_and_reports_it_once() {
        let sent = Arc::new(Sent::default());
        let reporter = PrReporter::new(sent.clone());
        let run = PrReadRun {
            caller: Some(PrLookupCaller::RefreshPoll),
            ran_for_ms: Some(2_500.0),
        };
        for _ in 0..2 {
            assert!(report_unclassified_defect(
                &reporter,
                &defect(DefectKind::Syntax),
                PrReadProvider::Github,
                "pr_by_number",
                Some("[{"),
                run
            ));
        }
        let sent = sent.0.lock().unwrap();
        let [(name, tags, level)] = &sent[..] else {
            panic!("one report, not {}", sent.len());
        };
        assert_eq!(
            (name.as_str(), *level),
            ("SyntaxError", handled_report::ReportLevel::Warning)
        );
        for (tag, value) in [
            ("source", "pr"),
            ("provider", "github"),
            ("stage", "pr_by_number"),
            ("requested_by", "background"),
            ("output_shape", "truncated_json"),
            ("output_length", "<100"),
            ("caller", "refresh_poll"),
            ("ran_for", "1-5s"),
        ] {
            assert_eq!(tags.get(tag).map(String::as_str), Some(value), "{tag}");
        }
    }

    /// A report keeps how serious the reader found it, and the codes the failure came with.
    #[test]
    fn a_report_keeps_its_level_its_name_and_its_code() {
        let sent = Arc::new(Sent::default());
        let reporter = PrReporter::new(sent.clone());
        let lost = BoardError::Command(CommandFailure {
            message: "Command failed".to_owned(),
            stderr: None,
            code: Some(CommandCode::Name("EACCES".to_owned())),
            killed: false,
        });
        let details = HandledReport {
            tags: vec![("stage", "list".to_owned())],
            detail_tags: Vec::new(),
            level: ReportLevel::Error,
        };
        Reporter::report(&reporter, &lost, details);
        assert_eq!(
            sent.0.lock().unwrap()[0].2,
            handled_report::ReportLevel::Error
        );
        let file = PrError::from(std::io::Error::other("the disk is gone"));
        reporter.report_at("create", &caught(&file));
        assert_eq!(sent.0.lock().unwrap()[1].0, "Error");
        let code_of = |error: &BoardError| caught_board(error).error().code.clone();
        let text = |code: &str| Some(ErrorCode::Text(code.to_owned()));
        assert_eq!(code_of(&lost), text("EACCES"));
        let refused = BoardError::from(ServiceError {
            name: "LinearError",
            message: "no".to_owned(),
            status: 400,
            code: Some("RATELIMITED".to_owned()),
            retry_after_ms: None,
        });
        assert_eq!(code_of(&refused), text("RATELIMITED"));
    }

    /// `pr-report-behavior.test.ts`: a failure that says nothing about the app is left out.
    #[test]
    fn reports_a_defect_and_no_expected_failure() {
        let sent = Arc::new(Sent::default());
        let reporter = PrReporter::new(sent.clone());
        let expected = [
            BoardError::refusal("no"),
            BoardError::CliTransient {
                name: "GhTransientError",
                message: "again".to_owned(),
            },
            NetworkFailure::Failed {
                code: Some("ENOTFOUND".to_owned()),
            }
            .into(),
            NetworkFailure::Failed { code: None }.into(),
        ];
        for error in expected {
            reporter.report_at("resolve", &caught(&PrError::Board(error)));
        }
        assert!(sent.0.lock().unwrap().is_empty());
        let failure = CommandFailure {
            message: "Command failed".to_owned(),
            stderr: None,
            code: Some(CommandCode::Exit(3)),
            killed: false,
        };
        for error in [defect(DefectKind::Type), failure.into()] {
            reporter.report_at("resolve", &caught(&PrError::Board(error)));
        }
        let sent = sent.0.lock().unwrap();
        let names: Vec<_> = sent
            .iter()
            .map(|(name, tags, _)| (name.as_str(), tags["stage"].as_str()))
            .collect();
        assert_eq!(names, [("TypeError", "resolve"), ("Error", "resolve")]);
        assert_eq!(sent[1].1.get("exit_code").map(String::as_str), Some("3"));
    }
}
