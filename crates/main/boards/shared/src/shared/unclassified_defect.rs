//! Reports a failed read of a pull request that is the app's fault, not the service's.

use tokio::time::Instant;

use super::reports::{HandledReport, ReportLevel, Reporter};
use crate::error::{BoardError, CommandFailure, DefectKind};
use crate::js::trim;

/// Whose pull request was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrReadProvider {
    /// GitHub
    Github,
    /// Azure DevOps
    AzureDevops,
    /// GitLab
    Gitlab,
    /// Bitbucket
    Bitbucket,
}

impl PrReadProvider {
    /// Its name in a report.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Github => "github",
            Self::AzureDevops => "azure_devops",
            Self::Gitlab => "gitlab",
            Self::Bitbucket => "bitbucket",
        }
    }
}

/// Who wants to know about a pull request: `PRLookupCaller`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrLookupCaller {
    /// The regular look at every linked pull request.
    RefreshPoll,
    /// The search for pull requests that belong to a task.
    LinkPass,
    /// The user.
    Person,
    /// An agent.
    Agent,
}

impl PrLookupCaller {
    /// Its name in a report.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RefreshPoll => "refresh_poll",
            Self::LinkPass => "link_pass",
            Self::Person => "person",
            Self::Agent => "agent",
        }
    }

    const fn is_background(self) -> bool {
        matches!(self, Self::RefreshPoll | Self::LinkPass)
    }
}

/// Who started a read, and how long it took.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PrReadRun {
    /// Who.
    pub caller: Option<PrLookupCaller>,
    /// How long, in milliseconds.
    pub ran_for_ms: Option<f64>,
}

/// `startPrReadRun`: the result tells how long it is since this call.
pub fn start_pr_read_run(caller: Option<PrLookupCaller>) -> impl Fn() -> PrReadRun + Send + Sync {
    let started_at = Instant::now();
    move || PrReadRun {
        caller,
        ran_for_ms: Some(started_at.elapsed().as_secs_f64() * 1000.0),
    }
}

/// What other parts of the app give a report of a failed read.
pub trait DefectReports: Reporter {
    /// `ranForBucket`: a time as one of a few ranges.
    fn ran_for_bucket(&self, milliseconds: f64) -> String;

    /// `classifyCliOutputShape`: what kind of text a program printed instead of JSON.
    fn output_shape(&self, output: &str) -> String;

    /// `cliOutputLengthBucket`: its length as one of a few ranges.
    fn output_length_bucket(&self, output: &str) -> String;
}

/// `execFailureWithoutCommandLine`: the failure with what the program said as its text. The usual text
/// starts with the command line, whose branch names would match a search for words of the program.
#[must_use]
pub fn exec_failure_without_command_line(error: BoardError) -> BoardError {
    match error {
        BoardError::Command(CommandFailure {
            stderr: Some(stderr),
            code,
            killed,
            ..
        }) => BoardError::Command(CommandFailure {
            message: stderr.clone(),
            stderr: Some(stderr),
            code,
            killed,
        }),
        other => other,
    }
}

/// Whether a program ended well and printed nothing where the read wanted JSON. That is no answer, and not one that cannot be
/// read. Whoever can get one asks this before [`report_unclassified_defect`], which would report it. A program that failed has no
/// `output`.
#[must_use]
pub fn is_empty_cli_answer(error: &BoardError, output: Option<&str>) -> bool {
    is_unreadable(error) && output.is_some_and(|output| trim(output).is_empty())
}

const fn is_unreadable(error: &BoardError) -> bool {
    matches!(
        error,
        BoardError::Defect {
            kind: DefectKind::Syntax,
            ..
        }
    )
}

/// `reportUnclassifiedDefect`: reports a failure that is a defect, and says whether it was one. `output` is
/// what the program printed, which only goes into the report as its kind and length.
pub fn report_unclassified_defect(
    reports: &dyn DefectReports,
    error: &BoardError,
    provider: PrReadProvider,
    stage: &str,
    output: Option<&str>,
    run: PrReadRun,
) -> bool {
    let is_unreadable = is_unreadable(error);
    if !error.is_runtime_defect() && !is_unreadable {
        return false;
    }
    let mut detail_tags = Vec::new();
    if let (true, Some(output)) = (is_unreadable, output) {
        detail_tags.push(("output_shape", reports.output_shape(output)));
        detail_tags.push(("output_length", reports.output_length_bucket(output)));
    }
    if let Some(caller) = run.caller {
        detail_tags.push(("caller", caller.as_str().to_owned()));
    }
    if let Some(ran_for_ms) = run.ran_for_ms {
        detail_tags.push(("ran_for", reports.ran_for_bucket(ran_for_ms)));
    }
    let background = run.caller.is_some_and(PrLookupCaller::is_background);
    let requested_by = if background { "background" } else { "person" };
    let report = HandledReport {
        tags: vec![
            ("provider", provider.as_str().to_owned()),
            ("stage", stage.to_owned()),
            ("requested_by", requested_by.to_owned()),
        ],
        detail_tags,
        level: if background {
            ReportLevel::Warning
        } else {
            ReportLevel::Error
        },
    };
    reports.report(error, report);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::CommandCode;
    use crate::testing::RecordedReports;
    use std::time::Duration;

    fn defect(kind: DefectKind) -> BoardError {
        BoardError::Defect {
            kind,
            message: "internal".to_owned(),
        }
    }

    /// The table of `unclassified-defect-report.test.ts`.
    #[test]
    fn a_background_read_is_a_warning() {
        for (caller, level, requested_by) in [
            (Some(PrLookupCaller::Agent), ReportLevel::Error, "person"),
            (None, ReportLevel::Error, "person"),
            (Some(PrLookupCaller::Person), ReportLevel::Error, "person"),
            (
                Some(PrLookupCaller::RefreshPoll),
                ReportLevel::Warning,
                "background",
            ),
            (
                Some(PrLookupCaller::LinkPass),
                ReportLevel::Warning,
                "background",
            ),
        ] {
            let reports = RecordedReports::default();
            let run = PrReadRun {
                caller,
                ran_for_ms: None,
            };
            assert!(report_unclassified_defect(
                &reports,
                &defect(DefectKind::Type),
                PrReadProvider::Gitlab,
                "mr_branch",
                None,
                run
            ));
            let [(name, report)] = &reports.taken()[..] else {
                panic!("one report");
            };
            assert_eq!((*name, report.level), ("TypeError", level));
            let owned = |tags: &[(&'static str, &str)]| {
                tags.iter()
                    .map(|(name, value)| (*name, (*value).to_owned()))
                    .collect::<Vec<_>>()
            };
            let tags = [
                ("provider", "gitlab"),
                ("stage", "mr_branch"),
                ("requested_by", requested_by),
            ];
            assert_eq!(report.tags, owned(&tags));
            let caller = caller.map(|caller| ("caller", caller.as_str()));
            assert_eq!(report.detail_tags, owned(caller.as_slice()));
        }
    }

    #[test]
    fn only_unreadable_output_is_described() {
        let run = PrReadRun {
            caller: None,
            ran_for_ms: Some(2_500.0),
        };
        for (kind, detail) in [
            (
                DefectKind::Syntax,
                vec!["output_shape", "output_length", "ran_for"],
            ),
            (DefectKind::Range, vec!["ran_for"]),
        ] {
            let reports = RecordedReports::default();
            assert!(report_unclassified_defect(
                &reports,
                &defect(kind),
                PrReadProvider::Github,
                "pr_by_number",
                Some("[{"),
                run
            ));
            let names: Vec<_> = reports.taken()[0]
                .1
                .detail_tags
                .iter()
                .map(|(name, _)| *name)
                .collect();
            assert_eq!(names, detail);
        }
    }

    #[test]
    fn only_a_program_that_ended_well_answers_with_nothing() {
        let (syntax, other) = (defect(DefectKind::Syntax), defect(DefectKind::Type));
        for (error, output, expected) in [
            (&syntax, Some(""), true),
            (&syntax, Some("\n"), true),
            (&syntax, Some(" \r\n"), true),
            (&syntax, Some("[{"), false),
            (&syntax, None, false),
            (&other, Some(""), false),
            (&BoardError::Other(String::new()), Some(""), false),
        ] {
            assert_eq!(
                is_empty_cli_answer(error, output),
                expected,
                "{error:?} {output:?}"
            );
        }
    }

    #[test]
    fn a_failure_of_the_program_itself_is_not_reported() {
        let reports = RecordedReports::default();
        let error = BoardError::Other("no pull requests found".to_owned());
        let provider = PrReadProvider::Github;
        assert!(!report_unclassified_defect(
            &reports,
            &error,
            provider,
            "pr_by_number",
            None,
            PrReadRun::default()
        ));
        assert!(reports.taken().is_empty());
    }

    #[test]
    fn takes_the_command_line_out_of_a_failure() {
        let failure = CommandFailure {
            message: "Command failed: gh pr list --head network\nHTTP 404".to_owned(),
            stderr: Some("HTTP 404".to_owned()),
            code: Some(CommandCode::Exit(1)),
            killed: false,
        };
        let trimmed = exec_failure_without_command_line(failure.clone().into());
        let expected = CommandFailure {
            message: "HTTP 404".to_owned(),
            ..failure
        };
        assert_eq!(trimmed, expected.into());
        let not_started = BoardError::from(CommandFailure {
            message: "spawn gh ENOENT".to_owned(),
            ..Default::default()
        });
        assert_eq!(
            exec_failure_without_command_line(not_started.clone()),
            not_started
        );
    }

    #[tokio::test(start_paused = true)]
    async fn measures_from_the_start_of_the_read() {
        let finish = start_pr_read_run(Some(PrLookupCaller::RefreshPoll));
        tokio::time::advance(Duration::from_millis(250)).await;
        let expected = PrReadRun {
            caller: Some(PrLookupCaller::RefreshPoll),
            ran_for_ms: Some(250.0),
        };
        assert_eq!(finish(), expected);
        tokio::time::advance(Duration::from_millis(5_750)).await;
        assert_eq!(finish().ran_for_ms, Some(6_000.0));
    }
}
