//! A card dropped on any column but Done glides into its place, and none flies.
//!
//! The drag has its own short movement at the end of a drop. It is off over Done, where another card flies, and was once off everywhere.
use serde_json::Value;

use crate::expect::{expect, poll};
use crate::locator::pattern;
use crate::runner::File;

use super::move_to_done_confirm::dragging::{
    TITLE, card, card_in, column_of_card, expect_drag_began, flying, lane, one_card, press_card,
};

pub const FILE: File = File::free(&[(
    "Non-Done cross-column move - default drop animation (settle guard) > overlay clone persists after release and no flying card is created",
    glides,
)]);

/// Counts the dragged cards in each frame: the most there ever were, and those in the second frame after the button went up. Until
/// that frame is drawn there is -1.
const COUNT_DRAGGED: &str = "() => {
  const seen = { most: 0, afterDrop: -1 };
  window.__dragged = seen;
  let isUp = false;
  let framesSince = 0;
  document.addEventListener('mouseup', () => { isUp = true; }, { capture: true, once: true });
  const look = () => {
    const count = document.querySelectorAll('.drag-overlay').length;
    seen.most = Math.max(seen.most, count);
    if (isUp) framesSince += 1;
    if (framesSince === 2) seen.afterDrop = count;
    if (framesSince < 2) requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
}";

fn glides() {
    let page = one_card(Value::Null).launch();
    expect(&card_in(&page, "Executing", TITLE)).to_be_visible();
    page.evaluate(COUNT_DRAGGED);

    let (x, y) = press_card(&page, &card(&page, TITLE), "Code Review", 120.0);
    expect_drag_began(&page, 2_000);
    page.mouse_move_in(x, y, 15);
    expect(&lane(&page, "Code Review"))
        .timeout(2_000)
        .to_have_class(pattern("drop-highlight", ""));
    page.mouse_up();

    let dragged = || page.read::<(i32, i32)>("() => [__dragged.most, __dragged.afterDrop]", ());
    let (most, after_drop) = poll(dragged)
        .timeout(3_000)
        .pauses(&[50, 50, 50, 100, 100])
        .until(|(_, after_drop)| *after_drop >= 0);
    assert!(most >= 1);
    assert!(after_drop >= 1, "the dragged card was gone at once");
    expect(&flying(&page)).to_have_count(0);
    poll(|| column_of_card(&page))
        .timeout(3_000)
        .to_be("Code Review");
}
