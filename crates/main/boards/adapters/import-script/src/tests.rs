//! Compares what becomes of a script's output with the original. No script runs: a fake one prints.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::tz::TimeZone;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::ImportFetchInput;
use serde_json::{Value, json};

use super::adapter::first_line_of;
use super::parse_output::parse_script_output;
use super::runner::{
    OUTPUT_TOO_LARGE, ScriptRun, TIME_LIMIT, run_local, run_on_host, stderr_tail_lines,
};
use super::*;
use crate::error::BoardError;
use crate::fake_scripts::FakeScripts;
use crate::js_date::parse_date;
use crate::shared::adapter::{BoardAdapter, FindImported, SourceProject};
use crate::testing::{FixedClock, outcome, to_json};

fn closed(code: i64) -> ScriptEvent {
    ScriptEvent::Closed {
        code: Some(code),
        by_signal: false,
    }
}

fn printed(text: &str) -> ScriptEvent {
    ScriptEvent::Stdout(text.as_bytes().to_vec())
}

fn doing(events: impl IntoIterator<Item = ScriptEvent>) -> FakeScripts {
    FakeScripts {
        runs: Mutex::new([events.into_iter().collect()].into()),
        ..FakeScripts::default()
    }
}

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

#[test]
fn reads_output_as_the_original_does() {
    for case in cases("script-output") {
        let parsed = parse_script_output(&case.argument::<String>(0), &TimeZone::UTC);
        case.assert_returns(&outcome(parsed.map(to_json)));
    }
    for case in cases("script-output-halves") {
        let parsed = parse_script_output(&case.argument::<String>(0), &TimeZone::UTC);
        case.assert_returns(&outcome(parsed.map(to_json)));
    }
    for case in cases("script-stderr") {
        case.assert_returns(&stderr_tail_lines(&case.argument::<String>(0)));
    }
    for case in cases("script-label") {
        let script: String = case.argument(0);
        case.assert_returns(&first_line_of(&script));
        assert_eq!((URL_PARSER.build_label)(&script), first_line_of(&script));
    }
}

/// A recorded result as a run on this computer, or on a host for what only a host answers.
fn play(scripts: &mut FakeScripts, results: &[Value]) {
    scripts.is_remote = results.iter().any(|result| {
        result["code"].is_null() && result["timedOut"] == false || !result["error"].is_null()
    });
    for result in results {
        let text = |key: &str| result[key].as_str().map(str::to_owned);
        if result["startFailed"] == true {
            scripts.is_remote = false;
            let error = text("error").unwrap();
            scripts
                .runs
                .get_mut()
                .unwrap()
                .push_back(vec![ScriptEvent::Failed(error)]);
        } else if scripts.is_remote {
            let answer = HostCommandResult {
                code: result["code"].as_i64(),
                stdout: text("stdout").unwrap(),
                stderr: text("stderr"),
                timed_out: result["timedOut"] == true,
                error: text("error"),
            };
            scripts.answers.get_mut().unwrap().push_back(Ok(answer));
        } else {
            let mut events = vec![
                printed(&text("stdout").unwrap()),
                ScriptEvent::Stderr(text("stderr").unwrap_or_default().into_bytes()),
            ];
            events.extend(result["code"].as_i64().map(closed));
            scripts.runs.get_mut().unwrap().push_back(events);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn runs_a_script_as_the_original_does() {
    for case in cases("script-runs") {
        let mut scripts = FakeScripts::default();
        play(
            &mut scripts,
            case.raw_argument(1).unwrap().as_array().unwrap(),
        );
        let scripts = Arc::new(scripts);
        let now = parse_date("2026-11-17T12:00:00.000Z", &TimeZone::UTC).unwrap();
        let clock = Arc::new(FixedClock(now));
        let adapter = ImportScriptAdapter::new(scripts.clone(), scripts.clone(), clock);
        let mut outcomes = Vec::new();
        for step in case.raw_argument(0).unwrap().as_array().unwrap() {
            let repository = step[1].as_str().unwrap();
            let project = step[2].as_str().map(|path| SourceProject {
                path: path.to_owned(),
            });
            let done = if step[0] == "ids" {
                let ids = adapter.list_external_ids(adapter.id(), repository, project.as_ref());
                ids.unwrap().await.map(to_json)
            } else {
                let page = step[3].as_u64().unwrap_or(1);
                let input = json!({ "source": "script", "repository": repository, "page": page, "perPage": 100 });
                let input: ImportFetchInput = serde_json::from_value(input).unwrap();
                let find: FindImported = Arc::new(|_, _| Ok(HashSet::from(["b".to_owned()])));
                adapter
                    .fetch(&input, find, project.as_ref())
                    .await
                    .map(to_json)
            };
            outcomes.push(outcome(done));
        }
        let runs = scripts.started.lock().unwrap().len() + scripts.commands.lock().unwrap().len();
        case.assert_returns(&json!({ "outcomes": outcomes, "runs": runs }));
    }
}

/// From `import-script-runner.test.ts`, as are the next ones. The real programs of that file are fakes here.
#[tokio::test(start_paused = true)]
async fn collects_what_a_script_prints() {
    let scripts = doing([
        printed("[{\"id\":\"caf"),
        printed("\"}]"),
        ScriptEvent::Stderr(b"boom\n".to_vec()),
        closed(3),
    ]);
    let run = run_local(&scripts, "node list.js", "/p").await.unwrap();
    let expected = ScriptRun::Ended {
        code: Some(3),
        stdout: "[{\"id\":\"caf\"}]".to_owned(),
        stderr: "boom\n".to_owned(),
    };
    assert_eq!(run, expected);
    let started = scripts.started.lock().unwrap().remove(0);
    assert_eq!(
        started,
        (
            scripts.invocation("/bin/zsh", "node list.js"),
            "/p".to_owned()
        )
    );
    assert_eq!(*scripts.stopped.lock().unwrap(), 0);
}

#[tokio::test(start_paused = true)]
async fn joins_a_letter_that_came_in_two_pieces() {
    let [first, second] = "\u{e9}".as_bytes() else {
        unreachable!()
    };
    let scripts = doing([
        ScriptEvent::Stdout(vec![*first]),
        ScriptEvent::Stdout(vec![*second]),
        ScriptEvent::Closed {
            code: None,
            by_signal: true,
        },
    ]);
    let run = run_local(&scripts, "x", "/p").await.unwrap();
    let expected = ScriptRun::Ended {
        code: Some(1),
        stdout: "\u{e9}".to_owned(),
        stderr: String::new(),
    };
    assert_eq!(run, expected);
}

#[tokio::test(start_paused = true)]
async fn stops_a_script_that_prints_too_much_or_takes_too_long() {
    let limit = 256 * 1024;
    let scripts = doing([printed(&"x".repeat(limit)), printed("x"), closed(0)]);
    let run = run_local(&scripts, "x", "/p").await.unwrap();
    assert_eq!(run, ScriptRun::Refused(OUTPUT_TOO_LARGE.to_owned()));
    assert_eq!(*scripts.stopped.lock().unwrap(), 1);
    let scripts = doing([printed(&"x".repeat(limit)), closed(0)]);
    let run = run_local(&scripts, "x", "/p").await.unwrap();
    assert!(matches!(run, ScriptRun::Ended { stdout, .. } if stdout.len() == limit));

    let scripts = doing([printed("[")]);
    let begun = tokio::time::Instant::now();
    assert_eq!(
        run_local(&scripts, "x", "/p").await,
        Ok(ScriptRun::TimedOut)
    );
    assert_eq!(
        (begun.elapsed().as_secs(), *scripts.stopped.lock().unwrap()),
        (15, 1)
    );
}

#[tokio::test(start_paused = true)]
async fn keeps_only_the_end_of_the_error_stream() {
    let scripts = doing([
        ScriptEvent::Stderr("a".repeat(5000).into_bytes()),
        ScriptEvent::Stderr("b".repeat(96).into_bytes()),
        closed(1),
    ]);
    let run = run_local(&scripts, "x", "/p").await.unwrap();
    let expected = "a".repeat(4000) + &"b".repeat(96);
    assert!(matches!(run, ScriptRun::Ended { stderr, .. } if stderr == expected));
}

#[tokio::test]
async fn runs_a_script_of_a_remote_project_on_its_host() {
    let host = || HostFolder {
        host_id: "host-1".to_owned(),
        folder: "/remote/p".to_owned(),
    };
    let run = async |answer: Result<HostCommandResult, BoardError>| {
        let scripts = FakeScripts {
            answers: Mutex::new([answer].into()),
            ..FakeScripts::default()
        };
        let run = run_on_host(&scripts, host(), "node list.js").await;
        let command = scripts.commands.lock().unwrap().remove(0);
        (run, command)
    };
    let (ended, command) = run(Ok(HostCommandResult {
        code: Some(0),
        stdout: "[]".to_owned(),
        stderr: Some("warn".to_owned()),
        ..HostCommandResult::default()
    }))
    .await;
    let expected = ScriptRun::Ended {
        code: Some(0),
        stdout: "[]".to_owned(),
        stderr: "warn".to_owned(),
    };
    assert_eq!(ended, Ok(expected));
    let expected = HostCommand {
        program: "sh".to_owned(),
        arguments: vec!["-c".to_owned(), "node list.js".to_owned()],
        folder: "/remote/p".to_owned(),
        time_limit: Duration::from_secs(15),
    };
    assert_eq!(command, expected);
    assert_eq!(command.time_limit, TIME_LIMIT);

    let too_large = Ok(ScriptRun::Refused(OUTPUT_TOO_LARGE.to_owned()));
    let printed_too_much = HostCommandResult {
        stdout: "partial".to_owned(),
        error: Some("The program printed more than 8 MB, so it was stopped.".to_owned()),
        ..HostCommandResult::default()
    };
    assert_eq!(run(Ok(printed_too_much)).await.0, too_large);
    let reply = "a 300000 byte JSON body is over the 262144 byte limit";
    assert_eq!(
        run(Err(BoardError::Other(reply.to_owned()))).await.0,
        too_large
    );
    let lost = BoardError::Other("connection lost after 256 ms".to_owned());
    assert_eq!(run(Err(lost.clone())).await.0, Err(lost));

    let offline = FakeScripts {
        is_offline: true,
        ..FakeScripts::default()
    };
    let refused = run_on_host(&offline, host(), "x").await.unwrap();
    let refusal = "This project's host is not available, so the script did not run.";
    assert_eq!(refused, ScriptRun::Refused(refusal.to_owned()));
}

#[tokio::test(start_paused = true)]
async fn one_run_answers_for_five_seconds() {
    let run = |id: &str| {
        vec![
            printed(&format!("[{{\"id\":\"{id}\",\"title\":\"T\"}}]")),
            closed(0),
        ]
    };
    let scripts = Arc::new(FakeScripts {
        runs: Mutex::new([run("a"), run("b")].into()),
        ..FakeScripts::default()
    });
    let adapter = ImportScriptAdapter::new(scripts.clone(), scripts, Arc::new(FixedClock(0)));
    let project = SourceProject {
        path: "/p".to_owned(),
    };
    let ids = || {
        adapter
            .list_external_ids(adapter.id(), "x", Some(&project))
            .unwrap()
    };
    assert_eq!(ids().await.unwrap(), ["a"]);
    tokio::time::sleep(Duration::from_millis(4_999)).await;
    assert_eq!(ids().await.unwrap(), ["a"]);
    tokio::time::sleep(Duration::from_millis(2)).await;
    assert_eq!(ids().await.unwrap(), ["b"]);
}

/// A script needs nothing installed or signed in that the app could check.
#[tokio::test]
async fn is_ready_without_any_set_up() {
    let scripts = Arc::new(FakeScripts::default());
    let adapter = ImportScriptAdapter::new(scripts.clone(), scripts, Arc::new(FixedClock(0)));
    let ready = adapter.check_prerequisites(None).await.unwrap();
    assert!(ready.cli_ok && ready.auth_ok && ready.message.is_none());
}
