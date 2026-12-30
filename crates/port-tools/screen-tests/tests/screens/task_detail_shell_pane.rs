//! The shell beside the agent in the window of a task. Without this test a user could type Ctrl+C into the wrong terminal, lose a
//! running shell by hiding it, or keep a dead pane after the shell has ended.
use serde_json::{Value, json};

use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Role, pattern};
use crate::one_agent::{OneAgent, SESSION};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "the shell pane opens, shares the side, expands, and closes when its shell ends",
    whole_walk,
)]);

const WORKTREE: &str = "/mock/worktrees/shell-pane";

/// The sessions whose output the page last asked the core for.
#[track_caller]
fn last_focused(page: &Page) -> Vec<String> {
    page.read(
        "() => window.electronAPI.sessions.__setFocusedCalls.at(-1) ?? []",
        Value::Null,
    )
}

/// The sessions that got a Ctrl+C, in their order.
#[track_caller]
fn interrupted(page: &Page) -> Vec<String> {
    page.read(
        r"() => window.electronAPI.sessions.__writeCalls
          .filter((call) => call.payload === '\x03')
          .map((call) => call.sessionId)",
        Value::Null,
    )
}

fn whole_walk() {
    // One page walks through seven steps, so it gets their time.
    set_timeout(60_000);
    let page = OneAgent {
        lane: Some("Code Review"),
        task: json!({
            "worktree_path": WORKTREE, "branch_name": "feature/shell-pane", "base_branch": "main",
        }),
        session: json!({ "cwd": WORKTREE }),
        ..OneAgent::default()
    }
    .launch();
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=The one task")
        .first()
        .click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);

    let shell_button = page.get_by_test_id("shell-toggle");
    let shell_pane = page.get_by_test_id("shell-pane");
    let right_panel = page.get_by_test_id("task-detail-right-panel");

    // The button starts a shell and shows it beside the agent.
    expect(&shell_button).to_be_visible();
    // The status bar counts agents, and a shell runs none.
    let session_count = page.get_by_test_id("session-count");
    expect(&session_count).to_have_text(pattern(r"1 agent\b", ""));
    shell_button.click();
    expect(&shell_pane).to_be_visible();
    expect(&shell_pane.get_by_test_id("shell-cwd")).to_have_text(WORKTREE);
    expect(&session_count).to_have_text(pattern(r"1 agent\b", ""));
    let shell = present(
        shell_pane
            .get_attribute("data-session-id")
            .filter(|id| !id.is_empty()),
        "session of the shell",
    );
    assert_ne!(shell, SESSION, "the shell has a session of its own");
    expect(&right_panel.get_by_test_id("shell-pane")).to_be_visible();
    // Both terminals are on the screen, so both stream.
    poll(|| last_focused(&page))
        .until(|ids| ids.iter().any(|id| id == SESSION) && ids.contains(&shell));

    // Ctrl+C in the shell reaches the shell, and not the agent.
    let textarea = shell_pane.locator(".xterm-helper-textarea");
    expect(&textarea).to_be_attached();
    textarea.focus();
    page.press("Control+c");
    poll(|| interrupted(&page)).until(|ids| *ids == [shell.as_str()]);

    // Changes and the shell take turns on the side, and the shell runs on.
    let changes_expand = page.get_by_test_id("changes-expand");
    page.get_by_test_id("changes-toggle").click();
    expect(&changes_expand).to_be_visible();
    expect(&shell_pane).to_have_count(0);
    shell_button.click();
    expect(&shell_pane).to_be_visible();
    expect(&changes_expand).to_have_count(0);
    expect(&shell_pane).to_have_attribute("data-session-id", &shell);

    // Expand gives the shell the window, and Collapse puts it back.
    let shell_expand = page.get_by_test_id("shell-expand");
    let shell_collapse = page.get_by_test_id("shell-collapse");
    shell_expand.click();
    expect(&shell_collapse).to_be_visible();
    expect(&shell_expand).to_have_count(0);
    shell_collapse.click();
    expect(&shell_expand).to_be_visible();

    // The menu says Hide while the shell shows, and hides it.
    dialog
        .get_by_role(&Role::exactly("button", "Actions"))
        .click();
    let menu_shell = page.get_by_test_id("kebab-toggle-shell");
    expect(&menu_shell).to_have_text(pattern("Hide shell", ""));
    menu_shell.click();
    expect(&shell_pane).to_have_count(0);
    // A hidden shell stops streaming, and the agent beside it does not.
    poll(|| last_focused(&page)).until(|ids| !ids.contains(&shell));
    let focused = last_focused(&page);
    assert!(focused.iter().any(|id| id == SESSION), "{focused:?}");

    // The window still has the focus from the menu, so the keys need no click first.
    page.press("ControlOrMeta+Shift+T");
    expect(&shell_pane).to_be_visible();
    expect(&shell_pane).to_have_attribute("data-session-id", &shell);

    // When the shell ends its pane closes, and the next Show starts a new one.
    page.evaluate_with("(shell) => { window.__mockShellExit(shell); }", &shell);
    expect(&shell_pane).to_have_count(0);
    expect(&right_panel).to_have_count(0);
    shell_button.click();
    expect(&shell_pane).to_be_visible();
    expect(&shell_pane)
        .not()
        .to_have_attribute("data-session-id", &shell);
}
