//! The user lets go of an edge, and the window that is dragged never hears of it. The drag has to end all the same. Else no terminal takes
//! a new size any more, because all of them wait for the end of the drag.
use serde::Deserialize;
use serde_json::json;

use super::hold::expect_change_of_the_overlay;
use super::{EDIT_TASK, OVERLAY, Window, sizes_sent, tile};
use crate::app::page_now;
use crate::board::open_also;
use crate::expect::{expect, poll};
use crate::layout_change::{is_manager_resize_gate_open, read_terminal_trace};
use crate::locator::Find;
use crate::one_agent::SESSION;
use crate::page::Page;
use crate::values::assert_matches;

const RIGHT_EDGE: &str = r#"[data-testid="footprint-resizer-right"]"#;

/// Drags from the middle of this edge to the side.
#[track_caller]
fn drag_edge(page: &Page, edge: &str, by: f64) {
    let (x, y) = page.locator(edge).bounding_box().middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + by, y, 3);
    page.mouse_up();
}

pub fn next_maximize_fits() {
    let window = Window::open();
    let page = &window.page;
    window.wait_for_terminal();
    window.show_agent();
    let mut before = None;
    poll(|| {
        let count = sizes_sent(page).len();
        let is_settled = count > 0 && before == Some(count);
        before = Some(count);
        is_settled
    })
    .pauses(&[300])
    .timeout(10_000)
    .to_be(true);
    // The widest that the terminal of this window was told since so many sizes.
    let widest_since = |count: usize| {
        let sent = sizes_sent(page);
        let ours = sent.iter().skip(count).filter(|(id, _)| id == SESSION);
        ours.map(|(_, columns)| *columns).max().unwrap_or_default()
    };
    let sent = sizes_sent(page);
    let last = sent.iter().rfind(|(id, _)| id == SESSION);
    let columns = last.map(|(_, columns)| *columns).unwrap_or_default();
    assert!(columns > 0, "the terminal has no width");

    // Presses the right edge and drags it in, and then the browser no longer tells the window of the mouse.
    let id = window.id();
    page.evaluate_with(
        r#"(id) => {
          const edge = document.querySelector(`[data-testid="window-resize-${id}-e"]`);
          const frame = document.querySelector(`[data-testid="window-frame-${id}"]`);
          const box = edge.getBoundingClientRect();
          const x = box.left + box.width / 2;
          const y = box.top + box.height / 2;
          const event = { bubbles: true, cancelable: true, composed: true, pointerId: 1, pointerType: 'mouse', isPrimary: true };
          edge.dispatchEvent(new PointerEvent('pointerdown', { ...event, button: 0, buttons: 1, clientX: x, clientY: y }));
          frame.dispatchEvent(new PointerEvent('pointermove', { ...event, button: -1, buttons: 1, clientX: x - 40, clientY: y }));
          if (frame.hasPointerCapture(1)) frame.releasePointerCapture(1);
        }"#,
        &id,
    );
    let is_dragging = || is_manager_resize_gate_open(page);
    assert!(is_dragging(), "the drag has not begun");
    // The mouse moves with no button down.
    page.mouse_move(20.0, 20.0);
    poll(is_dragging).to_be(false);

    // The next drag must not take the place of one that is still open.
    drag_edge(
        page,
        &format!(r#"[data-testid="window-resize-{id}-e"]"#),
        -30.0,
    );
    let count = sizes_sent(page).len();
    window.button().click();
    poll(|| widest_since(count)).until(|widest| *widest > columns);
}

/// Where a group of tiled windows is, as parts of the area.
#[derive(Deserialize)]
struct Place {
    x: f64,
    w: f64,
}

pub fn edge_of_a_group() {
    let window = Window::open();
    let page = &window.page;
    expect(&window.dialog()).to_have_count(1);
    // The first window covers the card of the second task.
    open_also(page, EDIT_TASK);
    expect(&window.dialog()).to_have_count(2);
    tile(page);
    // There is room at the right to grow.
    page.evaluate(
        "() => {
          window.__zustandStores.window.getState().setTileTreeRect({ x: 0.1, y: 0.1, w: 0.7, h: 0.8 });
        }",
    );
    let place = || -> Place {
        page.read(
            "() => window.__zustandStores.window.getState().tileTreeRect",
            (),
        )
    };
    poll(|| (place().w - 0.7).abs() < 0.001).to_be(true);
    let before = place();
    let width = page.locator(OVERLAY).bounding_box().width;
    assert!(width > 0.0, "{width}");

    let (x, y) = page.locator(RIGHT_EDGE).bounding_box().middle();
    page.mouse_move(x, y);
    let since = page_now();
    // By the real mouse, so that the browser knows that a button is down. It moves the mouse by itself when the layout changes.
    page.mouse_down();
    page.mouse_move_in(x + 120.0, y, 4);
    page.locator(RIGHT_EDGE)
        .evaluate("(edge) => { if (edge.hasPointerCapture(1)) edge.releasePointerCapture(1); }");
    let is_dragging = || is_manager_resize_gate_open(page);
    poll(is_dragging).to_be(true);
    // The group takes its new place only at the end.
    let moved = (place().w - before.w).abs();
    assert!(moved < 0.001, "{moved}");

    // It lets go far away from the edge.
    page.mouse_move(20.0, 20.0);
    page.mouse_up();
    poll(is_dragging).to_be(false);
    let ended = read_terminal_trace(page, since, &["manager-resize-abandoned"]);
    assert_eq!(ended.len(), 1);
    assert_matches(&ended[0].detail, &json!({ "owner": "footprint-edge" }));
    let dragged = place();
    let missed = (dragged.w - (before.w + 120.0 / width)).abs();
    assert!(missed < 0.005, "{missed}");
    let moved = (dragged.x - before.x).abs();
    assert!(moved < 0.001, "{moved}");
    expect_change_of_the_overlay(&window, since);

    // The edge is free for the next drag.
    drag_edge(page, RIGHT_EDGE, 60.0);
    poll(|| place().w).until(|w| *w > dragged.w + 0.02);
}
