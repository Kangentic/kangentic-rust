//! What a card says about its workflow: the strip with the steps, what it waits for, the flag of a stalled task, and what took its place.
use serde_json::{Value, json};

use super::{
    WORKFLOW, agent, board_card, color, footer, idle_agent, launch, launch_with, open_menu,
    pause_workflow, say_changed, stall_at, strip_of, task, usual, view,
};
use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::steps::set_timeout;
use crate::workflow_seed::{PROJECT, WorkflowSeed, canvas_card};
use crate::workflows_page::open_workflow_on_page;

/// The mark before the title of a card, on the board and on the canvas.
const MARK: &str = "[data-card-title-row] svg[data-mark]";

pub fn strip_and_footers() {
    set_timeout(45_000);
    let page = launch();
    let strip = strip_of(&page, "t414");
    expect(&strip).to_contain_text("Usage budgets");
    expect(&strip.locator("svg").first()).to_have_attribute("stroke-width", "2");

    // The whole way: To Do and Planning are behind it, it is in Executing, and four are ahead with Done.
    let steps = strip.locator("[data-step-state]");
    expect(&steps).to_have_count(7);
    expect(&steps.first()).to_have_attribute("data-step-end", "todo");
    expect(&steps.last()).to_have_attribute("data-step-end", "done");
    // The column has its name above it, so this step is a bar too, and not the marker that the canvas draws.
    let current = strip.locator(r#"[data-step-state="current"]"#);
    expect(&current).to_have_accessible_name("Executing: now");
    expect(&current).to_have_css("width", "15px");
    expect(&current).to_have_css("height", "6px");
    expect(&strip.get_by_test_id("workflow-step-marker")).to_have_count(0);
    // A step behind it is grey, and one ahead has the color of its column.
    let faint = color(&page, "fg-faint");
    let done = strip.locator(r#"[data-step-state="done"]"#);
    expect(&done).to_have_count(2);
    for place in 0..done.count() {
        expect(&done.nth(place)).to_have_css("background-color", &faint);
    }
    let ahead = strip.locator(r#"[data-step-state="ahead"]"#);
    expect(&ahead).to_have_count(4);
    for place in 0..ahead.count() {
        let own = ahead
            .nth(place)
            .evaluate("(element) => getComputedStyle(element).backgroundColor");
        assert_ne!(own, faint);
    }

    let waiting = board_card(&page, "t415").get_by_test_id("workflow-step-track");
    expect(&waiting.locator(r#"[data-step-state="current"]"#))
        .to_have_attribute("data-step-end", "todo");
    expect(&waiting.locator(r#"[data-step-state="ahead"]"#)).to_have_count(6);
    expect(&waiting.get_by_test_id("workflow-step-marker")).to_have_count(0);
    // Nothing more is on the strip. Resting on the card shows its links, and a locked card just stays in its column.
    expect(&page.get_by_test_id("workflow-card-lock")).to_have_count(0);
    expect(&strip.locator("button")).to_have_count(0);
    expect(&strip.get_by_test_id("workflow-card-paused")).to_have_count(0);
    expect(&strip_of(&page, "t500")).to_have_count(0);

    expect(&footer(&page, "t415")).to_have_text("Blocked by #413...");
    expect(&footer(&page, "t418")).to_have_text("Blocked by 4 tasks...");
    expect(&footer(&page, "t419")).to_have_text("Queued...");
    expect(&footer(&page, "t500")).to_have_count(0);
}

pub fn strip_on_the_canvas() {
    let page = launch();
    open_workflow_on_page(&page, Some("Usage budgets"));
    let strip = canvas_card(&page, "t414").get_by_test_id("workflow-card-strip");
    expect(&strip).to_be_visible();
    expect(&strip.get_by_test_id("workflow-step-track")).to_have_count(1);
    let lock = page
        .get_by_test_id("workflow-canvas-card")
        .get_by_test_id("workflow-card-lock");
    expect(&lock).to_have_count(0);
}

/// Task 409, from which somebody made the workflow. The start moved it to Done.
fn add_source(seed: &mut WorkflowSeed) {
    seed.workflows[0]["source_task_id"] = json!("t409");
    let source = task(409, "Usage budgets and a hard cap", 6, None);
    seed.completed.push(source);
}

/// Puts all tasks of the workflow into Done.
fn finish(seed: &mut WorkflowSeed) {
    seed.workflows[0]["state"] = json!("done");
    let (members, others): (Vec<Value>, Vec<Value>) = std::mem::take(&mut seed.tasks)
        .into_iter()
        .partition(|task| task["workflow_id"] == WORKFLOW);
    seed.tasks = others;
    for mut member in members {
        member["swimlane_id"] = json!("lane-6");
        seed.completed.push(member);
    }
}

/// The line under a task in Done that says which workflow took its place.
fn superseded_line(page: &Page, id: &str) -> Locator {
    board_card(page, id)
        .locator("..")
        .get_by_test_id("superseded-line")
}

fn superseded_lines(page: &Page) -> Locator {
    page.locator(r#"[data-board-lanes] [data-testid="superseded-line"]"#)
}

pub fn superseded() {
    let page = launch_with(add_source);
    let line = superseded_line(&page, "t409");
    expect(&line).to_have_text("Superseded by Usage budgets");
    expect(&line.locator("svg")).to_have_attribute("style", pattern("--color-chart-5", ""));
    // A task of the workflow itself has none.
    expect(&superseded_line(&page, "t411")).to_have_count(0);
    expect(&superseded_lines(&page)).to_have_count(1);

    page.evaluate_with(
        "([project, workflow]) => window.electronAPI.workflows.rename(project, workflow, 'Spend limits')",
        [PROJECT, WORKFLOW],
    );
    expect(&line).to_have_text("Superseded by Spend limits");
}

pub fn superseded_by_a_finished_one() {
    let mut seed = usual();
    finish(&mut seed);
    add_source(&mut seed);
    let page = seed.launch();
    // No card has a strip now, so the list of Done shows that the board is there.
    board_card(&page, "t411").wait_visible(10_000);

    let line = superseded_line(&page, "t409");
    expect(&line).to_have_text("Superseded by Usage budgets");
    expect(&line.locator("svg")).to_have_attribute("style", pattern("--color-chart-5", ""));
    expect(&superseded_lines(&page)).to_have_count(1);
    let listed = || {
        page.evaluate_with(
            "async (project) => (await window.electronAPI.workflows.list(project)).length",
            PROJECT,
        )
    };
    poll(listed).to_be(0);
    expect(&page.get_by_test_id("app-rail-workflows-mark")).to_have_attribute("data-tone", "quiet");
}

#[track_caller]
fn expect_flag(mark: &Locator) {
    expect(mark).to_have_attribute("data-mark", "agent-stopped");
    expect(mark).to_have_class(pattern("text-attention", ""));
    expect(mark).to_have_accessible_name("Stopped");
    // It has no tip.
    expect(mark).to_have_accessible_description("");
}

/// Whatever became of the agent: that of 413 is paused, 414 has none, and 419 never left To Do.
pub fn stalled_flags() {
    const STALLED: [&str; 3] = ["t413", "t414", "t419"];
    let page = launch_with(|seed| {
        stall_at(seed, &STALLED);
        seed.sessions.push(idle_agent("t413"));
    });
    let on_board = |id: &str| board_card(&page, id).locator(MARK);
    let on_canvas = |id: &str| page.locator(&format!(r#"[data-workflow-task-key="{id}"] {MARK}"#));

    for id in STALLED {
        expect_flag(&on_board(id));
    }
    expect(&board_card(&page, "t413")).to_contain_text("Paused while idle");
    expect(&board_card(&page, "t419")).to_contain_text("Queued...");
    expect(&on_board("t415")).to_have_count(0);
    expect(&page.get_by_test_id("app-rail-workflows-mark"))
        .to_have_attribute("data-tone", "attention");

    open_menu(&page, "t414");
    page.get_by_test_id("context-open-workflow").click();
    expect(&view(&page)).to_be_visible();
    for id in STALLED {
        expect_flag(&on_canvas(id));
    }
    expect(&on_canvas("t415")).to_have_count(0);
}

/// Somebody answered the agent, so it works again. The workflow still counts as stalled there until that turn is over.
pub fn stalled_and_working() {
    let page = launch_with(|seed| {
        stall_at(seed, &["t414"]);
        seed.sessions.push(agent("t414", "thinking"));
    });
    expect(&board_card(&page, "t414").locator(MARK))
        .to_have_attribute("data-mark", "agent-working");
}

pub fn stalled_and_paused() {
    let page = launch_with(|seed| {
        stall_at(seed, &["t414"]);
        pause_workflow(seed);
    });
    expect(&strip_of(&page, "t414")).to_be_visible();
    let flag = board_card(&page, "t414").locator(r#"[data-mark="agent-stopped"]"#);
    expect(&flag).to_have_count(0);
}

pub fn flag_goes() {
    let page = launch_with(|seed| stall_at(seed, &["t414"]));
    let flag = board_card(&page, "t414")
        .locator(r#"[data-card-title-row] svg[data-mark="agent-stopped"]"#);
    expect(&flag).to_have_count(1);

    // The setting is about the toast alone.
    page.evaluate(
        "async () => {
          const { config } = window.electronAPI;
          const { notifications } = await config.get();
          const toasts = { ...notifications.toasts, onWorkflowStalled: false };
          await config.set({ notifications: { ...notifications, toasts } });
          await window.__zustandStores.config.getState().loadConfig();
        }",
    );
    say_changed(&page);
    let is_on = page.evaluate(
        "() => window.__zustandStores.config.getState().config.notifications.toasts.onWorkflowStalled",
    );
    assert_eq!(is_on, false);
    settle_frames(&page, 2);
    expect(&flag).to_have_count(1);

    page.evaluate("() => { window.__mockWorkflowStalls = {}; }");
    say_changed(&page);
    expect(&flag).to_have_count(0);
    expect(&strip_of(&page, "t414")).to_be_visible();
}

pub fn long_name() {
    const NAME: &str =
        "Usage budgets for every project of the whole team, with a warning before each hard cap";
    let page = launch();
    page.evaluate_with(
        "([project, workflow, title]) => window.electronAPI.workflows.rename(project, workflow, title)",
        [PROJECT, WORKFLOW, NAME],
    );
    let strip = strip_of(&page, "t414");
    let name = strip.get_by_text_exactly(NAME);
    expect(&name).to_be_visible();
    let cut = name.evaluate("(element) => element.scrollWidth - element.clientWidth");
    assert!(cut.as_f64().is_some_and(|cut| cut > 20.0), "{cut}");
    let card = board_card(&page, "t414").bounding_box();
    let track = strip.get_by_test_id("workflow-step-track").bounding_box();
    assert!(track.width > 0.0, "{track:?}");
    assert!(track.right() <= card.right() + 1.0, "{track:?} {card:?}");
    name.hover();
    expect(&page.locator("[data-tooltip]").having_text(NAME)).to_be_visible();
}
