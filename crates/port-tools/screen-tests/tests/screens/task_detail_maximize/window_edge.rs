//! The user pulls at the edge of the app's own window. The page sees no mouse then, only a new size in each frame. An agent draws all anew
//! for each size it hears of, so it hears of a few, and the last one is right.
use serde::Deserialize;

use super::{Window, expect_square, forget_sizes, launch, settle_sizes, sizes_sent};
use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::layout_change::expect_no_frame_hold;
use crate::locator::Find;
use crate::page::Page;
use crate::steps::set_timeout;

/// Pulls the edge out or in, a step in each frame.
#[track_caller]
fn drag_edge(page: &Page, from: (u32, u32), is_out: bool) {
    for step in 1..=40 {
        let (width, height) = (step * 8, step * 4);
        let size = if is_out {
            (from.0 + width, from.1 + height)
        } else {
            (from.0 - width, from.1 - height)
        };
        page.set_viewport_size(size.0, size.1);
        settle_frames(page, 1);
        // The first step often takes longer. Then a terminal has already begun to take its size when the page notices that this is a drag.
        if step == 1 {
            settle_frames(page, 2);
        }
    }
}

/// Has each terminal look at its size again.
#[track_caller]
fn ask_for_a_fit(page: &Page) {
    page.evaluate("() => { window.dispatchEvent(new Event('terminal-panel-resize')); }");
}

/// Waits until no terminal has a size to tell.
#[track_caller]
fn settle_fits(page: &Page) {
    poll(|| {
        forget_sizes(page);
        ask_for_a_fit(page);
        settle_frames(page, 3);
        sizes_sent(page).len()
    })
    .pauses(&[200])
    .timeout(10_000)
    .to_be(0);
}

/// Notes when the page gets another size, and how many sizes the core hears of while the page holds them back.
#[track_caller]
fn watch_drag(page: &Page) {
    page.evaluate(
        "() => {
          const gate = window.__kangenticTestModules.managerResizeGate;
          window.__drag = { steps: [], sentWhileHeld: 0 };
          window.addEventListener('resize', () => window.__drag.steps.push(Date.now()));
          const { sessions } = window.electronAPI;
          const { resize } = sessions;
          sessions.resize = (...given) => {
            if (gate.isManagerResizeInProgress()) window.__drag.sentWhileHeld += 1;
            return resize.apply(sessions, given);
          };
        }",
    );
}

/// How far the drag is for the core.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Drag {
    sent: usize,
    sent_while_held: usize,
    is_held: bool,
    /// In milliseconds, since the last step.
    idle: f64,
    /// A step that comes 150 ms after the one before it begins a new drag for the page. A slow computer makes several of one that way.
    /// 149 counts too, because the page reads its clock a moment later: one too many is no harm.
    drags: usize,
}

/// Waits until the drag is over for the core too, and all that was held back is sent.
#[track_caller]
fn settle_drag(page: &Page) -> Drag {
    let read = || -> Drag {
        page.read(
            "() => {
              const { steps, sentWhileHeld } = window.__drag;
              return {
                sent: window.electronAPI.sessions.__resizeCalls.length,
                sentWhileHeld,
                isHeld: window.__kangenticTestModules.managerResizeGate.isManagerResizeInProgress(),
                idle: Date.now() - (steps.at(-1) ?? Date.now()),
                drags: steps.filter((at, place) => place === 0 || at - steps[place - 1] >= 149).length,
              };
            }",
            (),
        )
    };
    let mut before = None;
    poll(|| {
        let drag = read();
        let is_quiet = !drag.is_held && drag.idle >= 500.0;
        let is_settled = is_quiet && drag.sent > 0 && before == Some(drag.sent);
        before = Some(drag.sent);
        is_settled
    })
    .pauses(&[250])
    .timeout(15_000)
    .to_be(true);
    read()
}

/// The size that was sent last is right: asked again, no terminal has another one. The one in the panel answers after 50 ms.
#[track_caller]
fn expect_final_size(page: &Page) {
    forget_sizes(page);
    ask_for_a_fit(page);
    let end = page.evaluate("() => performance.now() + 500");
    page.wait_for_function(
        "(end) => performance.now() >= end || window.electronAPI.sessions.__resizeCalls.length > 0",
        end,
        30_000,
    );
    assert_eq!(sizes_sent(page).len(), 0);
}

pub fn maximized_window() {
    set_timeout(45_000);
    let size = (1400, 900);
    let page = launch();
    page.set_viewport_size(size.0, size.1);
    let window = Window::open_on(page);
    let page = &window.page;
    window.wait_for_terminal();
    window.show_agent();
    window.button().click();
    expect_square(&window.frame());
    expect_no_frame_hold(page, 3_000);
    // What the terminal still sends for the large window must not count for the drag.
    settle_fits(page);
    forget_sizes(page);

    watch_drag(page);
    drag_edge(page, size, true);
    let drag = settle_drag(page);
    assert!(drag.sent > 0, "the agent never heard of the new size");
    assert_eq!(drag.sent_while_held, 0);
    // For each drag the first step, the one that was held back, and one more if the page drew the last step late.
    assert!(
        drag.sent <= 3 * drag.drags,
        "{} sizes in {} drags",
        drag.sent,
        drag.drags
    );
    expect_final_size(page);
}

pub fn panel_below() {
    set_timeout(45_000);
    let size = (1720, 1060);
    let page = launch();
    page.set_viewport_size(size.0, size.1);
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    expect(&page.get_by_test_id("task-detail-dialog")).to_have_count(0);
    expect(&page.locator(".xterm-screen"))
        .timeout(10_000)
        .to_have_count(1);
    settle_sizes(&page);

    watch_drag(&page);
    drag_edge(&page, size, false);
    let drag = settle_drag(&page);
    assert!(drag.sent > 0, "the agent never heard of the new size");
    expect_final_size(&page);
}
