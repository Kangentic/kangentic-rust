//! Between the end of a drag to Done and the flight of the card there is no frame without a card.
//!
//! The flight once began only after the look into the work tree, and until then the card was nowhere. That look runs beside the
//! flight now, and the task lands only after both.
use crate::expect::{expect, poll};
use crate::one_agent::OneAgent;
use crate::runner::File;

use super::move_to_done_confirm::dragging::{
    SLOW_CHECK, TITLE, card_in, drop_on_done, is_archived, with_worktree,
};

pub const FILE: File = File::free(&[(
    "Move to Done - continuous overlay/FlyingCard visibility > no blank frames between drag-overlay detach and FlyingCard mount",
    no_blank_frame,
)]);

/// Counts the frames that have neither the dragged card nor the flying one, from the first of the drag to the last of the flight.
const COUNT_BLANK_FRAMES: &str = "() => {
  window.__blankFrames = 0;
  let isDragSeen = false;
  let isFlightSeen = false;
  const look = () => {
    const isDragged = document.querySelector('.drag-overlay') !== null;
    const isFlying = document.querySelector('.flying-card') !== null;
    isDragSeen ||= isDragged;
    isFlightSeen ||= isFlying;
    if (isFlightSeen && !isFlying) return;
    if (isDragSeen && !isDragged && !isFlying) window.__blankFrames += 1;
    requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
}";

/// Notes whether the first move that the core is asked for came before the look into the work tree had ended.
const WATCH_ORDER: &str = "() => {
  const { git, tasks } = window.electronAPI;
  const check = git.checkPendingChanges.bind(git);
  const move = tasks.move.bind(tasks);
  let isChecked = false;
  window.__isMovedTooEarly = null;
  git.checkPendingChanges = async (...given) => {
    const found = await check(...given);
    isChecked = true;
    return found;
  };
  tasks.move = async (input) => {
    window.__isMovedTooEarly ??= !isChecked;
    return move(input);
  };
}";

fn no_blank_frame() {
    let page = OneAgent {
        before: SLOW_CHECK.to_owned(),
        ..with_worktree()
    }
    .launch();
    expect(&card_in(&page, "Executing", TITLE)).to_be_visible();
    page.evaluate(COUNT_BLANK_FRAMES);
    page.evaluate(WATCH_ORDER);
    drop_on_done(&page, TITLE);

    poll(|| is_archived(&page)).timeout(5_000).to_be(true);
    assert_eq!(page.evaluate("() => window.__blankFrames"), 0);
    // `null` would say that nothing moved.
    assert_eq!(page.evaluate("() => window.__isMovedTooEarly"), false);
}
