//! Who approves the plans of a column or of a task in a workflow: when the choice is locked, why, and what is saved.
//!
//! A choice that only looks right leaves a task waiting all night, so what is stored is compared too. In a workflow the choice is the Wait
//! checkbox of the plan step. Without it, Kangentic approves the plan itself.
use serde_json::{Value, json};

use crate::app::{WINDOW, create_project, fill, open_app, open_app_after};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::values::matches;
use crate::workflows_page::open_workflow_on_page;

pub const FILE: File = File::free(&[
    (
        "Column Manager Plan approval > a Board Profile locks both options and says why; Default unlocks them",
        locked_by_a_profile,
    ),
    (
        "Column Manager Plan approval > switching the agent to one that cannot approve plans saves Manual, not the Automatic picked before",
        another_agent,
    ),
    (
        "Column Manager Plan approval > a column with no agent of its own goes by the default agent of the project",
        default_agent,
    ),
    (
        "Column Manager Plan approval > saving a column that is not in plan mode sends no plan_approval and keeps a stored Automatic",
        without_plan_mode,
    ),
    (
        "Workflow task plan approval on its plan step > where its plan column runs an agent that cannot approve plans, the Wait is checked and locked with the reason",
        locked_wait,
    ),
    (
        "Workflow task plan approval on its plan step > with the default Claude plan column, the Wait is checked, and clearing it stores Automatic on the task only",
        cleared_wait,
    ),
    (
        "Workflow task plan approval on its plan step > a task's own agent beats the plan column's: a Claude task on a Codex column can clear its Wait",
        agent_of_the_task,
    ),
    (
        "Workflow task plan approval on its plan step > task detail's Workflow panel draws the same Wait, and a click sets the task's own value",
        wait_in_the_task,
    ),
]);

const PROFILE_REASON: &str =
    "Plan approval is shared by every profile. Switch to Default to change it.";
const CODEX_COLUMN_REASON: &str =
    "Kangentic can't approve Codex CLI's plans, so they wait for you.";
const PLAN_STEP_AUTOMATIC_TIP: &str = "Kangentic approves the plan, and the card moves on.";
const PLAN_STEP_MANUAL_TIP: &str = "You approve the plan. Approving moves the card on.";

const CODEX_IS_THERE: &str = "window.__mockAgentListOverrides = { codex: { found: true } };";

/// A new project on its board. `first` runs before the mock.
#[track_caller]
fn open_board(first: &[&str], scripts: &[&str]) -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app_after(&how, first, scripts);
    page.wait_for_selector("text=Kangentic", 15_000);
    create_project(&page, "Plan Approval");
    page
}

/// The Column Manager, opened by a click on the name of a column.
#[track_caller]
fn open_column_manager(page: &Page, column: &str) -> Locator {
    page.locator(&format!(r#"[data-swimlane-name="{column}"]"#))
        .locator(&format!("text={column}"))
        .click();
    let dialog = page.get_by_test_id("board-manager-dialog");
    expect(&dialog).timeout(3_000).to_be_visible();
    dialog
}

fn automatic(dialog: &Locator) -> Locator {
    dialog.get_by_test_id("column-plan-approval-automatic")
}

fn manual(dialog: &Locator) -> Locator {
    dialog.get_by_test_id("column-plan-approval-manual")
}

#[track_caller]
fn save(dialog: &Locator) {
    dialog.get_by_test_id("board-manager-save").click();
    dialog.wait_detached(3_000);
}

/// What the core has of a column.
#[track_caller]
fn stored_column(page: &Page, name: &str) -> Value {
    page.evaluate_with(
        "async (name) => {
          const lane = (await window.electronAPI.swimlanes.list()).find((one) => one.name === name);
          if (!lane) throw new Error(`No column named ${name}`);
          const { plan_approval, agent_override, description } = lane;
          return { plan_approval, agent_override, description };
        }",
        name,
    )
}

/// Waits until the core has all of `wanted` for a column.
#[track_caller]
fn expect_stored_column(page: &Page, name: &str, wanted: &Value) {
    poll(|| stored_column(page, name)).until(|seen| matches(seen, wanted));
}

fn locked_by_a_profile() {
    let page = open_board(
        &["window.__mockBoardProfiles = [{ id: 'profile-heavy', name: 'Heavy', columns: {} }];"],
        &[],
    );
    let dialog = open_column_manager(&page, "Planning");
    let (automatic, manual) = (automatic(&dialog), manual(&dialog));
    let profile = dialog.get_by_test_id("board-manager-profile-select");

    // Both are free under Default, so it is the profile that locks them.
    expect(&automatic).to_be_enabled();
    expect(&manual).to_be_enabled();
    expect(&automatic).to_have_accessible_description(
        "Approve each plan for you. Questions the agent asks still wait.",
    );

    profile.select_option("profile-heavy");
    expect(&dialog.get_by_test_id("board-manager-active-profile-pill")).to_have_text("Heavy");
    expect(&automatic).to_be_disabled();
    expect(&manual).to_be_disabled();
    expect(&automatic).to_have_accessible_description(PROFILE_REASON);
    expect(&manual).to_have_accessible_description(PROFILE_REASON);

    profile.select_option("");
    expect(&automatic).to_be_enabled();
    expect(&manual).to_be_enabled();
}

fn another_agent() {
    let page = open_board(&[], &[CODEX_IS_THERE]);
    let dialog = open_column_manager(&page, "Planning");
    let (automatic, manual) = (automatic(&dialog), manual(&dialog));

    automatic.click();
    expect(&automatic).to_have_attribute("aria-checked", "true");

    let agent = dialog.locator(r#"input[data-testid="column-agent-override"]"#);
    agent.click();
    // The menu is not inside of the dialog.
    page.get_by_test_id("column-agent-override-option-codex")
        .click();
    expect(&agent).to_have_value("Codex CLI");
    expect(&manual).to_have_attribute("aria-checked", "true");
    expect(&automatic).to_be_disabled();
    expect(&automatic).to_have_accessible_description(CODEX_COLUMN_REASON);

    save(&dialog);
    // The dialog shows Manual for such an agent whatever it holds. Only what is saved proves the change.
    expect_stored_column(
        &page,
        "Planning",
        &json!({ "agent_override": "codex", "plan_approval": "manual" }),
    );
}

fn default_agent() {
    let page = open_board(&[], &[CODEX_IS_THERE]);
    let default_agent = page.evaluate(
        "async () => {
          const [project] = await window.electronAPI.projects.list();
          await window.electronAPI.projects.setDefaultAgent(project.id, 'codex');
          const store = window.__zustandStores.project;
          await store.getState().loadCurrent();
          return store.getState().currentProject?.default_agent;
        }",
    );
    assert_eq!(default_agent, "codex");
    assert_eq!(
        stored_column(&page, "Planning")["agent_override"],
        Value::Null
    );

    let dialog = open_column_manager(&page, "Planning");
    expect(&automatic(&dialog)).to_be_disabled();
    expect(&automatic(&dialog)).to_have_accessible_description(CODEX_COLUMN_REASON);
    expect(&manual(&dialog)).to_have_attribute("aria-checked", "true");
}

fn without_plan_mode() {
    let page = open_board(&[], &[]);
    // Such a value comes from the board of somebody else.
    page.evaluate(
        "async () => {
          const lane = (await window.electronAPI.swimlanes.list()).find((one) => one.name === 'Code Review');
          if (lane) await window.electronAPI.swimlanes.update({ id: lane.id, plan_approval: 'automatic' });
          await window.__zustandStores.board.getState().loadBoard();
        }",
    );
    expect_stored_column(
        &page,
        "Code Review",
        &json!({ "plan_approval": "automatic" }),
    );
    page.evaluate(
        "() => {
          window.__planApprovalsSent = [];
          const update = window.electronAPI.swimlanes.update;
          window.electronAPI.swimlanes.update = async (input) => {
            const { plan_approval } = input;
            window.__planApprovalsSent.push(plan_approval === undefined ? 'not sent' : String(plan_approval));
            return update(input);
          };
        }",
    );

    let dialog = open_column_manager(&page, "Code Review");
    expect(&dialog.get_by_test_id("column-plan-approval")).to_have_count(0);
    // Something else has to change, or nothing is sent.
    dialog
        .get_by_test_id("board-manager-description")
        .fill("Reviews the diff before Testing.");
    save(&dialog);

    let sent: Vec<String> = page.read("() => window.__planApprovalsSent", ());
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0], "not sent");
    expect_stored_column(
        &page,
        "Code Review",
        &json!({ "description": "Reviews the diff before Testing.", "plan_approval": "automatic" }),
    );
}

/// The board of a running workflow, whose three tasks wait in To Do and have Planning before them.
#[track_caller]
fn open_workflow_board(planning: &Value) -> Page {
    let how = Open {
        size: Some((1600, 950)),
        ..Open::default()
    };
    let seed = fill(
        include_str!("seeds/plan_approval_controls.js"),
        &[("PLANNING", &planning.to_string())],
    );
    let page = open_app(&how, &[&seed]);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

/// The same workflow on its own page, where the first task is open beside it.
#[track_caller]
fn open_workflow(planning: &Value) -> Page {
    let page = open_workflow_board(planning);
    open_workflow_on_page(&page, Some("Plan approval"));
    expect(&plan_wait(&page)).to_be_visible();
    page
}

/// The Wait checkbox of the plan step.
fn plan_wait(within: &impl Find) -> Locator {
    within.get_by_test_id("workflow-route-wait-lane-1")
}

/// The tip belongs to the element around the checkbox.
#[track_caller]
fn expect_tip(wait: &Locator, tip: &str) {
    expect(&wait.locator("..")).to_have_accessible_description(tip);
}

/// What the core has for each task.
#[track_caller]
fn stored_tasks(page: &Page) -> Value {
    page.evaluate(
        "async () => {
          const { tasks } = await window.electronAPI.workflows.get('plan-approval-proj', 'wf-plan-approval');
          return Object.fromEntries(tasks.map((one) => [one.key, one.task?.plan_approval ?? null]));
        }",
    )
}

fn locked_wait() {
    // The column has a stored Automatic, which Codex can never act on.
    let page = open_workflow(&json!({ "agent": "codex", "approval": "automatic" }));
    let wait = plan_wait(&page);
    expect(&wait).to_be_checked();
    expect(&wait).to_be_disabled();
    expect(&wait).to_have_attribute("data-plan-step", "true");
    expect_tip(&wait, CODEX_COLUMN_REASON);
    // There is no second place for it.
    expect(&page.get_by_test_id("workflow-task-plan-approval-section")).to_have_count(0);
}

fn cleared_wait() {
    let page = open_workflow(&json!({ "agent": null, "approval": "manual" }));
    let wait = plan_wait(&page);
    expect(&wait).to_be_checked();
    expect(&wait).to_be_enabled();
    expect_tip(&wait, PLAN_STEP_MANUAL_TIP);

    page.evaluate(
        "() => {
          window.__planApprovalCalls = [];
          const { workflows } = window.electronAPI;
          const set = workflows.setTaskPlanApproval;
          workflows.setTaskPlanApproval = async (project, workflow, key, planApproval) => {
            window.__planApprovalCalls.push([key, planApproval]);
            return set(project, workflow, key, planApproval);
          };
        }",
    );
    // The task and its new value, for each time the page asked.
    let calls =
        || -> Vec<(String, Option<String>)> { page.read("() => window.__planApprovalCalls", ()) };

    wait.click();
    expect(&wait).not().to_be_checked();
    expect_tip(&wait, PLAN_STEP_AUTOMATIC_TIP);
    let after_clear = calls();
    assert_eq!(after_clear.len(), 1);
    let (task, approval) = &after_clear[0];
    assert_eq!(approval.as_deref(), Some("automatic"));
    let mut wanted = json!({ "t501": null, "t502": null, "t503": null });
    wanted[task.as_str()] = json!("automatic");
    assert_eq!(stored_tasks(&page), wanted);

    // Checked again it is what the column says, so the task has no value of its own.
    wait.click();
    expect(&wait).to_be_checked();
    let after_check = calls();
    assert_eq!(after_check.len(), 2);
    assert_eq!(after_check[1].1, None);
    assert_eq!(
        stored_tasks(&page),
        json!({ "t501": null, "t502": null, "t503": null })
    );
}

fn agent_of_the_task() {
    // If the agent of the column won, the Wait would be checked and locked.
    let page = open_workflow(
        &json!({ "agent": "codex", "approval": "automatic", "agentOfTasks": "claude" }),
    );
    let wait = plan_wait(&page);
    expect(&wait).to_be_enabled();
    expect(&wait).not().to_be_checked();
    expect_tip(&wait, PLAN_STEP_AUTOMATIC_TIP);
}

fn wait_in_the_task() {
    let page = open_workflow_board(&json!({ "agent": null, "approval": "manual" }));
    page.locator(r#"[data-board-lanes] [data-task-id="t501"]"#)
        .click();
    page.get_by_test_id("task-detail-edit-scroll")
        .wait_visible(15_000);
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.get_by_test_id("workflow-toggle").click();
    let wait = plan_wait(&dialog);
    expect(&wait).to_be_checked();
    expect(&dialog.get_by_test_id("workflow-task-plan-approval-section")).to_have_count(0);
    expect(&dialog.get_by_test_id("workflow-route-columns")).to_contain_text("Route");

    wait.click();
    expect(&wait).not().to_be_checked();
    poll(|| stored_tasks(&page)["t501"].clone()).to_be("automatic");
}
