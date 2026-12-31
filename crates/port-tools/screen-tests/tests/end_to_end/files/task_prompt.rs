//! The title and the description of a task reach its agent as its first prompt, and Planning starts it in plan mode.
//!
//! The shell shows the line that starts the agent, and that line has the whole prompt in it. So only what the mock says itself counts:
//! `MOCK_CLAUDE_PROMPT:<text>` and `MOCK_CLAUDE_PERMISSION_MODE:<mode>`.
use crate::agents::Desk;
use crate::board::column_id;
use crate::expect::poll;
use crate::runner::{File, shared};
use crate::sessions::wait_for_task_scrollback;
use crate::terminal_text::flat;

pub const FILE: File = File::sharing(&[
    (
        "Claude Agent -- Task Prompt > fresh session receives task title and description as prompt",
        gets_both_texts,
    ),
    (
        "Claude Agent -- Task Prompt > fresh session to Planning receives prompt in plan mode",
        plans_in_planning,
    ),
]);

const MARKER: &str = "MOCK_CLAUDE_PROMPT:";

/// What the mock got as its prompt. A long line can be broken anywhere, so the spaces go.
fn prompt(shown: &str) -> String {
    shown
        .find(MARKER)
        .map_or(String::new(), |place| flat(&shown[place..]))
}

/// Makes a task in this column, and claims that its agent gets both texts. Gives back all that its terminal shows.
fn starts_with_prompt(title: &str, description: &str, column: &str) -> String {
    let desk = shared(|| Desk::start("task-prompt", &["claude"], "default"));
    let page = &desk.page;
    let task = desk.task_in(title, description, &column_id(page, column));
    let shown = poll(|| wait_for_task_scrollback(page, &task, MARKER, 15_000).text)
        .timeout(15_000)
        .until(|shown| prompt(shown).contains(&flat(description)));
    assert!(prompt(&shown).contains(&flat(title)), "{shown}");
    shown
}

fn gets_both_texts() {
    starts_with_prompt(
        "Prompt Fresh",
        "Implement the login feature with OAuth support",
        "Code Review",
    );
}

fn plans_in_planning() {
    let shown = starts_with_prompt(
        "Prompt Plan",
        "Design the authentication architecture",
        "Planning",
    );
    assert!(
        shown.contains("MOCK_CLAUDE_PERMISSION_MODE:plan"),
        "{shown}"
    );
}
