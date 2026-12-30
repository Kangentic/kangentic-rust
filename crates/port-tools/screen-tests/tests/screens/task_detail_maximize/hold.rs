//! When a terminal holds its last frame while its size changes, what ends that, and what becomes of the output that comes meanwhile.
use serde::Deserialize;
use serde_json::{Value, json};

use super::{OVERLAY, Window, expect_square, launch, settle_sizes, sizes_sent};
use crate::app::{page_now, settle_frames};
use crate::expect::{expect, poll};
use crate::layout_change::{
    expect_no_frame_hold, expect_no_frame_hold_recovery, read_terminal_trace,
};
use crate::locator::Find;
use crate::one_agent::SESSION;
use crate::steps::set_timeout;
use crate::values::assert_matches;

/// The only case with animations.
pub fn fades_in() {
    set_timeout(45_000);
    let window = Window::open_still();
    let page = &window.page;
    window.have_full_screen_agent();
    page.evaluate("() => { document.documentElement.classList.remove('no-motion'); }");
    // Keeps the animations that the terminal's text has when the hold ends. It must not wait for that here: the click comes later.
    let watch = || {
        page.evaluate(
            r#"() => {
              window.__atTheEnd = new Promise((resolve) => {
                let hasHeld = false;
                window.__watchHold((isHolding, observer) => {
                  hasHeld ||= isHolding;
                  if (isHolding || !hasHeld) return;
                  observer.disconnect();
                  const text = document.querySelector('[data-testid="task-detail-dialog"] .xterm-screen');
                  resolve((text?.getAnimations() ?? []).map(({ effect }) => ({
                    duration: Number(effect.getTiming().duration),
                    isFade: 'opacity' in (effect.getKeyframes()[0] ?? {}),
                  })));
                });
              });
            }"#,
        )
    };
    let at_the_end = || page.evaluate("() => window.__atTheEnd");

    watch();
    window.button().click();
    assert_eq!(at_the_end(), json!([{ "duration": 80, "isFade": true }]));
    expect_no_frame_hold(page, 3_000);
    // Else this fade would be taken for one of the way back.
    poll(|| {
        page.evaluate(
            r#"() => document.querySelector('[data-testid="task-detail-dialog"] .xterm-screen')?.getAnimations().length ?? 0"#,
        )
    })
    .timeout(3_000)
    .to_be(0);

    watch();
    window.button().click();
    assert_eq!(at_the_end(), json!([]));
}

/// How long the terminal held its frame, and how many lines the agent had sent when that began and ended.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Held {
    milliseconds: f64,
    sent_before: u32,
    sent: u32,
}

/// The number of a line that says `stream 12`.
fn line_number(row: &str) -> Option<u32> {
    let rest = row.strip_prefix("stream ")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The terminal keeps the output back while it holds its frame. An agent that never pauses must not make it hold for ever, and nothing that
/// was kept back may be lost.
pub fn endless_output() {
    set_timeout(45_000);
    let window = Window::open_still();
    let page = &window.page;
    // How many lines it sends in that time depends on the computer, so it counts them, and stops a few lines after the hold.
    let lines_after = 5;
    page.evaluate_with(
        r"([session, linesAfter]) => {
          window.__sent = 0;
          window.__sentAtTheEnd = null;
          const timer = setInterval(() => {
            if (window.__sentAtTheEnd !== null && window.__sent >= window.__sentAtTheEnd + linesAfter) {
              clearInterval(timer);
              return;
            }
            window.__sent += 1;
            window.__mockFireSessionData(session, `stream ${window.__sent}\r\n`);
          }, 10);
        }",
        json!([SESSION, lines_after]),
    );
    let since = page_now();
    let held: Held = page.read(
        r#"() => new Promise((resolve) => {
          let start = null;
          window.__watchHold((isHolding) => {
            if (isHolding) {
              start ??= { at: performance.now(), sent: window.__sent };
            } else if (start && window.__sentAtTheEnd === null) {
              window.__sentAtTheEnd = window.__sent;
              resolve({ milliseconds: performance.now() - start.at, sentBefore: start.sent, sent: window.__sent });
            }
          });
          document.querySelector('[data-testid="task-detail-maximize"]').click();
        })"#,
        (),
    );
    // The app gives up the wait after 500 ms.
    let milliseconds = held.milliseconds;
    assert!(milliseconds >= 450.0, "{milliseconds}");
    assert!(milliseconds <= 2_000.0, "{milliseconds}");
    assert!(held.sent > held.sent_before, "nothing was kept back");
    expect_no_frame_hold_recovery(page, since);

    let sent = held.sent + lines_after;
    let read = || {
        let grid = window.grid();
        let rows = grid.as_ref().map(|grid| grid.viewport_rows.as_slice());
        let lines: Vec<u32> = rows
            .unwrap_or_default()
            .iter()
            .filter_map(|row| line_number(row))
            .collect();
        (lines, grid.and_then(|grid| grid.cursor_row))
    };
    poll(|| read().0.last().copied())
        .timeout(3_000)
        .to_be(Some(sent));
    let (lines, cursor) = read();
    let Some(cursor) = cursor else {
        panic!("the terminal has no cursor");
    };
    // Each row above the cursor is a line of it, or all lines are there.
    assert_eq!(lines.len(), cursor.min(sent as usize), "{lines:?}");
    // They go back to what was kept back, and none is missing or in another place.
    let first = lines.first();
    assert!(
        first.is_some_and(|first| *first <= held.sent),
        "{first:?} of {}",
        held.sent
    );
    let is_complete = lines.windows(2).all(|pair| pair[1] == pair[0] + 1);
    assert!(is_complete, "{lines:?}");
}

/// The core does not take the size, so no new frame of the agent comes for it. The terminal must not wait for one.
#[track_caller]
fn ends_at_the_answer(answer: Value) {
    set_timeout(45_000);
    let window = Window::open_still();
    let page = &window.page;
    page.evaluate_with(
        "(answer) => { window.__mockResizeResult = answer; }",
        answer,
    );
    let since = page_now();
    window.button().click();

    let ended = || read_terminal_trace(page, since, &["repaint-wait-settled"]);
    poll(|| ended().len()).until(|count| *count > 0);
    assert_eq!(ended()[0].detail["reason"], "released");
    expect_no_frame_hold(page, 3_000);
    expect_no_frame_hold_recovery(page, since);
}

pub fn size_refused() {
    ends_at_the_answer(json!({ "colsChanged": false, "refused": true }));
}

pub fn another_size_kept() {
    ends_at_the_answer(json!({ "colsChanged": false, "held": { "cols": 60, "rows": 20 } }));
}

/// The core tells all pages of each new size. A terminal that has another one says so, and during a hold that would be the old one.
pub fn echo_is_skipped() {
    set_timeout(45_000);
    let window = Window::open_still();
    let page = &window.page;
    // The core tells a wrong size at the very moment the terminal sends its own.
    page.evaluate_with(
        "(session) => {
          window.__wasHeld = null;
          const { sessions } = window.electronAPI;
          const { resize } = sessions;
          sessions.resize = (id, cols, rows) => {
            if (id === session && window.__wasHeld === null) {
              window.__wasHeld = window.__isHolding();
              window.__mockFirePtyResized(id, cols + 7, rows, 'desktop');
            }
            return resize(id, cols, rows);
          };
        }",
        SESSION,
    );
    let since = page_now();
    window.button().click();
    expect_no_frame_hold(page, 3_000);

    // Without this nothing below would say anything.
    assert_eq!(page.evaluate("() => window.__wasHeld"), true);
    let echoes = read_terminal_trace(page, since, &["pty-resize-echo"]);
    assert_eq!(echoes.len(), 1);
    assert_matches(
        &echoes[0].detail,
        &json!({ "action": "skip", "reason": "frame-hold" }),
    );
    // A terminal says its size again after 150 ms.
    settle_frames(page, 30);
    let again = read_terminal_trace(page, since, &["echo-reassert", "echo-reassert-deferred"]);
    assert!(again.is_empty(), "{again:?}");
    window.expect_one_size(since);
    expect_no_frame_hold_recovery(page, since);
}

pub fn dropped_at_the_edge() {
    set_timeout(45_000);
    let window = Window::open_still();
    let page = &window.page;
    let id = window.id();
    let state = || {
        page.evaluate_with(
            "(id) => window.__zustandStores.window.getState().windows[id]?.state ?? 'gone'",
            &id,
        )
    };
    assert_eq!(state(), "floating");
    let overlay = page.locator(OVERLAY).bounding_box();
    // The title itself, because the middle of the bar can have a button.
    let title = window
        .frame()
        .get_by_test_id("task-detail-titlebar")
        .get_by_test_id("task-title-text")
        .bounding_box();
    // Keeps each hold from now on, and whether it is over.
    page.evaluate(
        "() => {
          window.__holds = [];
          window.__watchHold((isHolding) => {
            const last = window.__holds.at(-1);
            if (isHolding && (!last || last.isOver)) window.__holds.push({ isOver: false });
            if (!isHolding && last) last.isOver = true;
          });
        }",
    );
    let since = page_now();

    let (x, y) = title.middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(overlay.x + 2.0, overlay.middle().1, 14);
    page.mouse_up();
    poll(state).to_be("snapped");
    expect_change_of_the_overlay(&window, since);
    poll(|| page.read::<usize>("() => window.__holds.length", ())).until(|count| *count > 0);
    expect_no_frame_hold(page, 3_000);
    let are_over = page.evaluate("() => window.__holds.every((hold) => hold.isOver)");
    assert_eq!(are_over, true);
    expect_no_frame_hold_recovery(page, since);
}

/// The windows changed as one step, for which all terminals hold their frames.
#[track_caller]
pub(super) fn expect_change_of_the_overlay(window: &Window, since: i64) {
    let changes = read_terminal_trace(&window.page, since, &["layout-landing-begin"]);
    let wanted = json!({ "scope": "window-overlay" });
    assert!(
        changes.iter().any(|change| change.detail == wanted),
        "{changes:?}"
    );
}

/// The window grows, and its terminal takes the new size at once, without holding a frame.
#[track_caller]
fn expect_no_hold_on_maximize(window: &Window) {
    let page = &window.page;
    page.evaluate(
        "() => {
          window.__hasHeld = false;
          window.__watchHold((isHolding) => { window.__hasHeld ||= isHolding; });
        }",
    );
    let since = page_now();
    window.button().click();
    poll(|| sizes_sent(page).len()).until(|count| *count > 0);
    // A hold would begin some frames after the size.
    settle_frames(page, 30);
    assert_eq!(page.evaluate("() => window.__hasHeld"), false);
    let holds = read_terminal_trace(page, since, &["frame-hold"]);
    assert!(holds.is_empty(), "{holds:?}");
    expect_square(&window.frame());
}

pub fn nothing_to_hold_yet() {
    set_timeout(45_000);
    let window = Window::open();
    window.wait_for_terminal();
    expect(&window.cover()).to_be_visible();
    settle_sizes(&window.page);
    expect_no_hold_on_maximize(&window);
}

pub fn still_loads_its_text() {
    set_timeout(45_000);
    let page = launch();
    // The earlier text of the terminal never arrives.
    page.evaluate_with(
        "(session) => { window.__mockScrollbackGate = { [session]: new Promise(() => {}) }; }",
        SESSION,
    );
    let window = Window::open_on(page);
    let page = &window.page;
    window.wait_for_terminal();
    window.show_agent();
    poll(|| page.evaluate("() => (window.__mockScrollbackCalls ?? []).some((call) => call.gated)"))
        .to_be(true);
    settle_sizes(page);
    expect_no_hold_on_maximize(&window);
}
