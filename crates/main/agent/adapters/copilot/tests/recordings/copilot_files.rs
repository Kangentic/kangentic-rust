//! What the app reads and writes in Copilot's files: `record/copilot-files.ts`.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::tz::TimeZone;
use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_common::agent::hooks::hook_utils::{AgentHook, HookScript, HookShell};
use kangentic_agent_common::process::{ChildEvent, ExitStatus};
use kangentic_agent_copilot::copilot::*;
use kangentic_agent_copilot::{AnswerOptions, Retrieval, SpawnCommandOptions};
use kangentic_agent_launch::answer::AnswerStreamEvent;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{PermissionMode, SubmissionContext};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::computer::{
    Computer, HOOK_PROGRAM, LIMITS, LINUX, Printed, Started, WINDOWS, place_of, stored_place_of,
};
use crate::fake_disk::FakeDisk;
use crate::inputs::{Launch, files_without_programs, pages_of, without_programs};
use crate::outside::{answered, logged};
use crate::{each_case, finish};

const FILE: &str = "/s/events.jsonl";

#[test]
fn finds_the_folder_of_the_cli() {
    for (fixture, platform) in [
        ("copilot-home-linux", LINUX),
        ("copilot-home-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let mut computer = Computer::new(platform, FakeDisk::default());
            if let Some(set) = case.argument::<Option<String>>(0) {
                computer = computer.with_variable("COPILOT_HOME", &set);
            }
            let (machine, place) = (computer.machine, place_of(case, 1));
            let place = place.as_ref();
            case.assert_returns(&[
                copilot_home_directory(&machine, place),
                copilot_history_path(&machine, place),
            ]);
        });
    }
}

#[test]
fn finds_the_conversation_of_a_session() {
    const REPORTED: &str = "/reported/x.jsonl";
    let ids = ["a", "b", "c", "d", "e", "w", "s", "../escape", "..", ""].map(|id| (id, None));
    let reported = [
        ("a", Some(REPORTED)),
        ("a", Some("/reported/none.jsonl")),
        ("", Some(REPORTED)),
        ("a", Some("")),
    ];
    for (fixture, platform) in [
        ("copilot-locate-linux", LINUX),
        ("copilot-locate-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let adapter = CopilotAdapter::new(Computer::of(platform, case).services());
            let (cwd, place): (String, _) = (case.argument(0), place_of(case, 1));
            let found = ids.iter().chain(&reported).map(|(id, reported)| {
                adapter.locate_session_history_file(id, &cwd, place.as_ref(), *reported)
            });
            case.assert_returns(&found.collect::<Vec<_>>());
        });
    }
    for (fixture, platform) in [
        ("copilot-session-folders-linux", LINUX),
        ("copilot-session-folders-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let disk = FakeDisk::of(case);
            let (sessions, exclude): (String, Option<String>) =
                (case.argument(0), case.argument(1));
            let folders = ["a", "b", "c", "d"].map(|id| {
                kangentic_session_folders(&disk, platform, &sessions, id, exclude.as_deref())
            });
            case.assert_returns(&folders);
        });
    }
    each_case("copilot-on-host", |case| {
        let adapter = CopilotAdapter::new(Computer::of(WINDOWS, case).services());
        let (target, id) = (
            stored_place_of(case, 0).unwrap(),
            case.argument::<String>(1),
        );
        let directory: String = case.argument(2);
        case.assert_returns(&json!({
            "files": adapter.remote_transcript_files(&id, &target, &directory),
            "seed": adapter.remote_resume_seed(&id, &target, &directory),
        }));
    });
}

/// The command, and with it the config folder of a session.
#[test]
fn builds_the_command_of_a_launch() {
    for (fixture, platform) in [
        ("copilot-command-linux", LINUX),
        ("copilot-command-win32", WINDOWS),
        ("copilot-session-linux", LINUX),
        ("copilot-session-win32", WINDOWS),
        ("copilot-session-refused", LINUX),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            let mut options = case.argument::<Launch>(0).options("/usr/bin/copilot");
            let place = place_of(case, 1);
            options.cli_target =
                place.map(|place| CliTarget::new(place, "/home/dev/my bin/copilot"));
            let adapter = CopilotAdapter::new(computer.services());
            let (command, lines) = logged(|| adapter.build_command(&options).unwrap());
            case.assert_returns(
                &json!({ "result": without_programs(&command, platform), "lines": lines }),
            );
            case.assert_files(&files_without_programs(&computer));
        });
    }
}

/// Every other case has the files in `~/.copilot`. Here they are in both folders, and Copilot reads the one the user set.
#[test]
fn copies_the_files_of_the_folder_the_user_set() {
    let computer =
        Computer::new(LINUX, FakeDisk::default()).with_variable("COPILOT_HOME", "/data/copilot");
    for (home, theme) in [("/data/copilot", "set"), ("/home/dev/.copilot", "usual")] {
        for name in ["settings.json", "config.json", "mcp-config.json"] {
            let text = json!({ "theme": theme }).to_string();
            computer.disk.put(&format!("{home}/{name}"), text);
        }
    }
    let adapter = CopilotAdapter::new(computer.services());
    adapter.build_command(&session("one", "/p")).unwrap();
    let files = computer.disk.files();
    for name in ["settings.json", "config.json", "mcp-config.json"] {
        let copy = &files[&format!("/p/.kangentic/sessions/one/copilot-config/{name}")];
        let copy: Value = serde_json::from_str(copy).unwrap();
        assert_eq!(copy["theme"], "set", "{name}");
    }
}

/// The recordings name the app's program and not how it is quoted. Copilot runs a hook in PowerShell, and the status
/// line in cmd.
#[test]
fn quotes_its_program_for_the_shell_that_runs_it() {
    let computer = Computer::new(WINDOWS, FakeDisk::default());
    let adapter = CopilotAdapter::new(computer.services());
    let options = SpawnCommandOptions {
        status_output_path: Some("/p/.kangentic/sessions/one/status.json".to_owned()),
        ..session("one", "/p")
    };
    adapter.build_command(&options).unwrap();
    let files = computer.disk.files();
    let read = |name: &str| -> Value {
        let (_, text) = files.iter().find(|(path, _)| path.ends_with(name)).unwrap();
        serde_json::from_str(text).unwrap()
    };
    let hook = AgentHook::new(HOOK_PROGRAM, WINDOWS);
    let start = |shell, script| hook.command(shell, script, &[]).unwrap();
    let status_line = start(HookShell::Cmd, HookScript::Status);
    let event = start(HookShell::ShOrPowerShell, HookScript::Event);
    assert_ne!(start(HookShell::Cmd, HookScript::Event), event);
    let shown = read("/copilot-config/config.json")["statusLine"]["command"].take();
    assert!(shown.as_str().unwrap().starts_with(&status_line), "{shown}");
    let hooks = read("/copilot-config/hooks/kangentic.json");
    let entries = hooks["hooks"].as_object().unwrap().values();
    let commands: Vec<_> = entries
        .flat_map(|entries| entries.as_array().unwrap())
        .filter_map(|entry| entry["command"].as_str())
        .collect();
    assert!(!commands.is_empty());
    let hint = start(HookShell::ShOrPowerShell, HookScript::BackgroundShellHint);
    for command in commands {
        assert!(
            command.starts_with(&event) || command.starts_with(&hint),
            "{command}"
        );
    }
}

fn session(id: &str, cwd: &str) -> SpawnCommandOptions {
    SpawnCommandOptions {
        pty_session_id: Some(id.to_owned()),
        events_output_path: Some(format!("/p/.kangentic/sessions/{id}/events.jsonl")),
        ..SpawnCommandOptions::new("/usr/bin/copilot", cwd, PermissionMode::Default)
    }
}

fn put_files(computer: &Computer, case: &Case, index: usize) {
    for (path, text) in case.argument::<BTreeMap<String, String>>(index) {
        computer.disk.put(&path, text);
    }
}

#[test]
fn removes_the_config_of_a_session_that_ended() {
    each_case("copilot-session-end", |case| {
        let computer = Computer::of(LINUX, case);
        let adapter = CopilotAdapter::new(computer.services());
        for started in case.argument::<Vec<String>>(0) {
            let (id, cwd) = started.split_once('@').unwrap();
            adapter.build_command(&session(id, cwd)).unwrap();
        }
        put_files(&computer, case, 2);
        for (directory, id) in case.argument::<Vec<(String, Option<String>)>>(1) {
            adapter.remove_hooks(&directory, id.as_deref());
        }
        case.assert_files(&files_without_programs(&computer));
    });
}

#[test]
fn confirms_a_command_that_was_typed() {
    for (fixture, platform) in [
        ("copilot-confirm", LINUX),
        ("copilot-confirm-distro", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            let adapter = CopilotAdapter::new(computer.services());
            for (index, cwd) in case.argument::<Vec<String>>(0).iter().enumerate() {
                adapter
                    .build_command(&session(&format!("s{index}"), cwd))
                    .unwrap();
            }
            put_files(&computer, case, 1);
            let context: SubmissionContext = case.argument(2);
            case.assert_returns(&adapter.confirm_submission(&context));
        });
    }
}

/// `copilot-adapter.ts`: the history is read again on each question, because the CLI writes it some time after the return key.
#[test]
fn a_command_counts_as_typed_once_the_history_has_it() {
    let computer = Computer::new(LINUX, FakeDisk::default());
    let adapter = CopilotAdapter::new(computer.services());
    let typed = json!({ "type": "command-injection", "text": " /model gpt-5 ", "sentAt": 1_767_225_600_000_i64 });
    let typed: SubmissionContext = serde_json::from_value(typed).unwrap();
    let history = "/home/dev/.copilot/command-history-state.json";
    assert!(!adapter.confirm_submission(&typed));
    computer
        .disk
        .put(history, r#"{"commandHistory":["/effort high"]}"#);
    assert!(!adapter.confirm_submission(&typed));
    computer.disk.put(
        history,
        r#"{"commandHistory":["/model gpt-5","/effort high"]}"#,
    );
    assert!(adapter.confirm_submission(&typed));
}

#[test]
fn reads_a_conversation() {
    each_case("copilot-transcript", |case| {
        let machine = Computer::of(LINUX, case).machine;
        let most = case.argument::<Option<u64>>(1);
        let most = most.unwrap_or(LIMITS.parse_window_bytes);
        case.assert_returns(&parse_copilot_transcript(&machine, "c-1", FILE, most));
    });
    each_case("copilot-transcript-zone", |case| {
        let mut machine = Computer::of(LINUX, case).machine;
        machine.time_zone = TimeZone::get("America/New_York").unwrap();
        let read = parse_copilot_transcript(&machine, "c-1", FILE, LIMITS.parse_window_bytes);
        case.assert_returns(&read);
    });
    each_case("copilot-transcript-pages", |case| {
        let machine = Computer::of(LINUX, case).machine;
        let read = |request: &_| read_copilot_transcript_page(&machine, "c-1", FILE, request);
        case.assert_returns(&pages_of(case, 1, read));
    });
}

#[test]
fn asks_the_cli_what_it_can_do() {
    for (fixture, platform) in [
        ("copilot-discover-linux", LINUX),
        ("copilot-discover-many", LINUX),
        ("copilot-discover-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let answer: Value = case.argument(1);
            let computer =
                Computer::with_programs(platform, FakeDisk::of(case), move |_| answered(&answer));
            let adapter = CopilotAdapter::new(computer.services());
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
    effort: Option<String>,
    #[serde(default)]
    searches: bool,
    #[serde(default)]
    listens: bool,
    run_directory: Option<String>,
    #[serde(default)]
    in_distro: bool,
}

fn session_of(arguments: &[String]) -> &str {
    let flag = arguments
        .iter()
        .position(|argument| argument == "--session-id");
    &arguments[flag.unwrap() + 1]
}

/// What was started, with the id the recorder gives the session: the `count`th it was asked for.
fn with_recorded_session(started: &Started, count: u32) -> Vec<Value> {
    let recorded = format!("00000000-0000-4000-8000-{count:012}");
    let mut runs = started.noted();
    for run in &mut runs {
        let arguments: Vec<String> = serde_json::from_value(run["args"].take()).unwrap();
        let id = session_of(&arguments);
        assert_eq!(id.len(), 36);
        run["args"] = arguments
            .iter()
            .map(|argument| {
                if argument == id {
                    recorded.as_str()
                } else {
                    argument
                }
            })
            .collect();
    }
    runs
}

/// Asks as the recording does, and compares all there is to see.
fn check_answer(case: &Case) {
    let asked: Asked = case.argument(0);
    let (platform, cli, cwd, home) = if asked.in_distro {
        let cli = r"\\wsl.localhost\Ubuntu\usr\bin\copilot";
        (WINDOWS, cli, r"C:\p", "//wsl.localhost/Ubuntu/home/dev")
    } else {
        (LINUX, "/usr/bin/copilot", "/p", "/home/dev")
    };
    // The original starts over in the run folder it makes, and has asked for an id by then.
    let has_directory = asked
        .run_directory
        .as_ref()
        .is_some_and(|directory| !directory.is_empty());
    let starts_over = asked.in_distro && asked.searches && !has_directory;
    let computer = Computer::of(platform, case);
    let disk = Arc::clone(&computer.disk);
    let at_start = move |arguments: &[String], _own| {
        let id = session_of(arguments);
        disk.put(
            &format!("{home}/.copilot/session-state/{id}/events.jsonl"),
            "x",
        );
        let mut files = disk.files().into_iter();
        let config = files.find(|(path, _)| path.ends_with("/copilot-answer-mcp.json"));
        let config = config.map(|(_, text)| text);
        Map::from_iter([("config".to_owned(), json!(config))])
    };
    let started = computer.print_from_cli_with(case.argument::<Printed>(1), at_start);
    let adapter = CopilotAdapter::new(computer.services());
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
    let answer = finish(adapter.answer_from_context("Why?\n", cli, cwd, options));
    let events = std::mem::take(&mut *events.lock().unwrap());
    let result = match answer {
        Ok(answer) => json!({ "answer": answer, "events": events }),
        Err(error) => json!({ "failed": error.to_string(), "events": events }),
    };
    let mut seen = json!({
        "result": result,
        "started": with_recorded_session(&started, if starts_over { 2 } else { 1 }),
    });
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
    each_case("copilot-ask", check_answer);
    each_case("copilot-ask-distro", check_answer);
}

const TOKEN_FILE: &str = "/run/copilot-answer-mcp.json";

/// A computer with a folder of a run, and the options of a question that searches from there.
fn searching() -> (Computer, AnswerOptions) {
    let computer = Computer::new(LINUX, FakeDisk::default());
    computer.disk.put("/run/kept", "");
    let options = AnswerOptions {
        retrieval: Some(Retrieval {
            url: "http://127.0.0.1:4100/mcp/p/answer-1".to_owned(),
            token: "secret".to_owned(),
        }),
        run_directory: Some("/run".to_owned()),
        ..AnswerOptions::default()
    };
    (computer, options)
}

fn file_names(disk: &FakeDisk) -> Vec<String> {
    disk.files().into_keys().collect()
}

/// Copilot reads the file with the server's token while it runs. Then it goes, however the run ended.
#[test]
fn keeps_the_token_in_a_given_folder_for_as_long_as_copilot_runs() {
    let answer = r#"{"type":"assistant.message","data":{"messageId":"m","content":"Because."}}"#;
    for (stdout, code) in [(answer, 0), ("", 1)] {
        let (computer, options) = searching();
        let disk = Arc::clone(&computer.disk);
        let at_start = move |arguments: &[String], _own| {
            assert!(
                arguments.contains(&format!("@{TOKEN_FILE}")),
                "{arguments:?}"
            );
            assert!(disk.files()[TOKEN_FILE].contains("secret"));
            Map::new()
        };
        let printed = Printed {
            stdout: Some(format!("{stdout}\n")),
            code: Some(code),
            ..Printed::default()
        };
        let started = computer.print_from_cli_with(printed, at_start);
        let adapter = CopilotAdapter::new(computer.services());
        let answer = finish(adapter.answer_from_context("?", "/usr/bin/copilot", "/p", options));
        assert_eq!(answer.is_ok(), code == 0, "{answer:?}");
        assert_eq!(started.noted().len(), 1);
        assert_eq!(file_names(&computer.disk), ["/run/kept"]);
    }
}

#[test]
fn leaves_no_token_when_a_run_cannot_be_prepared() {
    let (computer, options) = searching();
    // What a write that fails halfway leaves.
    computer.disk.put(TOKEN_FILE, "secret");
    computer
        .disk
        .fail("write", TOKEN_FILE, ErrorKind::StorageFull);
    let adapter = CopilotAdapter::new(computer.services());
    let answer = finish(adapter.answer_from_context("?", "/usr/bin/copilot", "/p", options));
    assert!(answer.is_err());
    assert_eq!(file_names(&computer.disk), ["/run/kept"]);
}

/// A folder that was given serves a Copilot in a distro too, with the bridge to the app's server in it.
#[test]
fn runs_from_a_given_folder_in_a_distro() {
    let computer = Computer::new(WINDOWS, FakeDisk::default());
    computer.disk.put("C:/run/kept", "");
    let options = AnswerOptions {
        run_directory: Some(r"C:\run".to_owned()),
        ..searching().1
    };
    let disk = Arc::clone(&computer.disk);
    let at_start = move |arguments: &[String], _own| {
        let config = "@/mnt/c/run/copilot-answer-mcp.json".to_owned();
        assert!(arguments.contains(&config), "{arguments:?}");
        assert!(disk.files()["C:/run/copilot-answer-mcp.json"].contains("secret"));
        Map::new()
    };
    let answer = r#"{"type":"assistant.message","data":{"messageId":"m","content":"Because."}}"#;
    let printed = Printed {
        stdout: Some(format!("{answer}\n")),
        ..Printed::default()
    };
    let started = computer.print_from_cli_with(printed, at_start);
    let adapter = CopilotAdapter::new(computer.services());
    let cli = r"\\wsl.localhost\Ubuntu\usr\bin\copilot";
    let answer = finish(adapter.answer_from_context("?", cli, r"C:\p", options));
    assert_eq!(answer.unwrap(), "Because.");
    assert_eq!(started.noted().len(), 1);
    let relays = [r"start C:\run C:\run\events.jsonl", "close"];
    assert_eq!(computer.relays.noted(), relays);
    let left = file_names(&computer.disk);
    assert!(left.contains(&"C:/run/kept".to_owned()), "{left:?}");
    let is_config = |path: &String| path.ends_with("copilot-answer-mcp.json");
    assert!(!left.iter().any(is_config), "{left:?}");
}

async fn until(is_so: impl Fn() -> bool) {
    let waiting = async {
        while !is_so() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), waiting)
        .await
        .unwrap();
}

/// Copilot goes on when nobody waits for its answer.
#[test]
fn keeps_the_token_for_a_run_nobody_waits_for() {
    let (computer, options) = searching();
    let running = computer.leave_cli_running();
    let adapter = CopilotAdapter::new(computer.services());
    finish(async {
        let answer = adapter.answer_from_context("?", "/usr/bin/copilot", "/p", options);
        tokio::select! {
            _ = answer => unreachable!("nothing was printed yet"),
            () = until(|| !running.lock().unwrap().is_empty()) => {}
        }
        // Whatever ends with the caller has ended by then.
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(file_names(&computer.disk), [TOKEN_FILE, "/run/kept"]);
        let ended = ExitStatus {
            code: Some(0),
            signal: None,
        };
        let copilot = running.lock().unwrap().pop().unwrap();
        copilot.send(ChildEvent::Exit(ended.clone())).unwrap();
        copilot.send(ChildEvent::Close(ended)).unwrap();
        until(|| file_names(&computer.disk) == ["/run/kept"]).await;
    });
}

#[test]
fn names_a_task() {
    each_case("copilot-summarize", |case| {
        let computer = Computer::of(LINUX, case);
        let started = computer.print_from_cli(case.argument::<Printed>(1));
        let adapter = CopilotAdapter::new(computer.services());
        let (prompt, model): (String, Option<String>) = (case.argument(0), case.argument(2));
        let options = AnswerOptions {
            effort: model.as_ref().map(|_| "low".to_owned()),
            model,
            ..AnswerOptions::default()
        };
        let title = finish(adapter.summarize(&prompt, "/usr/bin/copilot", "/p", options));
        let result = match title {
            Ok(title) => json!({ "title": title }),
            Err(error) => json!({ "failed": error.to_string() }),
        };
        case.assert_returns(
            &json!({ "result": result, "started": with_recorded_session(&started, 1) }),
        );
    });
}

/// A launch whose config folder cannot be written whole does not start.
#[test]
fn starts_no_copilot_whose_config_folder_cannot_be_written() {
    let computer = Computer::new(LINUX, FakeDisk::default());
    let config = "/p/.kangentic/sessions/one/copilot-config/settings.json";
    computer
        .disk
        .fail("write", config, ErrorKind::PermissionDenied);
    let adapter = CopilotAdapter::new(computer.services());
    assert!(adapter.build_command(&session("one", "/p")).is_err());

    // A program with a dollar sign and no drive is one that PowerShell cannot be given, for the hint about
    // background commands as for the other hooks.
    let computer = Computer::new(WINDOWS, FakeDisk::default());
    let mut services = computer.services();
    services.hook = AgentHook::new("/a$pp/kangentic-hook", WINDOWS);
    let options = SpawnCommandOptions {
        mcp_server_enabled: Some(true),
        mcp_server_url: Some("http://127.0.0.1:4100/mcp/p/one".to_owned()),
        mcp_server_token: Some("secret".to_owned()),
        ..session("one", "/p")
    };
    assert!(
        CopilotAdapter::new(services)
            .build_command(&options)
            .is_err()
    );
}

/// A CLI in a distro that cannot be read is not asked what it can do.
#[tokio::test]
async fn says_that_a_copilot_of_an_unreadable_distro_takes_no_model() {
    let computer = Computer::new(WINDOWS, FakeDisk::default());
    computer.distro_is_off.store(true, Ordering::SeqCst);
    let adapter = CopilotAdapter::new(computer.services());
    let path = r"\\wsl.localhost\Ubuntu\usr\bin\copilot";
    let capabilities = adapter.discover_capabilities(path).await;
    assert_eq!(capabilities.supports_model_override, Some(false));
    assert!(computer.runs.asked().is_empty());
}
