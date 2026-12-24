//! The dev tools' view of the terminals. The recorder builds the originals with development off, where every
//! one of these answers is empty, and the original has no test. So the values here come from reading
//! `src/renderer/utils/terminal-grid-registry.ts`.

use std::rc::Rc;

use kangentic_ui_helpers_board::page::Element;
use kangentic_ui_helpers_board::terminal_capture_registry::{ReadableTerminal, TerminalBuffer, TerminalLine};
use kangentic_ui_helpers_board::terminal_grid_registry::*;
use serde_json::{Value, json};

use crate::fake_page::{FakeElement, FakePage};
use crate::fakes::FakeClock;

struct Terminal {
    element: Option<FakeElement>,
    lines: Vec<(&'static str, bool)>,
    is_gone: bool,
}

impl ReadableTerminal for Terminal {
    fn columns(&self) -> usize {
        5
    }
    fn rows(&self) -> usize {
        3
    }
    fn buffer(&self) -> Option<TerminalBuffer> {
        (!self.is_gone).then_some(TerminalBuffer {
            length: self.lines.len(),
            viewport_row: 1,
            is_alternate: true,
            cursor_row: 2,
            cursor_column: 4,
            scroll_top: Some(0),
            scroll_bottom: None,
        })
    }
    fn line(&self, row: usize, columns: usize) -> Option<TerminalLine> {
        let (text, is_wrapped) = self.lines.get(row)?;
        Some(TerminalLine {
            text: text.chars().take(columns).collect(),
            is_wrapped: *is_wrapped,
        })
    }
}

impl MountedTerminal for Terminal {
    type Element = FakeElement;
    fn element(&self) -> Option<FakeElement> {
        self.element.clone()
    }
    fn focus(&self) {
        self.element.as_ref().unwrap().focus();
    }
}

fn page() -> FakePage {
    FakePage::new(json!({ "nodes": [
        { "id": "layer", "tag": "DIV", "matches": ["#window-layer-root"], "rect": [0, 0, 100.5, 60.4] },
        { "id": "first", "tag": "DIV", "parent": "layer", "matches": [".xterm"] },
        { "id": "first-viewport", "tag": "DIV", "parent": "first", "matches": [".xterm-viewport"], "rect": [0, 0, 100, 50] },
        { "id": "first-screen", "tag": "DIV", "parent": "first", "matches": [".xterm-screen"], "rect": [3, 4, 95.6, 48.2] },
        { "id": "panel", "tag": "DIV", "matches": ["[data-testid=\"terminal-session-pane\"]"] },
        { "id": "second", "tag": "DIV", "parent": "panel" },
        { "id": "second-screen", "tag": "DIV", "parent": "second", "matches": [".xterm-screen"] },
    ] }))
}

fn terminal(page: &FakePage, id: Option<&str>) -> Rc<Terminal> {
    Rc::new(Terminal {
        element: page.find(id),
        lines: vec![
            ("zero", false),
            ("one   more", true),
            ("   ", false),
            ("two \u{a0}", false),
        ],
        is_gone: false,
    })
}

fn trace(is_dev: bool) -> (Rc<TerminalTrace>, Rc<FakeClock>) {
    let clock = Rc::new(FakeClock::default());
    clock.0.set(1000);
    (
        Rc::new(TerminalTrace::new(is_dev, Rc::<FakeClock>::clone(&clock))),
        clock,
    )
}

fn as_json(value: impl serde::Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

#[test]
fn reports_each_terminal() {
    let page = page();
    let grids = TerminalGrids::new(trace(true).0);
    let _first = grids.register(terminal(&page, Some("first")), Some("one"));
    let _unmounted = grids.register(terminal(&page, None), None);
    let gone = Terminal {
        element: page.find(Some("second")),
        lines: vec![("text", true)],
        is_gone: true,
    };
    let _gone = grids.register(Rc::new(gone), Some("two"));

    assert_eq!(
        as_json(grids.read_terminal_grids()),
        json!([
            {
                "handle": "term-1", "sessionId": "one", "surface": "board-window", "cols": 5, "rows": 3,
                "hostWidth": 101.0, "hostHeight": 60.0, "viewportClientWidth": 90.0, "viewportOffsetWidth": 100.0,
                "screenWidth": 96.0, "screenHeight": 48.0, "gridOverflowPx": 6.0, "wrappedLines": 1, "nonEmptyLines": 3,
                "altScreen": true, "scrollRegionTop": 0, "scrollRegionBottom": null,
            },
            {
                "handle": "term-2", "sessionId": null, "surface": "unknown", "cols": 5, "rows": 3,
                "hostWidth": null, "hostHeight": null, "viewportClientWidth": null, "viewportOffsetWidth": null,
                "screenWidth": null, "screenHeight": null, "gridOverflowPx": null, "wrappedLines": 1, "nonEmptyLines": 3,
                "altScreen": true, "scrollRegionTop": 0, "scrollRegionBottom": null,
            },
            {
                "handle": "term-3", "sessionId": "two", "surface": "bottom-panel", "cols": 5, "rows": 3,
                "hostWidth": 0.0, "hostHeight": 0.0, "viewportClientWidth": null, "viewportOffsetWidth": null,
                "screenWidth": 0.0, "screenHeight": 0.0, "gridOverflowPx": null, "wrappedLines": 0, "nonEmptyLines": 0,
                "altScreen": null, "scrollRegionTop": null, "scrollRegionBottom": null,
            },
        ])
    );
    assert_eq!(
        as_json(grids.read_terminal_grid_rows("one")),
        json!([{
            "handle": "term-1", "sessionId": "one", "surface": "board-window", "cols": 5, "rows": 3, "altScreen": true,
            "scrollRegionTop": 0, "scrollRegionBottom": null, "cursorRow": 2, "cursorColumn": 4,
            "viewportRows": ["one", "", "two"],
        }])
    );
    assert_eq!(
        as_json(grids.read_terminal_grid_rows("two"))[0]["viewportRows"],
        json!([])
    );
}

#[test]
fn finds_a_session_by_its_terminal() {
    let page = page();
    let grids = TerminalGrids::new(trace(true).0);
    // The second terminal of a session counts when the first has nothing to show.
    let _hidden = grids.register(terminal(&page, Some("second")), Some("one"));
    let first = grids.register(terminal(&page, Some("first")), Some("one"));

    let rect = as_json(grids.read_session_terminal_rect("one"));
    assert_eq!(rect, json!({ "x": 3.0, "y": 4.0, "width": 95.6, "height": 48.2 }));
    assert_eq!(grids.read_session_terminal_rect("two"), None);

    let holder = |id| grids.session_id_of_terminal_target(page.find(Some(id)).as_ref());
    assert_eq!(holder("first-screen").as_deref(), Some("one"));
    assert_eq!(holder("layer"), None);
    assert_eq!(grids.session_id_of_terminal_target(None), None);

    let region = |top, bottom, rows| ScrollRegion { top, bottom, rows };
    assert_eq!(
        grids.read_session_scroll_region("one"),
        region(Some(0), None, Some(3))
    );
    assert_eq!(grids.read_session_scroll_region("two"), region(None, None, None));

    assert!(grids.focus_session_terminal_for_devtools("one"));
    assert!(!grids.focus_session_terminal_for_devtools("two"));
    assert_eq!(page.log(), [json!(["focus", "second"])]);

    drop(first);
    assert_eq!(holder("first-screen"), None);
}

#[test]
fn logs_a_terminal_that_comes_and_goes() {
    let page = page();
    let (trace, clock) = trace(true);
    let grids = TerminalGrids::new(Rc::clone(&trace));
    let registration = grids.register(terminal(&page, Some("first")), Some("one"));
    clock.0.set(2000);
    drop(registration);
    trace.trace_terminal_renderer(None, "plain");
    assert_eq!(
        as_json(trace.read()),
        json!([
            { "ts": 1000, "source": "renderer", "sessionId": "one", "event": "mount",
              "detail": { "handle": "term-1", "cols": 5, "rows": 3, "surface": "board-window" } },
            { "ts": 2000, "source": "renderer", "sessionId": "one", "event": "dispose", "detail": { "handle": "term-1" } },
            { "ts": 2000, "source": "renderer", "sessionId": null, "event": "plain" },
        ])
    );
    for count in 0..300 {
        trace.trace_with(None, "many", || json!({ "count": count }));
    }
    let events = trace.read();
    assert_eq!(events.len(), 300);
    assert_eq!(events[0].detail, Some(json!({ "count": 0 })));
}

#[test]
fn keeps_nothing_outside_development() {
    let page = page();
    let (trace, _) = trace(false);
    let grids = TerminalGrids::new(Rc::clone(&trace));
    let _registration = grids.register(terminal(&page, Some("first")), Some("one"));
    trace.trace_with(None, "never", || panic!("nobody reads these details"));
    assert!(trace.read().is_empty());
    assert!(grids.read_terminal_grids().is_empty());
    assert!(!grids.focus_session_terminal_for_devtools("one"));
}
