//! Every list to choose from marks its current row in one way: the row is a selected `option` and ends with a check, and no other
//! row has either. Looked at in each of the three kinds: the shared one, the one for fonts, and the one for models.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, open_settings, run_id};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    ("the shared Combobox checks the current row", shared_kind),
    ("FontCombobox checks the current font", fonts),
    (
        "ModelCombobox > checks a picked model row after its 1M chip, and no row before a pick",
        picked_model,
    ),
    (
        "ModelCombobox > checks the 1M row when the 1M version is the value",
        large_model,
    ),
    (
        "ModelCombobox > checks an alias row when an alias is the value",
        alias,
    ),
]);

const CHECK: &str = "svg.lucide-check";
const OPUS: &str = r#"[data-model-option][data-model-id="claude-opus-5-5"]"#;
const OPUS_1M: &str = r#"[data-model-1m][data-model-id="claude-opus-5-5[1m]"]"#;
const OPUS_ALIAS: &str = r#"[data-model-option][data-model-alias="opus"]"#;

/// Without an alias every version is a row of its own, Opus with its 1M chip.
fn claude_models(has_alias: bool) -> Value {
    let mut capabilities = json!({
        "effortLevels": ["low", "medium", "high"],
        "supportsModelOverride": true,
        "models": ["claude-haiku-4-5", "claude-opus-5-5", "claude-opus-5-5[1m]", "claude-sonnet-5-5"],
        "modelDisplayNames": {
            "claude-haiku-4-5": "Haiku 4.5",
            "claude-opus-5-5": "Opus 5.5",
            "claude-opus-5-5[1m]": "Opus 5.5 (1M)",
            "claude-sonnet-5-5": "Sonnet 5.5",
        },
    });
    if has_alias {
        capabilities["modelDisplayNames"]["opus"] = json!("Opus");
        capabilities["modelAliases"] = json!([{ "id": "opus", "resolvesTo": "claude-opus-5-5" }]);
    }
    json!({ "claude": { "capabilities": capabilities } })
}

#[track_caller]
fn project_page() -> Page {
    set_timeout(30_000);
    let page = launch_page();
    create_project(&page, &format!("RowCheck {}", run_id()));
    page
}

#[track_caller]
fn open_settings_tab(page: &Page, name: &str) {
    open_settings(page);
    page.get_by_role(&Role::exactly("button", name)).click();
}

#[track_caller]
fn expect_only_checked(menu: &Locator, current: &Locator) {
    expect(menu).to_have_attribute("role", "listbox");
    expect(current).to_have_attribute("role", "option");
    expect(current).to_have_attribute("aria-selected", "true");
    expect(&menu.locator(r#"[aria-selected="true"]"#)).to_have_count(1);
    expect(&menu.locator(CHECK)).to_have_count(1);
}

fn shared_kind() {
    let page = project_page();
    open_settings_tab(&page, "Agent");
    let field = page.get_by_test_id("agent-permission-mode");
    let current = page.get_by_test_id("agent-permission-mode-option-plan");
    field.click();
    current.click();
    let closed = field.input_value();

    field.click();
    let menu = page.get_by_test_id("agent-permission-mode-menu");
    expect(&menu).to_be_visible();
    expect_only_checked(&menu, &current);
    // It is the row that the closed field named.
    expect(&current).to_have_text(closed);
}

fn fonts() {
    let page = project_page();
    open_settings_tab(&page, "Terminal");
    let field = page
        .get_by_test_id("setting-row-terminal.fontFamily")
        .get_by_test_id("terminal-font-family");
    let current = page.get_by_test_id("terminal-font-family-option-Consolas");
    field.click();
    current.click();
    expect(&field).to_have_value("Consolas");

    field.click();
    let menu = page.get_by_test_id("terminal-font-family-menu");
    expect(&menu).to_be_visible();
    expect_only_checked(&menu, &current);
    expect(&current.locator(CHECK)).to_have_count(1);
}

/// Opens the list of models in the dialog for a new task. Gives back its field and its menu.
#[track_caller]
fn open_models(page: &Page, has_alias: bool) -> (Locator, Locator) {
    page.evaluate_with(
        "async (overrides) => {
          window.__mockAgentListOverrides = overrides;
          await window.__zustandStores?.config.getState().loadAgentList();
        }",
        claude_models(has_alias),
    );
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Add task")
        .click();
    page.locator(r#"input[placeholder="Task title"]"#)
        .wait_visible(30_000);
    page.get_by_test_id("task-advanced-toggle").click();
    let field = page.locator(r#"input[data-testid="task-model-override"]"#);
    field.click();
    let menu = page.get_by_test_id("task-model-override-menu");
    expect(&menu).to_be_visible();
    (field, menu)
}

fn picked_model() {
    let page = project_page();
    let (field, menu) = open_models(&page, false);
    expect(&menu).to_have_attribute("role", "listbox");
    expect(&menu.locator(CHECK)).to_have_count(0);

    let current = menu.locator(OPUS);
    current.click();
    field.click();
    expect_only_checked(&menu, &current);
    // The check ends the row, behind the 1M chip, which is a choice of its own and not the current one.
    let row = current.locator("xpath=ancestor::*[@data-model-row][1]");
    expect(&row.locator("[data-model-1m]")).to_have_attribute("aria-selected", "false");
    let is_behind = row.evaluate(
        "(element) => {
          const chip = element.querySelector('[data-model-1m]');
          const check = element.querySelector('svg.lucide-check');
          return chip && check
            ? (chip.compareDocumentPosition(check) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0
            : null;
        }",
    );
    assert_eq!(is_behind, true, "the check sits after the 1M chip");
}

fn large_model() {
    let page = project_page();
    let (field, menu) = open_models(&page, false);
    let chip = menu.locator(OPUS_1M);
    chip.click();
    field.click();
    expect_only_checked(&menu, &chip);
    expect(&menu.locator(OPUS)).to_have_attribute("aria-selected", "false");
}

fn alias() {
    let page = project_page();
    let (field, menu) = open_models(&page, true);
    let current = menu.locator(OPUS_ALIAS);
    current.click();
    field.click();
    expect_only_checked(&menu, &current);
}
