//! What the app reads and writes in Gemini's files: `record/gemini-files.ts`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, WslCliPlace};
use kangentic_agent_common::agent::wsl_distro::{NetworkingMode, WslDistroFacts};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_gemini::gemini::*;
use kangentic_agent_gemini::{
    AnswerOptions, SessionIdSearch, SpawnCommandOptions, TranscriptSource,
};
use kangentic_agent_launch::answer::AnswerStreamEvent;
use kangentic_agent_launch::conversation::CallWindow;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{PermissionMode, TranscriptEntry};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::time::Instant;

use crate::computer::{Computer, LIMITS, LINUX, Printed, WINDOWS, place_of, stored_place_of};
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::inputs::{
    Launch, files_without_programs, first_page, page_summary, pages_of, session_of, waits_since,
    with_recorded_session, without_programs,
};
use crate::outside::{answered, logged};
use crate::{each_case, finish, finish_paused};

const FILE: &str = "/s/chat.jsonl";

#[test]
fn reads_a_conversation() {
    each_case("gemini-transcript", |case| {
        let machine = Computer::of(LINUX, case).machine;
        let most = case.argument::<Option<u64>>(1);
        let most = most.unwrap_or(LIMITS.parse_window_bytes);
        case.assert_returns(&parse_gemini_transcript(&machine, "c-1", FILE, most));
    });
    each_case("gemini-transcript-new-york", |case| {
        let mut machine = Computer::of(LINUX, case).machine;
        machine.time_zone = TimeZone::get("America/New_York").unwrap();
        let most = LIMITS.parse_window_bytes;
        case.assert_returns(&parse_gemini_transcript(&machine, "c-1", FILE, most));
    });
    each_case("gemini-transcript-windows", |case| {
        let machine = Computer::of(LINUX, case).machine;
        let most = LIMITS.parse_window_bytes;
        let windows: Vec<(u64, u64)> = case.argument(1);
        // The adapter adds the path in the original.
        let read = |(start, bytes)| {
            let window = parse_gemini_transcript_window(&machine, "c-1", FILE, start, bytes, most);
            let mut window = json!(window);
            let path = window.as_object_mut().unwrap().shift_remove("sourcePath");
            assert_eq!(path, Some(json!(FILE)));
            window
        };
        case.assert_returns(&windows.into_iter().map(read).collect::<Vec<_>>());
    });
    each_case("gemini-transcript-pages", |case| {
        let machine = Computer::of(LINUX, case).machine;
        let read = |request: &_| read_gemini_transcript_page(&machine, "c-1", Some(FILE), request);
        case.assert_returns(&pages_of(case, 1, read));
    });
}

/// One set of cursors reads the file, and reads it again after each change.
#[test]
fn adds_up_what_a_chat_used() {
    each_case("gemini-totals", |case| {
        let computer = Computer::of(LINUX, case);
        let (disk, machine) = (&*computer.disk, &computer.machine);
        let cursors = GeminiUsageCursors::new();
        let path: String = case.argument(1);
        let windows: Vec<(Option<f64>, Option<f64>)> = case.argument(2);
        let read = || {
            let of_window = |&(since_ms, until_ms): &(Option<f64>, Option<f64>)| {
                let window = CallWindow { since_ms, until_ms };
                (
                    cursors.tool_counts(machine, &path, window),
                    cursors.tool_result_tokens(machine, &path, window),
                )
            };
            let windows: Vec<_> = windows.iter().map(of_window).collect();
            json!({ "usage": cursors.usage(machine, &path), "windows": windows })
        };
        let mut answers = vec![read()];
        for index in 3.. {
            let Some(text) = case.argument::<Option<String>>(index) else {
                break;
            };
            disk.put(&path, text);
            answers.push(read());
        }
        case.assert_returns(&answers);
    });
}

fn check_reads(case: &Case, platform: Platform) {
    let adapter = GeminiAdapter::new(Computer::of(platform, case).services());
    let [id, cwd]: [String; 2] = [0, 1].map(|index| case.argument(index));
    let (place, reported): (_, Option<String>) = (place_of(case, 2), case.argument(3));
    let (place, reported) = (place.as_ref(), reported.as_deref());
    let (located, waits) = finish_paused(async {
        let started = Instant::now();
        let located = adapter
            .locate_session_history_file(&id, &cwd, place, reported)
            .await;
        (located, waits_since(started))
    });

    let parsed = adapter.parse_transcript(&id, &cwd, place, reported);
    let window = adapter.parse_transcript_window(&id, &cwd, 0, 1500, place, reported);
    let page =
        page_summary(adapter.read_transcript_page(&id, &cwd, &first_page(), place, reported));
    let source = TranscriptSource {
        transcript_path: reported,
        agent_session_id: Some(&id),
        cwd: Some(&cwd),
        place,
    };
    let second = |second: f64| Some(1_790_845_200_000.0 + second * 1000.0);
    let calls = CallWindow {
        since_ms: second(5.0),
        until_ms: second(6.0),
    };
    let all = CallWindow {
        since_ms: None,
        until_ms: None,
    };
    let without_id = TranscriptSource {
        agent_session_id: None,
        place: None,
        ..source
    };
    let without_folder = TranscriptSource {
        cwd: None,
        ..source
    };
    let subagents = adapter.parse_subagent_usage(&id, &cwd, place, reported);
    case.assert_returns(&json!({
        "located": located,
        "waits": waits,
        "parsed": [json!(parsed.source_path), json!(parsed.entries.len())],
        "window": [
            json!(window.source_path),
            json!(window.entries.len()),
            json!(window.next_byte_offset),
            json!(window.total_bytes),
            json!(window.first_byte_offset),
            json!(window.end_byte),
        ],
        "page": page,
        "usage": adapter.transcript_usage(source),
        "counts": adapter.transcript_tool_counts(source, calls),
        "tokens": adapter.transcript_tool_result_tokens(source, all),
        "withoutId": adapter.transcript_usage(without_id),
        "withoutFolder": adapter.transcript_usage(without_folder),
        "subagents": [
            json!(subagents.source_path),
            json!(adapter.stat_subagent_transcripts(&id, &cwd, place, reported)),
        ],
    }));
}

#[test]
fn finds_the_conversation_of_a_session() {
    each_case("gemini-reads-linux", |case| check_reads(case, LINUX));
    each_case("gemini-reads-win32", |case| check_reads(case, WINDOWS));
}

#[test]
fn finds_the_session_of_a_launch() {
    each_case("gemini-capture", |case| {
        check_capture(case, Computer::of(LINUX, case))
    });
    each_case("gemini-capture-win32", |case| {
        check_capture(case, Computer::of(WINDOWS, case));
    });
    // Its chat was written before the launch, whatever it says of itself.
    each_case("gemini-capture-old", |case| {
        let computer = Computer::of(LINUX, case);
        for (path, text) in case.files() {
            computer.disk.put_at(path, text, RECORDED_AT_MS - 30_001, 1);
        }
        check_capture(case, computer);
    });
}

fn check_capture(case: &Case, computer: Computer) {
    let sessions = GeminiSessions::new(computer.machine);
    let cli_target = stored_place_of(case, 2);
    let is_patient = case.argument::<Option<bool>>(3).unwrap_or(false);
    let max_attempts = (!is_patient).then_some(2);
    let ((result, waits), lines) = logged(|| {
        finish_paused(async {
            let started = Instant::now();
            let search = SessionIdSearch {
                spawned_at_ms: case.argument(1),
                cwd: "/work/Shop".to_owned(),
                cli_target: cli_target.clone(),
                max_attempts,
                should_continue: None,
                claimed_session_ids: None,
            };
            let Some(id) = sessions.capture_session_id(&search).await else {
                return (json!([null, null]), waits_since(started));
            };
            let search = ChatFileSearch {
                agent_session_id: id.clone(),
                cwd: search.cwd,
                cli_target: search.cli_target,
                max_attempts,
            };
            let located = [
                sessions.locate(&search).await,
                sessions.locate(&search).await,
            ];
            (json!([id, located]), waits_since(started))
        })
    });
    case.assert_returns(&json!({ "result": { "result": result, "waits": waits }, "lines": lines }));
}

#[test]
fn proves_that_a_conversation_is_gone() {
    for (fixture, platform, cwd) in [
        ("gemini-gone", LINUX, "/work/shop"),
        ("gemini-gone-win32", WINDOWS, r"C:\work\shop"),
    ] {
        each_case(fixture, |case| {
            let adapter = GeminiAdapter::new(Computer::of(platform, case).services());
            let (reported, place): (Vec<String>, _) = (case.argument(0), place_of(case, 2));
            let id = "7d21b8e4-5a63-4f0c-b19d-3e8a2c6f4b70";
            case.assert_returns(&adapter.prove_conversation_gone(
                id,
                &reported,
                cwd,
                place.as_ref(),
            ));
        });
    }
}

/// The command, and with it the settings of a session.
#[test]
fn builds_the_command_of_a_launch() {
    for (fixture, platform) in [
        ("gemini-command-linux", LINUX),
        ("gemini-command-win32", WINDOWS),
        ("gemini-session-linux", LINUX),
        ("gemini-session-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            let mut options = case.argument::<Launch>(0).options("/usr/bin/gemini");
            let place = place_of(case, 1);
            options.cli_target =
                place.map(|place| CliTarget::new(place, "/home/dev/my bin/gemini"));
            let adapter = GeminiAdapter::new(computer.services());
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

/// `Step` of the recording.
#[derive(Deserialize)]
#[serde(untagged)]
enum Step {
    Ready {
        ready: String,
    },
    Start {
        start: String,
        cwd: String,
        root: Option<String>,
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

fn launch(id: String, cwd: &str, root: Option<String>, has_server: bool) -> SpawnCommandOptions {
    let mut options = SpawnCommandOptions::new("/usr/bin/gemini", cwd, PermissionMode::Default);
    if has_server {
        options.mcp_server_enabled = Some(true);
        options.mcp_server_url = Some("http://127.0.0.1:4100/mcp/p/s".to_owned());
        options.mcp_server_token = Some("secret".to_owned());
    } else {
        options.events_output_path = Some(format!("/p/.kangentic/sessions/{id}/events.jsonl"));
    }
    options.project_root = root;
    options.pty_session_id = Some(id);
    options
}

#[test]
fn keeps_the_hooks_while_a_session_of_the_folder_runs() {
    each_case("gemini-session-life", |case| {
        let git: String = case.argument(1);
        let answer = match git.as_str() {
            "untracked" => json!({ "exitCode": 1 }),
            "missing" => json!({ "missing": true }),
            printed => json!({ "stdout": printed }),
        };
        let computer =
            Computer::with_programs(LINUX, FakeDisk::of(case), move |_| answered(&answer));
        let adapter = GeminiAdapter::new(computer.services());
        for step in case.argument::<Vec<Step>>(0) {
            match step {
                Step::Ready { ready } => finish(adapter.ensure_trust(&ready, None)),
                Step::Start {
                    start,
                    cwd,
                    root,
                    mcp,
                } => {
                    adapter
                        .build_command(&launch(start, &cwd, root, mcp))
                        .unwrap();
                }
                Step::Write { write, text } => computer.disk.put(&write, text),
                Step::End { end, cwd } => adapter.remove_hooks(&cwd, end.as_deref()),
            }
        }
        case.assert_returns(&json!({ "asked": computer.runs.asked() }));
        case.assert_files(&files_without_programs(&computer));
    });
}

/// A line about JSON that cannot be read, without the reason, whose words are those of the JSON reader.
fn without_reason(line: &str) -> &str {
    line.find(": ").map_or(line, |end| &line[..end])
}

#[test]
fn takes_the_hooks_out_of_a_folder() {
    each_case("gemini-hooks-remove", |case| {
        let computer = Computer::of(LINUX, case);
        let hook = computer.services().hook;
        let (_, lines) = logged(|| remove_gemini_hooks(&*computer.disk, LINUX, &hook, "/p"));
        case.assert_returns(
            &lines
                .iter()
                .map(|line| without_reason(line))
                .collect::<Vec<_>>(),
        );
        case.assert_files(&computer.disk.files());
    });
}

#[test]
fn trusts_the_folder_of_a_task() {
    for (fixture, platform) in [
        ("gemini-trust-ensure-linux", LINUX),
        ("gemini-trust-ensure-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            let adapter = GeminiAdapter::new(computer.services());
            let (folder, place) = (case.argument::<String>(0), place_of(case, 1));
            finish(adapter.ensure_trust(&folder, place.as_ref()));
            case.assert_files(&computer.disk.files());
            // Git is asked whether a folder's settings are the project's, but not for a folder on a host.
            let settings = platform.join(&[&folder, ".gemini", "settings.json"]);
            computer.disk.put(&settings, "{}");
            finish(adapter.ensure_trust(&folder, place.as_ref()));
            let is_on_host = place.as_ref().is_some_and(CliPlace::is_ssh);
            assert_eq!(computer.runs.asked().is_empty(), is_on_host);
        });
    }
    for (fixture, platform) in [
        ("gemini-trust-remove-linux", LINUX),
        ("gemini-trust-remove-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            let adapter = GeminiAdapter::new(computer.services());
            adapter.on_worktree_removed(&case.argument::<String>(0), place_of(case, 1).as_ref());
            case.assert_files(&computer.disk.files());
        });
    }
}

#[test]
fn follows_a_project_that_moved() {
    for (fixture, platform) in [
        ("gemini-relocate-linux", LINUX),
        ("gemini-relocate-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            let adapter = GeminiAdapter::new(computer.services());
            let [before, after]: [String; 2] = [0, 1].map(|index| case.argument(index));
            let (_, lines) = logged(|| adapter.on_project_relocated(&before, &after));
            case.assert_returns(&json!({ "lines": lines }));
            case.assert_files(&computer.disk.files());
        });
    }
}

#[test]
fn asks_the_cli_what_it_can_do() {
    for (fixture, platform) in [
        ("gemini-discover-linux", LINUX),
        ("gemini-discover-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let answer: Value = case.argument(1);
            let computer =
                Computer::with_programs(platform, FakeDisk::of(case), move |_| answered(&answer));
            let adapter = GeminiAdapter::new(computer.services());
            let result = finish(adapter.discover_capabilities(&case.argument::<String>(2)));
            case.assert_returns(&json!({ "result": result, "asked": computer.runs.asked() }));
        });
    }
}

/// `Asked` of the recording.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    model: Option<String>,
    #[serde(default)]
    listens: bool,
    run_directory: Option<String>,
    #[serde(default)]
    in_distro: bool,
}

/// Asks as the recording does, and compares all there is to see. The chat of the run has to be gone after it.
fn check_answer(case: &Case) {
    let asked: Asked = case.argument(0);
    let (platform, cli, cwd, home) = if asked.in_distro {
        let cli = r"\\wsl.localhost\Ubuntu\usr\bin\gemini";
        (WINDOWS, cli, r"C:\Shop", "//wsl.localhost/Ubuntu/home/dev")
    } else {
        (LINUX, "/usr/bin/gemini", "/Shop", "/home/dev")
    };
    let computer = Computer::of(platform, case);
    let disk = Arc::clone(&computer.disk);
    let at_start = move |arguments: &[String], _own| {
        let id = &session_of(arguments, "--session-id")[..8];
        disk.put(
            &format!("{home}/.gemini/tmp/Shop/chats/session-x-{id}.jsonl"),
            "x",
        );
        Map::new()
    };
    let started = computer.print_from_cli_with(case.argument::<Printed>(1), at_start);
    let adapter = GeminiAdapter::new(computer.services());
    let events: Arc<Mutex<Vec<AnswerStreamEvent>>> = Arc::default();
    let heard = Arc::clone(&events);
    let options = AnswerOptions {
        model: asked.model,
        on_event: asked
            .listens
            .then(|| Box::new(move |event| heard.lock().unwrap().push(event)) as _),
        run_directory: asked.run_directory,
        ..AnswerOptions::default()
    };
    let answer = finish(adapter.answer_from_context("Why?\n", cli, cwd, options));
    let events = std::mem::take(&mut *events.lock().unwrap());
    let result = match answer {
        Ok(answer) => json!({ "answer": answer, "events": events }),
        Err(error) => json!({ "failed": error.to_string(), "events": events }),
    };
    let mut seen =
        json!({ "result": result, "started": with_recorded_session(&started, "--session-id") });
    if asked.in_distro {
        seen["relays"] = json!(computer.relays.noted());
    } else {
        assert!(computer.relays.noted().is_empty());
    }
    case.assert_returns(&seen);
    case.assert_files(&computer.disk.files());
}

#[test]
fn answers_a_question() {
    each_case("gemini-ask", check_answer);
    each_case("gemini-ask-distro", check_answer);
}

#[test]
fn names_a_task() {
    each_case("gemini-summarize", |case| {
        check_name(case, LINUX, "/usr/bin/gemini", "/p");
    });
    each_case("gemini-summarize-distro", |case| {
        let cli = r"\\wsl.localhost\Ubuntu\usr\bin\gemini";
        check_name(case, WINDOWS, cli, r"C:\Shop");
    });
}

fn check_name(case: &Case, platform: Platform, cli: &str, cwd: &str) {
    let computer = Computer::of(platform, case);
    let started = computer.print_from_cli(case.argument::<Printed>(1));
    let adapter = GeminiAdapter::new(computer.services());
    let options = AnswerOptions {
        model: case.argument(2),
        ..AnswerOptions::default()
    };
    let prompt: String = case.argument(0);
    let title = finish(adapter.summarize(&prompt, cli, cwd, options));
    let result = match title {
        Ok(title) => json!({ "title": title }),
        Err(error) => json!({ "failed": error.to_string() }),
    };
    case.assert_returns(
        &json!({ "result": result, "started": with_recorded_session(&started, "--session-id") }),
    );
}

#[test]
fn removes_the_chat_of_a_question() {
    for (fixture, platform) in [
        ("gemini-remove-chat-linux", LINUX),
        ("gemini-remove-chat-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            let [cwd, id]: [String; 2] = [0, 1].map(|index| case.argument(index));
            let place: Option<CliPlace> = place_of(case, 2);
            remove_gemini_chat(&computer.machine, &cwd, &id, place.as_ref());
            let files: BTreeMap<String, String> = computer.disk.files();
            case.assert_files(&files);
        });
    }
}

/// Gemini's list of projects says where the chats of a folder are. When what it says for this folder is no
/// name, no chat is removed. Without the list's entry the folder's own name is the place.
#[test]
fn removes_no_chat_when_the_list_of_projects_cannot_be_read_for_the_folder() {
    for (registry, is_kept) in [
        (json!({ "projects": { "/work/shop": 5 } }), true),
        (json!({ "projects": {} }), false),
    ] {
        let computer = Computer::new(LINUX, FakeDisk::default());
        let chat = "/home/dev/.gemini/tmp/shop/chats/session-2026-01-01-abcdef12.json";
        computer
            .disk
            .put("/home/dev/.gemini/projects.json", registry.to_string());
        computer.disk.put(chat, "{}");
        remove_gemini_chat(&computer.machine, "/work/shop", "abcdef12-3456", None);
        assert_eq!(
            computer.disk.files().contains_key(chat),
            is_kept,
            "{registry}"
        );
    }
}

/// Settings whose hooks Gemini could not read stop the launch, and the person's file stays as it was.
#[test]
fn starts_no_gemini_over_hooks_that_are_not_in_its_shape() {
    let computer = Computer::new(LINUX, FakeDisk::default());
    let settings = "/p/.gemini/settings.json";
    let own = r#"{"hooks":{"AfterTool":"mine"}}"#;
    computer.disk.put(settings, own);
    let adapter = GeminiAdapter::new(computer.services());
    let built = adapter.build_command(&launch("one".to_owned(), "/p", None, false));
    assert!(built.is_err(), "{built:?}");
    assert_eq!(computer.disk.files()[settings], own);
}

/// The hooks of a Gemini in a distro run a copy of the script in the folder. Without the copy there is no command,
/// and no settings that name a script which is not there.
#[test]
fn starts_no_gemini_in_a_distro_whose_hook_script_cannot_be_copied() {
    let computer = Computer::new(LINUX, FakeDisk::default());
    computer.disk.put_folder("/p/.git/info");
    computer.disk.fail(
        "write",
        "/p/.kangentic/gemini-wsl-hook.sh",
        std::io::ErrorKind::PermissionDenied,
    );
    let mut options = launch("one".to_owned(), "/p", None, false);
    let place = CliPlace::Wsl(WslCliPlace {
        distro: "Ubuntu".to_owned(),
        facts: WslDistroFacts {
            distro: "Ubuntu".to_owned(),
            home_linux: "/home/dev".to_owned(),
            home_unc: r"\\wsl.localhost\Ubuntu\home\dev".to_owned(),
            unc_root: r"\\wsl.localhost\Ubuntu".to_owned(),
            interactive_path: "/usr/bin".to_owned(),
            env: Environment::new(),
            networking_mode: NetworkingMode::Nat,
        },
        linux_cli_path: None,
    });
    options.cli_target = Some(CliTarget::new(place, "/home/dev/gemini"));
    let adapter = GeminiAdapter::new(computer.services());
    let built = adapter.build_command(&options);
    assert!(built.is_err(), "{built:?}");
    assert!(
        !computer
            .disk
            .files()
            .contains_key("/p/.gemini/settings.json")
    );
}

#[test]
fn fills_a_template_of_gemini_with_what_it_names() {
    let variables = [("title".to_owned(), "Login".to_owned())]
        .into_iter()
        .collect();
    assert_eq!(
        GeminiAdapter::interpolate_template("Fix {{title}}", &variables),
        "Fix Login"
    );
}

/// The chats of a session on a host are not on this disk, so nothing here is looked through for them.
#[test]
fn looks_through_nothing_for_the_chat_of_a_session_on_a_host() {
    let computer = Computer::new(LINUX, FakeDisk::default());
    let disk = Arc::clone(&computer.disk);
    let sessions = GeminiSessions::new(computer.machine);
    let host = serde_json::from_value(json!({
        "kind": "ssh", "hostId": "host-a", "home": "/home/dev", "shellName": "bash",
        "localHome": "", "roots": [],
    }))
    .unwrap();
    let search = ChatFileSearch {
        agent_session_id: "abcdef12-3456".to_owned(),
        cwd: "/work/Shop".to_owned(),
        cli_target: Some(host),
        max_attempts: Some(2),
    };
    let found = finish_paused(async { sessions.locate(&search).await });
    assert_eq!(found, None);
    assert_eq!((disk.count("list"), disk.count("stat")), (0, 0));
}

/// A patch finds the call it is about by the id. An id that is no text or number names no call, so its result
/// lands nowhere.
#[test]
fn gives_a_patched_result_only_to_the_call_its_id_names() {
    let computer = Computer::new(LINUX, FakeDisk::default());
    let message = json!({
        "id": "g1", "type": "gemini",
        "toolCalls": [{ "id": { "n": 1 }, "name": "a" }, { "id": "s", "name": "b" }],
    });
    let patch = json!({ "$patch": {
        "id": "g1",
        "toolCalls": [{ "id": { "n": 1 }, "result": "no" }, { "id": "s", "result": "yes" }],
    } });
    computer.disk.put(FILE, format!("{message}\n{patch}\n"));
    let entries =
        parse_gemini_transcript(&computer.machine, "c-1", FILE, LIMITS.parse_window_bytes);
    let answered: Vec<&str> = entries
        .iter()
        .filter_map(|entry| match entry {
            TranscriptEntry::ToolResult { tool_use_id, .. } => Some(tool_use_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(answered, ["s"]);
}
