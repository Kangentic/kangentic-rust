//! A card dropped on Done flies at once, and its task lands only after the user said yes to the question about its work tree.
use crate::expect::{expect, poll};
use crate::gestures::click_past_drag_swallow;
use crate::locator::Find;
use crate::one_agent::{OneAgent, TASK};
use crate::runner::File;

use super::move_to_done_confirm::dragging::{
    TITLE, card_in, completions, drop_on_done, is_archived, pending, watch_completions,
    with_worktree,
};

pub const FILE: File = File::free(&[(
    "Move to Done - confirm dialog animated path > clicking Move after the confirm dialog releases the gate and archives the task",
    confirmed,
)]);

fn confirmed() {
    let page = OneAgent {
        before: pending(1, 0, None),
        ..with_worktree()
    }
    .launch();
    expect(&card_in(&page, "Executing", TITLE)).to_be_visible();
    watch_completions(&page);
    drop_on_done(&page, TITLE);

    let question = page.locator("text=Move to Done?");
    expect(&question).timeout(3_000).to_be_visible();
    expect(&page.locator("text=1 uncommitted file will be lost")).to_be_visible();
    // It is on its way since the drop, and has not landed.
    assert!(completions(&page).0 >= 1);
    assert!(!is_archived(&page));

    click_past_drag_swallow(
        &page.locator(r#"button:has-text("Move")"#).first(),
        &question,
        "hidden",
    );
    expect(&question).timeout(3_000).to_be_hidden();
    poll(|| completions(&page).1.last().cloned())
        .timeout(5_000)
        .to_be(Some(TASK.to_owned()));
    assert!(completions(&page).1.iter().any(|task| task == TASK));
    assert!(is_archived(&page));
}
