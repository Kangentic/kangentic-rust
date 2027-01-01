//! Cursor's own files and its runs: `record/cursor-files.ts`.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, SshCliPlace};
use kangentic_agent_common::agent::host_files::PlaceFiles;
use kangentic_agent_cursor::*;
use kangentic_agent_cursor::{AnswerOptions, Retrieval, SettingsChangeSpec, SpawnCommandOptions};
use kangentic_agent_launch::answer::AnswerStreamEvent;
use kangentic_agent_launch::launch::{CreateSessionRequest, FreshSessionAgent};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{PermissionMode, SessionIdCreation};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::computer::{
    Computer, Host, LIMITS, LINUX, Printed, Record, WINDOWS, place_of, stored_place_of,
};
use crate::fake_disk::FakeDisk;
use crate::inputs::{Launch, pages_of};
use crate::outside::{answered, logged, printed};
use crate::{each_case, finish};

const CLI: &str = "/usr/bin/cursor-agent";
const FILE: &str = "/s/a.jsonl";

#[test]
fn finds_the_conversation_of_a_session() {
    for (fixture, platform) in [
        ("cursor-locate-linux", LINUX),
        ("cursor-locate-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            let adapter = CursorAdapter::new(computer.services());
            let (cwd, id): (String, String) = (case.argument(0), case.argument(2));
            let (place, reported) = (place_of(case, 1), case.argument::<Option<String>>(3));
            let (machine, place, reported) =
                (&computer.machine, place.as_ref(), reported.as_deref());
            case.assert_returns(&json!([
                cursor_transcript_file_path(machine, &cwd, &id, place),
                adapter.locate_session_history_file(&id, &cwd, place, reported),
                resolve_cursor_transcript_read_path(machine, &id, &cwd, place, reported),
            ]));
        });
    }
    each_case("cursor-on-host", |case| {
        let adapter = CursorAdapter::new(Computer::of(WINDOWS, case).services());
        let target = stored_place_of(case, 0).unwrap();
        case.assert_returns(&adapter.remote_transcript_files(
            "a",
            &case.argument::<String>(1),
            &target,
        ));
    });
}

#[test]
fn reads_a_conversation() {
    each_case("cursor-transcript", |case| {
        let machine = Computer::of(LINUX, case).machine;
        let most = case.argument::<Option<u64>>(1);
        let most = most.unwrap_or(LIMITS.parse_window_bytes);
        let parsed = parse_cursor_transcript(&machine, "c-1", FILE, most);
        case.assert_returns(
            &json!({ "entries": parsed.entries, "sourcePath": parsed.source_path }),
        );
    });
    each_case("cursor-transcript-pages", |case| {
        let machine = Computer::of(LINUX, case).machine;
        let read = |request: &_| read_cursor_transcript_page(&machine, "c-1", FILE, request);
        case.assert_returns(&pages_of(case, 1, read));
    });
    each_case("cursor-clock-before", |case| {
        let disk = FakeDisk::of(case);
        let places = case.argument::<Vec<u64>>(1).into_iter();
        let clocks = places.map(|place| cursor_timestamp_before(&disk, FILE, place).unwrap_or(0));
        case.assert_returns(&clocks.collect::<Vec<_>>());
    });
}

/// `Said` of the recording: what the CLI answers to each question.
#[derive(Clone, Default, Deserialize)]
struct Said {
    help: Value,
    models: Value,
    #[serde(default)]
    about: Value,
    #[serde(default)]
    chat: Value,
}

const HELP: &str = "  --model <model>           Model to use (e.g., gpt-5, sonnet-4)\n";
const MODELS: &str = "Available models\n\nauto - Auto (default)\ngpt-5.3-codex-high - Codex 5.3 High\ncomposer-2.5 - Composer 2.5 (current)\ncursor-grok-4.5-high - Cursor Grok 4.5 High\nclaude-fable-5-high - Claude Fable 5 1M (NO ZDR)\n\nTip: use --model <id> to switch.\n";

impl Said {
    /// `known` of the recording.
    fn known() -> Self {
        Self {
            help: json!({ "stdout": HELP }),
            models: json!({ "stdout": MODELS }),
            ..Self::default()
        }
    }

    fn on(self, platform: kangentic_agent_common::Platform, case: &Case) -> Computer {
        Computer::with_programs(platform, FakeDisk::of(case), move |run| {
            let about = [
                ("--list-models", &self.models),
                (" about ", &self.about),
                ("create-chat", &self.chat),
            ];
            let asked = about.iter().find(|(word, _)| run.contains(word));
            let answer = asked.map_or(&self.help, |(_, answer)| *answer);
            match answer {
                Value::Null => answered(&json!({ "missing": true })),
                answer => answered(answer),
            }
        })
    }
}

#[test]
fn asks_the_cli_what_it_can_do() {
    for (fixture, platform) in [
        ("cursor-discover-linux", LINUX),
        ("cursor-discover-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = case.argument::<Said>(0).on(platform, case);
            let adapter = CursorAdapter::new(computer.services());
            let result = finish(async {
                let failing = case.raw_argument(2).and_then(Value::as_u64).unwrap_or(0);
                let mut answers = Vec::new();
                for call in case.argument::<Vec<String>>(1) {
                    let is_off = (answers.len() as u64) < failing;
                    computer.distro_is_off.store(is_off, Ordering::SeqCst);
                    let path = call.trim_end_matches('!');
                    answers.push(
                        adapter
                            .discover_capabilities(path, call.ends_with('!'))
                            .await,
                    );
                }
                answers
            });
            case.assert_returns(&json!({ "result": result, "asked": computer.runs.asked() }));
        });
    }
}

#[test]
fn names_a_model_by_the_list_of_the_cli() {
    each_case("cursor-named", |case| {
        let adapter = CursorAdapter::new(Said::known().on(LINUX, case).services());
        if case.argument(0) {
            finish(adapter.discover_capabilities(CLI, false));
        }
        let name: String = case.argument(1);
        let options = SpawnCommandOptions {
            model: Some(name.clone()),
            ..SpawnCommandOptions::new(CLI, "/p", PermissionMode::Default)
        };
        let change = SettingsChangeSpec {
            model_changed: true,
            model: Some(&name),
            effort_changed: true,
            effort: Some("high"),
        };
        let init = json!({ "type": "system", "subtype": "init", "model": name });
        case.assert_returns(&json!({
            "command": adapter.build_command(&options),
            "typed": adapter.injection_sequence(change),
            "configured": adapter.configured_model_from_command(&format!("cursor-agent --model \"{name}\"")),
            "shown": adapter.usage_from_output(&format!("{init}\n")),
        }));
    });
}

/// A session says its model by the name people read. That is no id, so it is never a row of its own to pick.
#[test]
fn a_name_a_session_showed_is_not_added_to_the_models() {
    let computer = Computer::with_programs(LINUX, FakeDisk::default(), |run| {
        printed(if run.contains("--list-models") {
            "composer-2 - Composer 2\ngpt-5.3-codex-high - Codex 5.3 High\n"
        } else {
            "--model <model>"
        })
    });
    let adapter = CursorAdapter::new(computer.services());
    let listed = finish(adapter.discover_capabilities(CLI, false));
    let ids = ["composer-2", "gpt-5.3-codex-high"].map(str::to_owned);
    assert_eq!(listed.models.as_deref(), Some(&ids[..]));
    for (name, id) in [
        ("Codex 5.3 High", "gpt-5.3-codex-high"),
        ("Grok 9 Fast", "Grok 9 Fast"),
    ] {
        let init = json!({ "type": "system", "subtype": "init", "model": name });
        let usage = adapter.usage_from_output(&format!("{init}\n")).unwrap();
        assert_eq!(usage.model.unwrap().id, id);
    }
    assert_eq!(finish(adapter.discover_capabilities(CLI, false)), listed);
}

/// `more` of the recording.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[derive(Default)]
struct Attaching {
    taking_back: bool,
    disposes: bool,
    lists: bool,
}

#[test]
fn asks_which_model_a_session_uses() {
    for (fixture, platform) in [
        ("cursor-attach-linux", LINUX),
        ("cursor-attach-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let said = Said {
                about: case.raw_argument(2).unwrap().clone(),
                ..Said::known()
            };
            let computer = said.on(platform, case);
            let adapter = CursorAdapter::new(computer.services());
            let mut options = case.argument::<Launch>(0).options(CLI);
            options.pty_session_id = Some("s".to_owned());
            let place = place_of(case, 1);
            options.cli_target =
                place.map(|place| CliTarget::new(place, "/home/dev/my bin/cursor-agent"));
            let more: Attaching = case.argument(3);
            let applied = Arc::new(Mutex::new(Vec::new()));
            let heard = Arc::clone(&applied);
            finish(async {
                if more.lists {
                    adapter.discover_capabilities(CLI, false).await;
                }
                let _ = adapter.build_command(&options);
                let apply = Box::new(move |usage| heard.lock().unwrap().push(usage));
                let attachment = adapter.attach_session("s", more.taking_back, apply);
                let attachment = (!more.disposes).then_some(attachment);
                for _ in 0..20 {
                    tokio::task::yield_now().await;
                }
                drop(attachment);
            });
            let result = applied.lock().unwrap().clone();
            case.assert_returns(&json!({ "result": result, "asked": computer.runs.asked() }));
        });
    }
}

#[test]
fn creates_a_chat_before_a_session() {
    for (fixture, platform) in [
        ("cursor-create-chat-linux", LINUX),
        ("cursor-create-chat-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let said = Said {
                chat: case.raw_argument(0).unwrap().clone(),
                ..Said::known()
            };
            let computer = said.on(platform, case);
            let adapter = CursorAdapter::new(computer.services());
            let chat = case.raw_argument(0).unwrap()["stdout"].as_str();
            let host = Arc::new(Host::answering(chat.unwrap_or_default()));
            let mut place = place_of(case, 2);
            if let Some(CliPlace::Ssh(place)) = &mut place {
                place.files = Some(PlaceFiles(Arc::clone(&host) as _));
            }
            let is_on_host = place.is_some();
            let request = CreateSessionRequest {
                cli_path: case.argument(1),
                working_directory: "/p".to_owned(),
                place,
                server: None,
            };
            let (created, lines) = logged(|| finish(adapter.create_session_id(request)));
            let mut created = json!(created.unwrap());
            if is_on_host {
                created["onHost"] = json!(*host.asked.lock().unwrap());
            }
            case.assert_returns(&json!({
                "result": { "result": created, "lines": lines },
                "asked": computer.runs.asked(),
            }));
        });
    }
}

/// `Asked` of the recording.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    model: Option<String>,
    #[serde(default)]
    searches: bool,
    #[serde(default)]
    listens: bool,
    run_directory: Option<String>,
    #[serde(default)]
    in_distro: bool,
}

const CHAT: &str = "0be67127-e43c-49ca-959b-5ec0742ab328";

/// Asks as the recording does, and compares all there is to see.
fn check_answer(case: &Case) {
    let asked: Asked = case.argument(0);
    let (platform, cli, cwd, home) = if asked.in_distro {
        let cli = r"\\wsl.localhost\Ubuntu\usr\bin\cursor-agent";
        (WINDOWS, cli, r"C:\p", "//wsl.localhost/Ubuntu/home/dev")
    } else {
        (LINUX, CLI, "/p", "/home/dev")
    };
    let computer = Computer::of(platform, case);
    let disk = Arc::clone(&computer.disk);
    let at_start = move |_: &[String], own: Record| {
        for chat in ["w1/other", &format!("w2/{CHAT}")] {
            disk.put(&format!("{home}/.cursor/chats/{chat}/x"), "x");
        }
        Record::from_iter([("own".to_owned(), Value::Object(own))])
    };
    let started = computer.print_from_cli_with(case.argument::<Printed>(1), at_start);
    let adapter = CursorAdapter::new(computer.services());
    let events: Arc<Mutex<Vec<AnswerStreamEvent>>> = Arc::default();
    let heard = Arc::clone(&events);
    let options = AnswerOptions {
        model: asked.model,
        effort: None,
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
    each_case("cursor-ask", check_answer);
    each_case("cursor-ask-distro", check_answer);
}

#[test]
fn names_a_task() {
    each_case("cursor-summarize", |case| {
        let computer = Computer::of(LINUX, case);
        let started = computer.print_from_cli(case.argument::<Printed>(1));
        let adapter = CursorAdapter::new(computer.services());
        let (prompt, model): (String, Option<String>) = (case.argument(0), case.argument(2));
        let title = finish(adapter.summarize(&prompt, CLI, "/p", model.as_deref()));
        let result = match title {
            Ok(title) => json!({ "title": title }),
            Err(error) => json!({ "failed": error.to_string() }),
        };
        case.assert_returns(&json!({ "result": result, "started": started.noted() }));
    });
}

#[test]
fn keeps_the_folder_for_answers() {
    for (fixture, platform) in [
        ("cursor-remove-chat-linux", LINUX),
        ("cursor-remove-chat-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            remove_cursor_chat(
                &computer.machine,
                &case.argument::<String>(0),
                place_of(case, 1).as_ref(),
            );
            case.assert_files(&computer.disk.files());
        });
    }
    let entry_of = |bridge| {
        if bridge {
            CursorMcpEntry::Bridge
        } else {
            CursorMcpEntry::Address
        }
    };
    each_case("cursor-entries", |case| {
        case.assert_returns(&entry_of(case.argument(0)).to_json());
    });
    each_case("cursor-workspace", |case| {
        let disk = FakeDisk::of(case);
        write_cursor_answer_workspace(&disk, LINUX, "/answers", entry_of(case.argument(1)))
            .unwrap();
        case.assert_files(&disk.files());
    });
}

/// A chat that ran out of its time is told apart from one that failed, on a host as on this computer.
#[test]
fn says_whether_a_chat_on_a_host_timed_out_or_could_not_be_asked_for() {
    for (answer, timed_out) in [(Some("times out"), true), (None, false)] {
        let computer = Computer::new(LINUX, FakeDisk::default());
        let adapter = CursorAdapter::new(computer.services());
        let place = CliPlace::Ssh(SshCliPlace {
            host_id: "host-a".to_owned(),
            home: "/home/dev".to_owned(),
            shell_name: "bash".to_owned(),
            local_home: "/home/dev/hosts/host-a".to_owned(),
            roots: Vec::new(),
            linux_cli_path: None,
            files: answer.map(|answer| PlaceFiles(Arc::new(Host::answering(answer)) as _)),
        });
        let request = CreateSessionRequest {
            cli_path: "cursor-agent".to_owned(),
            working_directory: "/p".to_owned(),
            place: Some(place),
            server: None,
        };
        let created = finish(adapter.create_session_id(request)).unwrap();
        match created {
            SessionIdCreation::Timeout { .. } => assert!(timed_out),
            SessionIdCreation::Failed { .. } => assert!(!timed_out),
            other => unreachable!("{other:?}"),
        }
    }
}
