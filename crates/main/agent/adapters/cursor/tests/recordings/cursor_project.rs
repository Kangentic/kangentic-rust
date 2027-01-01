//! The files a launch leaves in a project's `.cursor`: `record/cursor-files.ts`, and what its disk cannot do from the
//! original's `cursor-hook-config.test.ts`.

use std::io::ErrorKind;
use std::sync::Barrier;
use std::thread;

use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_cursor::SpawnCommandOptions;
use kangentic_agent_cursor::*;
use kangentic_agent_launch::launch::{FreshLaunch, FreshSessionAgent};
use kangentic_shared_types::PermissionMode;
use serde_json::{Value, json};

use crate::computer::{Computer, HOOK_PROGRAM, LINUX, WINDOWS, place_of, ubuntu};
use crate::each_case;
use crate::fake_disk::FakeDisk;
use crate::inputs::{Launch, files_without_programs};
use crate::outside::logged;

const CLI: &str = "/usr/bin/cursor-agent";
const HOOKS: &str = "/p/.cursor/hooks.json";

#[test]
fn builds_the_command_of_a_launch() {
    for (fixture, platform) in [
        ("cursor-command-linux", LINUX),
        ("cursor-command-win32", WINDOWS),
        ("cursor-session-linux", LINUX),
        ("cursor-session-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            let mut options = case.argument::<Launch>(0).options(CLI);
            let place = place_of(case, 1);
            options.cli_target =
                place.map(|place| CliTarget::new(place, "/home/dev/my bin/cursor-agent"));
            let adapter = CursorAdapter::new(computer.services());
            let (command, lines) = logged(|| adapter.build_command(&options));
            let launch = FreshLaunch {
                permission_mode: options.permission_mode,
                non_interactive: Some(options.non_interactive),
                prompt: options.prompt.clone(),
            };
            let result = json!({
                "command": command,
                "env": adapter.build_env(&options),
                "reportsId": adapter.reports_launch_session_id(&launch),
            });
            case.assert_returns(&json!({ "result": result, "lines": lines }));
            case.assert_files(&files_without_programs(&computer));
        });
    }
}

/// The flag loads what the file names, so it stands on the command only when the entry was written.
#[test]
fn a_launch_loads_the_tools_only_when_their_entry_was_written() {
    let users = "{ // mine\n  \"mcpServers\": {} }";
    for (file, loads) in [(None, true), (Some(users), false)] {
        let computer = Computer::new(LINUX, FakeDisk::default());
        computer.disk.put("/p/.git/HEAD", "x");
        if let Some(text) = file {
            computer.disk.put("/p/.cursor/mcp.json", text);
        }
        let adapter = CursorAdapter::new(computer.services());
        let command = adapter.build_command(&SpawnCommandOptions {
            pty_session_id: Some("one".to_owned()),
            events_output_path: Some("/p/.kangentic/sessions/one/events.jsonl".to_owned()),
            mcp_server_enabled: Some(true),
            mcp_server_url: Some("http://127.0.0.1:4100/mcp/p/s".to_owned()),
            mcp_server_token: Some("secret".to_owned()),
            ..SpawnCommandOptions::new(CLI, "/p", PermissionMode::Default)
        });
        assert_eq!(command.contains("--approve-mcps"), loads, "{command}");
        let written = &computer.disk.files()["/p/.cursor/mcp.json"];
        assert_eq!(written == users, !loads, "{written}");
    }
}

#[test]
fn keeps_the_mcp_file_of_a_project() {
    each_case("cursor-mcp-file", |case| {
        let computer = Computer::of(LINUX, case);
        let adapter = CursorAdapter::new(computer.services());
        let disk = &*computer.disk;
        let run = |step: &String| match step.as_str() {
            "remove" => {
                remove_cursor_project_mcp_config(disk, LINUX, "/p");
                Value::Null
            }
            "problem" => json!([
                cursor_project_mcp_config_problem(disk, LINUX, "/p"),
                adapter.kangentic_mcp_blocked_reason("/p"),
            ]),
            step => {
                let entry = if step == "bridge" {
                    CursorMcpEntry::Bridge
                } else {
                    CursorMcpEntry::Address
                };
                json!(write_cursor_project_mcp_config(disk, LINUX, "/p", entry))
            }
        };
        let steps: Vec<String> = case.argument(1);
        let (result, lines) = logged(|| steps.iter().map(run).collect::<Vec<_>>());
        case.assert_returns(&json!({ "result": result, "lines": lines }));
        case.assert_files(&disk.files());
    });
}

#[test]
fn keeps_the_hooks_file_of_a_project() {
    each_case("cursor-hooks-file", |case| {
        let computer = Computer::of(LINUX, case);
        let (disk, hook) = (&*computer.disk, AgentHook::new(HOOK_PROGRAM, LINUX));
        let run = |step: &String| {
            if step == "remove" {
                remove_cursor_project_hooks(disk, LINUX, &hook, "/p");
                return Value::Null;
            }
            json!(write_cursor_project_hooks(disk, LINUX, &hook, "/p", None))
        };
        let steps: Vec<String> = case.argument(1);
        let (result, lines) = logged(|| steps.iter().map(run).collect::<Vec<_>>());
        case.assert_returns(&json!({ "result": result, "lines": lines }));
        case.assert_files(&files_without_programs(&computer));
    });
}

/// Does a step of the recording: `one@/p`, `one@/p!` for a run that prints, and `-one@/p` for the end.
fn step(adapter: &CursorAdapter, computer: &Computer, step: &str) -> Value {
    let named = step.trim_start_matches('-').trim_end_matches('!');
    let (id, cwd) = named.split_once('@').unwrap();
    if step.starts_with('-') {
        adapter.remove_hooks(cwd, Some(id));
    } else {
        let prints = step.ends_with('!');
        let mode = if prints {
            PermissionMode::BypassPermissions
        } else {
            PermissionMode::Default
        };
        let _ = adapter.build_command(&SpawnCommandOptions {
            pty_session_id: Some(id.to_owned()),
            events_output_path: Some(format!("/p/.kangentic/sessions/{id}/events.jsonl")),
            mcp_server_enabled: Some(true),
            mcp_server_url: Some("http://127.0.0.1:4100/mcp/p/s".to_owned()),
            mcp_server_token: Some("secret".to_owned()),
            prompt: prints.then(|| "go".to_owned()),
            ..SpawnCommandOptions::new(CLI, cwd, mode)
        });
    }
    let files = computer.disk.files();
    let folder = cwd.trim_end_matches('/');
    let has = ["hooks.json", "mcp.json"]
        .map(|name| files.contains_key(&format!("{folder}/.cursor/{name}")));
    json!(has)
}

#[test]
fn takes_itself_out_when_the_last_session_ends() {
    each_case("cursor-session-end", |case| {
        let computer = Computer::of(LINUX, case);
        let adapter = CursorAdapter::new(computer.services());
        let steps: Vec<String> = case.argument(1);
        let run = |name: &String| step(&adapter, &computer, name);
        let (result, lines) = logged(|| steps.iter().map(run).collect::<Vec<_>>());
        case.assert_returns(&json!({ "result": result, "lines": lines }));
        case.assert_files(&files_without_programs(&computer));
    });
}

/// The original starts and ends a session in one turn each, so one never takes out what the other has written.
#[test]
fn a_session_that_starts_keeps_its_files_while_another_ends() {
    for _ in 0..200 {
        let computer = Computer::new(LINUX, FakeDisk::default());
        computer.disk.put("/p/.git/HEAD", "x");
        let adapter = CursorAdapter::new(computer.services());
        step(&adapter, &computer, "one@/p");
        let both = Barrier::new(2);
        let run = |name| {
            both.wait();
            step(&adapter, &computer, name)
        };
        thread::scope(|scope| {
            scope.spawn(|| run("two@/p"));
            scope.spawn(|| run("-one@/p"));
        });
        let files = computer.disk.files();
        assert!(files.contains_key(HOOKS) && files.contains_key("/p/.cursor/mcp.json"));
    }
}

/// `reports false and leaves the path alone when hooks.json cannot be read as a file`, `reports false instead of
/// throwing when the file cannot be written, and keeps it out of the git exclude`, and `removal does not throw when
/// the file cannot be deleted or rewritten`.
#[test]
fn a_disk_that_refuses_leaves_the_project_as_it_is() {
    let hook = AgentHook::new(HOOK_PROGRAM, LINUX);
    let project = || {
        let disk = FakeDisk::default();
        disk.put("/p/.git/HEAD", "x");
        disk
    };
    let write = |disk: &FakeDisk| write_cursor_project_hooks(disk, LINUX, &hook, "/p", None);

    let folder_in_place = project();
    folder_in_place.put_folder(HOOKS);
    assert!(!write(&folder_in_place));
    assert_eq!(folder_in_place.count("write"), 0);

    let full = project();
    full.fail("write", HOOKS, ErrorKind::StorageFull);
    assert!(!write(&full));
    assert_eq!(full.files().keys().collect::<Vec<_>>(), ["/p/.git/HEAD"]);

    let own_only = project();
    assert!(write(&own_only));
    let with_users = project();
    with_users.put(
        HOOKS,
        r#"{"version":1,"hooks":{"stop":[{"command":"./my-stop.sh"}]}}"#,
    );
    assert!(write(&with_users));
    for (disk, call) in [(own_only, "remove"), (with_users, "write")] {
        let before = disk.files();
        disk.fail(call, HOOKS, ErrorKind::PermissionDenied);
        remove_cursor_project_hooks(&disk, LINUX, &hook, "/p");
        assert_eq!(disk.files(), before);
    }
}

/// `writes no hooks file and reports false when the transport cannot be prepared`
#[test]
fn a_distro_that_gets_no_script_gets_no_hooks() {
    let disk = FakeDisk::default();
    disk.fail("write", "C:/p/session*", ErrorKind::NotADirectory);
    let hook = AgentHook::new(HOOK_PROGRAM, WINDOWS);
    let place = ubuntu();
    let elsewhere = CursorWslHooks {
        place: &place,
        session_directory: r"C:\p\session",
    };
    let (written, lines) =
        logged(|| write_cursor_project_hooks(&disk, WINDOWS, &hook, r"C:\p", Some(elsewhere)));
    assert!(!written);
    // The original prepares the session's folder first, so the project has no copy of the script either.
    assert!(disk.files().is_empty(), "{:?}", disk.files());
    assert!(
        lines[0].starts_with("[cursor] Could not build the hook commands"),
        "{lines:?}"
    );
}

/// A file of the project that cannot be changed stays as it was, and the log names it.
#[test]
fn says_when_the_mcp_file_of_a_project_cannot_be_changed() {
    let path = "/p/.cursor/mcp.json";
    let computer = Computer::new(LINUX, FakeDisk::default());
    computer
        .disk
        .fail("write", path, ErrorKind::PermissionDenied);
    let (written, lines) = logged(|| {
        write_cursor_project_mcp_config(&*computer.disk, LINUX, "/p", CursorMcpEntry::Address)
    });
    assert!(!written);
    assert!(!computer.disk.files().contains_key(path));
    assert!(
        lines.concat().contains("Failed to write MCP config"),
        "{lines:?}"
    );

    let computer = Computer::new(LINUX, FakeDisk::default());
    computer
        .disk
        .put(path, r#"{"mcpServers":{"kangentic":{}}}"#);
    computer
        .disk
        .fail("remove", path, ErrorKind::PermissionDenied);
    let ((), lines) = logged(|| remove_cursor_project_mcp_config(&*computer.disk, LINUX, "/p"));
    assert!(computer.disk.files().contains_key(path));
    assert!(
        lines.concat().contains("Failed to clean up MCP config"),
        "{lines:?}"
    );
}

/// In a distro the tools come through a script in the session's folder. Without it the session starts without
/// them, and no file of the project names them.
#[test]
fn starts_cursor_in_a_distro_without_tools_when_the_bridge_cannot_be_prepared() {
    let computer = Computer::new(LINUX, FakeDisk::default());
    computer.disk.put("/p/.git/HEAD", "x");
    computer.disk.fail(
        "write",
        "/p/.kangentic/sessions/one/wsl-hooks/signal",
        ErrorKind::PermissionDenied,
    );
    let options = SpawnCommandOptions {
        pty_session_id: Some("one".to_owned()),
        events_output_path: Some("/p/.kangentic/sessions/one/events.jsonl".to_owned()),
        mcp_server_enabled: Some(true),
        mcp_server_url: Some("http://127.0.0.1:4100/mcp/p/s".to_owned()),
        mcp_server_token: Some("secret".to_owned()),
        cli_target: Some(CliTarget::new(ubuntu(), "/home/dev/cursor-agent")),
        ..SpawnCommandOptions::new(CLI, "/p", PermissionMode::Default)
    };
    let adapter = CursorAdapter::new(computer.services());
    let (command, lines) = logged(|| adapter.build_command(&options));
    assert!(!command.contains("--approve-mcps"), "{command}");
    assert!(!computer.disk.files().contains_key("/p/.cursor/mcp.json"));
    assert!(
        lines.concat().contains("without Kangentic tools"),
        "{lines:?}"
    );
}

#[test]
fn leaves_the_files_of_the_answer_folder_that_are_already_right() {
    let computer = Computer::new(LINUX, FakeDisk::default());
    let write = || {
        write_cursor_answer_workspace(&*computer.disk, LINUX, "/answers", CursorMcpEntry::Address)
    };
    write().unwrap();
    let written = computer.disk.count("write");
    assert!(written > 0);
    write().unwrap();
    assert_eq!(computer.disk.count("write"), written);
}
