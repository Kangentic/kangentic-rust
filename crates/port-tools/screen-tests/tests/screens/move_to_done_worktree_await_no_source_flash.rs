//! A card dropped on Done does not come back to its old column while the app still looks into its work tree.
use crate::expect::{expect, poll};
use crate::one_agent::{OneAgent, TASK};
use crate::runner::File;

use super::move_to_done_confirm::dragging::{
    SLOW_CHECK, TITLE, board_says, card_in, drop_on_done, with_worktree,
};

pub const FILE: File = File::free(&[(
    "Move to Done - no source-column flash on a worktree task (git-probe await) > the source card never returns to full opacity during the checkPendingChanges await",
    stays_away,
)]);

/// Keeps how bright the card in Executing gets once the drag has begun. The dragged and the flying one lie outside of the column.
const WATCH_OPACITY: &str = r#"(id) => {
  window.__brightest = 0;
  let isDragSeen = false;
  const look = () => {
    isDragSeen ||= document.querySelector('.drag-overlay') !== null;
    const card = document.querySelector(`[data-swimlane-name="Executing"] [data-task-id="${id}"]`);
    if (isDragSeen && card) {
      const opacity = parseFloat(getComputedStyle(card).opacity);
      if (opacity > window.__brightest) window.__brightest = opacity;
    }
    window.__nextLook = requestAnimationFrame(look);
  };
  look();
}"#;

fn stays_away() {
    let page = OneAgent {
        before: SLOW_CHECK.to_owned(),
        ..with_worktree()
    }
    .launch();
    let source = card_in(&page, "Executing", TITLE);
    expect(&source).to_be_visible();
    page.evaluate_with(WATCH_OPACITY, TASK);
    drop_on_done(&page, TITLE);

    let is_archived = format!("state.archivedTasks.some((task) => task.id === '{TASK}')");
    poll(|| board_says(&page, &is_archived))
        .timeout(5_000)
        .to_be(true);
    let brightest: f64 = page.read(
        "() => { cancelAnimationFrame(window.__nextLook); return window.__brightest; }",
        (),
    );
    // During the drag it is at 0.4.
    assert!(brightest < 0.9, "the card was at {brightest} in its column");
    expect(&source).to_have_count(0);
}
