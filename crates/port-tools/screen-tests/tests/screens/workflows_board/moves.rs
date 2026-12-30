//! Who may move a task of a workflow: the workflow while the agent of the task is at work, and a person once it has stopped.
use serde_json::json;

use super::{
    LOCKED, PAUSE_TO_MOVE, TITLE, agent, board_card, color, column, expect_dragging,
    expect_links_of, expect_no_links, in_column, inspector_title, keep_links, launch, launch_with,
    line, open_menu, order_in_to_do, pause_workflow, pick_up, stop_in_review, view,
};
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::steps::pause;
use crate::values::matches;

/// Drags task 414 to a column and lets go there.
#[track_caller]
fn drag_to_column(page: &Page, name: &str) {
    let target = column(page, name).bounding_box();
    pick_up(page, "t414");
    page.mouse_move_in(target.middle().0, target.y + 120.0, 15);
    page.mouse_up();
}

#[track_caller]
fn expect_kept_in_executing(page: &Page) {
    expect(&in_column(page, "Executing")).to_be_visible();
    expect(&in_column(page, "Testing")).to_have_count(0);
}

pub fn stopped_agent() {
    let page = launch_with(|seed| seed.sessions.push(agent("t414", "idle")));
    drag_to_column(&page, "Testing");
    expect(&in_column(&page, "Testing")).to_be_visible();
    expect(&in_column(&page, "Executing")).to_have_count(0);
}

/// The task has no agent yet, which alone looks as if it had stopped. The core says that one is being started.
pub fn starting_agent() {
    let page = launch();
    page.evaluate("() => { window.__mockFireSpawnProgress('t414', 'Creating worktree'); }");
    let progress =
        || page.evaluate("() => window.__zustandStores.session.getState().spawnProgress['t414']");
    poll(progress).to_be("Creating worktree");
    drag_to_column(&page, "Testing");
    expect_kept_in_executing(&page);
}

#[track_caller]
fn keeps_the_card_while(activity: &str) {
    let page = launch_with(|seed| seed.sessions.push(agent("t414", activity)));
    drag_to_column(&page, "Testing");
    expect_kept_in_executing(&page);
}

pub fn working_agent() {
    keeps_the_card_while("thinking");
}

pub fn asking_agent() {
    keeps_the_card_while("permission");
}

pub fn locked_in_its_column() {
    let page = launch_with(|seed| seed.sessions.push(agent("t414", "thinking")));
    keep_links(&page, "t414");
    expect_links_of(&page, "t414");

    let executing = column(&page, "Executing").bounding_box();
    let review = column(&page, "Code Review").bounding_box();
    pick_up(&page, "t414");
    page.mouse_move_in(review.middle().0, review.y + 120.0, 15);

    // The pointer is over Code Review, and the card is still over its own column.
    let (dragged, _) = page.locator(".drag-overlay").bounding_box().middle();
    assert!(dragged > executing.x, "{dragged} {executing:?}");
    assert!(dragged < executing.right(), "{dragged} {executing:?}");
    let highlighted = r#"[data-board-lanes] [data-swimlane-name="Code Review"].drop-highlight"#;
    expect(&page.locator(highlighted)).to_have_count(0);
    // No column makes room for it.
    expect(&page.locator("[data-drop-shift], [data-drop-slot][data-visible]")).to_have_count(0);
    expect_links_of(&page, "t414");
    page.mouse_up();

    expect(&in_column(&page, "Executing")).to_be_visible();
    expect(&in_column(&page, "Code Review")).to_have_count(0);
    assert_eq!(toast_count_right_now(&page, PAUSE_TO_MOVE), 0);
    expect_links_of(&page, "t414");
}

/// It looks at what the board asks the core for.
pub fn locked_card_reorders() {
    let page = launch();
    assert_eq!(order_in_to_do(&page)[..3], ["t415", "t416", "t417"]);
    page.evaluate(
        "() => {
          const { tasks } = window.electronAPI;
          const move = tasks.move;
          window.__recordedMoves = [];
          tasks.move = (input, project) => {
            window.__recordedMoves.push(input);
            return move(input, project);
          };
        }",
    );

    let (x, y) = board_card(&page, "t415").bounding_box().middle();
    let target = board_card(&page, "t417").bounding_box().middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x, y + 12.0, 3);
    expect_dragging(&page);
    page.mouse_move_in(target.0, target.1, 20);
    // A hand rests before it lets go. Nothing in the page shows that the drag has seen the card under it.
    pause(400);
    page.mouse_up();

    let wanted = json!([{ "taskId": "t415", "targetSwimlaneId": "lane-0" }]);
    let moves =
        poll(|| page.evaluate("() => window.__recordedMoves")).until(|seen| matches(seen, &wanted));
    let place = moves[0]["targetPosition"].as_f64();
    assert!(place.is_some_and(|place| place > 0.0), "{moves}");
    assert_eq!(toast_count_right_now(&page, "locked"), 0);
    let card =
        page.locator(r#"[data-board-lanes] [data-swimlane-name="To Do"] [data-task-id="t415"]"#);
    expect(&card).to_have_count(1);
}

pub fn refused_drag() {
    let page = launch_with(stop_in_review);
    drag_to_column(&page, "To Do");
    let toast = page.get_by_test_id("toast").having_text(PAUSE_TO_MOVE);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Workflow running");
    expect(&toast.get_by_test_id("toast-body")).to_have_text(PAUSE_TO_MOVE);
    // It has no button. A click on it opens the workflow, as the next case shows.
    expect(&toast).to_have_css("cursor", "pointer");
    expect(&in_column(&page, "Code Review")).to_be_visible();

    expect_links_of(&page, "t414");
    expect(&line(&page, "out:t417")).to_have_count(1);
    // The card has the border of a selected one, and no other card looks different.
    let card = board_card(&page, "t414");
    expect(&card).to_have_css("border-top-color", color(&page, "accent"));
    for id in ["t419", "t417"] {
        expect(&board_card(&page, id)).to_have_css("opacity", "1");
    }
    expect(&board_card(&page, "t417")).to_have_css("outline-style", "none");
    expect(&page.locator("[data-board-lanes] [data-done-drop-zone]")).to_have_css("opacity", "1");
    expect(&line(&page, "out:t417").locator("path").nth(1))
        .to_have_attribute("stroke", "var(--color-accent-fg)");

    page.press("Escape");
    expect_no_links(&page);
    expect(&card)
        .not()
        .to_have_css("border-top-color", color(&page, "accent"));
}

/// Somebody resumed the workflow in another window after this menu was opened.
pub fn refused_by_the_core() {
    let page = launch_with(pause_workflow);
    page.evaluate_with(
        "(message) => { window.__mockTaskMoveThrow = message; }",
        LOCKED,
    );
    open_menu(&page, "t414")
        .get_by_test_id("context-move-to")
        .having_text("Code Review")
        .click();
    let toast = page.get_by_test_id("toast").having_text(LOCKED);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Workflow running");
    expect(&toast).to_have_attribute("data-variant", "info");
    // That is the title when a move fails.
    assert_eq!(toast_count_right_now(&page, "Couldn't move task"), 0);
    toast.click();
    expect(&view(&page)).to_be_visible();
    expect(&inspector_title(&page)).to_contain_text(TITLE);
}
