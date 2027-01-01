//! Compares every run of `az`, and what comes of it, with the original. Downloads and reports are from the
//! original's own tests, because a recording has neither.

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use kangentic_boards_shared::error::{BoardError, CommandCode, CommandFailure};
use kangentic_boards_shared::outside::{CommandOutput, CommandRequest};
use kangentic_boards_shared::shared::adapter::BoardAdapter;
use kangentic_boards_shared::shared::unclassified_defect::PrLookupCaller;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_domain::issue_links::ParsedIssueLink;
use kangentic_shared_types::{ExternalSource, FileAttachmentRef, Number};
use serde::Deserialize;
use serde_json::{Value, json};

use super::adapter::is_authed_download_url;
use super::*;
use crate::testing::{
    FakeCommands, FakeHttp, FixedClock, RecordedReports, already_imported, to_json,
};

/// 2026-11-17T12:00:00.000Z
const NOW: i64 = 1_794_916_800_000;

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
    clock: Arc<FixedClock>,
    commands: Arc<FakeCommands>,
    reports: Arc<RecordedReports>,
    http: Arc<FakeHttp>,
    azure: Arc<AzureDevOpsClient>,
    adapter: AzureDevOpsAdapter,
}

fn rig(answers: Option<Vec<Answer>>, http: FakeHttp, zone: &str, is_windows: bool) -> Rig {
    let commands = Arc::new(FakeCommands {
        missing: answers.is_none(),
        answers: Mutex::new(answers.into_iter().flatten().map(Into::into).collect()),
        ..FakeCommands::default()
    });
    let (reports, http) = (Arc::new(RecordedReports::default()), Arc::new(http));
    let clock = Arc::new(FixedClock {
        now: NOW.into(),
        zone: TimeZone::get(zone).unwrap(),
    });
    let parts = AzureParts {
        commands: commands.clone(),
        http: http.clone(),
        clock: clock.clone(),
        reports: reports.clone(),
    };
    let azure = Arc::new(AzureDevOpsClient::on(parts, is_windows));
    Rig {
        clock,
        commands,
        reports,
        http,
        adapter: AzureDevOpsAdapter::new(azure.clone()),
        azure,
    }
}

fn printing(output: &str) -> Rig {
    let answers = vec![Answer::Printed(output.to_owned())];
    rig(Some(answers), FakeHttp::default(), "UTC", false)
}

async fn create(azure: &AzureDevOpsClient, step: &Value) -> Value {
    let text = |index: usize| step[index].as_str().unwrap();
    let file = Path::new(text(4));
    match azure
        .create_pull_request(text(1), text(2), text(3), file)
        .await
    {
        Ok(number) => json!({ "answer": number }),
        Err(AzureCreateError::NotAsked(error)) => failed(&error),
        Err(AzureCreateError::Refused { ref output }) => {
            let message = "Azure DevOps refused to create the pull request";
            json!({ "failure": { "name": "AzPrCreateError", "message": message, "output": output } })
        }
    }
}

fn failed(error: &BoardError) -> Value {
    let is_engine_text = matches!(error.name(), "TypeError" | "SyntaxError");
    let message = if is_engine_text {
        String::new()
    } else {
        error.to_string()
    };
    json!({ "failure": { "name": error.name(), "message": message } })
}

async fn ask(rig: &Rig, step: &Value) -> Result<Value, BoardError> {
    let text = |index: usize| step[index].as_str().unwrap_or_default();
    let number = |index: usize| text(index).parse::<i64>().unwrap();
    let positive = |index: usize| u64::try_from(number(index)).unwrap_or_default();
    let (azure, adapter) = (&rig.azure, &rig.adapter);
    Ok(match text(0) {
        "byBranch" => to_json(
            azure
                .resolve_pr_by_branch(text(1), text(2), text(3), text(4), None)
                .await?,
        ),
        "byNumber" => to_json(
            azure
                .resolve_pr_by_number(text(1), positive(2), None)
                .await?,
        ),
        "byCommit" => to_json(
            azure
                .resolve_pr_by_commit(text(1), text(2), text(3), text(4), None)
                .await?,
        ),
        "prTitle" => to_json(azure.view_pull_request_title(text(1), text(2)).await?),
        "workItemTitle" => to_json(azure.view_work_item_title(text(1), text(2)).await?),
        "policies" => to_json(
            azure
                .resolve_policy_evaluations(text(1), text(2), positive(3))
                .await,
        ),
        "steps" => to_json(
            azure
                .resolve_failed_build_steps(text(1), text(2), number(3))
                .await?,
        ),
        "log" => to_json(
            azure
                .fetch_build_log(text(1), text(2), number(3), number(4))
                .await?,
        ),
        "token" => json!(azure.access_token().await?),
        "fetch" => {
            let imported: HashSet<String> = serde_json::from_value(step[2].clone()).unwrap();
            let find = already_imported(imported);
            let input = serde_json::from_value(step[1].clone()).unwrap();
            to_json(adapter.fetch(&input, find, None).await?)
        }
        "ids" => {
            let ids = adapter.list_external_ids(ExternalSource::AzureDevops, text(1), None);
            to_json(ids.unwrap().await?)
        }
        "hydrate" => {
            let issues = serde_json::from_value(step[2].clone()).unwrap();
            to_json(adapter.hydrate_for_import(text(1), issues).unwrap().await?)
        }
        "check" => to_json(adapter.check_cli(None, None).await?),
        "issue" => {
            let given = |key: &str| step[1][key].as_str().unwrap_or_default().to_owned();
            let link = ParsedIssueLink {
                tracker: serde_json::from_value(step[1]["tracker"].clone()).unwrap(),
                issue_id: given("issueId"),
                display_id: given("displayId"),
                repository: step[1]["repository"].as_str().map(str::to_owned),
                url: given("url"),
                pull_request: step[1]["pullRequest"] == true,
            };
            to_json(adapter.get_issue(&link).unwrap().await?)
        }
        method => panic!("{method}"),
    })
}

fn written(request: &CommandRequest) -> Value {
    assert_eq!(request.environment, [("KEPT".to_owned(), "yes".to_owned())]);
    json!({
        "program": request.program,
        "args": request.arguments,
        "cwd": request.folder,
        "timeout": request.time_limit.as_millis() as u64,
        "maxBuffer": Some(request.output_limit).filter(|limit| *limit != usize::MAX),
    })
}

/// Only these keep the code on the failure in the original.
fn has_server_code(step: &Value) -> bool {
    ["fetch", "token", "workItemTitle", "issue"]
        .iter()
        .any(|method| step[0] == *method)
}

async fn replay(case: &Case, zone: &str, is_windows: bool) -> Value {
    let rig = rig(case.argument(1), FakeHttp::default(), zone, is_windows);
    let mut outcomes = Vec::new();
    for step in case.raw_argument(0).unwrap().as_array().unwrap() {
        if step[0] == "create" {
            outcomes.push(create(&rig.azure, step).await);
            continue;
        }
        outcomes.push(match ask(&rig, step).await {
            Ok(answer) => json!({ "answer": answer }),
            Err(error) => {
                let mut outcome = failed(&error);
                if let Some(code) = azure_server_code(&error).filter(|_| has_server_code(step)) {
                    outcome["failure"]["serverCode"] = code.into();
                }
                outcome
            }
        });
    }
    let requests = rig.commands.requests.lock().unwrap();
    json!({ "requests": requests.iter().map(written).collect::<Vec<_>>(), "steps": outcomes })
}

/// An empty answer has a text of its own since 62d359c82, which `newer/azure-empty-answers` holds.
const EMPTY_ANSWERS: [(&str, usize); 3] = [
    ("azure-pull-requests", 6),
    ("azure-pull-requests", 68),
    ("azure-titles", 5),
];

#[tokio::test]
async fn asks_and_answers_as_the_original_does() {
    for (name, zone, is_windows) in [
        ("azure-pull-requests", "UTC", false),
        ("azure-checks", "UTC", false),
        ("azure-titles", "UTC", false),
        ("azure-import", "UTC", false),
        ("azure-windows", "UTC", true),
        ("azure-token-new-york", "America/New_York", false),
        ("newer/azure-empty-answers", "UTC", false),
    ] {
        let cases = load(env!("CARGO_MANIFEST_DIR"), name);
        for (index, case) in cases.iter().enumerate() {
            if !EMPTY_ANSWERS.contains(&(name, index)) {
                case.assert_returns(&replay(case, zone, is_windows).await);
            }
        }
    }
}

#[test]
fn reads_links_as_the_original_does() {
    let cases = |name: &str| load(env!("CARGO_MANIFEST_DIR"), name);
    for case in cases("azure-url") {
        let parsed = (URL_PARSER.parse)(&case.argument::<String>(0));
        case.assert_result(&parsed.map(|place| {
            let label = (URL_PARSER.build_label)(&place);
            (place, label)
        }));
    }
    for case in cases("azure-label") {
        case.assert_returns(&(URL_PARSER.build_label)(&case.argument::<String>(0)));
    }
    for case in cases("azure-download-url") {
        case.assert_returns(&is_authed_download_url(&case.argument::<String>(0)));
    }
}

const TOKEN: &str = r#"{ "accessToken": "token", "expiresOn": "2026-11-18 12:00:00.000000" }"#;

#[tokio::test]
async fn shows_the_token_only_to_azure_devops() {
    let urls = [
        (
            "https://dev.azure.com/myorg/_apis/wit/attachments/abc.png",
            true,
        ),
        ("https://attacker.example/x.png?ref=dev.azure.com", false),
        (
            "https://myorg.visualstudio.com/_apis/wit/attachments/abc.png",
            true,
        ),
        ("https://dev.azure.com.attacker.example/z.png", false),
        ("http://dev.azure.com/myorg/plain.png", false),
    ];
    let shown: Vec<_> = urls
        .iter()
        .map(|(_, is_shown)| is_shown.then(|| "Bearer token".to_owned()))
        .collect();
    let answers =
        || FakeHttp::answering([200, 200, 404, 200, 200].map(|status| (status, json!("bytes"))));
    let az = || Some(vec![Answer::Printed(TOKEN.to_owned())]);

    let given = rig(az(), answers(), "UTC", false);
    let text = urls.map(|(url, _)| format!("![a]({url})")).join(" ");
    let downloads = given.adapter.download_images(&text).await.unwrap();
    assert_eq!(
        (downloads.attachments.len(), downloads.skipped_count),
        (4, 1)
    );
    assert_eq!(given.http.authorizations(), shown);
    assert_eq!(given.commands.requests.lock().unwrap().len(), 1);

    let given = rig(az(), answers(), "UTC", false);
    let files = urls.map(|(url, _)| FileAttachmentRef {
        url: url.to_owned(),
        filename: "spec.pdf".to_owned(),
        size_bytes: Number::ZERO,
        external_ref: None,
    });
    let downloads = given.adapter.download_file_attachments(&files).unwrap();
    assert_eq!(downloads.await.unwrap().attachments[0].filename, "spec.pdf");
    assert_eq!(given.http.authorizations(), shown);

    // Nothing is asked of `az` when no address may have the token.
    let given = rig(None, answers(), "UTC", false);
    let downloads = given
        .adapter
        .download_file_attachments(&files[1..2])
        .unwrap();
    assert_eq!(downloads.await.unwrap().attachments.len(), 1);
    assert_eq!(given.http.authorizations(), [None]);
    assert!(given.commands.requests.lock().unwrap().is_empty());
}

/// From `azure-devops-import-fetch-failure.test.ts`.
#[tokio::test]
async fn a_download_without_a_sign_in_says_so() {
    let refused = Answer::Failed {
        message: "Command failed: az".to_owned(),
        stderr: "ERROR: Please run 'az login' to setup account.".to_owned(),
        code: None,
        exit_code: Some(1),
        killed: false,
    };
    let given = rig(Some(vec![refused]), FakeHttp::default(), "UTC", false);
    let text = "![shot](https://dev.azure.com/my-org/_apis/wit/attachments/abc?fileName=shot.png)";
    let error = given.adapter.download_images(text).await.unwrap_err();
    assert_eq!(error.name(), "AzUnavailableError");
}

#[tokio::test]
async fn looks_for_az_until_it_finds_it() {
    let missing = rig(None, FakeHttp::default(), "UTC", false);
    let both = futures_util::future::join(missing.azure.detect(), missing.azure.detect()).await;
    assert_eq!(both, (false, false));
    assert_eq!(
        *missing.commands.searches.lock().unwrap(),
        1,
        "they share the search"
    );
    assert!(!missing.azure.detect().await);
    assert_eq!(*missing.commands.searches.lock().unwrap(), 2);
    let there = printing("[]");
    let found = futures_util::future::join(there.azure.detect(), there.azure.detect()).await;
    assert_eq!(found, (true, true));
    assert_eq!(*there.commands.searches.lock().unwrap(), 1);
}

#[tokio::test(start_paused = true)]
async fn reports_output_it_cannot_read() {
    let given = printing("[{");
    let azure = &given.azure;
    let caller = Some(PrLookupCaller::RefreshPoll);
    azure
        .resolve_pr_by_branch("o", "p", "r", "b", caller)
        .await
        .unwrap_err();
    azure.resolve_pr_by_number("o", 1, None).await.unwrap_err();
    azure
        .resolve_pr_by_commit("o", "p", "r", "abcdef1", caller)
        .await
        .unwrap_err();
    azure.view_pull_request_title("o", "1").await.unwrap_err();
    azure.view_work_item_title("o", "1").await.unwrap_err();
    let taken = given.reports.taken();
    let stages: Vec<_> = taken
        .iter()
        .map(|(_, report)| report.tags[1].1.as_str())
        .collect();
    assert_eq!(
        stages,
        [
            "pr_by_branch",
            "pr_by_number",
            "pr_by_commit",
            "pr_title_by_id",
            "work_item_by_id"
        ]
    );
    for (name, report) in &taken {
        assert_eq!(*name, "SyntaxError");
        assert_eq!(report.tags[0], ("provider", "azure_devops".to_owned()));
        assert_eq!(report.detail_tags[1], ("output_length", "2".to_owned()));
    }
    assert_eq!(
        taken[0].1.detail_tags[2],
        ("caller", "refresh_poll".to_owned())
    );
    assert_eq!(taken[1].1.detail_tags[2].0, "ran_for");
    assert_eq!(taken[3].1.detail_tags.len(), 2);
}

/// From `unclassified-defect-report.test.ts`: an `az` that printed nothing did not answer. So nothing is reported, and the link stays.
#[tokio::test]
async fn an_answer_with_nothing_in_it_is_to_be_asked_again() {
    let commit = "a".repeat(40);
    for output in ["", "\n", "\r\n"] {
        let given = printing(output);
        let azure = &given.azure;
        let poll = Some(PrLookupCaller::RefreshPoll);
        let person = Some(PrLookupCaller::Person);
        let errors = [
            azure
                .resolve_pr_by_branch("o", "p", "r", "fix-the-door", None)
                .await
                .err(),
            azure.resolve_pr_by_number("o", 12, person).await.err(),
            azure.resolve_pr_by_number("o", 12, poll).await.err(),
            azure
                .resolve_pr_by_commit("o", "p", "r", &commit, None)
                .await
                .err(),
            azure.view_pull_request_title("o", "12").await.err(),
            azure.view_work_item_title("o", "12").await.err(),
        ];
        for error in errors.map(Option::unwrap) {
            assert_eq!(error.name(), "AzTransientError");
            let text = "The Azure DevOps CLI answered with nothing. Try again.";
            assert_eq!(error.to_string(), text);
        }
        assert!(given.reports.taken().is_empty());
    }
}

/// From `azure-devops-pr-resolver.test.ts`: a reason is in the log once, and 32 are remembered.
#[test]
fn warns_about_policies_once_for_each_reason() {
    let azure = printing("").azure;
    assert!(azure.is_new_policy_warning("0"));
    assert!(!azure.is_new_policy_warning("0"));
    for reason in 1..=32 {
        assert!(azure.is_new_policy_warning(&reason.to_string()));
    }
    assert!(!azure.is_new_policy_warning("32"));
    assert!(azure.is_new_policy_warning("0"));
}

#[tokio::test]
async fn keeps_ten_queries_for_a_minute() {
    let given = printing("[]");
    let ask = async |project: usize| {
        let step = json!(["fetch", { "source": "azure_devops", "repository": format!("o/{project}"), "page": 1, "perPage": 50 }, []]);
        ask(&given, &step).await.unwrap();
        given.commands.requests.lock().unwrap().len()
    };
    for project in 0..11 {
        assert_eq!(ask(project).await, project + 1);
    }
    assert_eq!(ask(1).await, 11);
    // The first one made room for the eleventh.
    assert_eq!(ask(0).await, 12);
    given.clock.now.fetch_add(59_999, Ordering::SeqCst);
    assert_eq!(ask(0).await, 12);
    given.clock.now.fetch_add(1, Ordering::SeqCst);
    assert_eq!(ask(0).await, 13);
}

/// What the import dialog shows of this board, and what a board that lacks a feature says of it.
#[tokio::test]
async fn says_of_itself_what_the_original_says() {
    let adapter = rig(None, FakeHttp::default(), "UTC", false).adapter;
    assert_eq!(
        (adapter.display_name(), adapter.icon()),
        ("Azure DevOps", "cloud")
    );
    assert!(adapter.work_item_type_is_item_type());
    assert!(adapter.keep_sign_in_alive(None).is_none());
}

/// The second failure of the same kind is not written to the log again, and still answers that nothing is known.
#[tokio::test]
async fn knows_no_policies_however_often_they_cannot_be_read() {
    let answers = ["no json", "no json"].map(|text| Answer::Printed(text.to_owned()));
    let rig = rig(Some(answers.into()), FakeHttp::default(), "UTC", false);
    let project = "11111111-1111-1111-1111-111111111111";
    let log = kangentic_port_fixtures::Log::listen();
    for _ in 0..2 {
        let read = rig
            .azure
            .resolve_policy_evaluations("https://dev.azure.com/acme", project, 7)
            .await;
        assert!(read.is_none());
    }
    let named = ["WARN", "policy evaluations unavailable for PR #7"];
    assert_eq!(log.assert_says(&named, &[]), 1);
}
