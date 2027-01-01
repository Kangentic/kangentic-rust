//! What is read out of Claude's conversations and its terminal.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Duration;

use jiff::tz::TimeZone;
use kangentic_agent_claude::claude::transcript::transcript_locator::ClaudeTranscriptQuery;
use kangentic_agent_claude_sessions::claude::history_view::*;
use kangentic_agent_claude_sessions::claude::permission_rejection_transcript::report_rejected_prompt_tools;
use kangentic_agent_claude_sessions::claude::queued_user_messages::*;
use kangentic_agent_claude_sessions::claude::session_history_parser::*;
use kangentic_agent_claude_sessions::claude::startup_failure::*;
use kangentic_agent_claude_sessions::claude::subscription_fallback::*;
use kangentic_agent_claude_sessions::claude::tool_results_written::*;
use kangentic_agent_claude_sessions::claude::transcript_cleanup::clean_claude_transcript;
use kangentic_agent_common::shared::child_env::Environment;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::bench::variables;
use crate::computer::Computer;
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::load;

const MISSING_ID: &str = "2451ea6b-0035-47a3-bf0c-d2371074312c";
const TRANSCRIPT: &str = "/home/dev/.claude/projects/-repo/c-1.jsonl";

#[test]
fn cleans_a_terminal() {
    for case in load("claude-cleanup") {
        case.assert_returns(&clean_claude_transcript(&case.argument::<String>(0)));
    }
    for case in load("claude-history-view") {
        case.assert_returns(&is_claude_history_view_showing(
            &case.argument::<Vec<String>>(0),
        ));
    }
    for case in load("claude-parser-constants") {
        case.assert_returns(&(
            QUEUED_READ_MAX_BYTES,
            TOOL_RESULTS_FIRST_WINDOW_BYTES,
            TOOL_RESULTS_WINDOW_BYTES,
            CLAUDE_HISTORY_TOGGLE_KEYS,
            CLAUDE_HISTORY_WRITE_OUT_KEYS,
        ));
    }
}

#[test]
fn reads_how_full_the_context_is() {
    for case in load("claude-history-usage") {
        let usage = parse_claude_session_history(&case.argument::<String>(0));
        case.assert_returns(&json!({ "usage": usage, "events": [], "activity": null }));
    }
}

#[test]
fn reads_what_was_typed_while_claude_was_busy() {
    for case in load("claude-queued-messages") {
        let line: Map<String, Value> = case.argument(0);
        case.assert_returns(&queued_human_message_of(&line, &TimeZone::UTC));
    }
    for case in load("claude-queued-reads") {
        let disk = FakeDisk::of(&case);
        let path: Option<String> = case.argument(0);
        let start = case.argument(1);
        let read = read_claude_queued_user_messages(&disk, path.as_deref(), start, &TimeZone::UTC);
        case.assert_returns(&read);
    }
    // More than one read takes, and none of it is a line that counts.
    let disk = FakeDisk::default();
    let limit = usize::try_from(QUEUED_READ_MAX_BYTES).unwrap();
    for (length, expected) in [(limit, Some(Vec::new())), (limit + 1, None)] {
        disk.put("/s/long.jsonl", vec![b'x'; length]);
        let read =
            read_claude_queued_user_messages(&disk, Some("/s/long.jsonl"), 0, &TimeZone::UTC);
        assert_eq!(read, expected);
    }
}

#[test]
fn knows_whether_every_result_is_written() {
    for case in load("claude-tool-results") {
        let lines: Vec<String> = case.argument(0);
        let lines = lines.iter().map(String::as_str);
        case.assert_returns(&tool_results_written_in(lines, &case.argument::<String>(1)));
    }
    for case in load("claude-tool-result-files") {
        let disk = FakeDisk::of(&case);
        let (path, id): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&read_tool_results_written(&disk, &path, &id));
    }
}

#[test]
fn names_why_claude_did_not_start() {
    let captures = include_str!("../../../../../../../../tests/fixtures/conpty-cmd-failures.json");
    let captures: Value = serde_json::from_str(captures).unwrap();
    let cases = [load("claude-endings"), load("newer/claude-new-screens")];
    for case in cases.iter().flatten() {
        let output: String = case.argument(0);
        case.assert_returns(&(
            describe_claude_startup_failure(&output),
            claude_names_missing_conversation(&output, MISSING_ID),
            claude_names_missing_conversation(&output, captures["resumedId"].as_str().unwrap()),
            identify_claude_user_setup_failure(&output),
            claude_names_startup_screen(&output),
            claude_prompt_holding_keys(&output),
        ));
    }
}

/// `Refused` of `fixtures/record/claude-parsers.ts`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Refused {
    files: BTreeMap<String, String>,
    tool_ids: Option<Vec<String>>,
    since_ms: Option<i64>,
    #[serde(default)]
    seconds: i64,
    transcript_path: Option<String>,
}

#[test]
fn finds_the_calls_that_were_refused() {
    let mut found = 0;
    for case in load("claude-rejections") {
        let refused: Refused = case.argument(0);
        let disk = FakeDisk::default();
        for (path, text) in &refused.files {
            disk.put_at(path, text, RECORDED_AT_MS + refused.seconds * 1000, 1);
        }
        let computer = Computer::linux(disk);
        computer.clock.set(RECORDED_AT_MS + 60_000);
        let query = ClaudeTranscriptQuery::new("c-1", "/repo").reported(refused.transcript_path);
        let rejected = report_rejected_prompt_tools(
            &computer.machine,
            &computer.locator,
            &query,
            &refused.tool_ids.unwrap_or_else(|| vec!["a".to_owned()]),
            refused.since_ms.unwrap_or(RECORDED_AT_MS),
        );
        found += rejected.len();
        case.assert_returns(&rejected);
    }
    assert!(found > 0);
    // Nothing is written yet.
    let computer = Computer::linux(FakeDisk::default());
    let query = ClaudeTranscriptQuery::new("c-1", "/repo");
    let ids = ["a".to_owned()];
    let rejected =
        report_rejected_prompt_tools(&computer.machine, &computer.locator, &query, &ids, 0);
    assert_eq!(rejected, Vec::<String>::new());
}

/// The cases are those of `claude-session-history-parser.test.ts`.
#[tokio::test(start_paused = true)]
async fn waits_a_minute_for_a_conversation() {
    let computer = Computer::linux(FakeDisk::default());
    let query = ClaudeTranscriptQuery::new("c-1", "/repo");
    let started = tokio::time::Instant::now();
    let locate = locate_claude_session_history(&computer.locator, &query);
    assert_eq!(locate.await, None);
    assert_eq!(started.elapsed(), Duration::from_secs(60));

    let started = tokio::time::Instant::now();
    let write = async {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        computer.disk.put(TRANSCRIPT, "{}\n");
    };
    let locate = locate_claude_session_history(&computer.locator, &query);
    let (found, ()) = tokio::join!(locate, write);
    assert_eq!(found.as_deref(), Some(TRANSCRIPT));
    assert_eq!(started.elapsed(), Duration::from_millis(1500));

    let locate = locate_claude_session_history(&computer.locator, &query);
    assert_eq!(locate.await.as_deref(), Some(TRANSCRIPT));
    assert_eq!(started.elapsed(), Duration::from_millis(1500));
}

const REFUSAL: &str = "Invalid API key · Fix external API key";

/// Runs that fail with these messages, then one that answers. What came of it, and what each run had to leave out.
async fn runs(
    environment: &Environment,
    failures: &[&'static str],
    may_run_again: bool,
) -> (Result<&'static str, &'static str>, Vec<Vec<String>>) {
    let left_out = RefCell::new(Vec::new());
    let run = async |names| {
        let mut left_out = left_out.borrow_mut();
        left_out.push(names);
        failures
            .get(left_out.len() - 1)
            .map_or(Ok("done"), |&failure| Err(failure))
    };
    let answer = run_with_subscription_fallback(environment, run, || may_run_again).await;
    (answer, left_out.into_inner())
}

/// The runs are those of `claude-subscription-fallback.test.ts`.
#[tokio::test]
async fn runs_again_on_the_stored_login() {
    for case in load("claude-credentials") {
        let environment: Environment = case.argument(0);
        let names = inherited_credential_names(&environment);
        case.assert_returns(&(&names, without_external_credential(&names)));
    }
    for case in load("claude-key-rejections") {
        case.assert_returns(&is_external_key_rejection(&case.argument::<String>(0)));
    }
    let key = ("ANTHROPIC_API_KEY", "sk-ant-stale");
    let with_key = variables([key]);
    let without: Vec<String> = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"]
        .map(str::to_owned)
        .into();
    let once = vec![Vec::new()];
    let twice = vec![Vec::new(), without];
    assert_eq!(runs(&with_key, &[], true).await, (Ok("done"), once.clone()));
    assert_eq!(
        runs(&with_key, &[REFUSAL], true).await,
        (Ok("done"), twice.clone())
    );
    // A user with no login gets the reason of the second run.
    let not_signed_in = "Not logged in · Please run /login";
    let answer = runs(&with_key, &[REFUSAL, not_signed_in], true).await;
    assert_eq!(answer, (Err(not_signed_in), twice.clone()));
    let answer = runs(&with_key, &[REFUSAL, REFUSAL], true).await;
    assert_eq!(answer, (Err(REFUSAL), twice));

    let timed_out = "the agent timed out";
    assert_eq!(
        runs(&with_key, &[timed_out], true).await,
        (Err(timed_out), once.clone())
    );
    assert_eq!(
        runs(&with_key, &[REFUSAL], false).await,
        (Err(REFUSAL), once.clone())
    );
    for environment in [
        variables([]),
        variables([("ANTHROPIC_AUTH_TOKEN", "token")]),
        variables([key, ("ANTHROPIC_BASE_URL", "https://example.invalid")]),
    ] {
        assert_eq!(
            runs(&environment, &[REFUSAL], true).await,
            (Err(REFUSAL), once.clone())
        );
    }
}
