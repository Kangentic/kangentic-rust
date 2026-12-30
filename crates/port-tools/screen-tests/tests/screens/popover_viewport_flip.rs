//! A menu with no room below its button opens above it, and is whole in the window either way.
//!
//! It grows as it opens. Its size is measured while it is still a bit smaller, so a menu that just did not fit once ran out of the window.
use crate::app::{create_project, dismiss_onboarding_checklist, launch_page, wait_for_board};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "a dropdown with no room below flips above and stays in the viewport",
    flips_above,
)]);

fn flips_above() {
    let page = launch_page();
    create_project(&page, "PopoverFlip");
    wait_for_board(&page);
    // Before the window gets low. The checklist is higher than that, so its button to skip would be out of reach.
    dismiss_onboarding_checklist(&page);
    page.set_viewport_size(1280, 700);

    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Code Review")
        .click();
    let dialog = page.locator(r#"[data-testid="board-manager-dialog"]"#);
    expect(&dialog).timeout(3_000).to_be_visible();

    // The last button of a dialog that is nearly as high as the window.
    let trigger = dialog.locator(r#"[data-testid="column-automation-add"][data-trigger="exit"]"#);
    trigger.scroll_into_view();
    trigger.click();
    let menu = page.locator(r#"[data-testid="column-automation-picker"]"#);
    expect(&menu).to_be_visible();

    // It is there before it has its full size. A pixel is allowed for sizes that are no whole number.
    poll(|| {
        let (_, height) = page.viewport_size();
        menu.try_bounding_box()
            .filter(|area| area.height != 0.0)
            .is_some_and(|area| area.y >= -1.0 && area.bottom() <= height + 1.0)
    })
    .timeout(3_000)
    .to_be(true);

    // Below the button it would not have fit, so the claim above says something.
    let (_, height) = page.viewport_size();
    assert!(trigger.bounding_box().bottom() + menu.bounding_box().height > height);
}
