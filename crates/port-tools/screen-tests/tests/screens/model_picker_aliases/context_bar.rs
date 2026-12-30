//! The list of models in the bar under a terminal. Its check stands at what was picked, and not at the version that runs.
use serde_json::{Value, json};

use super::{aliases_without_models, claude_with_aliases, set_agents};
use crate::app::{WINDOW, fill, open_app};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::{Open, Page};
use crate::steps::set_timeout;
use crate::terminal::open_command_terminal;

const TASK_ID: &str = "task-model-aliases";
const SESSION_ID: &str = "sess-model-aliases";
const LANE_ID: &str = "lane-model-aliases";
/// The colors of the check of a row, which is there also when the row has none.
const CHECKED: &str = "text-fg-secondary";
const UNCHECKED: &str = "text-transparent";

/// The app with a task whose agent runs. `default_model` is that of the project.
#[track_caller]
fn running_task(agents: &Value, default_model: Option<&str>) -> Page {
    set_timeout(30_000);
    let seed = fill(
        include_str!("../seeds/model_picker_aliases.js"),
        &[
            ("AGENTS", &agents.to_string()),
            ("DEFAULT_MODEL", &json!(default_model).to_string()),
            ("TASK_ID", TASK_ID),
            ("SESSION_ID", SESSION_ID),
            ("LANE_ID", LANE_ID),
        ],
    );
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app(&how, &[&seed]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

/// Says which model runs, as the agent's own reports do.
#[track_caller]
fn report_model(page: &Page, session: &str, model: &str, name: &str, window: u32) {
    page.evaluate_with(
        "({ session, model, contextWindowSize }) => {
          window.__zustandStores?.session.getState().updateUsage(session, {
            model,
            contextWindow: {
              usedPercentage: 0, usedTokens: 0, cacheTokens: 0, totalInputTokens: 0, totalOutputTokens: 0, contextWindowSize,
            },
            cost: { totalCostUsd: 0, totalDurationMs: 0 },
          });
        }",
        json!({
            "session": session,
            "model": { "id": model, "displayName": name, "effort": "high" },
            "contextWindowSize": window,
        }),
    );
}

/// The same for the task, whose model has room for a million.
#[track_caller]
fn task_runs(page: &Page, model: &str, name: &str) {
    report_model(page, SESSION_ID, model, name, 1_000_000);
}

/// Sets what was picked for the task and for its column.
#[track_caller]
fn set_overrides(page: &Page, task: Option<&str>, column: Option<&str>) {
    page.evaluate_with(
        "({ taskId, laneId, task, column }) => {
          window.__zustandStores?.board.setState((state) => ({
            tasks: state.tasks.map((one) => (one.id === taskId ? { ...one, model_override: task } : one)),
            swimlanes: state.swimlanes.map((lane) => (lane.id === laneId ? { ...lane, model_override: column } : lane)),
          }));
        }",
        json!({ "taskId": TASK_ID, "laneId": LANE_ID, "task": task, "column": column }),
    );
}

fn trigger(page: &Page) -> Locator {
    page.get_by_test_id("context-bar-model-trigger")
}

fn popover(page: &Page) -> Locator {
    page.get_by_test_id("context-bar-model-popover")
}

/// A part of the list, such as `alias-group`.
fn part(page: &Page, name: &str) -> Locator {
    popover(page).get_by_test_id(&format!("context-bar-model-popover-{name}"))
}

#[track_caller]
fn expect_check(row: &Locator, color: &str) {
    expect(&row.locator("svg")).to_have_class(pattern(color, ""));
}

pub fn own_pick() {
    let page = running_task(&claude_with_aliases(), None);
    set_overrides(&page, Some("opus"), None);
    task_runs(&page, "claude-opus-5-5", "Opus 5.5");
    expect(&trigger(&page)).to_contain_text("Opus 5.5");
    trigger(&page).click();

    expect(&part(&page, "alias-group")).to_be_visible();
    // Latest is the first heading, with none for all of it above.
    expect(&popover(&page).get_by_text_exactly("Model")).to_have_count(0);
    expect(&part(&page, "option-target-opus")).to_have_text("Opus 5.5");
    expect_check(&part(&page, "option-opus"), CHECKED);
    expect(&part(&page, "pinned-toggle")).to_have_text(pattern(r"Specific versions \(7\)", ""));
    // That it runs does not unfold the section it is in.
    expect(&part(&page, "option-claude-opus-5-5")).to_have_count(0);

    part(&page, "option-sonnet").click();
    expect(&popover(&page)).to_have_count(0);
    let sent = page.evaluate("() => window.__mockSetRuntimeOverrideCalls");
    assert_eq!(sent, json!([{ "taskId": TASK_ID, "model": "sonnet" }]));
}

pub fn column_default() {
    let page = running_task(&claude_with_aliases(), None);
    set_overrides(&page, None, Some("opus"));
    task_runs(&page, "claude-opus-5-5", "Opus 5.5");
    trigger(&page).click();
    let footer = part(&page, "option-clear");
    expect(&footer).to_have_text("Use column default (Opus)");
    expect_check(&footer, CHECKED);
    expect_check(&part(&page, "option-opus"), UNCHECKED);
}

/// Haiku has no alias, so its row can be seen while the versions are folded.
pub fn project_default() {
    let page = running_task(&claude_with_aliases(), Some("opus"));
    set_overrides(&page, None, None);
    task_runs(&page, "claude-haiku-4-5", "Haiku 4.5");
    trigger(&page).click();
    let footer = part(&page, "option-clear");
    expect(&footer).to_have_text("Use column default (Opus)");
    expect_check(&footer, CHECKED);
    // Nobody picked what runs.
    expect_check(&part(&page, "option-claude-haiku-4-5"), UNCHECKED);
    expect_check(&part(&page, "option-opus"), UNCHECKED);
}

pub fn no_model_list() {
    let page = running_task(&claude_with_aliases(), None);
    set_agents(&page, &aliases_without_models());
    task_runs(&page, "claude-opus-5-5", "Opus 5.5");
    expect(&trigger(&page)).to_be_visible();
    trigger(&page).click();
    expect(&part(&page, "alias-group")).to_be_visible();
    expect(&popover(&page).locator("button[data-model-alias]")).to_have_count(3);
    expect(&part(&page, "pinned-toggle")).to_have_count(0);
}

/// An agent that was started with `sonnet` runs under that name until it reports a version. Here `sonnet` is an alias alone, and no
/// model of the list.
pub fn live_alias() {
    let mut agents = claude_with_aliases();
    agents["claude"]["capabilities"]["models"]
        .as_array_mut()
        .expect("a list of models")
        .retain(|model| model != "sonnet");
    let page = running_task(&agents, None);
    task_runs(&page, "sonnet", "Sonnet");
    expect(&trigger(&page)).to_contain_text("Sonnet");
    trigger(&page).click();
    expect(&part(&page, "alias-group")).to_be_visible();
    expect_check(&part(&page, "option-sonnet"), CHECKED);
    expect_check(&part(&page, "option-opus"), UNCHECKED);
}

/// It has no column whose default it could follow, so the check stands at the model that runs.
pub fn command_terminal() {
    let page = running_task(&claude_with_aliases(), Some("opus"));
    open_command_terminal(&page);
    let window = page.get_by_test_id("command-terminal-window");
    expect(&window).to_be_visible();
    expect(&window.get_by_test_id("usage-bar"))
        .timeout(5_000)
        .to_be_visible();

    // The mock makes up the id of the session.
    let session = poll(|| {
        page.read::<String>(
            "async () => (await window.electronAPI.sessions.list()).find((one) => one.transient)?.id ?? ''",
            (),
        )
    })
    .until(|id| !id.is_empty());
    report_model(&page, &session, "claude-haiku-4-5", "Haiku 4.5", 200_000);

    window.get_by_test_id("context-bar-model-trigger").click();
    let footer = part(&page, "option-clear");
    expect(&footer).to_have_text("Use column default (Opus)");
    expect_check(&footer, UNCHECKED);
    expect_check(&part(&page, "option-claude-haiku-4-5"), CHECKED);
}
