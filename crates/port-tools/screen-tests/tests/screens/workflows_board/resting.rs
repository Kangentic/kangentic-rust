//! A pointer that rests on a card shows its links until it leaves. On a busy computer it can rest longer than a test means it to, so these
//! look at how things end, and never claim that nothing showed on the way.
use kangentic_browser_page::Media;
use serde_json::{Value, json};

use super::{
    WORKFLOW, add_to_do, agent, board_card, color, column, expect_dragging, expect_links_of,
    expect_no_links, expect_shown, in_column, keep_links, launch, launch_with, let_time_pass, line,
    order_in_to_do, overlay,
};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::steps::pause;
use crate::workflow_seed::PROJECT;

/// Longer than the 400 ms that a pointer has to rest, so links that were going to show are there.
const PAST_THE_REST: u32 = 800;
/// Longer than the lines take to fade.
const PAST_A_FADE: u32 = 400;

/// Moves the pointer onto the description of a card, below its strip, and gives back where that is.
#[track_caller]
fn rest_on(page: &Page, id: &str) -> (f64, f64) {
    let card = board_card(page, id);
    card.scroll_into_view();
    let area = card.bounding_box();
    let (x, y) = (area.middle().0, area.y + area.height * 0.6);
    page.mouse_move_in(x, y, 4);
    (x, y)
}

/// Moves the pointer into the corner of the window, where there is no card.
#[track_caller]
fn leave(page: &Page) {
    page.mouse_move_in(2.0, 2.0, 4);
}

pub fn previews_and_hides() {
    let page = launch();
    rest_on(&page, "t414");
    expect_links_of(&page, "t414");
    expect_shown(&page);
    expect(&line(&page, "out:t417")).to_have_count(1);
    expect(&board_card(&page, "t414")).to_have_css("border-top-color", color(&page, "accent"));
    // The card itself is the way to them.
    expect(&page.get_by_test_id("workflow-links-button")).to_have_count(0);

    leave(&page);
    expect_no_links(&page);
}

pub fn dragged_away() {
    let page = launch_with(|seed| seed.sessions.push(agent("t414", "thinking")));
    let (x, y) = rest_on(&page, "t414");
    expect_links_of(&page, "t414");

    let review = column(&page, "Code Review").bounding_box();
    page.mouse_down();
    page.mouse_move_in(x, y + 12.0, 3);
    expect_dragging(&page);
    page.mouse_move_in(review.middle().0, review.y + 160.0, 10);
    let_time_pass(&page, PAST_A_FADE);
    expect_links_of(&page, "t414");
    expect_shown(&page);

    page.mouse_up();
    expect_no_links(&page);
    expect(&in_column(&page, "Executing")).to_be_visible();
}

pub fn dragged_in_its_column() {
    let page = launch();
    let (x, y) = rest_on(&page, "t415");
    expect_links_of(&page, "t415");

    let target = board_card(&page, "t416").bounding_box().middle();
    let planning = column(&page, "Planning").bounding_box().middle();
    page.mouse_down();
    page.mouse_move_in(x, y + 12.0, 3);
    expect_dragging(&page);

    // Away from the card and out of its column. In the middle of a drag the program can send a leave that names no button. That ends nothing
    // either, because the card knows of its own press.
    page.mouse_move_in(planning.0, target.1, 12);
    board_card(&page, "t415").evaluate(
        "(card) => { card.dispatchEvent(new PointerEvent('pointerleave', { pointerType: 'mouse', buttons: 0 })); }",
    );
    let_time_pass(&page, PAST_A_FADE);
    expect_links_of(&page, "t415");
    expect_shown(&page);

    // To the place of 416, where the card then lies under the pointer.
    page.mouse_move_in(target.0, target.1, 12);
    // A hand rests before it lets go. Nothing in the page shows that the drag has seen the card under it.
    pause(400);
    page.mouse_up();
    expect(&page.locator(".drag-overlay")).to_have_count(0);
    let first_two = || -> Vec<String> { order_in_to_do(&page).into_iter().take(2).collect() };
    poll(first_two).to_be(["t416", "t415"]);

    let_time_pass(&page, PAST_THE_REST);
    expect_links_of(&page, "t415");
    expect_shown(&page);

    leave(&page);
    expect_no_links(&page);
}

pub fn kept_links_stay() {
    let page = launch();
    keep_links(&page, "t414");
    expect_links_of(&page, "t414");

    leave(&page);
    let_time_pass(&page, PAST_THE_REST);
    expect_links_of(&page, "t414");

    rest_on(&page, "t413");
    let_time_pass(&page, PAST_THE_REST);
    expect_links_of(&page, "t414");
}

/// A task that was just added to the workflow.
pub fn no_links() {
    let page = launch_with(|seed| add_to_do(seed, 420, "Rate limit the budgets API", WORKFLOW));
    rest_on(&page, "t420");
    let_time_pass(&page, PAST_THE_REST);
    expect_no_links(&page);
}

/// Takes the links away, and says a moment later what the lines do: `exit` while they fade, or `gone`.
#[track_caller]
fn phase_after_clear(page: &Page) -> Value {
    page.evaluate(
        r#"async () => {
          window.__zustandStores.workflow.getState().clearLinks();
          await new Promise((resolve) => setTimeout(resolve, 0));
          return document.querySelector('[data-testid="workflow-links-overlay"]')?.getAttribute('data-phase') ?? 'gone';
        }"#,
    )
}

pub fn fades() {
    let page = launch();
    // The page itself looks at each frame until the lines are there. A look from here would come after the fade.
    let running = page.evaluate_with(
        r#"async ([project, workflow]) => {
          void window.__zustandStores.workflow.getState().showLinks('t414', project, workflow);
          const isFading = (target, property) => (target?.getAnimations() ?? [])
            .some((one) => one.playState === 'running' && one.transitionProperty.startsWith(property));
          for (let frame = 0; frame < 30; frame += 1) {
            const lines = document.querySelector('[data-testid="workflow-links-overlay"]');
            if (lines) {
              const card = document.querySelector('[data-board-lanes] [data-task-id="t414"]');
              return { lines: isFading(lines, 'opacity'), card: isFading(card, 'border') };
            }
            await new Promise((resolve) => requestAnimationFrame(resolve));
          }
          return null;
        }"#,
        [PROJECT, WORKFLOW],
    );
    assert_eq!(running, json!({ "lines": true, "card": true }));
    expect_shown(&page);
    expect(&overlay(&page)).to_have_css("transition-duration", "0.16s");
    assert_eq!(phase_after_clear(&page), "exit");
    expect_no_links(&page);

    page.emulate_media(&Media {
        reduced_motion: "reduce".to_owned(),
        ..Media::default()
    });
    keep_links(&page, "t414");
    expect_shown(&page);
    expect(&overlay(&page)).to_have_css("transition-duration", "0s");
    assert_eq!(phase_after_clear(&page), "gone");
}
