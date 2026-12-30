//! A task with a work tree flies into Done too.
//!
//! The look into its work tree draws the board anew during the drop. The drag then once no longer knew where the card had been, and
//! the task landed without a flight.
use crate::expect::expect;
use crate::runner::File;

use super::move_to_done_confirm::dragging::{
    TITLE, card_in, drop_on_done, expect_in_done, flying, with_worktree,
};

pub const FILE: File = File::free(&[(
    "Move to Done - worktree-path rect fallback > a worktree task with a clean check flies into Done",
    flies,
)]);

fn flies() {
    let page = with_worktree().launch();
    expect(&card_in(&page, "Executing", TITLE)).to_be_visible();
    // The flying card is gone again by the time Done shows the task.
    page.evaluate(
        "() => {
          window.__isFlightSeen = false;
          new MutationObserver(() => {
            if (document.querySelector('.flying-card')) window.__isFlightSeen = true;
          }).observe(document.body, { childList: true, subtree: true });
        }",
    );
    drop_on_done(&page, TITLE);
    expect_in_done(&page, &[TITLE]);
    expect(&flying(&page)).to_have_count(0);
    assert_eq!(page.evaluate("() => window.__isFlightSeen"), true);
}
