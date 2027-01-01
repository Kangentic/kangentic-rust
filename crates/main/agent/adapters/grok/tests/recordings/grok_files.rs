//! What the app reads and writes in Grok's files: `record/grok-files.ts`.

use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_grok::*;
use kangentic_agent_grok::{AnswerOptions, Retrieval, SpawnCommandOptions, TranscriptSource};
use kangentic_agent_launch::answer::AnswerStreamEvent;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{PermissionMode, SubmissionContext};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::time::Instant;

use crate::computer::{
    Computer, LIMITS, LINUX, Printed, Record, WINDOWS, place_of, stored_place_of,
};
use crate::fake_disk::FakeDisk;
use crate::inputs::{
    Launch, files_without_programs, first_page, page_summary, pages_of, session_of, waits_since,
    with_recorded_session, without_programs,
};
use crate::outside::{answered, logged};
use crate::{each_case, finish, finish_paused};

const CLI: &str = "/usr/bin/grok";
const FILE: &str = "/home/dev/.grok/sessions/%2Fp/c-1/chat_history.jsonl";

fn grok_on(computer: &Computer) -> GrokAdapter {
    GrokAdapter::new(computer.services())
}

#[test]
fn reads_a_conversation() {
    each_case("grok-transcript", |case| {
        let machine = Computer::of(LINUX, case).machine;
        let most = case.argument::<Option<u64>>(1);
        let most = most.unwrap_or(LIMITS.parse_window_bytes);
        case.assert_returns(&parse_grok_transcript(&machine, "c-1", "/p", None, most));
    });
    each_case("grok-transcript-windows", |case| {
        let machine = Computer::of(LINUX, case).machine;
        let windows: Vec<(u64, u64)> = case.argument(1);
        let read =
            |(start, bytes)| parse_grok_transcript_window(&machine, "c-1", FILE, start, bytes);
        case.assert_returns(&windows.into_iter().map(read).collect::<Vec<_>>());
    });
    each_case("grok-transcript-pages", |case| {
        let machine = Computer::of(LINUX, case).machine;
        let read = |request: &_| read_grok_transcript_page(&machine, "c-1", FILE, request);
        case.assert_returns(&pages_of(case, 1, read));
    });
}

fn check_reads(case: &Case, platform: Platform) {
    let adapter = grok_on(&Computer::of(platform, case));
    let [id, cwd]: [String; 2] = [0, 1].map(|index| case.argument(index));
    let place = place_of(case, 2);
    let place = place.as_ref();
    let parsed = adapter.parse_transcript(&id, &cwd, place);
    let window = adapter.parse_transcript_window(&id, &cwd, 0, 1500, place);
    let source = TranscriptSource {
        transcript_path: None,
        agent_session_id: Some(&id),
        cwd: Some(&cwd),
        place,
    };
    let without_id = TranscriptSource {
        agent_session_id: None,
        ..source
    };
    let without_folder = TranscriptSource {
        cwd: None,
        ..source
    };
    case.assert_returns(&json!({
        "located": adapter.locate_session_history_file(&id, &cwd, place),
        "parsed": [json!(parsed.source_path), json!(parsed.entries.len())],
        "window": [
            json!(window.source_path),
            json!(window.entries.len()),
            json!(window.next_byte_offset),
            json!(window.total_bytes),
            json!(window.first_byte_offset),
            json!(window.end_byte),
        ],
        "page": page_summary(adapter.read_transcript_page(&id, &cwd, &first_page(), place)),
        "usage": adapter.transcript_usage(source),
        "counts": adapter.transcript_tool_counts(source),
        "withoutId": adapter.transcript_usage(without_id),
        "withoutFolder": adapter.transcript_usage(without_folder),
    }));
}

#[test]
fn finds_the_conversation_of_a_session() {
    each_case("grok-reads-linux", |case| check_reads(case, LINUX));
    each_case("grok-reads-win32", |case| check_reads(case, WINDOWS));
    each_case("grok-usage-file", |case| {
        let machine = Computer::of(LINUX, case).machine;
        case.assert_returns(&grok_transcript_usage(&machine, "c-1", "/p", None));
    });
}

#[test]
fn waits_for_the_file_of_a_session() {
    for (fixture, platform, cwd) in [
        ("grok-locate-linux", LINUX, "/shop/App"),
        ("grok-locate-win32", WINDOWS, r"C:\shop\App"),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            let (adapter, machine) = (grok_on(&computer), computer.machine);
            let (id, place) = (case.argument::<String>(0), stored_place_of(case, 1));
            let attempts: Option<u32> = case.argument(2);
            let (located, waits) = finish_paused(async {
                let started = Instant::now();
                let located = match attempts {
                    None => {
                        adapter
                            .locate_new_session_history(&id, cwd, place.as_ref())
                            .await
                    }
                    _ => {
                        locate_grok_updates_file(&machine, &id, cwd, place.as_ref(), attempts).await
                    }
                };
                (located, waits_since(started))
            });
            case.assert_returns(&json!({ "result": located, "waits": waits }));
        });
    }
}

#[test]
fn sees_that_a_typed_text_became_a_message() {
    each_case("grok-submitted", |case| {
        let adapter = grok_on(&Computer::of(LINUX, case));
        case.assert_returns(&adapter.is_command_submitted(&case.argument::<SubmissionContext>(1)));
    });
    each_case("grok-submitted-win32", |case| {
        let adapter = grok_on(&Computer::of(WINDOWS, case));
        case.assert_returns(&adapter.is_command_submitted(&case.argument::<SubmissionContext>(1)));
    });
}

/// The command, and with it the files of the folder.
#[test]
fn builds_the_command_of_a_launch() {
    for (fixture, platform) in [
        ("grok-command-linux", LINUX),
        ("grok-command-win32", WINDOWS),
        ("grok-session-linux", LINUX),
        ("grok-session-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            let mut options = case.argument::<Launch>(0).options(CLI);
            let place = place_of(case, 1);
            options.cli_target = place.map(|place| CliTarget::new(place, "/home/dev/my bin/grok"));
            let adapter = grok_on(&computer);
            let (command, lines) = logged(|| adapter.build_command(&options).unwrap());
            case.assert_returns(&json!({
                "result": {
                    "command": without_programs(&command, platform),
                    "env": adapter.build_env(&options),
                },
                "lines": lines,
            }));
            case.assert_files(&files_without_programs(&computer));
        });
    }
}

#[test]
fn keeps_the_config_of_the_user() {
    each_case("grok-mcp-file", |case| {
        let computer = Computer::of(LINUX, case);
        let steps: Vec<String> = case.argument(1);
        let (_, lines) = logged(|| {
            for step in &steps {
                let block = match step.as_str() {
                    "url" => GrokMcpBlock::Url,
                    "bridge" => GrokMcpBlock::Bridge,
                    _ => {
                        remove_grok_mcp_config(&*computer.disk, LINUX, "/p");
                        continue;
                    }
                };
                write_grok_mcp_config(&*computer.disk, LINUX, "/p", block);
            }
        });
        case.assert_returns(&json!({ "lines": lines }));
        case.assert_files(&computer.disk.files());
    });
}

/// `Step` of the recording.
#[derive(Deserialize)]
#[serde(untagged)]
enum Step {
    Start {
        start: String,
        cwd: String,
        #[serde(default)]
        mcp: bool,
    },
    Write {
        write: String,
        text: String,
    },
    End {
        end: Option<String>,
        cwd: String,
    },
}

fn launch(id: String, cwd: &str, has_server: bool) -> SpawnCommandOptions {
    let mut options = SpawnCommandOptions::new(CLI, cwd, PermissionMode::Default);
    if has_server {
        options.mcp_server_enabled = Some(true);
        options.mcp_server_url = Some("http://127.0.0.1:4100/mcp/p/s".to_owned());
        options.mcp_server_token = Some("secret".to_owned());
    } else {
        options.events_output_path = Some(format!("/p/.kangentic/sessions/{id}/events.jsonl"));
    }
    options.pty_session_id = Some(id);
    options
}

#[test]
fn keeps_the_hooks_while_a_session_of_the_folder_runs() {
    each_case("grok-session-life", |case| {
        let computer = Computer::of(LINUX, case);
        let adapter = grok_on(&computer);
        let (_, lines) = logged(|| {
            for step in case.argument::<Vec<Step>>(0) {
                match step {
                    Step::Start { start, cwd, mcp } => {
                        adapter.build_command(&launch(start, &cwd, mcp)).unwrap();
                    }
                    Step::Write { write, text } => computer.disk.put(&write, text),
                    Step::End { end, cwd } => adapter.remove_hooks(&cwd, end.as_deref()),
                }
            }
        });
        case.assert_returns(&json!({ "lines": lines }));
        case.assert_files(&files_without_programs(&computer));
    });
}

/// Whether the case is about the root of a drive with no name. Node takes the drive of the working folder for it, and
/// only Windows has one.
fn needs_a_drive(platform: Platform, case: &Case) -> bool {
    let content: Option<String> = case.argument(2);
    let names_the_root = content.is_some_and(|content| content.contains("[folders.'/']"));
    platform.is_windows() && names_the_root && place_of(case, 1).is_none() && !cfg!(windows)
}

#[test]
fn trusts_the_folder_of_a_task() {
    kangentic_port_fixtures::work_on_the_drive_of_the_recorder();
    for (fixture, platform) in [
        ("grok-trust-ensure-linux", LINUX),
        ("grok-trust-ensure-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            if needs_a_drive(platform, case) {
                return;
            }
            let computer = Computer::of(platform, case);
            let (folder, place) = (case.argument::<String>(0), place_of(case, 1));
            finish(grok_on(&computer).ensure_trust(&folder, place.as_ref()));
            case.assert_files(&computer.disk.files());
        });
    }
    for (fixture, platform) in [
        ("grok-trust-remove-linux", LINUX),
        ("grok-trust-remove-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            if needs_a_drive(platform, case) {
                return;
            }
            let computer = Computer::of(platform, case);
            let (folder, place) = (case.argument::<String>(0), place_of(case, 1));
            grok_on(&computer).on_worktree_removed(&folder, place.as_ref());
            case.assert_files(&computer.disk.files());
        });
    }
    for (fixture, platform) in [
        ("grok-trusted-linux", LINUX),
        ("grok-trusted-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            if needs_a_drive(platform, case) {
                return;
            }
            let computer = Computer::of(platform, case);
            let (folder, place) = (case.argument::<String>(0), place_of(case, 1));
            let trust = GrokTrust::new(computer.machine.clone());
            case.assert_returns(&(
                trust.is_trusted(&folder, place.as_ref()),
                grok_on(&computer).kangentic_mcp_blocked_reason(&folder, place.as_ref()),
            ));
        });
    }
}

#[test]
fn follows_a_project_that_moved() {
    for (fixture, platform) in [
        ("grok-relocate-linux", LINUX),
        ("grok-relocate-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            let [before, after]: [String; 2] = [0, 1].map(|index| case.argument(index));
            let (_, lines) = logged(|| grok_on(&computer).on_project_relocated(&before, &after));
            case.assert_returns(&json!({ "lines": lines }));
            case.assert_files(&computer.disk.files());
        });
    }
}

/// A computer whose programs all give the answer of the case.
fn computer_that_answers(platform: Platform, case: &Case, index: usize) -> Computer {
    let answer: Value = case.argument(index);
    Computer::with_programs(platform, FakeDisk::of(case), move |_| answered(&answer))
}

#[test]
fn asks_the_cli_what_it_can_do() {
    for (fixture, platform) in [
        ("grok-discover-linux", LINUX),
        ("grok-discover-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = computer_that_answers(platform, case, 1);
            let adapter = grok_on(&computer);
            let mut answers = Vec::new();
            for call in case.argument::<Vec<String>>(2) {
                let (cli_path, is_forced) = call
                    .strip_suffix('!')
                    .map_or((&*call, false), |path| (path, true));
                answers.push(finish(adapter.discover_capabilities(cli_path, is_forced)));
            }
            case.assert_returns(&json!({ "result": answers, "asked": computer.runs.asked() }));
        });
    }
}

#[test]
fn asks_the_cli_whether_somebody_is_signed_in() {
    for (fixture, platform) in [("grok-probe-linux", LINUX), ("grok-probe-win32", WINDOWS)] {
        each_case(fixture, |case| {
            let computer = computer_that_answers(platform, case, 0);
            let result = finish(grok_on(&computer).probe_auth(&case.argument::<String>(1)));
            case.assert_returns(&json!({ "result": result, "asked": computer.runs.asked() }));
        });
    }
}

/// `Asked` of the recording.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    model: Option<String>,
    effort: Option<String>,
    #[serde(default)]
    searches: bool,
    #[serde(default)]
    listens: bool,
    run_directory: Option<String>,
    #[serde(default)]
    in_distro: bool,
}

/// Asks as the recording does, and compares all there is to see. The session of the run has to be gone after it.
fn check_answer(case: &Case) {
    let asked: Asked = case.argument(0);
    let (platform, cli, cwd, home, folder) = if asked.in_distro {
        let cli = r"\\wsl.localhost\Ubuntu\usr\bin\grok";
        let home = "//wsl.localhost/Ubuntu/home/dev";
        (
            WINDOWS,
            cli,
            r"C:\answers",
            home,
            "%2Fmnt%2Fc%2Fanswers-wsl-Ubuntu",
        )
    } else {
        (LINUX, CLI, "/answers", "/home/dev", "%2Fanswers")
    };
    let computer = Computer::of(platform, case);
    let disk = Arc::clone(&computer.disk);
    let at_start = move |_: &[String], own: Record| {
        for id in ["01a00b63-e666-71b3-8a30-a1829680cfdc", "other", "a b"] {
            disk.put(&format!("{home}/.grok/sessions/{folder}/{id}/x"), "x");
        }
        let mut prompts: Vec<_> = disk.files().into_iter().collect();
        prompts.retain(|(path, _)| path.ends_with("kangentic-prompt.md"));
        Record::from_iter([
            ("own".to_owned(), Value::Object(own)),
            ("prompts".to_owned(), json!(prompts)),
        ])
    };
    let started = computer.print_from_cli_with(case.argument::<Printed>(1), at_start);
    let events: Arc<Mutex<Vec<AnswerStreamEvent>>> = Arc::default();
    let heard = Arc::clone(&events);
    let options = AnswerOptions {
        model: asked.model,
        effort: asked.effort,
        retrieval: asked.searches.then(|| Retrieval {
            url: "http://127.0.0.1:4100/mcp/p/answer-1".to_owned(),
            token: "secret".to_owned(),
        }),
        on_event: asked
            .listens
            .then(|| Box::new(move |event| heard.lock().unwrap().push(event)) as _),
        run_directory: asked.run_directory,
    };
    let answer = finish(grok_on(&computer).answer_from_context("Why?\n", cli, cwd, options));
    let events = std::mem::take(&mut *events.lock().unwrap());
    let result = match answer {
        Ok(answer) => json!({ "answer": answer, "events": events }),
        Err(error) => json!({ "failed": error.to_string(), "events": events }),
    };
    let mut seen = json!({ "result": result, "started": started.noted() });
    let relays = computer.relays.noted();
    if asked.in_distro {
        seen["relays"] = json!(relays);
    } else {
        assert!(
            relays.is_empty(),
            "a run on this computer needs no relay: {relays:?}"
        );
    }
    case.assert_returns(&seen);
    case.assert_files(&computer.disk.files());
}

#[test]
fn answers_a_question() {
    each_case("grok-ask", check_answer);
    each_case("grok-ask-distro", check_answer);
}

#[test]
fn names_a_task() {
    each_case("grok-summarize", |case| {
        check_name(case, LINUX, CLI, "/p", "/home/dev/.grok/sessions/%2Fp");
    });
    each_case("grok-summarize-distro", |case| {
        let sessions = "//wsl.localhost/Ubuntu/home/dev/.grok/sessions/%2Fmnt%2Fc%2Fshop";
        let cli = r"\\wsl.localhost\Ubuntu\usr\bin\grok";
        check_name(case, WINDOWS, cli, r"C:\shop", sessions);
    });
}

/// Names a task as the recording does. The session of the run has to be gone from `sessions` after it.
fn check_name(case: &Case, platform: Platform, cli: &str, cwd: &str, sessions: &str) {
    let computer = Computer::of(platform, case);
    let disk = Arc::clone(&computer.disk);
    let sessions = sessions.to_owned();
    let at_start = move |arguments: &[String], _| {
        for id in [session_of(arguments, "-s"), "other"] {
            disk.put(&format!("{sessions}/{id}/x"), "x");
        }
        Map::new()
    };
    let started = computer.print_from_cli_with(case.argument::<Printed>(1), at_start);
    let options = AnswerOptions {
        model: case.argument(2),
        effort: case.argument(3),
        ..AnswerOptions::default()
    };
    let prompt: String = case.argument(0);
    let title = finish(grok_on(&computer).summarize(&prompt, cli, cwd, options));
    let result = match title {
        Ok(title) => json!({ "title": title }),
        Err(error) => json!({ "failed": error.to_string() }),
    };
    case.assert_returns(
        &json!({ "result": result, "started": with_recorded_session(&started, "-s") }),
    );
    case.assert_files(&computer.disk.files());
}
