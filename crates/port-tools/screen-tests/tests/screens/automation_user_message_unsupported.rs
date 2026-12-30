//! An automation that waits for words of the user, in a column whose agent cannot tell what the user wrote. It is shown off with the
//! reason. Without that the user relies on a sign-off that never comes.
use serde_json::json;

use crate::app::{create_project, launch_with, run_id};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "the row follows the agent picked for its column, before anything is saved",
        follows_the_agent,
    ),
    (
        "a row on the user's message is shown off where the agent cannot report one, with the reason",
        shown_off,
    ),
]);

/// The settings of the column Executing, where Claude tells nothing of the user's messages and Codex does.
#[track_caller]
fn open_column() -> (Page, Locator) {
    // The page reads the list of agents once, as it loads.
    let agents = json!({
        "claude": { "reportsUserMessages": false },
        "codex": { "found": true, "reportsUserMessages": true, "reportsTurnEnd": true },
    });
    let page = launch_with("__mockAgentListOverrides", &agents);
    create_project(&page, &format!("UserMessageUnsupported Test {}", run_id()));
    page.evaluate(
        "async () => {
          const lanes = await window.electronAPI.swimlanes.list();
          const executing = lanes.find((lane) => lane.name === 'Executing');
          if (!executing) throw new Error('no Executing column');
          await window.electronAPI.automations.replaceForColumn(executing.id, [{
            name: 'On to Code Review', type: 'move_to_column', trigger: 'turn_end', enabled: true,
            config: { targetColumn: 'Code Review' }, condition: null, final_line: '*signed off*',
            text_match_source: 'user', max_runs: null,
          }], executing.id);
        }",
    );
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .locator("text=Executing")
        .click();
    let manager = page.get_by_test_id("board-manager-dialog");
    expect(&manager).timeout(3_000).to_be_visible();
    (page, manager)
}

fn automation(manager: &Locator) -> Locator {
    manager.locator(r#"[data-testid="column-automation-row"][data-name="On to Code Review"]"#)
}

fn follows_the_agent() {
    let (page, manager) = open_column();
    let row = automation(&manager);
    let pick_agent = |name: &str| {
        manager
            .locator(r#"input[data-testid="column-agent-override"]"#)
            .click();
        page.get_by_test_id(&format!("column-agent-override-option-{name}"))
            .click();
    };
    expect(&row).to_have_attribute("data-can-run", "false");
    pick_agent("codex");
    expect(&row).to_have_attribute("data-can-run", "true");
    expect(&row.get_by_test_id("column-automation-enabled")).to_be_enabled();
    pick_agent("claude");
    expect(&row).to_have_attribute("data-can-run", "false");

    manager
        .get_by_role(&Role::named("button", "Cancel"))
        .click();
    page.locator("button").having_text("Discard").click();
    expect(&manager).to_have_count(0);
}

fn shown_off() {
    let (page, manager) = open_column();
    let row = automation(&manager);
    expect(&row).to_have_attribute("data-can-run", "false");
    // It is saved as on, so it comes back by itself with an agent that can.
    expect(&row).to_have_attribute("data-enabled", "true");
    let toggle = row.get_by_test_id("column-automation-enabled");
    expect(&toggle).to_be_disabled();
    expect(&toggle).to_have_accessible_description(
        "This column's agent doesn't report the messages you send.",
    );

    // The saved row keeps its line, so that it says what it is.
    row.click();
    let editor = page.get_by_test_id("edit-automation-dialog");
    expect(&editor).to_be_visible();
    editor
        .get_by_test_id("edit-automation-card-condition-header")
        .click();
    let condition = editor.get_by_test_id("edit-automation-card-condition");
    let prompt_line = condition.get_by_test_id("edit-automation-condition-line-prompt");
    expect(&prompt_line).to_be_visible();
    expect(&condition.get_by_test_id("edit-automation-final-line-line"))
        .to_have_value("*signed off*");

    let menu = page.get_by_test_id("edit-automation-add-condition-menu");
    let add = condition.get_by_test_id("edit-automation-add-condition");
    let reply = menu.get_by_test_id("edit-automation-add-condition-reply");
    let prompt = menu.get_by_test_id("edit-automation-add-condition-prompt");
    add.click();
    expect(&menu).to_be_visible();
    // Both are one field, which the line has already.
    expect(&reply).to_have_count(0);
    expect(&prompt).to_have_count(0);
    page.press("Escape");
    expect(&menu).to_have_count(0);
    expect(&editor).to_be_visible();

    // Without the line, only what the agent can tell is offered.
    condition
        .get_by_test_id("edit-automation-condition-line-prompt-remove")
        .click();
    expect(&prompt_line).to_have_count(0);
    add.click();
    expect(&reply).to_be_visible();
    expect(&prompt).to_have_count(0);
}
