//! A drag draws the frame of every card again, many times over. Without these it draws what is in the cards again too, and a drag
//! stutters on a full board.
//!
//! The mark of a working agent asks for its animations each time it is drawn, so these calls count how often a card's content is.
use crate::app::{open_app, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::{Open, Page};
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "the probe counts a card whose content does change",
        probe_counts,
    ),
    (
        "a drag start and a change of target re-render no card content",
        drag_draws_no_content,
    ),
]);

/// The session of the last of the six cards with an agent.
const LAST_SESSION: &str = "sess-card-content-5";

#[track_caller]
fn counting_board() -> Page {
    let how = Open {
        size: Some((1600, 1000)),
        ..Open::default()
    };
    let page = open_app(
        &how,
        &[include_str!("seeds/board_drag_skips_card_content.js")],
    );
    let spinning =
        page.locator(r#"[data-swimlane-name="Executing"] [data-mark="agent-working"] .kng-spin"#);
    expect(&spinning).timeout(15_000).to_have_count(6);
    page.evaluate(
        "() => {
          window.__cardMarkRenders = 0;
          const original = Element.prototype.getAnimations;
          Element.prototype.getAnimations = function (options) {
            if (this.closest('[data-swimlane-task-list] > [data-task-id]')) window.__cardMarkRenders += 1;
            return original.call(this, options);
          };
        }",
    );
    page
}

#[track_caller]
fn reset_count(page: &Page) {
    page.evaluate("() => { window.__cardMarkRenders = 0; }");
}

#[track_caller]
fn read_count(page: &Page) -> u32 {
    page.read("() => window.__cardMarkRenders", ())
}

/// Chooses the session that the board highlights, and gives the one before.
#[track_caller]
fn set_active_session(page: &Page, session: Option<&str>) -> Option<String> {
    page.read(
        "(next) => {
          const { session } = window.__zustandStores;
          const previous = session.getState().activeSessionId;
          session.setState({ activeSessionId: next });
          return previous;
        }",
        session,
    )
}

/// Without this one, a count that always stays 0 would pass the drag.
fn probe_counts() {
    let page = shared(counting_board);
    reset_count(&page);
    // The highlight goes from one card to another, which changes what is in both.
    let previous = set_active_session(&page, Some(LAST_SESSION));
    assert_ne!(previous.as_deref(), Some(LAST_SESSION));
    poll(|| read_count(&page))
        .timeout(3_000)
        .until(|count| *count > 0);

    set_active_session(&page, previous.as_deref());
    settle_frames(&page, 4);
    reset_count(&page);
    settle_frames(&page, 10);
    assert_eq!(read_count(&page), 0, "a card is drawn again at rest");
}

fn drag_draws_no_content() {
    let page = shared(counting_board);
    let card = page
        .locator(r#"[data-task-id="task-card-content-drag"]"#)
        .bounding_box();
    let executing = page
        .locator(r#"[data-swimlane-name="Executing"] [data-swimlane-task-list]"#)
        .bounding_box();
    assert!(executing.width > 0.0, "Executing has no width");

    reset_count(&page);
    let (x, y) = card.middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + 12.0, y, 3);
    let overlay = page.locator(".drag-overlay");
    expect(&overlay).timeout(3_000).to_be_visible();
    // The start of a drag measures the board in several steps. The card is still over To Do.
    settle_frames(&page, 10);
    assert_eq!(read_count(&page), 0, "the start drew cards again");

    // Below the cards of Executing. The target of the drag changes, which reaches every card once more.
    page.mouse_move_in(executing.middle().0, executing.bottom() - 40.0, 12);
    let target = page.locator(r#"[data-swimlane-name="Executing"].drop-highlight"#);
    expect(&target).timeout(3_000).to_have_count(1);
    settle_frames(&page, 10);
    assert_eq!(read_count(&page), 0, "the new target drew cards again");

    page.press("Escape");
    page.mouse_up();
    expect(&overlay).timeout(3_000).to_have_count(0);
}
