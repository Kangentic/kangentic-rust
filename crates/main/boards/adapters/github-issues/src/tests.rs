//! Compares every run of `gh`, and what comes of it, with the original.

use std::sync::Arc;

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::IssueTracker;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::*;
use crate::error::{BoardError, CommandCode, CommandFailure};
use crate::outside::{CommandOutput, CommandRequest, HttpResponse};
use crate::shared::adapter::{BoardAdapter, FindImported};
use crate::shared::unclassified_defect::PrLookupCaller;
use crate::testing::{FakeCommands, FakeHttp, FixedClock, RecordedReports};
use kangentic_shared_domain::issue_links::{IssueLookupResult, ParsedIssueLink};

const NOW: i64 = 1_780_272_000_000;

#[derive(Deserialize)]
#[serde(untagged)]
enum Answer {
    Printed(String),
    #[serde(rename_all = "camelCase")]
    Failed {
        message: String,
        #[serde(default)]
        stderr: String,
        code: Option<String>,
        exit_code: Option<i64>,
        #[serde(default)]
        killed: bool,
    },
}

impl From<Answer> for Result<CommandOutput, BoardError> {
    fn from(answer: Answer) -> Self {
        match answer {
            Answer::Printed(stdout) => Ok(CommandOutput {
                stdout,
                stderr: String::new(),
            }),
            Answer::Failed {
                message,
                stderr,
                code,
                exit_code,
                killed,
            } => Err(CommandFailure {
                message,
                stderr: Some(stderr),
                code: exit_code
                    .map(CommandCode::Exit)
                    .or(code.map(CommandCode::Name)),
                killed,
            }
            .into()),
        }
    }
}

struct Rig {
    commands: Arc<FakeCommands>,
    reports: Arc<RecordedReports>,
    github: Arc<GitHubClient>,
}

fn rig(answers: Option<Vec<Answer>>) -> Rig {
    let environment = [
        ("GH_FORCE_TTY", "1"),
        ("CLICOLOR_FORCE", "1"),
        ("GH_REPO", "elsewhere/repo"),
        ("KEPT", "yes"),
    ];
    let commands = Arc::new(FakeCommands {
        missing: answers.is_none(),
        environment: environment
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .into(),
        answers: std::sync::Mutex::new(answers.into_iter().flatten().map(Into::into).collect()),
        ..Default::default()
    });
    let reports = Arc::new(RecordedReports::default());
    let github = Arc::new(GitHubClient::new(GitHubParts {
        commands: commands.clone(),
        http: Arc::new(FakeHttp::default()),
        clock: Arc::new(FixedClock(NOW)),
        reports: reports.clone(),
    }));
    Rig {
        commands,
        reports,
        github,
    }
}

fn printing(output: &str) -> Rig {
    rig(Some(vec![Answer::Printed(output.to_owned())]))
}

fn to_json(value: impl Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

async fn ask(github: &Arc<GitHubClient>, method: &str, given: &Value) -> Result<Value, BoardError> {
    let text = |key: &str| given[key].as_str().unwrap_or_default().to_owned();
    let named = given.get("named").map(|named| GhNamedRepository {
        repository: named["repository"].as_str().unwrap().to_owned(),
        hostname: named["hostname"].as_str().unwrap().to_owned(),
    });
    let folder = text("cwd");
    let place = named
        .as_ref()
        .map_or(GhPlace::Checkout(&folder), GhPlace::Named);
    let number = given["number"].as_i64().unwrap_or_default();
    let positive = u64::try_from(number).unwrap_or_default();
    let known = given.get("imported").cloned().unwrap_or(json!([]));
    let imported: FindImported =
        Arc::new(move |_, _| Ok(serde_json::from_value(known.clone()).unwrap()));
    let issues = GitHubIssuesAdapter::new(github.clone());
    let projects = GitHubProjectsAdapter::new(github.clone());
    let input = || serde_json::from_value(given["input"].clone()).unwrap();
    let branch = text("branch");
    Ok(match method {
        "byBranch" => to_json(github.resolve_pr_by_branch(place, &branch, None).await?),
        "byNumber" => to_json(github.resolve_pr_by_number(place, positive, None).await?),
        "byCommit" => to_json(
            github
                .resolve_pr_by_commit(place, &text("commit"), None)
                .await?,
        ),
        "checks" => to_json(github.view_pull_request_checks(place, positive).await?),
        "log" => to_json(github.view_job_failed_log(place, &text("job")).await?),
        "create" => {
            let pull = |key: &str| given["pull"][key].as_str().unwrap();
            let new = NewPullRequest {
                repository: pull("repository"),
                head: pull("head"),
                base: pull("base"),
                title: pull("title"),
                body_file: pull("bodyFile"),
                draft: given["pull"]["draft"].as_bool().unwrap(),
            };
            to_json(github.create_pull_request(&new).await?)
        }
        "bypass" => to_json(github.resolve_merge_bypass(place, positive).await),
        "permission" => to_json(
            github
                .resolve_head_repository_permission(place, positive)
                .await,
        ),
        "requiredChecks" => to_json(github.resolve_required_status_checks(place, &branch).await),
        "branchRules" => to_json(github.resolve_branch_rules(place, &branch).await),
        "ruleset" => to_json(github.resolve_ruleset_bypass(place, number).await),
        "issue" => {
            let title = github
                .view_issue(&text("repository"), &text("issue"))
                .await?;
            to_json(title.map(|title| json!({ "title": title })))
        }
        "fetchIssues" => to_json(issues.fetch(&input(), imported, None).await?),
        "fetchProject" => to_json(projects.fetch(&input(), imported, None).await?),
        "checkIssues" => to_json(issues.check_cli(None, None).await?),
        "checkProjects" => to_json(projects.check_cli(None, None).await?),
        _ => panic!("{method}"),
    })
}

fn seen(request: &CommandRequest) -> Value {
    let environment: Map<_, _> = request
        .environment
        .iter()
        .map(|(name, value)| (name.clone(), json!(value)))
        .collect();
    json!({
        "args": request.arguments,
        "cwd": request.folder,
        "timeout": u64::try_from(request.time_limit.as_millis()).unwrap(),
        "maxBuffer": request.output_limit,
        "env": environment,
    })
}

async fn outcome(case: &Case) -> Value {
    let rig = rig(case.argument(2));
    let method: String = case.argument(0);
    let result = ask(&rig.github, &method, case.raw_argument(1).unwrap()).await;
    let requests: Vec<_> = rig
        .commands
        .requests
        .lock()
        .unwrap()
        .iter()
        .map(seen)
        .collect();
    match result {
        Ok(result) => json!({ "requests": requests, "result": result }),
        Err(error) => {
            let is_engine_text = matches!(error.name(), "SyntaxError" | "TypeError");
            let message = if is_engine_text {
                String::new()
            } else {
                error.to_string()
            };
            let mut shown = json!({ "name": error.name(), "message": message });
            if let BoardError::PullRequestRefused { output } = error {
                shown["output"] = output.into();
            }
            json!({ "requests": requests, "error": shown })
        }
    }
}

/// An empty answer has a text of its own since 62d359c82, which `newer/github-empty-answers` holds.
const EMPTY_ANSWER: (&str, usize) = ("github-pull-requests", 6);

#[tokio::test]
async fn asks_and_answers_as_the_original_does() {
    for recording in [
        "github-pull-requests",
        "github-create",
        "github-merge-rules",
        "github-issue",
        "github-import",
        "newer/github-empty-answers",
    ] {
        let cases = load(env!("CARGO_MANIFEST_DIR"), recording);
        for (index, case) in cases.iter().enumerate() {
            if EMPTY_ANSWER != (recording, index) {
                case.assert_returns(&outcome(case).await);
            }
        }
    }
}

#[test]
fn reads_links_as_the_original_does() {
    for (recording, parser) in [
        ("github-issues-url", ISSUES_URL_PARSER),
        ("github-projects-url", PROJECTS_URL_PARSER),
    ] {
        for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
            let parsed = (parser.parse)(&case.argument::<String>(0));
            case.assert_result(&parsed.map(|repository| (parser.build_label)(&repository)));
        }
    }
}

/// From `unclassified-defect-report.test.ts`: only output that cannot be read is reported.
#[tokio::test]
async fn reports_output_it_cannot_read() {
    let place = GhPlace::Checkout("/repo");
    for (output, name, stage) in [
        ("not json", "SyntaxError", "pr_by_commit"),
        ("[null]", "TypeError", "pr_by_commit"),
    ] {
        let rig = printing(output);
        let caller = Some(PrLookupCaller::RefreshPoll);
        let error = rig
            .github
            .resolve_pr_by_commit(place, "abc", caller)
            .await
            .unwrap_err();
        assert_eq!(error.name(), "GhTransientError");
        let [(reported, report)] = &rig.reports.taken()[..] else {
            panic!("one report");
        };
        assert_eq!(*reported, name);
        let tags = [
            ("provider", "github".to_owned()),
            ("stage", stage.to_owned()),
            ("requested_by", "background".to_owned()),
        ];
        assert_eq!(report.tags, tags);
        let details: Vec<_> = report.detail_tags.iter().map(|(name, _)| *name).collect();
        assert!(details.ends_with(&["caller", "ran_for"]));
    }
    let failing = rig(Some(vec![Answer::Failed {
        message: "Command failed: gh".to_owned(),
        stderr: "HTTP 401".to_owned(),
        code: None,
        exit_code: Some(1),
        killed: false,
    }]));
    assert!(failing.github.view_issue("a/b", "1").await.is_err());
    assert!(failing.reports.taken().is_empty());
}

/// From `unclassified-defect-report.test.ts`: a `gh` that printed nothing did not answer. So nothing is reported, and the link stays.
#[tokio::test]
async fn an_answer_with_nothing_in_it_is_to_be_asked_again() {
    let place = GhPlace::Checkout("/repo");
    let commit = "a".repeat(40);
    for output in ["", "\n", "\r\n"] {
        let rig = printing(output);
        let github = &rig.github;
        let poll = Some(PrLookupCaller::RefreshPoll);
        let person = Some(PrLookupCaller::Person);
        let errors = [
            github
                .resolve_pr_by_branch(place, "fix-the-door", None)
                .await
                .err(),
            github.resolve_pr_by_number(place, 12, person).await.err(),
            github.resolve_pr_by_number(place, 12, poll).await.err(),
            github
                .resolve_pr_by_commit(place, &commit, None)
                .await
                .err(),
            github.view_pull_request_checks(place, 12).await.err(),
            github.view_issue("owner/repo", "12").await.err(),
        ];
        for error in errors.map(Option::unwrap) {
            assert_eq!(error.name(), "GhTransientError");
            let text = "The GitHub CLI answered with nothing. Try again.";
            assert_eq!(error.to_string(), text);
        }
        assert!(rig.reports.taken().is_empty());
    }
}

/// The original starts the clock once `gh` is found.
#[tokio::test(start_paused = true)]
async fn leaves_the_search_for_the_program_out_of_the_time() {
    let rig = printing("not json");
    let place = GhPlace::Checkout("/repo");
    assert!(
        rig.github
            .resolve_pr_by_number(place, 31, None)
            .await
            .is_err()
    );
    let (_, report) = rig.reports.taken().remove(0);
    assert_eq!(
        report.detail_tags.last(),
        Some(&("ran_for", "0 ms".to_owned()))
    );
}

#[tokio::test(start_paused = true)]
async fn looks_for_the_program_until_it_is_there() {
    let missing = rig(None);
    let both = tokio::join!(missing.github.detect(), missing.github.detect());
    assert_eq!(both, (None, None));
    assert_eq!(*missing.commands.searches.lock().unwrap(), 1);
    assert_eq!(missing.github.detect().await, None);
    assert_eq!(*missing.commands.searches.lock().unwrap(), 2);
    let found = printing("");
    let both = tokio::join!(found.github.detect(), found.github.detect());
    assert_eq!(both, (Some("/usr/bin/gh"), Some("/usr/bin/gh")));
    assert_eq!(*found.commands.searches.lock().unwrap(), 1);
}

fn link(url: &str, tracker: IssueTracker, repository: Option<&str>) -> ParsedIssueLink {
    ParsedIssueLink {
        tracker,
        issue_id: "7".to_owned(),
        display_id: "#7".to_owned(),
        repository: repository.map(str::to_owned),
        url: url.to_owned(),
        pull_request: true,
    }
}

/// From `board-issue-lookup.test.ts`.
#[tokio::test]
async fn looks_up_a_linked_issue_on_its_own_server() {
    let title = r#"{"title":"Speed up the build"}"#;
    let found = IssueLookupResult::Found {
        title: "Speed up the build".to_owned(),
    };
    let github = IssueTracker::Github;
    for (link, output, expected, asked) in [
        (
            link(
                "https://github.com/acme/web/pull/7",
                github,
                Some("acme/web"),
            ),
            title,
            found.clone(),
            Some("acme/web"),
        ),
        (
            link(
                "https://GIT.example.com/acme/web/issues/7",
                github,
                Some("acme/web"),
            ),
            title,
            found,
            Some("git.example.com/acme/web"),
        ),
        (
            link(
                "https://github.com/acme/web/pull/7",
                github,
                Some("acme/web"),
            ),
            "{}",
            IssueLookupResult::NotFound,
            Some("acme/web"),
        ),
        (
            link(
                "https://github.com/acme/web/pull/7",
                github,
                Some("acme/web"),
            ),
            "x",
            IssueLookupResult::Unavailable,
            Some("acme/web"),
        ),
        (
            link("https://github.com/acme/web/pull/7", github, None),
            title,
            IssueLookupResult::Unavailable,
            None,
        ),
        (
            link(
                "https://linear.app/a/issue/A-7",
                IssueTracker::Linear,
                Some("a"),
            ),
            title,
            IssueLookupResult::Unavailable,
            None,
        ),
    ] {
        let rig = printing(output);
        let adapter = GitHubIssuesAdapter::new(rig.github.clone());
        assert_eq!(adapter.get_issue(&link).unwrap().await, Ok(expected));
        let requests = rig.commands.requests.lock().unwrap();
        assert_eq!(requests.first().map(|run| run.arguments[4].as_str()), asked);
    }
}

#[tokio::test]
async fn downloads_the_images_of_a_text() {
    let http = FakeHttp::answering([HttpResponse::whole(200, Vec::new(), "bytes")]);
    let github = Arc::new(GitHubClient::new(GitHubParts {
        commands: Arc::new(FakeCommands::default()),
        http: Arc::new(http),
        clock: Arc::new(FixedClock(NOW)),
        reports: Arc::new(RecordedReports::default()),
    }));
    let text = "![a](https://example.com/a.png)";
    let downloads = GitHubProjectsAdapter::new(github)
        .download_images(text)
        .await
        .unwrap();
    assert_eq!(downloads.attachments[0].filename, "a.png");
    assert_eq!(
        (downloads.attachments.len(), downloads.skipped_count),
        (1, 0)
    );
}

/// Each question the connect dialog asks says what to install when `gh` is not there.
#[tokio::test]
async fn says_to_install_gh_when_it_is_not_there() {
    let rig = rig(None);
    let told = rig.github.sign_in_problem().await.unwrap();
    assert_eq!(
        told,
        "gh CLI not found. Install it from https://cli.github.com"
    );
    let told = rig.github.project_scope_problem().await.unwrap();
    assert_eq!(told, "gh CLI not found");
}

#[tokio::test]
async fn downloads_the_images_of_a_text_of_an_issue() {
    let http = FakeHttp::answering([HttpResponse::whole(200, Vec::new(), "bytes")]);
    let github = Arc::new(GitHubClient::new(GitHubParts {
        commands: Arc::new(FakeCommands::default()),
        http: Arc::new(http),
        clock: Arc::new(FixedClock(NOW)),
        reports: Arc::new(RecordedReports::default()),
    }));
    let downloads = GitHubIssuesAdapter::new(github)
        .download_images("![a](https://example.com/a.png)")
        .await
        .unwrap();
    assert_eq!(downloads.attachments[0].filename, "a.png");
}

/// A cause that repeats is written to the log once. An old one makes room, so the list cannot grow without end.
#[test]
fn warns_of_a_cause_once_until_many_others_have_come() {
    let causes = super::client::WarnedCauses::default();
    assert!(causes.is_new("first"));
    assert!(!causes.is_new("first"));
    for other in 0..32 {
        assert!(causes.is_new(&format!("other {other}")));
    }
    assert!(causes.is_new("first"));
    assert!(!causes.is_new("other 31"));
}

/// The second failure of the same kind is not written to the log again, and still answers that nothing is known.
#[tokio::test]
async fn knows_no_bypass_however_often_it_cannot_be_read() {
    let answers = ["no json", "no json"].map(|text| Answer::Printed(text.to_owned()));
    let rig = rig(Some(answers.into()));
    let log = kangentic_port_fixtures::Log::listen();
    for _ in 0..2 {
        let place = GhPlace::Checkout("/repo");
        assert!(rig.github.resolve_merge_bypass(place, 7).await.is_none());
    }
    let named = ["WARN", "merge bypass probe failed for PR #7"];
    assert_eq!(log.assert_says(&named, &[]), 1);
}
