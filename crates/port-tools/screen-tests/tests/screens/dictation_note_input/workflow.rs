//! The back button on the page of a workflow, where no Browser pane is open. A short press goes back to the board, and a long one is for
//! talking. Without these a short press shows the chip and types nothing, or the workflow stays open.
use std::time::Duration;

use serde_json::json;

use super::talk::{
    BACK, BACK_DOWN, BACK_UP, BY_BACK, CODE_REVIEW, MIDDLE, Talk, ends, is_workflow_open,
    open_workflow_from_card, point, steer, was_chip_seen, watch_for_chip,
};
use super::{App, WAIT};
use crate::expect::{expect, poll};
use crate::locator::Find;

const IN_WORKFLOW: Talk = Talk {
    in_workflow: true,
    ..BY_BACK
};

#[track_caller]
fn open(talk: Talk) -> App {
    let app = App::open(talk);
    open_workflow_from_card(&app.page);
    expect(&app.page.get_by_test_id("workflow-crumb-origin"))
        .to_have_attribute("data-crumb-kind", "project");
    app
}

/// Presses a button and lifts it 30 ms later. The page does both, so a busy computer cannot make a long press of it.
#[track_caller]
fn tap(app: &App, button: u32, held: u32) {
    app.page.evaluate_with(
        "async ([button, held]) => {
          const fire = (kind, buttons) => document.body.dispatchEvent(new PointerEvent(kind, {
            button, buttons, pointerType: 'mouse', bubbles: true, cancelable: true,
          }));
          fire('pointerdown', held);
          await new Promise((resolve) => setTimeout(resolve, 30));
          fire('pointerup', 0);
        }",
        [button, held],
    );
}

/// The press began a recording, which is thrown away.
#[track_caller]
fn expect_canceled(app: &App) {
    poll(|| app.asked("__cancelCalls"))
        .timeout(WAIT)
        .to_be(["mock-dictation-1"]);
}

pub fn tap_goes_back() {
    let app = open(IN_WORKFLOW);
    watch_for_chip(&app.page);
    tap(&app, 3, BACK);

    poll(|| is_workflow_open(&app.page))
        .timeout(WAIT)
        .to_be(false);
    expect(&app.page.locator(CODE_REVIEW)).to_be_visible();
    expect_canceled(&app);
    assert_eq!(ends(&app.page), ["navigation-tap"]);
    let stops = app.asked("__stopCalls").len();
    assert_eq!(stops, 0, "a short press has nothing to write down");
    assert_eq!(was_chip_seen(&app.page), false, "it shows no chip");
    assert_eq!(app.status(), "idle");
}

pub fn tap_under_a_question() {
    let app = open(IN_WORKFLOW);
    app.page.get_by_test_id("workflow-name").click();
    app.page.get_by_test_id("workflow-delete").click();
    let question = app.page.get_by_test_id("workflow-delete-confirm");
    expect(&question).to_be_visible();

    tap(&app, 3, BACK);
    expect_canceled(&app);
    assert_eq!(is_workflow_open(&app.page), true);
    expect(&question).to_be_visible();
}

pub fn hold_shows_the_chip() {
    let app = open(IN_WORKFLOW);
    point(&app.page, &[BACK_DOWN]);
    app.expect_status("recording");
    expect(&app.chip()).to_be_visible();
    point(&app.page, &[BACK_UP]);
    app.expect_status("idle");
    assert_eq!(app.asked("__stopCalls").len(), 1);
    assert_eq!(is_workflow_open(&app.page), true);

    // Now the engine takes longer to start than a short press lasts, which is 200 ms. The chip has to be there as soon as it has started.
    steer(&app.page, "__holdStarts", &json!([]));
    point(&app.page, &[BACK_DOWN]);
    std::thread::sleep(Duration::from_millis(400));
    steer(&app.page, "__releaseStart", &json!([0, "mock-dictation-2"]));
    app.expect_status("recording");
    expect(&app.chip()).to_be_visible();
    point(&app.page, &[BACK_UP]);
    app.expect_status("idle");
}

/// The middle button goes nowhere, so a short press of it does not either.
pub fn middle_button() {
    let app = open(Talk {
        key: "Mouse:Middle",
        ..IN_WORKFLOW
    });
    tap(&app, 1, MIDDLE);
    expect_canceled(&app);
    assert_eq!(is_workflow_open(&app.page), true);
}

pub fn without_dictation() {
    let app = open(Talk {
        is_off: true,
        ..IN_WORKFLOW
    });
    point(&app.page, &[BACK_DOWN]);
    poll(|| is_workflow_open(&app.page))
        .timeout(WAIT)
        .to_be(false);
    assert_eq!(app.status(), "idle");
}
