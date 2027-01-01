//! Claude's diff panel. Not recorded, because the original takes the lock, which waits with timers. The cases are those of
//! `claude-diff-panel.test.ts`.

use std::io::ErrorKind;

use kangentic_agent_claude::claude::diff_panel::ensure_diff_panel_closed;
use kangentic_agent_claude::claude::launch::claude_json_lock::{
    ClaudeJsonLock, claude_json_lock_path,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;

use crate::Computer;
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};

const STATE: &str = "/home/dev/.claude.json";

fn holding(text: Option<&str>) -> Computer {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    computer.disk.put_folder("/home/dev");
    if let Some(text) = text {
        computer.disk.put(STATE, text);
    }
    computer
}

/// Every file there is after the panel was closed. A copy or a temporary file would show.
async fn closed(computer: &Computer) -> Vec<(String, String)> {
    let lock = ClaudeJsonLock::new(computer.machine.clone());
    ensure_diff_panel_closed(&computer.machine, &lock)
        .await
        .unwrap();
    computer.disk.files().into_iter().collect()
}

fn only(text: &str) -> Vec<(String, String)> {
    vec![(STATE.to_owned(), text.to_owned())]
}

#[tokio::test(start_paused = true)]
async fn closes_the_panel_and_keeps_the_rest() {
    for (before, after) in [
        (
            Some(r#"{"oauthAccount":{"accountUuid":"a"},"projects":{"C:/a":{"x":[1]}}}"#),
            "{\n  \"oauthAccount\": {\n    \"accountUuid\": \"a\"\n  },\n  \"projects\": {\n    \"C:/a\": {\n      \"x\": [\n        1\n      ]\n    }\n  },\n  \"diffSidebarOpen\": false\n}",
        ),
        (
            Some(r#"{"diffSidebarOpen":true,"theme":"dark"}"#),
            "{\n  \"diffSidebarOpen\": false,\n  \"theme\": \"dark\"\n}",
        ),
        (None, "{\n  \"diffSidebarOpen\": false\n}"),
    ] {
        let computer = holding(before);
        assert_eq!(closed(&computer).await, only(after));
        let lock = claude_json_lock_path(&computer.machine, None);
        assert!(!computer.disk.exists(&lock));
    }
}

#[tokio::test(start_paused = true)]
async fn writes_nothing_when_there_is_nothing_to_close_or_to_read() {
    // Closed already, torn while Claude writes it, no object, and half an emoji, which the original keeps.
    for text in [
        r#"{"diffSidebarOpen":false}"#,
        r#"{"oauthAccount": {"#,
        "[]",
        "null",
        r#"{"name":"a\ud83d"}"#,
    ] {
        let computer = holding(Some(text));
        assert_eq!(closed(&computer).await, only(text));
        assert_eq!(computer.disk.count("write"), 0, "{text}");
    }
    let computer = holding(Some("{}"));
    computer
        .disk
        .fail("read", STATE, ErrorKind::PermissionDenied);
    assert_eq!(closed(&computer).await, only("{}"));
}

/// Such a file is not a missing one. A new one in its place would sign the user out and forget their projects.
#[tokio::test(start_paused = true)]
async fn keeps_the_file_of_a_network_share_that_does_not_answer() {
    let text = r#"{"oauthAccount":{"accountUuid":"a"}}"#;
    let computer = holding(Some(text));
    computer.disk.lose_share_of(STATE);
    assert_eq!(closed(&computer).await, only(text));
    assert_eq!(computer.disk.count("write"), 0);
}

#[tokio::test(start_paused = true)]
async fn a_lock_that_stays_held_costs_only_the_write() {
    let computer = holding(Some("{}"));
    let lock = claude_json_lock_path(&computer.machine, None);
    computer
        .disk
        .put_folder_at(&lock, RECORDED_AT_MS + 60 * 60 * 1000);
    assert_eq!(closed(&computer).await, only("{}"));
}

#[tokio::test(start_paused = true)]
async fn a_lock_that_cannot_be_made_is_an_error() {
    let computer = holding(Some("{}"));
    let path = claude_json_lock_path(&computer.machine, None);
    computer
        .disk
        .fail("mkdir", &path, ErrorKind::PermissionDenied);
    let lock = ClaudeJsonLock::new(computer.machine.clone());
    assert!(
        ensure_diff_panel_closed(&computer.machine, &lock)
            .await
            .is_err()
    );
    assert_eq!(computer.disk.files()[STATE], "{}");
}
