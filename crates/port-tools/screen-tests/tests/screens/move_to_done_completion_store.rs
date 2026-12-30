//! When the card that flies into Done lets its task land: at the end of the flight, or at once when there is nowhere to fly to.
//!
//! A timer stands by for a flight whose end nobody hears of. These two are about that timer, and start the flight without a drag.
use crate::expect::expect;
use crate::locator::Find;
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;
use crate::runner::File;

use super::move_to_done_confirm::dragging::{
    SECOND, SECOND_TITLE, TITLE, expect_in_done, flying, lane, one_card, second_card,
    start_completion,
};

pub const FILE: File = File::free(&[
    (
        "FlyingCard - timer and immediate-finalize paths > finalizeCompletion fires immediately when [data-done-drop-zone] is absent",
        nowhere_to_fly,
    ),
    (
        "FlyingCard - timer and immediate-finalize paths > stale fallback timer does not trigger an extra tasks.move after completingTask is replaced",
        replaced,
    ),
]);

/// Two cards in Executing.
#[track_caller]
fn launch() -> Page {
    let board = OneAgent {
        after: second_card("lane-2", 1),
        ..one_card(serde_json::Value::Null)
    };
    let page = board.launch();
    lane(&page, "Done").wait_visible(15_000);
    page
}

/// Done shows these tasks, and nothing flies any more.
#[track_caller]
fn expect_finished(page: &Page, titles: &[&str]) {
    expect_in_done(page, titles);
    expect(&flying(page)).to_have_count(0);
}

fn nowhere_to_fly() {
    let page = launch();
    // The timer is noted and never rings here, so only the way without it can finish the task.
    page.evaluate(
        "() => {
          document.querySelector('[data-done-drop-zone]')?.remove();
          window.__isTimerSet = false;
          const setTimer = window.setTimeout.bind(window);
          window.setTimeout = (handler, timeout, ...rest) => {
            if (timeout !== 700) return setTimer(handler, timeout, ...rest);
            window.__isTimerSet = true;
            return 0;
          };
        }",
    );
    start_completion(&page, TASK, None);
    expect_finished(&page, &[TITLE]);
    expect(&lane(&page, "Executing").get_by_text(TITLE)).to_have_count(0);
    assert_eq!(page.evaluate("() => window.__isTimerSet"), false);
}

fn replaced() {
    let page = launch();
    page.evaluate(
        "() => {
          const { tasks } = window.electronAPI;
          const move = tasks.move.bind(tasks);
          window.__moves = 0;
          tasks.move = async (input) => {
            window.__moves += 1;
            return move(input);
          };
        }",
    );
    // The second one takes the place of the first while that is still on its way.
    start_completion(&page, TASK, None);
    start_completion(&page, SECOND, None);
    expect_finished(&page, &[TITLE, SECOND_TITLE]);

    // A timer as long as the one that stands by, set after it, rings after it. A left one has rung by then.
    page.evaluate(
        "() => new Promise((resolve) => {
          setTimeout(() => requestAnimationFrame(() => requestAnimationFrame(() => resolve())), 700);
        })",
    );
    // One for each task. A left timer would make a third.
    assert_eq!(page.evaluate("() => window.__moves"), 2);
    expect_finished(&page, &[TITLE, SECOND_TITLE]);
}
