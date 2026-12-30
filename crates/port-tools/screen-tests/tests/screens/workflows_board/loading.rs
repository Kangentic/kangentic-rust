//! Links that somebody clears while the core still reads the workflow. The answer comes after that, and must not draw them.
use super::{
    board_card, expect_links_of, expect_no_links, keep_links, launch, pick_up, press_on_empty_board,
};
use crate::expect::poll;
use crate::page::Page;

/// Asks for the links of a card, and holds the answer of the core.
#[track_caller]
fn ask_and_hold(page: &Page, id: &str) {
    page.evaluate(
        "() => {
          delete window.__mockReleaseWorkflowGet;
          window.__mockHoldNextWorkflowGet = true;
        }",
    );
    keep_links(page, id);
    // The stand-in for the core has this function only while it holds an answer.
    poll(|| page.evaluate("() => typeof window.__mockReleaseWorkflowGet === 'function'"))
        .to_be(true);
}

/// Lets the answer come, and says whether the lines show in one of the next three frames. An answer is drawn a frame or two later, so a
/// look right after it would be too early. All of it is one step in the page, so that each frame is after the answer.
#[track_caller]
fn draws_after_answer(page: &Page) -> bool {
    page.read(
        r#"async () => {
          window.__mockReleaseWorkflowGet?.();
          let shown = false;
          for (let frame = 0; frame < 3; frame += 1) {
            await new Promise((resolve) => requestAnimationFrame(resolve));
            if (document.querySelector('[data-testid="workflow-links-overlay"]')) shown = true;
          }
          return shown;
        }"#,
        (),
    )
}

#[track_caller]
fn expect_answer_draws_nothing(page: &Page) {
    assert!(!draws_after_answer(page), "the answer drew the links");
}

/// The first links of all are on their way, and nothing is drawn.
#[track_caller]
fn launch_in_first_load() -> Page {
    let page = launch();
    ask_and_hold(&page, "t413");
    expect_no_links(&page);
    page
}

/// The links of 413 are drawn, and those of 414 are on their way.
#[track_caller]
fn launch_in_second_load() -> Page {
    let page = launch();
    keep_links(&page, "t413");
    expect_links_of(&page, "t413");
    ask_and_hold(&page, "t414");
    expect_links_of(&page, "t413");
    page
}

pub fn escape_in_first_load() {
    let page = launch_in_first_load();
    page.press("Escape");
    expect_answer_draws_nothing(&page);
    expect_no_links(&page);
}

pub fn press_in_first_load() {
    let page = launch_in_first_load();
    press_on_empty_board(&page);
    expect_answer_draws_nothing(&page);
    expect_no_links(&page);
}

/// A press on a card is none on the empty board, so only the drag clears them.
pub fn drag_in_first_load() {
    let page = launch_in_first_load();
    board_card(&page, "t500").scroll_into_view();
    let (x, y) = pick_up(&page, "t500");
    expect_answer_draws_nothing(&page);
    page.mouse_move_in(x, y, 3);
    page.mouse_up();
    expect_no_links(&page);
}

pub fn escape_in_second_load() {
    let page = launch_in_second_load();
    page.press("Escape");
    expect_no_links(&page);
    expect_answer_draws_nothing(&page);
    expect_no_links(&page);
}

pub fn press_in_second_load() {
    let page = launch_in_second_load();
    press_on_empty_board(&page);
    expect_no_links(&page);
    expect_answer_draws_nothing(&page);
    expect_no_links(&page);
}

/// Without this the others would pass if an answer that was held never drew anything.
pub fn nothing_clears() {
    let page = launch_in_first_load();
    assert!(draws_after_answer(&page), "the answer drew nothing");
    expect_links_of(&page, "t413");
}
