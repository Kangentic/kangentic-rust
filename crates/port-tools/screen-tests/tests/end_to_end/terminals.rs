//! What the tests do with the Command Terminal: its panel, and the agents that run in it for no task.
use serde::Deserialize;
use serde_json::Value;

use crate::expect::poll;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::sessions::scrollback;

/// A Command Terminal that runs.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Terminal {
    pub id: String,
    /// Its place in the panel, such as `slot-1`.
    pub slot: Option<String>,
    /// The agent's own name for the conversation.
    pub conversation: Option<String>,
    /// Whether somebody has typed into it.
    pub is_used: bool,
    /// The name that its user gave it.
    pub label: Option<String>,
    /// What the processes of this terminal carry, so that they can be found when it ends.
    pub tag: String,
    pub process: Option<u32>,
}

/// The terminals that run, in the order of their places.
#[track_caller]
pub fn terminals(page: &Page) -> Vec<Terminal> {
    let mut rows: Vec<Terminal> = page.read(
        "async () => (await window.electronAPI.sessions.list())
          .filter((session) => session.transient && session.status === 'running')
          .map((session) => ({
            id: session.id,
            slot: session.commandTerminalSlot ?? null,
            conversation: session.agentSessionId ?? null,
            isUsed: session.hasUserInput === true,
            label: session.commandTerminalLabel ?? null,
            tag: session.taskId,
            process: session.pid ?? null,
          }))",
        Value::Null,
    );
    rows.sort_by(|one, other| one.slot.cmp(&other.slot));
    rows
}

/// Types as a person does. The program keeps only a conversation that somebody has written in.
#[track_caller]
pub fn write_in(page: &Page, terminal: &str) {
    page.evaluate_with(
        "(id) => { window.electronAPI.sessions.write(id, 'hello\\r'); }",
        terminal,
    );
    poll(|| {
        let mut rows = terminals(page).into_iter();
        rows.any(|row| row.id == terminal && row.is_used)
    })
    .timeout(15_000)
    .to_be(true);
}

/// Ends a terminal for good, as its button does.
#[track_caller]
pub fn stop(page: &Page, terminal: &str) {
    page.evaluate_with(
        "(id) => window.electronAPI.sessions.killTransient(id)",
        terminal,
    );
}

/// Waits until the agent of this terminal says that it goes on with this conversation.
#[track_caller]
pub fn wait_until_it_goes_on(page: &Page, terminal: &str, conversation: &str) {
    let words = format!("MOCK_CLAUDE_RESUMED:{conversation}");
    poll(|| scrollback(page, terminal))
        .timeout(20_000)
        .until(|text| text.contains(&words));
}

/// The conversations that wait under Earlier.
#[track_caller]
pub fn earlier(page: &Page, project: &str) -> Vec<Option<String>> {
    page.read(
        "async (id) => (await window.electronAPI.sessions.listCommandTerminalHistory(id)).map((entry) => entry.agentSessionId ?? null)",
        project,
    )
}

/// The windows of the panel, one for each terminal.
pub fn windows(page: &Page) -> Locator {
    page.get_by_test_id("command-terminal-window")
}

/// Opens the panel or closes it.
#[track_caller]
pub fn press_panel_keys(page: &Page) {
    page.press("Control+Shift+P");
}

/// Opens the panel, which starts nothing by itself, and starts the first terminal by its button.
#[track_caller]
pub fn start_first_terminal(page: &Page) {
    press_panel_keys(page);
    let start = page.get_by_test_id("command-terminal-start-new");
    start.wait_visible(20_000);
    start.click();
    windows(page).first().wait_visible(20_000);
}

/// Starts one more, by the button of the open panel.
#[track_caller]
pub fn start_next_terminal(page: &Page) {
    page.get_by_test_id("command-terminal-new").click();
}
