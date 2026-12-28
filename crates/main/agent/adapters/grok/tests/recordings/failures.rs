//! What happens when a file cannot be written, moved or removed, which no recording can show: the `catch` blocks of
//! the originals, and the lines they log.

use kangentic_agent_cursor::cursor_project_slug;
use kangentic_agent_grok::{GrokAdapter, GrokTrust};

use crate::failing::*;
use crate::outside::logged;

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
    let project = format!(
        "/home/dev/.grok/agent-host/projects/{}",
        cursor_project_slug(OLD)
    );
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
