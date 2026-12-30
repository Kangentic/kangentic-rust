//! The menu of a card: which moves it offers, why others are disabled, and its two ways to a workflow.
use serde_json::{Value, json};

use super::{
    LOCKED, PAUSE_TO_MOVE, REMOVE_FIRST, TITLE, WORKFLOW, add_orphan, agent, board_card, footer,
    in_column, inspector_title, launch, launch_with, menu_of_card, open_menu, pause_workflow,
    stop_in_review, strip_of, view,
};
use crate::expect::{expect, poll};
use crate::locator::{Button, Click, Find, Locator};
use crate::page::Page;
use crate::steps::must;
use crate::workflow_seed::PROJECT;
use crate::workflows_page::close_workflows_page;

/// The rows that move the card to another column.
fn move_rows(menu: &Locator) -> Locator {
    menu.get_by_test_id("context-move-to")
}

#[track_caller]
fn expect_offered(row: &Locator) {
    expect(row).not().to_have_attribute("aria-disabled", "true");
}

pub fn locked_rows() {
    let page = launch_with(|seed| seed.sessions.push(agent("t414", "thinking")));
    let menu = open_menu(&page, "t414");
    let entry = |id: &str| menu.get_by_test_id(id);
    expect(&entry("context-open-workflow")).to_be_visible();
    // Resting on the card shows its links, so the menu has no row for them.
    expect(&entry("context-show-workflow-links")).to_have_count(0);
    let rows = move_rows(&menu);
    expect(&rows).to_have_count(5);
    for place in 0..rows.count() {
        expect(&rows.nth(place)).to_have_attribute("aria-disabled", "true");
    }
    for column in ["To Do", "Planning", "Code Review", "Testing", "Merge"] {
        expect(&rows.having_text(column)).to_have_accessible_description(PAUSE_TO_MOVE);
    }
    for id in ["context-send-to-backlog", "context-archive-task"] {
        expect(&entry(id)).to_have_accessible_description(LOCKED);
    }
    // All of a disabled row is dim, and one that can be chosen is not.
    let review = rows.having_text("Code Review");
    for disabled in [&review, &entry("context-archive-task")] {
        expect(disabled).to_have_css("opacity", "0.4");
        expect(disabled).to_have_css("cursor", "not-allowed");
    }
    expect(&entry("context-edit-task")).to_have_css("opacity", "1");
    expect_offered(&entry("context-edit-task"));
    expect(&entry("context-new-workflow")).to_have_count(0);

    // A click on a disabled row does nothing. A usual one would wait until the row is enabled.
    review.click_with(Click {
        force: true,
        ..Click::default()
    });
    expect(&menu).to_be_visible();
    expect(&in_column(&page, "Executing")).to_be_visible();
}

pub fn paused_workflow() {
    let page = launch_with(pause_workflow);
    // The footer in To Do is what says it. A sign on the strip looked like stray bars.
    expect(&footer(&page, "t419")).to_have_text("Paused");
    expect(&strip_of(&page, "t414")).to_be_visible();
    expect(&board_card(&page, "t414").get_by_test_id("workflow-card-paused")).to_have_count(0);
    let menu = open_menu(&page, "t414");
    expect_offered(&move_rows(&menu).having_text("To Do"));
    expect_offered(&move_rows(&menu).having_text("Code Review"));
    expect(&menu.get_by_test_id("context-send-to-backlog"))
        .to_have_accessible_description(REMOVE_FIRST);
}

pub fn stopped_card() {
    let page = launch_with(stop_in_review);
    let menu = open_menu(&page, "t414");
    let rows = move_rows(&menu);
    expect_offered(&rows.having_text("Testing"));
    expect_offered(&rows.having_text("Executing"));
    expect(&rows.having_text("To Do")).to_have_accessible_description(PAUSE_TO_MOVE);
    expect(&menu.get_by_test_id("context-archive-task"))
        .to_have_accessible_description(REMOVE_FIRST);
}

pub fn workflow_entries() {
    let page = launch_with(add_orphan);
    let open_entry = page.get_by_test_id("context-open-workflow");
    let new_entry = page.get_by_test_id("context-new-workflow");
    let close = || {
        page.press("Escape");
        expect(&menu_of_card(&page)).to_have_count(0);
    };
    // A task of nobody has the entry, so it is not missing below for another reason.
    open_menu(&page, "t500");
    expect(&new_entry).to_be_visible();
    close();

    open_menu(&page, "t415");
    expect(&open_entry).to_be_visible();
    expect(&new_entry).to_have_count(0);
    close();

    open_menu(&page, "t421");
    expect(&page.get_by_test_id("context-delete-task")).to_be_visible();
    expect(&open_entry).to_have_count(0);
    expect(&new_entry).to_have_count(0);
}

pub fn open_workflow() {
    let page = launch();
    open_menu(&page, "t414");
    page.get_by_test_id("context-open-workflow").click();
    expect(&view(&page)).to_be_visible();
    expect(&page.get_by_test_id("workflow-name")).to_contain_text("Usage budgets");
    expect(&inspector_title(&page)).to_contain_text(TITLE);
}

#[track_caller]
fn open_project(page: &Page) -> Value {
    page.evaluate("() => window.__zustandStores.project.getState().currentProject?.id ?? null")
}

/// The other board lists another workflow first. So a page that went there and took the first one would show the wrong one.
pub fn open_workflow_of_another_board() {
    const HOME: &str = "project-planning";
    let page = launch_with(|seed| {
        seed.other_projects = vec![json!({ "id": HOME, "name": "kangentic-planning" })];
        seed.workflows[0]["projectId"] = json!(HOME);
        let decoy = json!({
            "id": "wf-decoy", "title": "Decoy plan", "state": "draft", "color_slot": 2, "agent_name": null,
            "draft": { "tasks": [], "links": [] }, "projectId": HOME,
        });
        seed.workflows.insert(0, decoy);
        // The tasks stay on this board, and the other one lists none of them.
        for task in seed.tasks.iter_mut().chain(&mut seed.completed) {
            if task["workflow_id"] == WORKFLOW {
                task["projectId"] = json!(PROJECT);
            }
        }
    });
    assert_eq!(open_project(&page), PROJECT);

    open_menu(&page, "t414");
    page.get_by_test_id("context-open-workflow").click();
    expect(&view(&page)).to_be_visible();
    assert_eq!(open_project(&page), PROJECT);
    let name = page.get_by_test_id("workflow-name");
    expect(&name).to_contain_text("Usage budgets");
    expect(&name).not().to_contain_text("Decoy plan");
    expect(&inspector_title(&page)).to_contain_text(TITLE);

    // The way back leads to the board it was opened from, and not to the one where the workflow is at home.
    let crumb = page.get_by_test_id("workflow-crumb-origin");
    expect(&crumb).to_have_attribute("data-crumb-kind", "project");
    expect(&crumb).to_have_accessible_name("kangentic");
    crumb.click();
    expect(&view(&page)).to_have_count(0);
    expect(&board_card(&page, "t414")).to_be_visible();
    assert_eq!(open_project(&page), PROJECT);
}

pub fn new_workflow() {
    let page = launch();
    let menu = open_menu(&page, "t500");
    expect(&menu.get_by_test_id("context-open-workflow")).to_have_count(0);
    menu.get_by_test_id("context-new-workflow").click();
    expect(&view(&page)).to_be_visible();
    expect(&page.get_by_test_id("workflow-name")).to_contain_text("Untitled workflow");
    // A task that has left To Do is not offered one.
    close_workflows_page(&page);
    open_menu(&page, "t414");
    expect(&page.get_by_test_id("context-new-workflow")).to_have_count(0);
}

pub fn stays_in_the_window() {
    const WIDTH: f64 = 900.0;
    const HEIGHT: f64 = 600.0;
    let page = launch_with(|seed| seed.size = Some((900, 600)));
    // The lowest point of the window that lies on a card of the workflow in To Do.
    let press: Option<(f64, f64)> = page.read(
        r#"() => {
          const lane = document.querySelector('[data-board-lanes] [data-testid="swimlane"][data-swimlane-name="To Do"]');
          let lowest = null;
          for (const card of lane?.querySelectorAll('[data-task-id]') ?? []) {
            if (!card.querySelector('[data-testid="workflow-card-strip"]')) continue;
            const box = card.getBoundingClientRect();
            const x = box.left + 24;
            for (let y = Math.min(box.bottom - 4, window.innerHeight - 4); y > box.top; y -= 4) {
              if (!card.contains(document.elementFromPoint(x, y))) continue;
              if (!lowest || y > lowest[1]) lowest = [x, y];
              break;
            }
          }
          return lowest;
        }"#,
        (),
    );
    let (x, y) = press.expect("a card of the workflow is on the screen");
    // A click on the card would scroll it into view first, and the point is that it lies low.
    page.mouse_move(x, y);
    must("the right button", page.engine().mouse_down(Button::Right));
    must("the right button", page.engine().mouse_up(Button::Right));

    let menu = menu_of_card(&page);
    menu.wait_visible(15_000);
    expect(&menu.get_by_test_id("context-open-workflow")).to_be_visible();
    // It grows from its corner as it opens, so its size counts only after that.
    let has_opened = || {
        menu.evaluate(
            "(element) => element.getAnimations().every((animation) => animation.playState === 'finished')",
        )
    };
    poll(has_opened).to_be(true);

    let area = menu.bounding_box();
    assert!(
        y + area.height > HEIGHT,
        "it has room below the press: {area:?}"
    );
    assert!(area.x >= 0.0, "{area:?}");
    assert!(area.y >= 0.0, "{area:?}");
    assert!(area.right() <= WIDTH, "{area:?}");
    assert!(area.bottom() <= HEIGHT, "{area:?}");
    expect(&page.get_by_test_id("context-delete-task")).to_be_in_viewport_by(1.0);
}
