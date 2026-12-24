//! What happens when a file cannot be written, moved or removed, which no recording can show: the `catch` blocks of
//! the originals, and the lines they log.

use std::io::ErrorKind;

use kangentic_agents_copilot_kimi_cursor::cursor::cursor_project_slug;
use kangentic_agents_gemini_grok::SpawnCommandOptions;
use kangentic_agents_gemini_grok::gemini::{GeminiAdapter, GeminiTrust};
use kangentic_agents_gemini_grok::grok::{GrokAdapter, GrokTrust};
use kangentic_shared_types::{AgentCapabilities, PermissionMode};
use serde_json::json;

use crate::computer::{Computer, LINUX, WINDOWS};
use crate::fake_disk::FakeDisk;
use crate::finish;
use crate::outside::logged;

const DENIED: ErrorKind = ErrorKind::PermissionDenied;
const OLD: &str = "/work/old-project";
const NEW: &str = "/work/new-project";

fn computer() -> Computer {
    Computer::new(LINUX, FakeDisk::default())
}

/// A session that reports its events and has the app's server.
fn session() -> SpawnCommandOptions {
    let mut options = SpawnCommandOptions::new("/usr/bin/agent", "/p", PermissionMode::Default);
    options.events_output_path = Some("/p/.kangentic/sessions/a/events.jsonl".to_owned());
    options.mcp_server_url = Some("http://127.0.0.1:4100/mcp/p/s".to_owned());
    options.mcp_server_token = Some("secret".to_owned());
    options.pty_session_id = Some("a".to_owned());
    options
}

/// Each line starts with the text of its place, and there are no others.
fn assert_logged(lines: &[String], starts: &[&str]) {
    let is_each = lines.len() == starts.len();
    let mut pairs = lines.iter().zip(starts);
    assert!(
        is_each && pairs.all(|(line, start)| line.starts_with(start)),
        "{lines:?}"
    );
}

/// `createMergedSettings`: a folder that cannot be made is logged, and Gemini starts without the hooks. A file that
/// cannot be written stops the start.
#[test]
fn starts_gemini_without_a_settings_folder() {
    let expected = GeminiAdapter::new(computer().services()).build_command(&session());

    let computer = computer();
    computer.disk.fail("write", "/p/.gemini", DENIED);
    let adapter = GeminiAdapter::new(computer.services());
    let (command, lines) = logged(|| adapter.build_command(&session()));
    assert_eq!(command.unwrap(), expected.unwrap());
    assert_logged(
        &lines,
        &["[gemini] Failed to create .gemini directory: /p/.gemini "],
    );
    assert!(!computer.disk.files().contains_key("/p/.gemini/settings.json"));

    computer.disk.repair();
    computer.disk.fail("write", "/p/.gemini/settings.json", DENIED);
    assert!(adapter.build_command(&session()).is_err());
}

/// `ensureWorktreeTrust` and `removeWorktreeTrust` of `trust-manager.ts`
#[test]
fn only_logs_that_geminis_trust_cannot_be_changed() {
    let computer = computer();
    let path = "/home/dev/.gemini/trustedFolders.json";
    let trusted = json!({ "/work/gone": "TRUST_FOLDER" }).to_string();
    computer.disk.put(path, &trusted);
    computer.disk.fail("write", path, DENIED);
    let trust = GeminiTrust::new(computer.machine.clone());
    let (_, lines) = logged(|| {
        trust.ensure("/work/new", None);
        trust.remove("/work/gone", None);
    });
    let expected = [
        "[gemini] Failed to pre-approve folder trust ",
        "[gemini] Failed to drop folder trust for a removed worktree ",
    ];
    assert_logged(&lines, &expected);
    assert_eq!(computer.disk.files()[path], trusted);
}

/// `migrateGeminiProjectData`: a project whose folder cannot be renamed stays as it is, and the others move.
#[test]
fn moves_the_worktrees_of_a_gemini_project_that_cannot_move() {
    let computer = computer();
    let gemini = |path: &str| format!("/home/dev/.gemini/{path}");
    let (old_worktree, new_worktree) = (
        format!("{OLD}/.kangentic/worktrees/task-a"),
        format!("{NEW}/.kangentic/worktrees/task-a"),
    );
    let projects = json!({ "projects": { OLD: "old-project", &old_worktree: "task-a" } });
    computer.disk.put(&gemini("projects.json"), projects.to_string());
    computer
        .disk
        .put(&gemini("tmp/old-project/chats/one.json"), "chat");
    computer
        .disk
        .put(&gemini("tmp/task-a/.project_root"), &old_worktree);
    computer.disk.put_folder(&new_worktree);
    computer.disk.fail("rename", &gemini("tmp/old-project"), DENIED);
    let adapter = GeminiAdapter::new(computer.services());
    let (_, lines) = logged(|| adapter.on_project_relocated(OLD, NEW));
    assert_logged(&lines, &[&format!("[GEMINI_RELOCATE] Failed to migrate {OLD}: ")]);
    let files = computer.disk.files();
    assert!(files.contains_key(&gemini("tmp/old-project/chats/one.json")));
    assert_eq!(files[&gemini("tmp/task-a/.project_root")], new_worktree);
    let registry: serde_json::Value = serde_json::from_str(&files[&gemini("projects.json")]).unwrap();
    let expected = json!({ "projects": { OLD: "old-project", new_worktree: "task-a" } });
    assert_eq!(registry, expected);
}

/// `writeHooksFile`, `writeMcpConfig` and what removes both
#[test]
fn only_logs_that_groks_files_cannot_be_changed() {
    let (hooks, config) = ("/p/.grok/hooks/kangentic.json", "/p/.grok/config.toml");
    let computer = computer();
    let disk = &computer.disk;
    let adapter = GrokAdapter::new(computer.services());
    let start = || logged(|| adapter.build_command(&session()).unwrap());
    let (expected, lines) = start();
    assert_logged(&lines, &[]);

    disk.fail("remove", hooks, DENIED);
    disk.fail("remove", config, DENIED);
    let (_, lines) = logged(|| adapter.remove_hooks("/p", Some("a")));
    let not_removed = [
        "[grok] Failed to remove hooks file: /p/.grok/hooks/kangentic.json ",
        "[grok] Failed to clean up MCP config: /p/.grok/config.toml ",
    ];
    assert_logged(&lines, &not_removed);
    assert!(disk.files().contains_key(hooks) && disk.files().contains_key(config));

    disk.repair();
    disk.fail("write", hooks, DENIED);
    disk.fail("write", "/p/.grok", DENIED);
    let (command, mut lines) = start();
    assert_eq!(command, expected);
    lines.sort();
    let not_written = [
        "[grok] Failed to write MCP config: /p/.grok/config.toml ",
        "[grok] Failed to write hooks file: /p/.grok/hooks/kangentic.json ",
    ];
    assert_logged(&lines, &not_written);
}

/// `migrateGrokProjectData`: the conversations newer versions keep stay where they are when they cannot be moved.
#[test]
fn only_logs_that_the_conversations_of_a_grok_project_cannot_move() {
    let computer = computer();
    let project = format!("/home/dev/.grok/agent-host/projects/{}", cursor_project_slug(OLD));
    let conversation = format!("{project}/agent-transcripts/one/one.jsonl");
    computer.disk.put(&conversation, "said");
    computer.disk.fail("rename", &project, DENIED);
    let adapter = GrokAdapter::new(computer.services());
    let (_, lines) = logged(|| adapter.on_project_relocated(OLD, NEW));
    let expected = format!("[GROK_RELOCATE] Failed to migrate agent-host transcripts for {OLD}: ");
    assert_logged(&lines, &[&expected]);
    assert!(computer.disk.files().contains_key(&conversation));
}

/// `ensureWorktreeTrust` of `trust-manager.ts`: a worktree belongs to a project, which the root of the disk is not.
#[test]
fn trusts_no_worktree_at_the_root() {
    let computer = computer();
    let trust = GrokTrust::new(computer.machine.clone());
    trust.ensure_worktree("/.kangentic/worktrees/x", None);
    assert!(computer.disk.files().is_empty());
    trust.ensure_worktree("/a/.kangentic/worktrees/x", None);
    assert_eq!(computer.disk.files().len(), 1);
}

/// `discoverGrokCapabilities` and `discoverGeminiCapabilities`, for a CLI in a distro that does not answer
#[test]
fn knows_nothing_of_a_cli_in_a_distro_that_is_gone() {
    let mut computer = Computer::new(WINDOWS, FakeDisk::default());
    computer.has_distro = false;
    let grok = GrokAdapter::new(computer.services());
    let of_grok = grok.discover_capabilities(r"\\wsl.localhost\Ubuntu\usr\bin\grok", false);
    assert_eq!(finish(of_grok), AgentCapabilities::default());
    let gemini = GeminiAdapter::new(computer.services());
    let of_gemini = gemini.discover_capabilities(r"\\wsl.localhost\Ubuntu\usr\bin\gemini");
    let expected = json!({ "supportsModelOverride": false, "effortLevels": [] });
    assert_eq!(json!(finish(of_gemini)), expected);
    assert!(computer.runs.asked().is_empty());
}
