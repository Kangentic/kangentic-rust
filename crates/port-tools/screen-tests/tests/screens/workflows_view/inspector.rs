//! The inspector beside the canvas: the order of the run, or the route of one task with Run and Wait for each column. What cannot change
//! any more is locked and says why.
use serde_json::{Value, json};

use super::{RUNNING, TASKS, View, more, running_seed, seed_with_agent, style_of};
use crate::counted::present;
use crate::expect::expect;
use crate::locator::{Find, Locator, Role, pattern};
use crate::workflow_seed::PROJECT;

const IS_LATE: &str = "It has passed Planning, so it can no longer change.";
const HAS_REACHED: &str = "#414 has reached Executing. Only the columns after it can change.";

/// What an agent can wait for: the kind that it reports, the mark, and its name. A wait of no known kind has the mark of a question.
/// So only the approval shows that the kind reaches the mark.
const WAITS: [(Option<&str>, &str, &str); 3] = [
    (
        Some("question"),
        "agent-question",
        r"^Asking you a question for \d+s$",
    ),
    (
        Some("approval"),
        "agent-approval",
        r"^Waiting for your approval for \d+s$",
    ),
    (None, "agent-question", r"^Waiting on you for \d+s$"),
];

/// The element that a checkbox is in. That one has the description.
fn around(element: &Locator) -> Locator {
    element.locator("..")
}

impl View {
    /// The Wait of a column in the route, by the place of the column.
    fn wait_box(&self, column: u32) -> Locator {
        self.by_id(&format!("workflow-route-wait-lane-{column}"))
    }

    fn run_switch(&self, column: u32) -> Locator {
        self.by_id(&format!("workflow-route-switch-lane-{column}"))
    }

    /// Chooses a task in the order of the run, which is there while no task is selected.
    #[track_caller]
    fn select_in_run_order(&self, key: &str) {
        self.click_empty_canvas();
        self.run_order_row(key).click();
    }

    /// What the core has for the plan of a task.
    #[track_caller]
    fn stored_plan_approval(&self, key: &str) -> Value {
        self.page.evaluate_with(
            "async ([project, wanted]) => {
              const { tasks } = await window.electronAPI.workflows.get(project, 'wf-usage');
              return tasks.find((task) => task.key === wanted)?.task?.plan_approval ?? null;
            }",
            [PROJECT, key],
        )
    }

    /// Tells the page what the agent of #414 does, as the core does it. It began two seconds ago.
    #[track_caller]
    fn report_activity(&self, state: &str, wait_kind: Option<&str>) {
        self.page.evaluate_with(
            "([project, state, waitKind]) => {
              const reason = { kind: state, since: Date.now() - 2000, ...(waitKind ? { waitKind } : {}) };
              window.__mockFireActivity('sess-t414', state, reason, project, 't414');
            }",
            json!([PROJECT, state, wait_kind]),
        );
    }
}

/// The Planning column asks the user to approve each plan. A task in To Do still has it ahead.
pub fn plan_approval() {
    let view = View::running();
    let section = view.by_id("workflow-task-plan-approval-section");
    view.click_empty_canvas();
    expect(&view.by_id("workflow-run-order")).to_be_visible();
    expect(&section).to_have_count(0);

    view.run_order_row("t419").click();
    expect(&section).to_have_count(0);
    expect(&view.by_id("workflow-route-heading")).to_have_text(pattern("route", "i"));
    expect(&view.by_id("workflow-route-columns")).to_contain_text("Run");

    let planning = view.wait_box(1);
    expect(&planning).to_have_attribute("data-plan-step", "true");
    expect(&planning).to_be_checked();
    expect(&around(&planning))
        .to_have_accessible_description("You approve the plan. Approving moves the card on.");

    planning.click();
    expect(&planning).not().to_be_checked();
    expect(&around(&planning))
        .to_have_accessible_description("Kangentic approves the plan, and the card moves on.");
    assert_eq!(view.stored_plan_approval("t419"), "automatic");
    // Wait never changes Run.
    expect(&view.route_row("Planning"))
        .not()
        .to_have_attribute("data-step-state", "skipped");

    // What the column says itself is stored as nothing.
    planning.click();
    expect(&planning).to_be_checked();
    assert_eq!(view.stored_plan_approval("t419"), Value::Null);
}

pub fn plan_step_locks() {
    let view = View::running();
    view.select_in_run_order("t419");
    let planning = view.wait_box(1);
    expect(&planning).to_be_checked();
    let executing = view.route_row("Executing");
    let before = executing.try_bounding_box();

    view.run_switch(1).click();
    expect(&view.route_row("Planning")).to_have_attribute("data-step-state", "skipped");
    expect(&planning).not().to_be_checked();
    expect(&planning).to_be_disabled();
    expect(&around(&planning))
        .to_have_accessible_description("Turn on Run for Planning to wait there.");
    let after = executing.try_bounding_box();
    let before = present(before, "place of Executing before");
    let after = present(after, "place of Executing after");
    // Something that came between them would be a whole row high.
    assert!((after.y - before.y).abs() < 2.0, "{before:?} {after:?}");

    // One is in Executing, and one is done.
    for key in ["t414", "t411"] {
        view.select_in_run_order(key);
        view.expect_selected(key, true);
        expect(&planning).to_be_disabled();
        expect(&around(&planning)).to_have_accessible_description(IS_LATE);
    }
}

pub fn title_chip() {
    let view = View::open(&seed_with_agent("t414"), RUNNING);
    view.card("t414").click();
    let title = view.by_id("workflow-inspector-title");
    expect(&title).to_contain_text("Refuse to spawn past the hard cap");
    let chip = title.locator(r#"span[role="img"]"#);
    let mark = chip.locator("svg[data-mark]");
    let expect_idle = || {
        expect(&mark).to_have_attribute("data-mark", "agent-idle");
        expect(&chip).to_have_accessible_name("Idle");
    };
    // Nobody has said yet what this agent does.
    expect_idle();
    for (kind, picture, name) in WAITS {
        view.report_activity("permission", kind);
        expect(&mark).to_have_attribute("data-mark", picture);
        expect(&chip).to_have_accessible_name(pattern(name, ""));
    }
    view.report_activity("idle", None);
    expect_idle();
}

pub fn row_mark() {
    let view = View::open(&seed_with_agent("t414"), RUNNING);
    view.click_empty_canvas();
    expect(&view.by_id("workflow-run-order-row")).to_have_count(9);
    let row = view.run_order_row("t414");
    let mark = row.locator("svg[data-mark]");
    let chip = row.locator(r#"span[role="img"]"#);

    // A long title is cut, so its tip has all of it.
    let task = TASKS.iter().find(|(number, ..)| *number == 414);
    let (_, title, _) = present(task, "task 414");
    let tip = view.page.locator("[data-tooltip]");
    row.get_by_text_exactly(*title).hover();
    expect(&tip).to_have_text(*title);
    view.page.mouse_move(0.0, 0.0);
    expect(&tip).to_have_count(0);

    expect(&mark).to_have_attribute("data-mark", "agent-idle");
    for (kind, picture, _) in WAITS {
        view.report_activity("permission", kind);
        expect(&mark).to_have_attribute("data-mark", picture);
        expect(&chip).to_have_accessible_name("Waiting for you");
    }
    view.report_activity("idle", None);
    expect(&mark).to_have_attribute("data-mark", "agent-idle");
    expect(&chip).to_have_accessible_name("Waiting for you");
}

pub fn first_task() {
    let view = View::running();
    let title = view.by_id("workflow-inspector-title");
    let prompt = view.by_id("workflow-inspector-prompt");
    view.expect_selected("t411", true);
    expect(&title).to_contain_text("Budgets table and repository");
    expect(&prompt).to_have_count(0);

    // A click beside the cards takes the selection away, and nothing brings it back.
    view.click_empty_canvas();
    expect(&view.selected_card()).to_have_count(0);
    expect(&prompt).to_have_count(0);
    expect(&view.by_id("workflow-run-order-row")).to_have_count(9);
    view.run_order_row("t417").click();
    view.expect_selected("t417", true);
    expect(&title).to_contain_text("Suspend a task past its cap");
}

/// #414 is in Executing, so it has reached Planning and Executing.
pub fn reached_steps() {
    let view = View::running();
    view.card("t414").click();
    expect(&view.run_switch(1)).to_be_disabled();
    expect(&view.run_switch(1)).to_have_accessible_description(HAS_REACHED);
    expect(&view.run_switch(3)).to_be_enabled();
    let add_blocker = view.by_id("workflow-add-blocker");
    expect(&add_blocker).to_be_disabled();
    expect(&add_blocker).to_have_accessible_description(
        "#414 has started. Only a task in To Do can wait for another.",
    );
    // It waited for #412, which is done, and #417 still waits for it.
    let unlink = |key: &str| view.link_row(key).get_by_test_id("workflow-unlink");
    expect(&unlink("t412")).to_be_disabled();
    expect(&unlink("t412"))
        .to_have_accessible_description("#412 is done. Removing the link changes nothing.");
    expect(&unlink("t417")).to_be_enabled();

    // A column that is still ahead can be left out.
    view.run_switch(3).click();
    expect(&view.by_id("workflow-route-row").nth(2))
        .to_have_attribute("data-step-state", "skipped");
}

/// Merge can only send a task back, so somebody has to move each card out of it.
pub fn wait_boxes() {
    let mut seed = running_seed();
    seed.after = more(&json!({
        "automations": [{
            "swimlane_id": "lane-5", "name": "Back to Executing", "type": "move_to_column",
            "trigger": "turn_end", "config": { "targetColumn": "Executing" },
            "final_line": "Changes requested",
        }],
    }));
    let view = View::open(&seed, RUNNING);
    view.card("t414").click();
    expect(&view.by_id("workflow-route-columns")).to_contain_text("Run");
    expect(&view.by_id("workflow-route-columns")).to_contain_text("Wait");
    // To Do and Done have none.
    let steps = view.by_id("workflow-route-row");
    let boxes = view
        .page
        .locator(r#"input[data-testid^="workflow-route-wait-"]"#);
    expect(&boxes).to_have_count(steps.count());

    let executing = view.wait_box(2);
    expect(&executing).to_be_disabled();
    expect(&around(&executing)).to_have_accessible_description(HAS_REACHED);
    // Here Wait is the approval of the plan, which is over.
    let planning = view.wait_box(1);
    expect(&planning).to_be_disabled();
    expect(&around(&planning)).to_have_accessible_description(IS_LATE);

    let merge = view.wait_box(5);
    expect(&merge).to_be_checked();
    expect(&merge).to_be_disabled();
    expect(&around(&merge))
        .to_have_accessible_description("Only a person moves a card out of Merge.");

    // Ahead of the task a click decides, and Run stays on.
    let review = view.wait_box(3);
    expect(&review).not().to_be_checked();
    review.click();
    expect(&review).to_be_checked();
    expect(&steps.nth(2))
        .not()
        .to_have_attribute("data-step-state", "skipped");

    // Without Run there is nothing to wait in.
    let testing = view.wait_box(4);
    testing.click();
    expect(&testing).to_be_checked();
    view.run_switch(4).click();
    expect(&testing).not().to_be_checked();
    expect(&testing).to_be_disabled();
    expect(&around(&testing))
        .to_have_accessible_description("Turn on Run for Testing to wait there.");
    expect(&review).to_be_checked();
}

pub fn link_rows() {
    let view = View::running();
    view.card("t414").click();
    // The one that is done and the one that waits have different rows.
    for (key, title, number) in [
        ("t412", "Budget settings tab", "#412"),
        ("t417", "Suspend a task past its cap", "#417"),
    ] {
        let row = view.link_row(key);
        let title_part = row.get_by_test_id("workflow-link-title");
        let number_part = row.get_by_test_id("workflow-link-number");
        expect(&title_part).to_have_text(title);
        expect(&number_part).to_have_text(number);
        assert_eq!(style_of(&title_part, "fontWeight"), "500");
        let font = style_of(&number_part, "fontFamily");
        assert!(font.to_lowercase().contains("mono"), "{font}");
    }
    let footer = view.by_id("workflow-inspector-footer");
    assert_eq!(style_of(&footer, "borderTopWidth"), "0px");
}

pub fn long_column_name() {
    let long_name = "Executing every remaining step of the plan before anybody looks at the result";
    let mut seed = running_seed();
    seed.columns = json!({ "Executing": { "name": long_name } });
    let view = View::open(&seed, RUNNING);
    view.card("t414").click();
    let name = view.route_row(long_name).get_by_text_exactly(long_name);
    let hidden = name.evaluate("(element) => element.scrollWidth - element.clientWidth");
    assert!(hidden.as_f64() > Some(20.0), "{hidden}");
    name.hover();
    expect(&view.page.locator("[data-tooltip]")).to_have_text(long_name);
}

pub fn done_task_stays() {
    let view = View::running();
    view.card("t411").click();
    let remove = view.by_id("workflow-remove-task");
    expect(&remove).to_be_disabled();
    expect(&remove).to_have_accessible_description("#411 is done and stays with its workflow.");
}

pub fn whole_route() {
    let view = View::running();
    let switch = Role::of("switch");
    let todo = view.by_id("workflow-route-todo");
    let done = view.by_id("workflow-route-done");
    view.card("t414").click();
    expect(&todo).to_contain_text("To Do");
    expect(&todo).to_have_attribute("data-step-state", "done");
    expect(&todo.get_by_role(&switch)).to_be_disabled();
    expect(&done).to_have_attribute("data-step-state", "ahead");
    expect(&done.get_by_role(&switch)).to_be_disabled();
    let rows = view.page.locator(
        r#"[data-testid="workflow-route-todo"], [data-testid="workflow-route-row"], [data-testid="workflow-route-done"]"#,
    );
    expect(&rows.first()).to_have_attribute("data-testid", "workflow-route-todo");
    expect(&rows.last()).to_have_attribute("data-testid", "workflow-route-done");

    // This one waits in To Do.
    view.card("t415").click();
    expect(&todo).to_have_attribute("data-step-state", "current");
}
