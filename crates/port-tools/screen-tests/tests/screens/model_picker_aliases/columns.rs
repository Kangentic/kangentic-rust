//! The model of a column: its field in the Column Manager, and its cell in the table All columns.
use serde_json::{Value, json};

use super::{
    ModelField, OPUS_TARGET, PLAIN_ROWS, aliases_without_models, claude_with_aliases,
    project_with_aliases, set_agents,
};
use crate::app::{WINDOW, create_project, open_app_after, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::{Open, Page};
use crate::steps::set_timeout;

/// Gives columns what is saved for them, by their names.
#[track_caller]
fn save_columns(page: &Page, columns: Value) {
    page.evaluate_with(
        "(columns) => {
          window.__zustandStores?.board.setState((state) => ({
            swimlanes: state.swimlanes.map((lane) => ({ ...lane, ...columns[lane.name] })),
          }));
        }",
        columns,
    );
}

fn column(agent: Option<&str>, model: &str) -> Value {
    json!({ "agent_override": agent, "model_override": model })
}

/// Opens the Column Manager at Code Review.
#[track_caller]
fn open_column(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Code Review")
        .click();
    let dialog = page.get_by_test_id("board-manager-dialog");
    expect(&dialog).timeout(3_000).to_be_visible();
    dialog
}

#[track_caller]
fn show_all_columns(dialog: &Locator) {
    dialog.get_by_test_id("board-manager-tab-all").click();
}

fn row(dialog: &Locator, column: &str) -> Locator {
    dialog
        .get_by_test_id("board-manager-overview-row")
        .having_text(column)
}

/// The cell of a column's model in the table.
fn cell(dialog: &Locator, column: &str) -> Locator {
    row(dialog, column).locator("td").nth(3)
}

/// The mark of a cell whose model has a newer version.
fn newer(dialog: &Locator, column: &str) -> Locator {
    cell(dialog, column).locator("[data-overview-newer]")
}

/// The value of a cell that differs from the default.
fn changed(dialog: &Locator, column: &str) -> Locator {
    cell(dialog, column).locator(r#"[data-state="changed"]"#)
}

/// The agent knows only the older version. The newer one ran once, and stands only in the list of what was seen.
pub fn discovered_version() {
    set_timeout(30_000);
    let agents = json!({ "claude": { "capabilities": {
        "effortLevels": ["low", "medium", "high"],
        "supportsModelOverride": true,
        "models": ["claude-sonnet-5"],
        "modelDisplayNames": { "claude-sonnet-5": "Sonnet 5", "claude-sonnet-5-5": "Sonnet 5.5" },
    } } });
    let config = json!({ "discoveredModelsByAgent": { "claude": ["claude-sonnet-5-5"] } });
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    // The mock reads the config as it loads.
    let first = format!(
        "window.__mockAgentListOverrides = {agents}; window.__mockConfigOverrides = {config};"
    );
    let page = open_app_after(&how, &[&first], &[]);
    page.wait_for_selector("text=Kangentic", 15_000);
    create_project(&page, &format!("DiscoveredNewer {}", run_id()));
    let known = page.evaluate(
        "async () => {
          const agents = await window.electronAPI.agents.list();
          return agents.find((agent) => agent.name === 'claude')?.capabilities?.models ?? [];
        }",
    );
    assert_eq!(known, json!(["claude-sonnet-5"]));

    save_columns(
        &page,
        json!({ "Code Review": { "model_override": "claude-sonnet-5" } }),
    );
    let dialog = open_column(&page);
    show_all_columns(&dialog);
    expect(&changed(&dialog, "Code Review")).to_have_text("Sonnet 5");
    expect(&newer(&dialog, "Code Review")).to_have_accessible_name("Sonnet 5.5 available");
}

/// Codex has neither aliases nor a list, so the same two models have no marks there.
pub fn saved_pins() {
    let page = project_with_aliases();
    let mut agents = claude_with_aliases();
    agents["codex"] = json!({ "found": true });
    set_agents(&page, &agents);
    save_columns(
        &page,
        json!({
            "Code Review": column(None, "claude-sonnet-5"),
            "Executing": column(None, "opus"),
            "Testing": column(Some("codex"), "claude-sonnet-5"),
            "Merge": column(Some("codex"), "opus"),
        }),
    );
    let dialog = open_column(&page);
    show_all_columns(&dialog);

    expect(&cell(&dialog, "Code Review").locator("[data-state]")).to_have_text("Sonnet 5");
    expect(&newer(&dialog, "Code Review")).to_have_count(1);
    expect(&newer(&dialog, "Code Review")).to_have_accessible_name("Sonnet 5.5 available");
    let alias = cell(&dialog, "Executing").locator("[data-state]");
    expect(&alias).to_have_text("Opus");
    expect(&alias).to_have_accessible_description(OPUS_TARGET);
    expect(&newer(&dialog, "Executing")).to_have_count(0);

    expect(&changed(&dialog, "Testing")).to_be_visible();
    expect(&newer(&dialog, "Testing")).to_have_count(0);
    let of_codex = changed(&dialog, "Merge");
    expect(&of_codex).to_be_visible();
    expect(&of_codex)
        .not()
        .to_have_accessible_description(pattern("Latest", ""));
    expect(&newer(&dialog, "Merge")).to_have_count(0);
}

/// "Opus" comes from a board file that somebody edited by hand, and means the alias. "Workhorse" is known to nobody, and a column uses it.
pub fn models_of_other_columns() {
    let page = project_with_aliases();
    save_columns(
        &page,
        json!({ "Executing": column(None, "Opus"), "Merge": column(None, "Workhorse") }),
    );
    open_column(&page);
    let model = ModelField::new(&page, "column-model-override");
    model.input.click();
    expect(&model.menu).to_be_visible();
    expect(&model.menu.locator(r#"[data-model-alias="opus"]"#)).to_have_count(1);
    expect(&model.menu.locator(PLAIN_ROWS)).to_have_texts(&["Haiku 4.5", "Workhorse"]);
}

pub fn model_no_longer_listed() {
    let page = project_with_aliases();
    let retired = "claude-retired-1";
    save_columns(&page, json!({ "Code Review": column(None, retired) }));
    let dialog = open_column(&page);
    let model = ModelField::new(&page, "column-model-override");
    expect(&model.input).to_have_value(retired);

    dialog
        .get_by_test_id("board-manager-name")
        .fill("Reviewing");
    dialog.get_by_test_id("board-manager-save").click();
    dialog.wait_detached(3_000);
    poll(|| {
        page.evaluate(
            "async () => {
              const columns = await window.electronAPI.swimlanes.list();
              return columns.find((lane) => lane.name === 'Reviewing')?.model_override ?? null;
            }",
        )
    })
    .to_be(retired);
}

pub fn list_that_lands_late() {
    let page = project_with_aliases();
    let mut agents = aliases_without_models();
    agents["claude"]["capabilities"]["modelDisplayNames"] = json!({});
    set_agents(&page, &agents);
    save_columns(
        &page,
        json!({ "Code Review": column(None, "claude-sonnet-5") }),
    );
    open_column(&page);
    let model = ModelField::new(&page, "column-model-override");
    // Nobody knows its name yet.
    expect(&model.input).to_have_value("claude-sonnet-5");
    set_agents(&page, &claude_with_aliases());
    expect(&model.input).to_have_value("Sonnet 5");
}

/// Picked in the dialog, and not saved yet.
pub fn picked_models() {
    let page = project_with_aliases();
    let dialog = open_column(&page);
    let model = ModelField::new(&page, "column-model-override");
    let column = "Code Review";

    model.input.click();
    model.versions().click();
    page.locator(r#"[data-model-option][data-model-id="claude-sonnet-5"]"#)
        .click();
    show_all_columns(&dialog);
    expect(&changed(&dialog, column)).to_have_text("Sonnet 5");
    expect(&newer(&dialog, column)).to_have_accessible_name("Sonnet 5.5 available");

    row(&dialog, column).click();
    model.input.click();
    page.locator(r#"button[data-model-alias="opus"]"#).click();
    show_all_columns(&dialog);
    let alias = changed(&dialog, column);
    expect(&alias).to_have_text("Opus");
    expect(&alias).to_have_accessible_description(OPUS_TARGET);
    expect(&newer(&dialog, column)).to_have_count(0);
}
