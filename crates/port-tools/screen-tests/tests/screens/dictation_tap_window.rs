//! A press of the back button is only known for a hold after 200 ms. Until then nothing may show, because a short press goes a page back.
//!
//! Without these a short press types half a sentence into the field the user was in, or shows the chip after it has gone back, and a
//! long one types nothing. Over the page of a Browser pane a short press would record, and not leave the open workflow.
use super::dictation_note_input::talk::{
    BACK_UP, BY_BACK, CODE_REVIEW, HEARD, NOTHING, SHOWN, Talk, asked, board_search, chip,
    expect_status, hear, is_workflow_open, open_workflow_from_card, point, point_in_guest, status,
    was_chip_seen, watch_for_chip,
};
use crate::app::page_now;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "push-to-talk tap window > a partial inside the tap window is held back, and a hold types it once the window has passed",
        words_wait,
    ),
    (
        "push-to-talk tap window > a quick tap never shows the chip or types into the field once the window has passed",
        tap_shows_nothing,
    ),
    (
        "guest-forwarded back tap over an open workflow > with dictation on, a tap cancels the dictation and leaves the workflow",
        leaves_the_workflow,
    ),
    (
        "guest-forwarded back tap over an open workflow > with dictation off, a tap leaves the workflow with nothing started",
        leaves_it_without_dictation,
    ),
]);

const WAIT: u64 = 10_000;
const IN_WORKFLOW: Talk = Talk {
    in_workflow: true,
    ..BY_BACK
};

/// Presses the back button and waits until the app records. All of it in the page, so that a busy computer adds no time between the
/// steps. Gives the milliseconds it took.
#[track_caller]
fn press_until_it_records(page: &Page) -> f64 {
    page.read(
        "async () => {
          const start = performance.now();
          document.body.dispatchEvent(new PointerEvent('pointerdown', {
            button: 3, buttons: 8, pointerType: 'mouse', bubbles: true, cancelable: true,
          }));
          while (window.__zustandStores.dictation.getState().status !== 'recording') {
            if (performance.now() - start > 5000) throw new Error('it never recorded');
            await new Promise((resolve) => setTimeout(resolve, 0));
          }
          return performance.now() - start;
        }",
        (),
    )
}

fn words_wait() {
    let page = BY_BACK.open();
    let search = board_search(&page);
    search.click();
    let spent = press_until_it_records(&page);
    hear(&page, HEARD);
    assert!(
        spent < 150.0,
        "the 200 ms were nearly over before the words came: {spent}"
    );
    expect(&search).to_have_value("");
    expect(&chip(&page)).to_have_count(0);

    // Then it is a hold, and what came before is typed.
    expect(&chip(&page)).to_be_visible();
    expect(&search).to_have_value(SHOWN);
    point(&page, &[BACK_UP]);
    expect_status(&page, "idle");
}

fn tap_shows_nothing() {
    let page = BY_BACK.open();
    let search = board_search(&page);
    search.click();
    watch_for_chip(&page);
    press_until_it_records(&page);
    hear(&page, HEARD);
    point(&page, &[BACK_UP]);
    expect_status(&page, "idle");

    // Watches until the 200 ms are long over, or until a chip comes.
    let end = page.evaluate("() => performance.now() + 500");
    page.wait_for_function(
        "(end) => performance.now() >= end || window.__chipSeen",
        end,
        15_000,
    );
    assert_eq!(was_chip_seen(&page), false, "a short press shows no chip");
    expect(&search).to_have_value("");
    assert_eq!(asked(&page, "__cancelCalls"), ["mock-dictation-1"]);
}

/// A short press in the page of a Browser pane, as the core tells of it. No pane has a page with this id, so it is the app that goes
/// back.
#[track_caller]
fn tap_in_guest(page: &Page, until_it_records: bool) {
    let guest = 4242;
    let at = page_now();
    point_in_guest(page, guest, &[("back", "down", at)]);
    if until_it_records {
        expect_status(page, "recording");
    }
    point_in_guest(page, guest, &[("back", "up", at + 30)]);
}

fn leaves_the_workflow() {
    let page = IN_WORKFLOW.open();
    open_workflow_from_card(&page);
    watch_for_chip(&page);
    tap_in_guest(&page, true);

    poll(|| asked(&page, "__cancelCalls"))
        .timeout(WAIT)
        .to_be(["mock-dictation-1"]);
    poll(|| is_workflow_open(&page)).timeout(WAIT).to_be(false);
    expect(&page.locator(CODE_REVIEW)).to_be_visible();
    assert_eq!(was_chip_seen(&page), false);
}

fn leaves_it_without_dictation() {
    let page = Talk {
        is_off: true,
        ..IN_WORKFLOW
    }
    .open();
    open_workflow_from_card(&page);
    tap_in_guest(&page, false);

    poll(|| is_workflow_open(&page)).timeout(WAIT).to_be(false);
    assert_eq!(status(&page), "idle");
    assert_eq!(asked(&page, "__cancelCalls"), NOTHING);
}
