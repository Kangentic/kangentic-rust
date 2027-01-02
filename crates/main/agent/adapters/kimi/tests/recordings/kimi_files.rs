//! What the app reads and writes in Kimi's files: `record/kimi-files.ts`.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Barrier};
use std::thread;

use kangentic_agent_common::agent::cli::cli_target::{CliTarget, cli_path_for_target};
use kangentic_agent_kimi::*;
use kangentic_agent_kimi::{
    ParsedSubagentUsage, SessionIdSearch, SpawnCommandOptions, TranscriptSource,
};
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_agent_launch::hooks::KangenticMcpRelay;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{
    PermissionMode, SessionIdLoginEvidence, SessionIdStoreEvidence, StoredCliTarget,
    TranscriptPageDirection, TranscriptPageUnavailableReason,
};
use serde_json::{Value, json};

use crate::computer::{
    Computer, LIMITS, LINUX, Printed, SetClock, WINDOWS, place_of, program_answer, stored_place_of,
};
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::inputs::{Launch, pages_of};
use crate::outside::logged;
use crate::{each_case, finish};

const FILE: &str = "/s/wire.jsonl";

#[test]
fn finds_the_folder_of_the_cli() {
    for (fixture, platform) in [("kimi-home-linux", LINUX), ("kimi-home-win32", WINDOWS)] {
        each_case(fixture, |case| {
            let mut computer = Computer::new(platform, FakeDisk::default());
            if let Some(set) = case.argument::<Option<String>>(0) {
                computer = computer.with_variable("KIMI_CODE_HOME", &set);
            }
            let (home, place) = (KimiHome::new(computer.machine), place_of(case, 1));
            let place = place.as_ref();
            case.assert_returns(&[
                home.directory(place),
                home.session_index_path(place),
                home.config_path(place),
                home.credentials_directory(place),
            ]);
        });
    }
}

#[test]
fn finds_the_folder_of_a_session() {
    const IDS: [&str; 13] = [
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "none",
    ];
    for (fixture, platform) in [
        ("kimi-sessions-linux", LINUX),
        ("kimi-sessions-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let home = KimiHome::new(Computer::of(platform, case).machine);
            let place = place_of(case, 0);
            let place = place.as_ref();
            let found = IDS.map(|id| {
                json!([
                    home.find_session_directory(id, place),
                    home.locate_wire_file(id, place),
                    home.session_deleted(id, place),
                ])
            });
            let folders: Vec<Vec<String>> = case.argument(1);
            let in_folder = folders
                .iter()
                .map(|folder| home.sessions_for_work_dir(folder, place));
            case.assert_returns(
                &json!({ "found": found, "inFolder": in_folder.collect::<Vec<_>>() }),
            );
        });
    }
    each_case("kimi-remote", |case| {
        let adapter = KimiAdapter::new(Computer::of(WINDOWS, case).services());
        let (target, id) = (
            stored_place_of(case, 0).unwrap(),
            case.argument::<String>(1),
        );
        let list = adapter.remote_transcript_index(&case.argument::<String>(2), &target);
        let text = case
            .files()
            .iter()
            .find(|(path, _)| path.ends_with("index.jsonl"));
        let index = list.map(|list| {
            let ids = (list.session_ids_in)(text.unwrap().1, &list.folder);
            json!({ "path": list.path, "folder": list.folder, "ids": ids })
        });
        let files = adapter.remote_transcript_files(&id, &target);
        case.assert_returns(&json!({ "files": files, "index": index }));
    });
}

#[test]
fn follows_what_a_session_does() {
    each_case("kimi-history", |case| {
        let adapter = KimiAdapter::new(Computer::of(LINUX, case).services());
        let (parts, session): (Vec<String>, String) = (case.argument(0), case.argument(1));
        let mut parser = adapter.session_history_parser(session == "background");
        let answers = parts.iter().map(|part| {
            if session == "alone" {
                adapter.home().parse_history(part, LIMITS.hook_detail_cap)
            } else {
                parser.parse(part)
            }
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    });
}

#[test]
fn reads_a_conversation() {
    each_case("kimi-transcript", |case| {
        let machine = Computer::of(LINUX, case).machine;
        let most = case
            .argument::<Option<u64>>(1)
            .unwrap_or(LIMITS.parse_window_bytes);
        case.assert_returns(&parse_kimi_transcript(&machine, "c-1", FILE, most));
    });
    each_case("kimi-transcript-windows", |case| {
        let machine = Computer::of(LINUX, case).machine;
        let (mut start, mut answers) = (0, Vec::new());
        loop {
            let window =
                parse_kimi_transcript_window(&machine, "c-1", FILE, start, case.argument(1));
            let next = window.next_byte_offset;
            let mut answer = serde_json::to_value(window).unwrap();
            // The adapter adds the path to what this function of the original answers.
            assert_eq!(
                answer.as_object_mut().unwrap().shift_remove("sourcePath"),
                Some(json!(FILE))
            );
            answers.push(answer);
            if next <= start {
                break;
            }
            start = next;
        }
        case.assert_returns(&answers);
    });
    each_case("kimi-transcript-pages", |case| {
        let machine = Computer::of(LINUX, case).machine;
        let read = |request: &_| read_kimi_transcript_page(&machine, "c-1", FILE, request);
        case.assert_returns(&pages_of(case, 1, read));
    });
}

fn relay() -> KangenticMcpRelay {
    KangenticMcpRelay {
        command: "C:/app/agent-hook.exe".to_owned(),
        args: vec!["mcp-relay-bridge".to_owned()],
    }
}

#[test]
fn shares_the_mcp_file_of_a_project_with_its_owner() {
    for (fixture, asks_why) in [("kimi-mcp-write", false), ("kimi-mcp-unusable", true)] {
        each_case(fixture, |case| {
            let disk = FakeDisk::of(case);
            let (result, lines) = logged(|| {
                let written = write_kimi_project_mcp_config(&disk, LINUX, "/p", &relay()).unwrap();
                let problem = asks_why.then(|| kimi_project_mcp_config_problem(&disk, LINUX, "/p"));
                problem.map_or(json!(written), |problem| json!([written, problem]))
            });
            case.assert_returns(&json!({ "result": result, "lines": lines }));
            case.assert_files(&disk.files());
        });
    }
    each_case("kimi-mcp-problem", |case| {
        let adapter = KimiAdapter::new(Computer::of(LINUX, case).services());
        case.assert_returns(&adapter.kangentic_mcp_blocked_reason("/p"));
    });
    each_case("kimi-mcp-remove", |case| {
        let disk = FakeDisk::of(case);
        let ((), lines) = logged(|| remove_kimi_project_mcp_config(&disk, LINUX, "/p"));
        case.assert_returns(&json!({ "lines": lines }));
        case.assert_files(&disk.files());
    });
}

fn launch(case: &Case) -> SpawnCommandOptions {
    let mut options = case.argument::<Launch>(0).options("/usr/bin/kimi");
    // The recordings leave the server off unless they name it.
    if case
        .raw_argument(0)
        .unwrap()
        .get("mcpServerEnabled")
        .is_none()
    {
        options.mcp_server_enabled = Some(false);
    }
    options
}

#[test]
fn builds_the_command_of_a_launch() {
    for (fixture, platform) in [
        ("kimi-command-linux", LINUX),
        ("kimi-command-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let mut options = launch(case);
            if case.argument::<bool>(1) {
                let place = crate::computer::ubuntu();
                options.cli_target = Some(CliTarget::new(place, "/home/dev/my bin/kimi"));
            }
            let adapter = KimiAdapter::new(Computer::of(platform, case).services());
            case.assert_result(&adapter.build_command(&options));
        });
    }
    each_case("kimi-environment", |case| {
        let adapter = KimiAdapter::new(Computer::new(LINUX, FakeDisk::default()).services());
        case.assert_returns(&adapter.build_env(&launch(case)));
    });
}

fn with_server(cwd: &str, session: &str) -> SpawnCommandOptions {
    SpawnCommandOptions {
        mcp_server_url: Some("http://127.0.0.1:4100/mcp/p/s".to_owned()),
        mcp_server_token: Some("secret".to_owned()),
        status_output_path: Some(format!("{cwd}/.kangentic/sessions/{session}/status.json")),
        pty_session_id: Some(session.to_owned()),
        ..SpawnCommandOptions::new("kimi", cwd, PermissionMode::Default)
    }
}

/// `the shared MCP file` of the original's `kimi-adapter.test.ts`: it stays while a session of the folder runs.
#[test]
fn keeps_the_server_in_the_project_until_its_last_session_ends() {
    let config = "/p/.kimi-code/mcp.json";
    let computer = Computer::new(LINUX, FakeDisk::default());
    computer.disk.put_folder("/p/.git/info");
    let adapter = KimiAdapter::new(computer.services());
    adapter.build_command(&with_server("/p", "one")).unwrap();
    adapter.build_command(&with_server("/p", "two")).unwrap();
    let files = computer.disk.files();
    let written: Value = serde_json::from_str(&files[config]).unwrap();
    assert_eq!(
        written,
        json!({ "mcpServers": { "kangentic": { "command": "C:/app/agent-hook.exe", "args": ["mcp-relay-bridge"] } } })
    );
    // Neither the address nor the token is written down.
    assert!(!files[config].contains("secret") && !files[config].contains("4100"));
    assert!(files["/p/.git/info/exclude"].contains(".kimi-code/mcp.json"));
    adapter.remove_hooks("/p", Some("one"));
    assert!(computer.disk.files().contains_key(config));
    adapter.remove_hooks("/p", Some("two"));
    assert!(!computer.disk.files().contains_key(config));

    // The original starts and ends a session in one turn each, so one never takes out what the other has written.
    for _ in 0..200 {
        adapter.build_command(&with_server("/p", "one")).unwrap();
        let both = Barrier::new(2);
        thread::scope(|scope| {
            scope.spawn(|| {
                both.wait();
                adapter.build_command(&with_server("/p", "two")).unwrap();
            });
            scope.spawn(|| {
                both.wait();
                adapter.remove_hooks("/p", Some("one"));
            });
        });
        assert!(computer.disk.files().contains_key(config));
        adapter.remove_hooks("/p", Some("two"));
    }
}

/// A session elsewhere starts the relay through a script in the project, which finds the server's address in a file
/// of the session.
#[test]
fn reaches_the_server_from_a_distro() {
    let computer = Computer::new(WINDOWS, FakeDisk::default());
    computer.disk.put_folder("C:/p/.git/info");
    let adapter = KimiAdapter::new(computer.services());
    let place = crate::computer::ubuntu();
    let options = SpawnCommandOptions {
        cli_target: Some(CliTarget::new(place.clone(), "/usr/bin/kimi")),
        ..with_server(r"C:\p", "one")
    };
    adapter.build_command(&options).unwrap();
    let files = computer.disk.files();
    let excluded = &files["C:/p/.git/info/exclude"];
    assert!(excluded.contains(".kangentic/") && excluded.contains(".kimi-code/mcp.json"));
    assert!(files.contains_key("C:/p/.kangentic/kimi-wsl-hook.sh"));
    let written: Value = serde_json::from_str(&files["C:/p/.kimi-code/mcp.json"]).unwrap();
    let entry = written["mcpServers"]["kangentic"].to_string();
    let script = cli_path_for_target(r"C:\p\.kangentic\kimi-wsl-hook.sh", Some(&place), WINDOWS);
    assert!(entry.contains(&script), "{entry}");
}

#[test]
fn says_when_the_server_cannot_be_put_into_the_project() {
    // `Partial read, or a write that failed` of the original's `kimi-mcp-config.test.ts`: the launch fails.
    let computer = Computer::new(LINUX, FakeDisk::default());
    computer.disk.put_folder("/p");
    computer.disk.fail(
        "write",
        "/p/.kimi-code/mcp.json",
        ErrorKind::PermissionDenied,
    );
    let adapter = KimiAdapter::new(computer.services());
    assert!(adapter.build_command(&with_server("/p", "one")).is_err());

    let no_status = SpawnCommandOptions {
        status_output_path: None,
        ..with_server("/q", "one")
    };
    let (command, lines) = logged(|| adapter.build_command(&no_status).unwrap());
    assert_eq!(command, "kimi");
    let warning = "[kimi command-builder] mcpServerEnabled is true but statusOutputPath is missing - skipping MCP config wiring";
    assert_eq!(lines, [warning]);
    assert!(computer.disk.files().is_empty());

    computer.disk.put(
        "/p/.kimi-code/mcp.json",
        r#"{"mcpServers":{"kangentic":{}},"a":1}"#,
    );
    let ((), lines) = logged(|| remove_kimi_project_mcp_config(&*computer.disk, LINUX, "/p"));
    assert_eq!(lines.len(), 1);
    assert!(lines[0].starts_with("[kimi] Failed to clean up MCP config: /p/.kimi-code/mcp.json"));
}

#[test]
fn asks_the_cli_what_it_can_do() {
    for (fixture, platform) in [
        ("kimi-discover-linux", LINUX),
        ("kimi-discover-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let answer: String = case.argument(1);
            let answer = match answer.as_str() {
                "help" => "Usage: kimi\n  --model TEXT\n".to_owned(),
                "old-help" => "Usage: kimi\n".to_owned(),
                _ => answer,
            };
            let computer = Computer::with_programs(platform, FakeDisk::of(case), move |_| {
                program_answer(&answer)
            });
            let adapter = KimiAdapter::new(computer.services());
            let result = finish(adapter.discover_capabilities(&case.argument::<String>(2)));
            case.assert_returns(&json!({ "result": result, "asked": computer.runs.asked() }));
        });
    }
    each_case("kimi-signed-in", |case| {
        let adapter = KimiAdapter::new(Computer::of(LINUX, case).services());
        case.assert_returns(&finish(adapter.probe_auth("/usr/bin/kimi")));
    });
    each_case("kimi-signed-in-distro", |case| {
        let computer = Computer::of(WINDOWS, case);
        computer
            .distro_is_off
            .store(!case.argument::<bool>(1), Ordering::SeqCst);
        let adapter = KimiAdapter::new(computer.services());
        case.assert_returns(&finish(
            adapter.probe_auth(r"\\wsl.localhost\Ubuntu\usr\bin\kimi"),
        ));
    });
    let computer = Computer::new(LINUX, FakeDisk::default());
    let credentials = "/home/dev/.kimi-code/credentials";
    computer
        .disk
        .fail("list", credentials, ErrorKind::PermissionDenied);
    let adapter = KimiAdapter::new(computer.services());
    assert_eq!(finish(adapter.probe_auth("/usr/bin/kimi")), None);
}

#[test]
fn names_a_task() {
    each_case("kimi-summarize", |case| {
        let computer = Computer::of(LINUX, case);
        let started = computer.print_from_cli(case.argument::<Printed>(1));
        let adapter = KimiAdapter::new(computer.services());
        let (prompt, model): (String, Option<String>) = (case.argument(0), case.argument(2));
        let title = finish(adapter.summarize(&prompt, "/usr/bin/kimi", "/p", model.as_deref()));
        let result = match title {
            Ok(title) => json!({ "title": title }),
            Err(error) => json!({ "failed": error.to_string() }),
        };
        case.assert_returns(&json!({ "result": result, "started": started.noted() }));
    });
}

#[test]
fn finds_the_session_a_launch_started() {
    const TEN_MINUTES_MS: i64 = 10 * 60 * 1_000;
    let claimed_of = |case: &Case| case.argument::<Option<HashSet<String>>>(3);
    for (fixture, platform) in [
        ("kimi-capture", LINUX),
        ("kimi-capture-gone", LINUX),
        ("kimi-capture-distro", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let clock = SetClock::at(RECORDED_AT_MS + TEN_MINUTES_MS);
            let adapter = KimiAdapter::new(Computer::of(platform, case).at(clock).services());
            let claimed = claimed_of(case);
            let search = SessionIdSearch {
                spawned_at_ms: case.argument(0),
                cwd: case.argument(1),
                cli_target: stored_place_of(case, 2),
                max_attempts: case.argument(4),
                should_continue: None,
                claimed_session_ids: claimed.map(|ids| {
                    Arc::new(move || ids.clone()) as Arc<dyn Fn() -> HashSet<String> + Send + Sync>
                }),
            };
            case.assert_returns(&finish(adapter.session_id_from_filesystem(&search)));
        });
    }
    // A disk that keeps no time of creation has the time of the last change instead, and the recorder's keeps both.
    for (created, changed, is_new) in [
        (None, RECORDED_AT_MS, true),
        (Some(0), RECORDED_AT_MS, true),
        (None, RECORDED_AT_MS - 5_001, false),
        (Some(RECORDED_AT_MS), 1, true),
        (Some(1), RECORDED_AT_MS, false),
    ] {
        let computer = Computer::new(LINUX, FakeDisk::default());
        let index = "{\"sessionId\":\"a\",\"sessionDir\":\"/s/a\",\"workDir\":\"/w\"}\n";
        let disk = &computer.disk;
        disk.put("/home/dev/.kimi-code/session_index.jsonl", index);
        disk.put_folder("/s/a");
        disk.put_folder_time("/s/a", changed);
        disk.put_created("/s/a", created);
        let home = KimiHome::new(computer.machine);
        let evidence = home.store_evidence("/w", None, Some(RECORDED_AT_MS), &HashSet::new());
        assert_eq!(evidence == SessionIdStoreEvidence::Present, is_new);
    }
    for (fixture, platform) in [("kimi-evidence", LINUX), ("kimi-evidence-distro", WINDOWS)] {
        each_case(fixture, |case| {
            let home = KimiHome::new(Computer::of(platform, case).machine);
            let (cwd, target): (String, _) = (case.argument(1), stored_place_of(case, 2));
            let claimed = claimed_of(case).unwrap_or_default();
            case.assert_returns(&home.store_evidence(
                &cwd,
                target.as_ref(),
                case.argument(0),
                &claimed,
            ));
        });
    }
}

fn step_end(uuid: &str, usage: Value, time: Option<i64>) -> String {
    let event = json!({ "type": "step.end", "uuid": uuid, "usage": usage });
    let mut record =
        json!({ "type": "context.append_loop_event", "agentId": "main", "event": event });
    if let Some(time) = time {
        record["time"] = json!(time);
    }
    format!("{record}\n")
}

fn tool_call(id: &str, name: &str, time: i64, step: &str) -> String {
    let event = json!({ "type": "tool.call", "stepUuid": step, "toolCallId": id, "name": name, "args": {} });
    let record = json!({ "type": "context.append_loop_event", "agentId": "main", "event": event, "time": time });
    format!("{record}\n")
}

fn spawned(id: &str, name: &str, call: &str, parent: Option<&str>) -> String {
    let mut record = json!({
        "type": "subagent.spawned", "subagentId": id, "subagentName": name, "parentToolCallId": call, "time": 1,
    });
    if let Some(parent) = parent {
        record["parentAgentId"] = json!(parent);
    }
    format!("{record}\n")
}

const T: i64 = 1_792_000_000_000;

/// The recorder has no file streams, so these are the cases of the original's `kimi-transcript-usage.test.ts`.
#[test]
fn counts_the_tokens_and_the_tools_of_a_session() {
    let computer = Computer::new(LINUX, FakeDisk::default());
    let machine = &computer.machine;
    let usage = |text: &str| {
        computer.disk.put(FILE, text);
        kimi_transcript_usage(machine, FILE).map(|usage| json!(usage))
    };
    let steps = [
        "{\"type\":\"metadata\",\"protocol_version\":\"1.5\",\"created_at\":1}\n",
        &step_end(
            "s1",
            json!({ "inputOther": 100, "output": 10, "inputCacheRead": 50, "inputCacheCreation": 5 }),
            Some(1_000),
        ),
        &step_end(
            "s2",
            json!({ "inputOther": 200, "output": 20 }),
            Some(1_000),
        ),
    ];
    assert_eq!(
        usage(&steps.concat()),
        Some(json!({ "inputTokens": 355, "outputTokens": 30 }))
    );
    assert_eq!(usage("{\"type\":\"metadata\"}\n"), None);
    assert_eq!(kimi_transcript_usage(machine, "/none"), None);

    let counts = |text: &str, since, until| {
        computer.disk.put(FILE, text);
        let counts = kimi_transcript_tool_counts(machine, FILE, since, until)?;
        let tools = counts.tool_breakdown.iter();
        let tools: Vec<_> = tools
            .map(|tool| json!([tool.tool_name, tool.call_count]))
            .collect();
        Some(json!([counts.tool_call_count, tools]))
    };
    let calls = |unit: i64| {
        let calls = [
            ("a", "Read", 1),
            ("a", "Read", 1),
            ("b", "Bash", 2),
            ("c", "Bash", 3),
        ];
        calls
            .map(|(id, name, time)| tool_call(id, name, time * unit, "s"))
            .concat()
    };
    assert_eq!(
        counts(&calls(1_000), None, None),
        Some(json!([3, [["Bash", 2], ["Read", 1]]]))
    );
    let far = 10_000_000_000_000;
    let second_only = counts(&calls(far), Some(2 * far), Some(3 * far));
    assert_eq!(second_only, Some(json!([1, [["Bash", 1]]])));
    let in_seconds =
        tool_call("a", "Read", T / 1_000, "s") + &tool_call("b", "Bash", T / 1_000 + 500, "s");
    let first_only = counts(&in_seconds, Some(T), Some(T + 100_000));
    assert_eq!(first_only, Some(json!([1, [["Read", 1]]])));
    let timeless = "{\"type\":\"context.append_loop_event\",\"event\":{\"type\":\"tool.call\",\"toolCallId\":\"x\",\"name\":\"Read\"}}\n";
    assert_eq!(
        counts(timeless, Some(1), None),
        Some(json!([1, [["Read", 1]]]))
    );
    assert_eq!(counts(timeless, Some(1), Some(2)), None);
    // Without an id each call counts, and without a name it is a `tool`.
    let nameless = tool_call("", "", 1_000, "s");
    assert_eq!(
        counts(&nameless.repeat(2), None, None),
        Some(json!([2, [["tool", 2]]]))
    );
    // A read that did not reach the end of the file gives no smaller total.
    let text = steps.concat() + &calls(1_000);
    let long = text.clone() + &text.repeat(100_000 / text.len());
    computer.disk.put(FILE, long);
    assert!(kimi_transcript_usage(machine, FILE).is_some());
    computer.disk.fail("read on", FILE, ErrorKind::Other);
    assert_eq!(kimi_transcript_usage(machine, FILE), None);
    assert!(kimi_transcript_tool_counts(machine, FILE, None, None).is_none());
    computer.disk.put(FILE, text);
    computer.disk.fail("read", FILE, ErrorKind::Other);
    assert_eq!(kimi_transcript_usage(machine, FILE), None);
    assert!(kimi_transcript_tool_counts(machine, FILE, None, None).is_none());
}

/// Also from `kimi-transcript-usage.test.ts`.
#[test]
fn counts_what_the_subagents_of_a_session_used() {
    const MAIN: &str = "/s/agents/main/wire.jsonl";
    each_case("kimi-subagent-signature", |case| {
        case.assert_returns(&stat_kimi_subagent_transcripts(
            &Computer::of(LINUX, case).machine,
            "/s",
        ));
    });
    let computer = Computer::new(LINUX, FakeDisk::default());
    let usage = || parse_kimi_subagent_usage(&computer.machine, "/s", MAIN);
    computer
        .disk
        .put(MAIN, spawned("agent-0", "explore", "call-1", None));
    assert!(!usage().directory_present);

    let request = "{\"type\":\"llm.request\",\"model\":\"k3\",\"provider\":\"p\",\"kind\":\"loop\",\"time\":1}\n";
    let used =
        json!({ "inputOther": 100, "output": 10, "inputCacheRead": 30, "inputCacheCreation": 5 });
    let lines = [
        request,
        &step_end("s1", used, Some(T)),
        &step_end("s2", json!({ "inputOther": 0, "output": 0 }), Some(1_000)),
        &tool_call("call-2", "Agent", 2, "s2"),
    ];
    computer
        .disk
        .put("/s/agents/agent-0/wire.jsonl", lines.concat());
    let expected = json!({
        "directoryPresent": true,
        "complete": true,
        "sourcePath": "/s/agents",
        "turns": [{
            "turnUuid": "sub:agent-0:s1", "subagentId": "agent-0", "agentType": "explore", "spawnDepth": 1,
            "parentToolUseId": "call-1", "ts": T, "model": "k3",
            "usage": { "inputTokens": 100, "outputTokens": 10, "cacheCreationInputTokens": 5, "cacheReadInputTokens": 30 },
        }],
        "spawnLinks": [{ "toolUseId": "call-2", "turnUuid": "sub:agent-0:s2" }],
    });
    assert_eq!(serde_json::to_value(usage()).unwrap(), expected);

    let deeper = spawned("agent-0", "explore", "call-1", Some("main"))
        + &spawned("agent-1", "review", "call-2", Some("agent-0"));
    computer.disk.put(MAIN, deeper);
    computer.disk.put(
        "/s/agents/agent-1/wire.jsonl",
        step_end("s2", json!({ "output": 9 }), None),
    );
    let turns = usage().turns;
    let of = |id: &str| turns.iter().find(|turn| turn.subagent_id == id).unwrap();
    assert_eq!(of("agent-0").spawn_depth, Some(1));
    let nested = of("agent-1");
    assert_eq!((nested.spawn_depth, nested.ts), (None, None));
    assert_eq!(nested.parent_tool_use_id.as_deref(), Some("call-2"));

    computer.disk.remove(MAIN);
    let without_main = usage();
    assert!(without_main.directory_present && !without_main.complete);
}

/// The branches of `parseKimiSubagentUsage` that the cases of the original's test leave out.
#[test]
fn counts_what_a_subagent_used_when_its_records_lack_something() {
    const MAIN: &str = "/s/agents/main/wire.jsonl";
    let computer = Computer::new(LINUX, FakeDisk::default());
    let disk = &computer.disk;
    let usage = || parse_kimi_subagent_usage(&computer.machine, "/s", MAIN);
    let wire = |id: &str| format!("/s/agents/{id}/wire.jsonl");
    let output = || json!({ "output": 1 });
    let timed = |uuid: &str, time: Value| {
        let mut record: Value = serde_json::from_str(&step_end(uuid, output(), None)).unwrap();
        record["time"] = time;
        format!("{record}\n")
    };

    // An empty text is no text, an id that is empty stays one, and the last spawn of an agent wins.
    let spawns = [
        spawned("agent-0", "first", "call-1", Some("agent-9")),
        spawned("agent-0", "", "", Some("")),
        spawned("", "nobody", "call-2", None),
        "{\"type\":\"subagent.spawned\",\"subagentId\":5,\"subagentName\":\"x\"}\n".to_owned(),
    ];
    disk.put(MAIN, spawns.concat());
    let model = |name: &str| format!("{{\"type\":\"llm.request\",\"model\":\"{name}\"}}\n");
    let lines = [
        step_end("before", output(), Some(T)),
        model("k3"),
        step_end("", output(), Some(T)),
        timed("text", json!("1792000000000")),
        timed("seconds", json!(1_792_000_000)),
        model("k4"),
        step_end("other-model", output(), Some(T)),
        tool_call("", "Agent", 1, "s"),
        tool_call("call-3", "Agent", 1, ""),
        tool_call("call-4", "Read", 1, "s"),
    ];
    disk.put(&wire("agent-0"), lines.concat());
    let read = usage();
    assert!(read.complete && read.spawn_links.is_empty());
    let turns = read.turns.iter().map(|turn| {
        assert_eq!((&turn.agent_type, &turn.parent_tool_use_id), (&None, &None));
        assert_eq!(turn.spawn_depth, Some(1));
        json!([turn.turn_uuid, turn.model, turn.ts])
    });
    assert_eq!(
        turns.collect::<Vec<_>>(),
        [
            json!(["sub:agent-0:before", null, T]),
            json!(["sub:agent-0:text", "k3", null]),
            json!(["sub:agent-0:seconds", "k3", T]),
            json!(["sub:agent-0:other-model", "k4", T]),
        ]
    );
    // A time that is a number but no time counts as now.
    disk.put(
        &wire("agent-0"),
        timed("zero", json!(0)) + &timed("below", json!(-5)),
    );
    let times = usage().turns.into_iter().map(|turn| json!(turn.ts));
    assert_eq!(
        times.collect::<Vec<_>>(),
        [json!(RECORDED_AT_MS), json!(RECORDED_AT_MS)]
    );

    // By name, whatever order the disk has. One that cannot be read makes the count incomplete.
    for id in ["agent-0", "agent-1", "agent-10", "agent-2"] {
        disk.put(&wire(id), step_end("s", output(), Some(T)));
    }
    disk.list_backwards();
    let ids = |usage: ParsedSubagentUsage| -> Vec<String> {
        let turns = usage.turns.into_iter();
        turns.map(|turn| turn.subagent_id).collect()
    };
    assert_eq!(ids(usage()), ["agent-0", "agent-1", "agent-10", "agent-2"]);
    disk.fail("read", &wire("agent-1"), ErrorKind::ResourceBusy);
    let partly = usage();
    assert!(partly.directory_present && !partly.complete);
    assert_eq!(ids(partly), ["agent-0", "agent-10", "agent-2"]);
}

/// The id finds the file, also when the path that was kept is an old one.
#[test]
fn reads_a_session_by_its_id() {
    let wire = "/s/a/agents/main/wire.jsonl";
    let computer = Computer::new(LINUX, FakeDisk::default());
    let index = "{\"sessionId\":\"a\",\"sessionDir\":\"/s/a\",\"workDir\":\"/w\"}\n";
    computer
        .disk
        .put("/home/dev/.kimi-code/session_index.jsonl", index);
    computer
        .disk
        .put(wire, step_end("s1", json!({ "output": 1 }), Some(T)));
    computer
        .disk
        .put("/old", step_end("s1", json!({ "output": 2 }), Some(T)));
    let adapter = KimiAdapter::new(computer.services());
    let output_of = |agent_session_id, transcript_path| {
        let source = TranscriptSource {
            agent_session_id,
            transcript_path,
            ..TranscriptSource::default()
        };
        adapter
            .transcript_usage(source)
            .map(|usage| json!(usage.output_tokens))
    };
    assert_eq!(output_of(Some("a"), Some("/old")), Some(json!(1)));
    assert_eq!(output_of(Some("b"), Some("/old")), Some(json!(2)));
    assert_eq!(output_of(None, Some("/old")), Some(json!(2)));
    assert_eq!(output_of(Some("b"), None), None);
    assert_eq!(
        adapter.locate_session_history_file("a", None).as_deref(),
        Some(wire)
    );
    assert_eq!(
        adapter.parse_transcript("a", None).source_path.as_deref(),
        Some(wire)
    );
    let missing = adapter.parse_transcript_window("b", 7, 10, None);
    assert_eq!(
        serde_json::to_value(missing).unwrap(),
        json!({ "entries": [], "sourcePath": null, "nextByteOffset": 7, "totalBytes": 0, "firstByteOffset": 7, "endByte": 7 })
    );
    // A session with no folder is no failed look: nothing was used, and that is all of it.
    let usage = adapter.parse_subagent_usage("b", None);
    assert!(!usage.directory_present && usage.complete);
    assert_eq!(usage.source_path, "");
    assert!(usage.turns.is_empty() && usage.spawn_links.is_empty());
    let usage = adapter.parse_subagent_usage("a", None);
    assert_eq!(usage.source_path, "/s/a/agents");
}

/// The cases of the original's `kimi-cached-file.test.ts`: a file is read again when its size or its time changed.
#[test]
fn reads_a_file_again_only_when_it_changed() {
    let config = "/home/dev/.kimi-code/config.toml";
    let named = |name: &str| format!("[models.a]\ndisplay_name = \"{name}\"\n");
    let computer = Computer::new(LINUX, FakeDisk::default());
    let home = KimiHome::new(computer.machine.clone());
    let name = || {
        home.model_by_alias("a")
            .and_then(|model| model.display_name)
    };
    assert_eq!(name(), None);
    computer.disk.put(config, named("One"));
    assert_eq!(
        (name(), name()),
        (Some("One".to_owned()), Some("One".to_owned()))
    );
    assert_eq!(computer.disk.count("read"), 1);
    // The same size at another time, and then another size at the same time.
    computer
        .disk
        .put_at(config, named("Two"), RECORDED_AT_MS + 1, 1);
    assert_eq!(name().as_deref(), Some("Two"));
    computer
        .disk
        .put_at(config, named("Three"), RECORDED_AT_MS + 1, 1);
    assert_eq!(name().as_deref(), Some("Three"));
    // A file that went away is forgotten, so the same one is read once more when it is back.
    let reads = computer.disk.count("read");
    computer.disk.remove(config);
    assert_eq!(name(), None);
    computer
        .disk
        .put_at(config, named("Three"), RECORDED_AT_MS + 1, 1);
    assert_eq!(name().as_deref(), Some("Three"));
    assert_eq!(computer.disk.count("read"), reads + 1);
}

/// The tools, the agents and the deletion of a session are read from the files its id names.
#[test]
fn reads_what_the_files_of_a_session_say_of_it() {
    let index = "{\"sessionId\":\"a\",\"sessionDir\":\"/s/a\",\"workDir\":\"/w\"}\n\
        {\"sessionId\":\"g\",\"sessionDir\":\"/s/g\",\"workDir\":\"/w\",\"deleted\":true}\n";
    let computer = Computer::new(LINUX, FakeDisk::default());
    computer
        .disk
        .put("/home/dev/.kimi-code/session_index.jsonl", index);
    computer.disk.put(
        "/s/a/agents/main/wire.jsonl",
        tool_call("c", "Read", T, "s"),
    );
    computer.disk.put(
        "/s/a/agents/agent-0/wire.jsonl",
        step_end("s1", json!({ "output": 1 }), Some(T)),
    );
    let adapter = KimiAdapter::new(computer.services());
    let calls = |agent_session_id| {
        let source = TranscriptSource {
            agent_session_id,
            ..TranscriptSource::default()
        };
        adapter
            .transcript_tool_counts(source, None, None)
            .map(|counts| json!(counts.tool_call_count))
    };
    assert_eq!(calls(Some("a")), Some(json!(1)));
    assert_eq!(calls(Some("b")), None);
    assert!(adapter.stat_subagent_transcripts("a", None).is_some());
    assert!(adapter.stat_subagent_transcripts("b", None).is_none());
    assert!(adapter.prove_conversation_gone("g", None));
    assert!(!adapter.prove_conversation_gone("a", None));
    assert!(!adapter.prove_conversation_gone("b", None));
    let request = TranscriptPageReadRequest {
        direction: TranscriptPageDirection::Around,
        cursor: None,
        position: Some(0),
        until_position: None,
        max_bytes: 1_000,
        source_token: None,
        probe: false,
    };
    assert!(matches!(
        adapter.read_transcript_page("b", &request, None),
        TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::FileMissing)
    ));
}

/// Leaving a folder takes the server out. A file that is gone meanwhile is what was wanted, and any other failure is
/// said.
#[test]
fn says_only_when_the_file_of_the_server_stays() {
    let config = "/p/.kimi-code/mcp.json";
    for (kind, said) in [(ErrorKind::NotFound, 0), (ErrorKind::PermissionDenied, 1)] {
        let disk = FakeDisk::default();
        disk.put(config, r#"{"mcpServers":{"kangentic":{}}}"#);
        disk.fail("remove", config, kind);
        let ((), lines) = logged(|| remove_kimi_project_mcp_config(&disk, LINUX, "/p"));
        assert_eq!(lines.len(), said, "{lines:?}");
    }
}

/// Kimi refuses a prompt without a model, and then no id ever comes. Only a Kimi that is proven to have none may keep
/// that from being reported, so all that cannot be told is unknown.
#[test]
fn says_whether_kimi_could_take_a_prompt() {
    for (fixture, platform) in [
        ("newer/kimi-login", LINUX),
        ("newer/kimi-login-elsewhere", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let mut computer = Computer::of(platform, case);
            if let Some(model) = case.argument::<Option<String>>(3) {
                computer = computer.with_variable("KIMI_MODEL_NAME", &model);
            }
            let cli_path: Option<String> = case.argument(1);
            let cli_target: Option<StoredCliTarget> = case.argument(2);
            let home = KimiHome::new(computer.machine);
            case.assert_returns(&home.login_evidence(cli_path.as_deref(), cli_target.as_ref()));
        });
    }
    // The recorder's disk refuses nothing.
    for (call, path) in [
        ("list", "/home/dev/.kimi-code/credentials"),
        ("read", "/home/dev/.kimi-code/config.toml"),
        ("stat", "/home/dev/.kimi-code"),
    ] {
        let computer = Computer::new(LINUX, FakeDisk::default());
        computer.disk.put_folder("/home/dev/.kimi-code");
        let home = KimiHome::new(computer.machine);
        let asked = || home.login_evidence(Some("/usr/bin/kimi"), None);
        assert_eq!(asked(), SessionIdLoginEvidence::SignedOut);
        computer.disk.fail(call, path, ErrorKind::PermissionDenied);
        assert_eq!(asked(), SessionIdLoginEvidence::Unknown, "{call}");
    }
    // Nor does it know a file that is listed as a folder, which Windows reports as if nothing were there.
    let computer = Computer::new(WINDOWS, FakeDisk::default());
    computer
        .disk
        .put("C:/Users/dev/.kimi-code/credentials", "not a folder");
    let home = KimiHome::new(computer.machine);
    let evidence = home.login_evidence(Some("C:/bin/kimi.exe"), None);
    assert_eq!(evidence, SessionIdLoginEvidence::Unknown);
}

/// A session on a host is not on this disk, and a list that cannot be opened proves nothing either way. So
/// neither counts as a session that is gone.
#[tokio::test]
async fn says_nothing_of_a_session_it_cannot_look_at() {
    let computer = Computer::new(LINUX, FakeDisk::default());
    let disk = Arc::clone(&computer.disk);
    let home = Arc::new(KimiHome::new(computer.machine));
    let host = serde_json::from_value(json!({
        "kind": "ssh", "hostId": "host-a", "home": "/home/dev", "shellName": "bash",
        "localHome": "", "roots": [],
    }))
    .unwrap();
    let claimed = HashSet::new();
    let asked = |target| home.store_evidence("/w", target, Some(RECORDED_AT_MS), &claimed);
    assert_eq!(asked(Some(&host)), SessionIdStoreEvidence::Unknown);
    assert_eq!(home.locate("a", Some(&host)).await, None);

    let index = home.session_index_path(None);
    disk.put(&index, "");
    disk.fail("read", &index, ErrorKind::PermissionDenied);
    assert_eq!(asked(None), SessionIdStoreEvidence::Unknown);
}

/// Without the relay's script a Kimi in a distro could not reach the app, so no command comes out and the file of
/// the project's servers is not written.
#[test]
fn starts_no_kimi_in_a_distro_whose_relay_cannot_be_copied() {
    let computer = Computer::new(LINUX, FakeDisk::default());
    computer.disk.put_folder("/p/.git/info");
    computer.disk.fail(
        "write",
        "/p/.kangentic/kimi-wsl-hook.sh",
        ErrorKind::PermissionDenied,
    );
    let mut options = with_server("/p", "one");
    let place = crate::computer::ubuntu();
    options.cli_target = Some(CliTarget::new(place, "/home/dev/kimi"));
    let adapter = KimiAdapter::new(computer.services());
    assert!(adapter.build_command(&options).is_err());
    let files = computer.disk.files();
    assert!(!files.contains_key("/p/.kimi-code/mcp.json"), "{files:?}");
}

/// A line that is JSON without a type says nothing, and the ones after it are read.
#[test]
fn passes_over_a_record_without_a_type() {
    let computer = Computer::new(LINUX, FakeDisk::default());
    let prompt = json!({
        "type": "turn.prompt", "input": [{ "type": "text", "text": "hello" }], "time": T,
    });
    computer
        .disk
        .put(FILE, format!("{{\"time\":{T}}}\n{prompt}\n"));
    let entries = parse_kimi_transcript(&computer.machine, "c-1", FILE, LIMITS.parse_window_bytes);
    let entries = json!(entries);
    assert_eq!(entries.as_array().map(Vec::len), Some(1), "{entries}");
    assert_eq!(entries[0]["text"], "hello");
}
