//! Factory's Droid.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_common::agent::cli::cli_target::place_from_stored;
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_droid::adapter::{HeadlessModel, SpawnCommandOptions};
use kangentic_agent_droid::browser_servers::droid_browser_server_names;
use kangentic_agent_droid::capability_discovery::*;
use kangentic_agent_droid::command_builder::{DROID_HOOK_SETTINGS_FILE, droid_permission_flags};
use kangentic_agent_droid::detector::parse_droid_version;
use kangentic_agent_droid::droid_adapter::*;
use kangentic_agent_droid::hook_manager::*;
use kangentic_agent_droid::idle_prompt::draws_droid_idle_prompt;
use kangentic_agent_droid::session_id_capture::cwd_to_session_slug;
use kangentic_agent_droid::startup_failure::identify_droid_user_setup_failure;
use kangentic_agent_droid::transcript_cleanup::{SharedCleanup, clean_droid_transcript};
use kangentic_agent_droid::transcript_parser::*;
use kangentic_agent_droid::{Machine, MatchedCommand};
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_shared_types::{
    EventType, StoredCliTarget, TranscriptEntry, TranscriptPageDirection,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::computer::{assert_pages, place_of, stored_host, target_of};
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::outside::{Answer, Outside, Warnings};
use crate::{Computer, assert_constant, each_case};

const FILE: &str = "/home/dev/.factory/sessions/-home-dev-app/c-1.jsonl";
const ID: &str = "0a1b2c3d-0000-4000-8000-0123456789ab";

fn droid_on(computer: &Computer, outside: &Outside) -> DroidAdapter {
    let machine = computer.machine.clone();
    let hook = AgentHook::new("/app/agent-hook", machine.platform);
    let (services, runs) = (outside.services(computer), outside.cli_runs(computer));
    // The recordings have the settings file here.
    DroidAdapter::new(
        machine,
        services,
        runs,
        hook,
        r"C:\data\config.json".to_owned(),
    )
}

/// A Droid that runs nothing.
fn droid(computer: &Computer) -> DroidAdapter {
    droid_on(computer, &Outside::silent(computer.machine.platform))
}

fn linux() -> Computer {
    Computer::with(FakeDisk::default(), Platform::Linux)
}

#[test]
fn says_what_droid_can_do() {
    assert_constant("droid-declaration", &DROID);
    let adapter = droid(&linux());
    let first_outputs = ["", "x", "\x1b[?25l", "a\x1b[?25lb", "\x1b[?25h"];
    let texts = json!({
        "telemetry": adapter.live_telemetry_unsupported(),
        "firstOutputs": first_outputs.map(|output| adapter.detect_first_output(output)),
    });
    assert_constant("droid-texts", &texts);
    let files = json!({ "home": DROID_REMOTE_FILES.home, "project": DROID_REMOTE_FILES.project });
    let answers = adapter.answer_capabilities();
    assert_constant(
        "droid-remote-files",
        &json!([
            files,
            DROID_REMOTE_SESSION_FILES,
            droid_file_change_tools(),
            answers
        ]),
    );
    assert!(DROID_REMOTE_FILES.private.is_empty());
    assert_eq!(adapter.accounts().key_env_vars, ["FACTORY_API_KEY"]);
}

#[test]
fn reads_what_droid_prints() {
    each_case("droid-version", |case| {
        case.assert_returns(&parse_droid_version(&case.argument::<String>(0)));
    });
    each_case("droid-setup-failure", |case| {
        case.assert_returns(&identify_droid_user_setup_failure(
            &case.argument::<String>(0),
        ));
    });
    each_case("droid-idle-prompt", |case| {
        case.assert_returns(&draws_droid_idle_prompt(&case.argument::<String>(0)));
    });
    each_case("droid-models", |case| {
        let list = parse_droid_exec_help_models(&case.argument::<String>(0));
        let models: Vec<&String> = list.display_names.keys().collect();
        case.assert_returns(&(models, &list.display_names, &list.effort_levels));
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HookOptions {
    #[serde(default)]
    capture_prompt_text: bool,
    browser_policy: Option<Matched>,
    design_edit: Option<Matched>,
}

#[derive(Deserialize)]
struct Matched {
    matcher: String,
    command: String,
}

impl From<Matched> for MatchedCommand {
    fn from(Matched { matcher, command }: Matched) -> Self {
        Self { matcher, command }
    }
}

#[test]
fn gives_a_session_its_hooks() {
    each_case("droid-session-hooks", |case| {
        let context: String = case.argument(0);
        let start = parse_droid_session_start(&context);
        case.assert_returns(&(parse_droid_session_id_from_hook(&context), start));
    });
    each_case("droid-hook-settings", |case| {
        let options: HookOptions = case.argument(0);
        let options = DroidHookOptions {
            capture_prompt_text: options.capture_prompt_text,
            browser_policy: options.browser_policy.map(Into::into),
            design_edit: options.design_edit.map(Into::into),
        };
        let command = |event: EventType, directives: &[String]| {
            let words = [event.as_str()].into_iter();
            let words = words.chain(directives.iter().map(String::as_str));
            Ok(words.collect::<Vec<_>>().join(" "))
        };
        case.assert_returns(&build_droid_hook_settings(&command, &options).unwrap());
    });
    each_case("droid-event-command", |case| {
        let hook = AgentHook::new("/app/agent-hook", Platform::Linux);
        let events: String = case.argument(0);
        let command = droid_event_command(&hook, &events);
        let settings = build_droid_hook_settings(&command, &DroidHookOptions::default()).unwrap();
        let command = settings["hooks"]["PreCompact"][0]["hooks"][0]["command"].as_str();
        let (_, arguments) = command.unwrap().split_once("event-bridge ").unwrap();
        case.assert_returns(&arguments);
    });
    each_case("droid-browser-spec", |case| {
        let config_path: String = case.argument(1);
        case.assert_returns(&droid_browser_policy_spec(case.argument(0), &config_path));
    });
    each_case("droid-design-spec", |case| {
        let folders: Vec<String> = case.argument(0);
        let machine = Computer::of(case).machine;
        case.assert_returns(&droid_design_edit_spec(&machine, &folders, None));
    });
    each_case("droid-browser-servers", |case| {
        let cwd: String = case.argument(1);
        let machine = Computer::of(case).machine;
        case.assert_returns(&droid_browser_server_names(&machine, &cwd, None));
    });
}

#[test]
fn builds_the_command_of_a_session() {
    each_case("droid-flags", |case| {
        case.assert_returns(&droid_permission_flags(case.argument(0)));
    });
    each_case("droid-exec-arguments", |case| {
        let (model, effort): (Option<String>, Option<String>) =
            (case.argument(0), case.argument(1));
        let choice = HeadlessModel {
            model: model.as_deref(),
            effort: effort.as_deref(),
        };
        case.assert_returns(&droid_exec_model_args(choice));
    });
    for (fixture, platform) in [
        ("droid-command-linux", Platform::Linux),
        ("droid-command-win32", Platform::Windows),
        ("droid-command-wsl", Platform::Windows),
        ("droid-command-ssh", Platform::Windows),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::with(FakeDisk::of(case), platform);
            let adapter = droid(&computer);
            let mut options: SpawnCommandOptions = case.argument(0);
            if fixture.ends_with("-wsl") || fixture.ends_with("-ssh") {
                options.cli_target = target_of(case, 1);
            }
            let command = adapter.build_command(&options);
            let environment = adapter.build_env(&options);
            case.assert_returns(&json!({ "command": command, "environment": environment }));
            case.assert_files(&computer.disk.files());
        });
    }
}

/// What a session on a host left in the copy of its project here, which the app writes back to the host.
#[test]
fn a_session_on_a_host_leaves_the_file_of_the_user_as_it_was() {
    each_case("droid-release-ssh", |case| {
        let computer = Computer::with(FakeDisk::of(case), Platform::Windows);
        let adapter = droid(&computer);
        let mut options: SpawnCommandOptions = case.argument(0);
        options.cli_target = target_of(case, 1);
        let _ = adapter.build_command(&options);
        let written = computer.disk.files();
        assert!(written.values().all(|text| !text.contains("not-for-disk")));
        adapter.remove_hooks(&options.cwd, Some("pty-1"));
        case.assert_files(&computer.disk.files());
    });
}

#[test]
fn takes_its_entry_out_of_the_folder() {
    each_case("droid-remove-hooks", |case| {
        let computer = Computer::of(case);
        droid(&computer).remove_hooks("/home/dev/app", None);
        case.assert_files(&computer.disk.files());
    });
}

#[test]
fn reads_a_conversation() {
    each_case("droid-slug", |case| {
        case.assert_returns(&cwd_to_session_slug(&case.argument::<String>(0)));
    });
    for (fixture, platform) in [
        ("droid-transcript-file-linux", Platform::Linux),
        ("droid-transcript-file-win32", Platform::Windows),
    ] {
        each_case(fixture, |case| {
            let machine = Computer::with(FakeDisk::default(), platform).machine;
            let (id, cwd): (String, String) = (case.argument(0), case.argument(1));
            let place = platform.is_windows().then(|| place_of(case, 2)).flatten();
            case.assert_returns(&droid_transcript_file_path(
                &machine,
                &id,
                &cwd,
                place.as_ref(),
            ));
        });
    }
    each_case("droid-transcript", |case| {
        let parsed = droid(&Computer::of(case)).parse_transcript("c-1", "/home/dev/app", None);
        assert_eq!(parsed.source_path, FILE);
        case.assert_returns(&parsed.entries);
    });
    each_case("droid-transcript-page", |case| {
        let adapter = droid(&Computer::of(case));
        assert_pages(case, |request| {
            adapter.read_transcript_page("c-1", "/home/dev/app", request, None)
        });
    });
}

/// From `droid-transcript-parser.test.ts`: a message without an id is named by its line, and the lines before the part
/// that is read count too.
#[test]
fn names_a_message_by_its_line_in_a_file_too_long_to_read() {
    let line = |text: &str| {
        let content = json!([{ "type": "text", "text": text }]);
        let message = json!({ "role": "user", "content": content });
        json!({ "type": "message", "timestamp": "2026-04-09T00:00:00Z", "message": message })
            .to_string()
    };
    let long = line(&"q".repeat(20 * 1024 * 1024));
    let computer = linux();
    let text = [line("first"), long, line("third"), line("fourth")].join("\n");
    computer.disk.put(FILE, text);
    let entries = parse_droid_transcript(&computer.machine, "c-1", FILE);
    let ids: Vec<_> = entries
        .iter()
        .filter_map(|entry| match entry {
            TranscriptEntry::User { uuid, .. } => Some(uuid.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["c-1:2", "c-1:3"]);
    assert!(matches!(entries[0], TranscriptEntry::System { .. }));
}

/// The part of the shared cleanup that the recorded drawings need: no line of them is one that every agent has.
struct Cleanup;

impl SharedCleanup for Cleanup {
    fn filter_noise_lines(&self, mut lines: Vec<String>, patterns: &[JsRegex]) -> Vec<String> {
        lines.retain(|line| !patterns.iter().any(|pattern| pattern.is_match(line)));
        lines
    }

    fn finalize_transcript(&self, text: &str) -> Option<String> {
        let text = JsRegex::new(r"\n{3,}", "g").replace_all(text, "\n\n");
        Some(text.trim().to_owned()).filter(|text| !text.is_empty())
    }
}

#[test]
fn takes_the_conversation_out_of_the_drawings() {
    each_case("droid-cleanup", |case| {
        case.assert_returns(&clean_droid_transcript(
            &case.argument::<String>(0),
            &Cleanup,
        ));
    });
}

#[test]
fn takes_the_conversations_along_when_a_project_moves() {
    each_case("droid-relocation", |case| {
        let computer = Computer::of(case);
        droid(&computer).on_project_relocated("/p/old", "/p/new");
        case.assert_files(&computer.disk.files());
    });
    // The recorder's disk moves only files. Here a whole folder goes, and one of a worktree.
    let computer = linux();
    let disk = &computer.disk;
    disk.put_folder("/p/new/.kangentic/worktrees/feat-x");
    let sessions = "/home/dev/.factory/sessions";
    disk.put(&format!("{sessions}/-p-old/a.jsonl"), "a");
    disk.put(&format!("{sessions}/-p-old2/s.jsonl"), "s");
    disk.put(
        &format!("{sessions}/-p-old-.kangentic-worktrees-feat-x/w.jsonl"),
        "w",
    );
    droid(&computer).on_project_relocated("/p/old", "/p/new");
    let moved = [
        ("-p-new-.kangentic-worktrees-feat-x/w.jsonl", "w"),
        ("-p-new/a.jsonl", "a"),
        ("-p-old2/s.jsonl", "s"),
    ]
    .map(|(name, text)| (format!("{sessions}/{name}"), text.to_owned()));
    assert_eq!(disk.files(), BTreeMap::from(moved));
}

#[test]
fn a_folder_that_cannot_be_moved_does_not_stop_the_others() {
    let computer = linux();
    let disk = &computer.disk;
    disk.put_folder("/p/new/.kangentic/worktrees/feat-x");
    let sessions = "/home/dev/.factory/sessions";
    let project = format!("{sessions}/-p-old");
    disk.put(&format!("{project}/a.jsonl"), "a");
    disk.put(
        &format!("{project}-.kangentic-worktrees-feat-x/w.jsonl"),
        "w",
    );
    disk.fail("rename", &project, ErrorKind::PermissionDenied);
    let warnings = Warnings::listen();
    droid(&computer).on_project_relocated("/p/old", "/p/new");
    let files: Vec<String> = disk.files().into_keys().collect();
    let worktree = format!("{sessions}/-p-new-.kangentic-worktrees-feat-x/w.jsonl");
    assert_eq!(files, [worktree, format!("{project}/a.jsonl")]);
    assert!(
        warnings.all()[0].starts_with("[DROID_RELOCATE] Failed to migrate sessions for /p/old: ")
    );
}

/// `mergeDirectoryInto` of `relocation-utils.ts`: the file that cannot be moved stays where it was, and so does its folder.
#[test]
fn a_session_that_cannot_be_moved_is_kept_in_the_old_folder() {
    let computer = linux();
    let disk = &computer.disk;
    let sessions = "/home/dev/.factory/sessions";
    let (old, new) = (format!("{sessions}/-p-old"), format!("{sessions}/-p-new"));
    disk.put(&format!("{old}/a.jsonl"), "a");
    disk.put(&format!("{old}/b.jsonl"), "b");
    disk.put(&format!("{new}/c.jsonl"), "c");
    disk.fail(
        "rename",
        &format!("{old}/b.jsonl"),
        ErrorKind::PermissionDenied,
    );
    droid(&computer).on_project_relocated("/p/old", "/p/new");
    let kept: Vec<(String, String)> = disk.files().into_iter().collect();
    let expected = [(&new, "a"), (&new, "c"), (&old, "b")]
        .map(|(folder, name)| (format!("{folder}/{name}.jsonl"), name.to_owned()));
    assert_eq!(kept, expected);
}

const MCP_FILE: &str = "/work/.factory/mcp.json";

/// A session with the app's MCP server, in `/work`.
fn session(pty_session_id: &str) -> SpawnCommandOptions {
    let options = json!({
        "agentPath": "/usr/bin/droid",
        "taskId": "task-1",
        "cwd": "/work",
        "permissionMode": "default",
        "shell": "bash",
        "eventsOutputPath": format!("/s/{pty_session_id}/events.jsonl"),
        "mcpServerUrl": format!("http://127.0.0.1:1/{pty_session_id}"),
        "mcpServerToken": "x",
        "ptySessionId": pty_session_id,
    });
    serde_json::from_value(options).unwrap()
}

fn in_work(computer: &Computer) -> Option<Value> {
    let text = computer.disk.files().remove(MCP_FILE)?;
    Some(serde_json::from_str(&text).unwrap())
}

/// The help of the interactive Droid lists no `--model`, and Droid ends on a flag it does not know. The options have no
/// effort at all.
#[test]
fn a_model_is_not_passed_to_a_droid_in_a_terminal() {
    let computer = linux();
    let adapter = droid(&computer);
    for (session_id, resume) in [(None, false), (Some(ID), true)] {
        let plain = SpawnCommandOptions {
            session_id: session_id.map(str::to_owned),
            resume,
            ..session("a")
        };
        let with_model = SpawnCommandOptions {
            model: Some("claude-opus-5".to_owned()),
            ..plain.clone()
        };
        let command = adapter.build_command(&with_model);
        assert!(!command.contains("claude-opus-5"), "{command}");
        assert_eq!(command, adapter.build_command(&plain));
    }
}

/// Not recorded, because the original's commands have the folder of its scripts in them. What each hook says is
/// recorded in `droid-hook-settings`. This is what a session on this computer puts in.
#[test]
fn a_session_on_this_computer_gets_its_hooks_in_a_file() {
    for (platform, folder, events) in [
        (Platform::Linux, "/s/a", "/s/a/events.jsonl"),
        (Platform::Windows, "C:/s/a", r"C:\s\a\events.jsonl"),
    ] {
        let computer = Computer::with(FakeDisk::default(), platform);
        let servers = json!({ "mcpServers": { "e2e-browser": { "args": ["@playwright/mcp"] } } });
        computer.disk.put(MCP_FILE, servers.to_string());
        let hooks_of = |options: &SpawnCommandOptions| {
            let _ = droid(&computer).build_command(options);
            let text = computer
                .disk
                .files()
                .remove(&format!("{folder}/droid-settings.json"));
            serde_json::from_str::<Value>(&text.unwrap()).unwrap()["hooks"].take()
        };
        let command = |entry: &Value| entry["hooks"][0]["command"].as_str().unwrap().to_owned();
        let mut options = session("a");
        options.events_output_path = Some(events.to_owned());
        let plain = hooks_of(&options);
        assert_eq!(plain["PreToolUse"].as_array().unwrap().len(), 2);
        options.capture_prompt_text = true;
        options.edit_folders = Some(vec!["/work/.kangentic/drawings/1".to_owned()]);
        let hooks = hooks_of(&options);
        let [tool, browser, design] = hooks["PreToolUse"].as_array().unwrap().as_slice() else {
            unreachable!("three entries")
        };
        let events = format!("{folder}/events.jsonl");
        assert!(command(tool).contains("event-bridge") && command(tool).contains(&events));
        for (entry, script, held) in [
            (
                browser,
                "browser-policy-bridge",
                ["e2e-browser", r"C:\\data\\config.json"],
            ),
            (
                design,
                "design-edit-bridge",
                ["/work/.kangentic/drawings/1", "file_path"],
            ),
        ] {
            let command = command(entry);
            assert!(command.contains(script), "{command}");
            let spec = command
                .split(' ')
                .next_back()
                .unwrap()
                .trim_matches(['"', '\'']);
            let spec = String::from_utf8(STANDARD.decode(spec).unwrap()).unwrap();
            assert!(held.iter().all(|part| spec.contains(part)), "{spec}");
        }
        let prompt = |hooks: &Value| command(&hooks["UserPromptSubmit"][0]);
        assert!(prompt(&hooks).len() > prompt(&plain).len());
    }
}

/// The entry names no session, so the second session leaves the file its neighbor has read alone.
#[test]
fn sessions_of_a_folder_share_one_entry() {
    let computer = linux();
    let adapter = droid(&computer);
    let command = adapter.build_command(&session("a"));
    assert_eq!(
        command,
        "/usr/bin/droid --cwd /work --settings /s/a/droid-settings.json"
    );
    let entry =
        json!({ "type": "stdio", "command": "/app/agent-hook", "args": ["mcp-relay-bridge"] });
    assert_eq!(
        in_work(&computer).unwrap()["mcpServers"]["kangentic"],
        entry
    );
    // Any write would give the file the time of the recordings again.
    let written = computer.disk.files().remove(MCP_FILE).unwrap();
    computer
        .disk
        .put_at(MCP_FILE, written, RECORDED_AT_MS + 5_000, 1);
    let _ = adapter.build_command(&session("b"));
    assert_eq!(computer.disk.times()[MCP_FILE], 5);
    let environment = adapter.build_env(&session("b")).unwrap();
    assert_eq!(environment["KANGENTIC_MCP_URL"], "http://127.0.0.1:1/b");

    adapter.remove_hooks("/work", Some("a"));
    adapter.remove_hooks("/work", Some("a"));
    assert!(in_work(&computer).is_some(), "b still uses it");
    adapter.remove_hooks("/work", Some("b"));
    assert!(in_work(&computer).is_none());
}

#[test]
fn keeps_the_servers_of_the_user() {
    let computer = linux();
    let mine = json!({ "mcpServers": { "mine": { "command": "x" } } });
    computer.disk.put(MCP_FILE, mine.to_string());
    let adapter = droid(&computer);
    let _ = adapter.build_command(&session("a"));
    let servers = in_work(&computer).unwrap()["mcpServers"].clone();
    assert_eq!(servers.as_object().unwrap().len(), 2);
    adapter.remove_hooks("/work", Some("a"));
    assert_eq!(in_work(&computer), Some(mine));
    // JavaScript spreads a text by its UTF-16 units, so the emoji is two. Not recorded, because the original writes each
    // half, which Rust's text cannot hold.
    computer
        .disk
        .put(MCP_FILE, json!({ "mcpServers": "a😀" }).to_string());
    let _ = adapter.build_command(&session("b"));
    let servers = in_work(&computer).unwrap()["mcpServers"].take();
    let names: Vec<&String> = servers.as_object().unwrap().keys().collect();
    assert_eq!(names, ["0", "1", "2", "kangentic"]);
}

/// From `droid-adapter.test.ts` and `droid-wsl.test.ts`: what cannot be written costs the session that part alone.
#[test]
fn starts_without_what_it_cannot_write() {
    let computer = linux();
    let warnings = Warnings::listen();
    let settings_path = format!("/s/a/{DROID_HOOK_SETTINGS_FILE}");
    computer
        .disk
        .fail("write", &settings_path, ErrorKind::PermissionDenied);
    let command = droid(&computer).build_command(&session("a"));
    assert_eq!(command, "/usr/bin/droid --cwd /work");
    assert!(warnings.all()[0].starts_with(
        "[droid] Could not write the hook settings file; the session runs without hooks: /s/a/droid-settings.json"
    ));
    assert!(in_work(&computer).is_some());

    each_case("droid-command-wsl", |case| {
        let mut options: SpawnCommandOptions = case.argument(0);
        if options.events_output_path.is_none() {
            return;
        }
        options.cli_target = target_of(case, 1);
        let computer = Computer::with(FakeDisk::of(case), Platform::Windows);
        let copy = r"C:\Users\dev\site\.kangentic\droid-wsl-hook.sh";
        computer
            .disk
            .fail("write", copy, ErrorKind::PermissionDenied);
        let warnings = Warnings::listen();
        assert!(
            droid(&computer)
                .build_command(&options)
                .contains(" --settings ")
        );
        assert!(warnings.all()[0].starts_with(
            "[droid] Could not prepare the MCP relay; the session runs without Kangentic tools: "
        ));
        let config = "C:/Users/dev/site/.factory/mcp.json";
        let before = case.files().get(config).cloned();
        assert_eq!(computer.disk.files().remove(config), before);
    });
}

#[tokio::test(start_paused = true)]
async fn waits_for_the_file_of_a_conversation() {
    let computer = linux();
    let adapter = Arc::new(droid(&computer));
    let start = tokio::time::Instant::now();
    assert_eq!(
        adapter
            .locate_session_history_file("c-1", "/home/dev/app", None)
            .await,
        None
    );
    assert_eq!(start.elapsed(), Duration::from_secs(5));

    let looking = tokio::spawn({
        let adapter = Arc::clone(&adapter);
        async move {
            adapter
                .locate_session_history_file("c-1", "/home/dev/app", None)
                .await
        }
    });
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    computer.disk.put(FILE, "");
    assert_eq!(looking.await.unwrap().as_deref(), Some(FILE));

    // A copy from a host is there or not.
    let start = tokio::time::Instant::now();
    let place = place_from_stored(&stored_host()).unwrap();
    let looked = adapter.locate_session_history_file("c-1", "/home/dev/app", Some(&place));
    assert_eq!(looked.await, None);
    assert_eq!(start.elapsed(), Duration::ZERO);

    let copied = FILE.replace("/home/dev", "/mirror");
    let content = json!([{ "type": "text", "text": "hi" }]);
    let message = json!({ "type": "message", "message": { "role": "user", "content": content } });
    computer.disk.put(&copied, format!("{message}\n"));
    let looked = adapter.locate_session_history_file("c-1", "/home/dev/app", Some(&place));
    assert_eq!(looked.await.as_ref(), Some(&copied));
    let parsed = adapter.parse_transcript("c-1", "/home/dev/app", Some(&place));
    assert_eq!((parsed.source_path, parsed.entries.len()), (copied, 1));
    let request = TranscriptPageReadRequest {
        direction: TranscriptPageDirection::After,
        cursor: Some("j:0".to_owned()),
        position: None,
        until_position: None,
        max_bytes: 1_000,
        source_token: None,
        probe: false,
    };
    let page = adapter.read_transcript_page("c-1", "/home/dev/app", &request, Some(&place));
    assert!(matches!(page, TranscriptPageRead::Page(_)));
}

#[tokio::test(start_paused = true)]
async fn finds_the_id_of_a_conversation_that_was_just_started() {
    let computer = linux();
    let folder = "/home/dev/.factory/sessions/-home-dev-app";
    let put = |name: &str, seconds: i64| {
        let changed_at_ms = RECORDED_AT_MS + seconds * 1000;
        computer
            .disk
            .put_at(&format!("{folder}/{name}"), "", changed_at_ms, 1);
    };
    let other = |digit: u8| format!("0a1b2c3d-0000-4000-8000-00000000000{digit}");
    let adapter = Arc::new(droid(&computer));
    let capture = || {
        let adapter = Arc::clone(&adapter);
        async move {
            adapter
                .capture_session_id(RECORDED_AT_MS, "/home/dev/app", None)
                .await
        }
    };
    put(&format!("{}.jsonl", other(1)), -31);
    put(&format!("{ID}.settings.json"), 5);
    put("notes.jsonl", 5);
    let start = tokio::time::Instant::now();
    assert_eq!(capture().await, None);
    assert_eq!(start.elapsed(), Duration::from_secs(10));

    let capturing = tokio::spawn(capture());
    tokio::time::sleep(Duration::from_millis(700)).await;
    put(&format!("{}.jsonl", other(2)), -30);
    assert_eq!(capturing.await.unwrap(), Some(other(2)));
    put(&format!("{ID}.jsonl"), 9);
    put(&format!("{}.jsonl", other(3)), 8);
    assert_eq!(capture().await.as_deref(), Some(ID));

    // The file of a Droid on a host is only there, so nothing waits for it.
    let start = tokio::time::Instant::now();
    let stored = stored_host();
    let on_host = adapter.capture_session_id(RECORDED_AT_MS, "/home/dev/app", Some(&stored));
    assert_eq!(on_host.await, None);
    assert_eq!(start.elapsed(), Duration::ZERO);
}

/// The help of Droid, as each case of the recording has it.
fn recorded_help() -> String {
    let cases = kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "droid-models");
    cases[0].argument(0)
}

#[tokio::test(start_paused = true)]
async fn asks_droid_for_its_models_once() {
    let help = recorded_help();
    let outside = Outside::answering(Platform::Linux, move |_| {
        Answer::prints(help.clone()).after(Duration::from_millis(10))
    });
    let adapter = droid_on(&linux(), &outside);
    let ask = |force| adapter.discover_capabilities("/usr/bin/droid", force);
    let (first, second) = tokio::join!(ask(false), ask(false));
    assert_eq!(first, second);
    assert_eq!(first, ask(false).await);
    assert_eq!(
        outside.runs.lines(),
        [r#"/usr/bin/droid ["exec", "--help"]"#]
    );
    // One that is forced does not wait for one that runs.
    let _ = tokio::join!(ask(true), ask(true));
    assert_eq!(outside.runs.all().len(), 3);
    adapter.discover_capabilities("/opt/droid", false).await;
    assert_eq!(outside.runs.all().len(), 4);

    let answer = serde_json::to_value(first).unwrap();
    assert_eq!(answer["supportsModelOverride"], false);
    assert_eq!(answer["effortLevels"], json!([]));
    assert_eq!(answer["models"].as_array().unwrap().len(), 8);
    assert_eq!(answer["modelDisplayNames"]["claude-opus-5"], "Opus 5");
    let levels = answer["effortLevelsByModel"]["claude-opus-5"].as_array();
    assert!(levels.unwrap().contains(&json!("xhigh")));
}

#[tokio::test]
async fn asks_a_droid_on_windows_and_in_a_distro() {
    let computer = Computer::with(FakeDisk::default(), Platform::Windows);
    let help = recorded_help();
    let outside = Outside::answering(Platform::Windows, move |_| Answer::prints(help.clone()));
    let adapter = droid_on(&computer, &outside);
    for cli_path in [
        r"C:\Users\dev\my tools\droid.cmd",
        r"\\wsl.localhost\Ubuntu\home\dev\.local\bin\droid",
    ] {
        let answer = adapter.discover_capabilities(cli_path, false).await;
        assert_eq!(answer.models.unwrap().len(), 8, "{cli_path}");
    }
    let lines = outside.runs.lines();
    assert_eq!(lines[0], r#""C:\Users\dev\my tools\droid.cmd" exec --help"#);
    assert!(
        lines[1].contains("wsl") && lines[1].contains("Ubuntu"),
        "{}",
        lines[1]
    );
    assert!(
        lines[1].contains("/home/dev/.local/bin/droid"),
        "{}",
        lines[1]
    );
    for run in outside.runs.all() {
        assert_eq!(run.options.timeout, Some(Duration::from_secs(5)));
        assert_eq!(run.options.max_buffer, Some(1024 * 1024));
    }
    assert!(outside.runs.all()[0].options.windows_hide);
}

#[tokio::test(start_paused = true)]
async fn asks_again_after_a_run_that_failed() {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    let read_help: ReadDroidHelp = Arc::new(move |_cli_path| {
        let times = count.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move { (times > 0).then(recorded_help) })
    });
    let capabilities = DroidCapabilities::new(read_help);
    let failed = capabilities.discover("/usr/bin/droid", false).await;
    let nothing = json!({ "supportsModelOverride": false, "effortLevels": [] });
    assert_eq!(serde_json::to_value(failed).unwrap(), nothing);
    let read = capabilities.discover("/usr/bin/droid", false).await;
    assert_eq!(read.models.unwrap().len(), 8);
    capabilities.discover("/usr/bin/droid", false).await;
    assert_eq!(asked.load(Ordering::Relaxed), 2);
}

#[tokio::test(start_paused = true)]
async fn runs_droid_without_a_terminal() {
    let computer = linux();
    let outside = Outside::silent(Platform::Linux);
    let started = outside.starts("Fix the login\n");
    let adapter = droid_on(&computer, &outside);
    let choice = HeadlessModel {
        model: Some("model-a"),
        effort: Some("high"),
    };
    let title = adapter.summarize("a long story", "/usr/bin/droid", "/work", choice);
    assert_eq!(title.await.unwrap(), "Fix the login");
    let answer =
        adapter.answer_from_context("why?", "/usr/bin/droid", "/work", HeadlessModel::default());
    assert_eq!(answer.await.unwrap(), "Fix the login");

    let started = started.lock().unwrap();
    let [(summary, summary_child), (question, question_child)] = started.as_slice() else {
        unreachable!("two runs")
    };
    let arguments =
        r#"/usr/bin/droid ["exec", "-o", "text", "--model", "model-a", "-r", "high", ""#;
    assert!(summary.starts_with(arguments), "{summary}");
    assert!(summary.contains("a long story"));
    assert_eq!(summary_child.read(), "");
    assert_eq!(question, r#"/usr/bin/droid ["exec", "-o", "text"]"#);
    assert_eq!(question_child.read(), "why?");
}

#[tokio::test(start_paused = true)]
async fn finds_droid_by_its_path() {
    let computer = linux();
    computer.disk.put("/opt/droid", "");
    let outside = Outside::answering(Platform::Linux, |_| Answer::prints("droid 1.30.0\n"));
    let adapter = droid_on(&computer, &outside);
    let info = adapter
        .detect(Some("/opt/droid"), DetectOptions::default())
        .await;
    assert_eq!(info.version.as_deref(), Some("1.30.0"));
    assert_eq!(outside.runs.lines(), [r#"/opt/droid ["--version"]"#]);
}

/// The session's own address and token are never in a file.
#[test]
fn writes_no_secret() {
    let computer = linux();
    let mut options = session("a");
    options.mcp_server_token = Some("not-for-disk".to_owned());
    let adapter = droid(&computer);
    let command = adapter.build_command(&options);
    let written: Vec<String> = computer
        .disk
        .files()
        .into_values()
        .chain([command])
        .collect();
    assert!(written.len() > 2);
    for text in written {
        assert!(
            !text.contains("not-for-disk") && !text.contains("127.0.0.1"),
            "{text}"
        );
    }
    let expected = IndexMap::from([
        (
            "KANGENTIC_MCP_URL".to_owned(),
            "http://127.0.0.1:1/a".to_owned(),
        ),
        ("KANGENTIC_MCP_TOKEN".to_owned(), "not-for-disk".to_owned()),
    ]);
    assert_eq!(adapter.build_env(&options), Some(expected));
}

/// Of a Droid on a host the app copies one conversation, and only one whose id is a plain name.
#[test]
fn names_the_conversation_to_copy_from_a_host() {
    let adapter = droid(&linux());
    let stored = stored_host();
    let files = adapter.remote_transcript_files(ID, "/home/dev/app", &stored);
    let expected = format!("/mirror/.factory/sessions/-home-dev-app/{ID}.jsonl");
    assert_eq!(files, [expected]);
    assert!(
        adapter
            .remote_transcript_files("../x", "/home/dev/app", &stored)
            .is_empty()
    );
    // One in a distro is read where it is.
    let distro: StoredCliTarget = serde_json::from_value(json!({
        "kind": "wsl", "distro": "Ubuntu", "homeLinux": "/home/dev",
        "homeUnc": r"\\wsl.localhost\Ubuntu\home\dev", "uncRoot": r"\\wsl.localhost\Ubuntu",
    }))
    .unwrap();
    assert!(place_from_stored(&distro).is_some());
    let files = adapter.remote_transcript_files(ID, "/home/dev/app", &distro);
    assert_eq!(files, [""; 0]);
}

#[expect(dead_code, reason = "the adapter is held by many threads")]
fn is_shared(adapter: DroidAdapter, machine: Machine) -> impl Send + Sync {
    (adapter, machine)
}

#[test]
fn says_when_the_mcp_file_of_a_folder_cannot_be_written() {
    let computer = linux();
    computer
        .disk
        .fail("write", MCP_FILE, ErrorKind::PermissionDenied);
    let warnings = Warnings::listen();
    let _ = droid(&computer).build_command(&session("a"));
    assert!(in_work(&computer).is_none());
    let said = warnings.all();
    assert!(
        said.iter()
            .any(|line| line
                .starts_with(&format!("[droid] Failed to write MCP config: {MCP_FILE} "))),
        "{said:?}"
    );
}

/// A file that is gone by the time it is looked at does not hide the conversation beside it.
#[tokio::test(start_paused = true)]
async fn passes_over_a_conversation_that_is_gone_by_now() {
    let computer = linux();
    let folder = "/home/dev/.factory/sessions/-home-dev-app";
    let gone = "0a1b2c3d-0000-4000-8000-000000000003";
    for (id, seconds) in [(ID, 1), (gone, 9)] {
        let changed_at_ms = RECORDED_AT_MS + seconds * 1000;
        computer
            .disk
            .put_at(&format!("{folder}/{id}.jsonl"), "", changed_at_ms, 1);
    }
    computer.disk.fail(
        "stat",
        &format!("{folder}/{gone}.jsonl"),
        ErrorKind::NotFound,
    );
    let adapter = droid(&computer);
    let found = adapter
        .capture_session_id(RECORDED_AT_MS, "/home/dev/app", None)
        .await;
    assert_eq!(found.as_deref(), Some(ID));
}
