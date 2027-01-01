//! The dev tools' view of the terminals.
//!
//! The recorder builds the originals with development off, where nothing is logged and no terminal registers.
//! It puts the terminals in the original's list itself, so what the list answers is recorded. The log has no
//! such way in, so the values of the tests about it come from reading
//! `src/renderer/utils/terminal-grid-registry.ts` and `focused-terminals.ts`.

use std::rc::Rc;

use indexmap::IndexSet;
use kangentic_ui_utils_board::page::Element;
use kangentic_ui_utils_board::terminal::focused_terminals::FocusedTerminals;
use kangentic_ui_utils_board::terminal::terminal_capture_registry::{
    ReadableTerminal, TerminalBuffer, TerminalLine,
};
use kangentic_ui_utils_board::terminal::terminal_grid_registry::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::check;
use crate::fake_page::{FakeElement, FakePage};
use crate::fakes::FakeClock;

/// A terminal as the recording has it.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Given {
    session_id: Option<String>,
    element: Option<String>,
    cols: usize,
    rows: usize,
    lines: Vec<Option<(String, bool)>>,
    viewport_row: usize,
    is_alternate: bool,
    scroll: Option<(usize, usize)>,
    is_gone: bool,
}

struct Terminal {
    given: Given,
    element: Option<FakeElement>,
}

impl ReadableTerminal for Terminal {
    fn columns(&self) -> usize {
        self.given.cols
    }
    fn rows(&self) -> usize {
        self.given.rows
    }
    fn buffer(&self) -> Option<TerminalBuffer> {
        (!self.given.is_gone).then_some(TerminalBuffer {
            length: self.given.lines.len(),
            viewport_row: self.given.viewport_row,
            is_alternate: self.given.is_alternate,
            cursor_row: 2,
            cursor_column: 4,
            scroll_top: self.given.scroll.map(|(top, _)| top),
            scroll_bottom: self.given.scroll.map(|(_, bottom)| bottom),
        })
    }
    fn line(&self, row: usize, columns: usize) -> Option<TerminalLine> {
        let (text, is_wrapped) = self.given.lines.get(row)?.as_ref()?;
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

fn mounted(page: &FakePage, given: Given) -> Rc<Terminal> {
    let element = page.find(given.element.as_deref());
    Rc::new(Terminal { given, element })
}

fn trace(is_dev: bool) -> (Rc<TerminalTrace>, Rc<FakeClock>) {
    let clock = Rc::new(FakeClock::default());
    clock.0.set(1000);
    (
        Rc::new(TerminalTrace::new(is_dev, Rc::<FakeClock>::clone(&clock))),
        clock,
    )
}

#[test]
fn reads_the_terminals() {
    check("terminal-grids", |case| {
        let page = FakePage::new(case.argument(0));
        let grids = TerminalGrids::new(trace(true).0);
        let register = |given: Given| {
            let session_id = given.session_id.clone();
            grids.register(mounted(&page, given), session_id.as_deref())
        };
        let _registrations: Vec<_> = case
            .argument::<Vec<Given>>(1)
            .into_iter()
            .map(register)
            .collect();
        let sessions: Vec<String> = case.argument(2);
        let targets: Vec<Option<String>> = case.argument(3);
        let rows = sessions.iter().map(|id| grids.read_terminal_grid_rows(id));
        let regions = sessions
            .iter()
            .map(|id| grids.read_session_scroll_region(id));
        let rects = sessions
            .iter()
            .map(|id| grids.read_session_terminal_rect(id));
        let holders = targets
            .iter()
            .map(|id| grids.session_id_of_terminal_target(page.find(id.as_deref()).as_ref()));
        json!([
            grids.read_terminal_grids(),
            rows.collect::<Vec<_>>(),
            regions.collect::<Vec<_>>(),
            rects.collect::<Vec<_>>(),
            holders.collect::<Vec<_>>(),
        ])
    });
}

fn page() -> FakePage {
    FakePage::new(json!({ "nodes": [
        { "id": "layer", "tag": "DIV", "matches": ["#window-layer-root"] },
        { "id": "first", "tag": "DIV", "parent": "layer" },
        { "id": "second", "tag": "DIV" },
    ] }))
}

fn terminal(page: &FakePage, element: &str) -> Rc<Terminal> {
    let given = Given {
        element: Some(element.to_owned()),
        cols: 5,
        rows: 3,
        ..Given::default()
    };
    mounted(page, given)
}

fn as_json(value: impl serde::Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

#[test]
fn focuses_the_first_terminal_of_a_session() {
    let page = page();
    let grids = TerminalGrids::new(trace(true).0);
    let second = grids.register(terminal(&page, "second"), Some("one"));
    let _first = grids.register(terminal(&page, "first"), Some("one"));
    assert!(grids.focus_session_terminal_for_devtools("one"));
    assert!(!grids.focus_session_terminal_for_devtools("two"));
    drop(second);
    assert!(grids.focus_session_terminal_for_devtools("one"));
    assert_eq!(
        page.log(),
        [json!(["focus", "second"]), json!(["focus", "first"])]
    );
}

#[test]
fn logs_a_terminal_that_comes_and_goes() {
    let page = page();
    let (trace, clock) = trace(true);
    let grids = TerminalGrids::new(Rc::clone(&trace));
    let registration = grids.register(terminal(&page, "first"), Some("one"));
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
fn logs_which_terminals_leave_and_come_into_view() {
    let (trace, _) = trace(true);
    let terminals = FocusedTerminals::new(Rc::clone(&trace));
    let sync = |ids: &[&str]| {
        terminals.sync(
            &ids.iter()
                .map(|id| (*id).to_owned())
                .collect::<IndexSet<_>>(),
        )
    };
    sync(&["a", "b"]);
    sync(&["c", "b"]);
    let events = trace.read();
    let events: Vec<_> = events
        .iter()
        .map(|event| (event.event.as_str(), event.session_id.as_deref().unwrap()))
        .collect();
    let expected = [
        ("terminal-refocus", "a"),
        ("terminal-refocus", "b"),
        ("terminal-unfocus", "a"),
        ("terminal-refocus", "c"),
    ];
    assert_eq!(events, expected);
}

#[test]
fn keeps_nothing_outside_development() {
    let page = page();
    let (trace, _) = trace(false);
    let grids = TerminalGrids::new(Rc::clone(&trace));
    let _registration = grids.register(terminal(&page, "first"), Some("one"));
    trace.trace_with(None, "never", || panic!("nobody reads these details"));
    assert!(trace.read().is_empty());
    assert!(grids.read_terminal_grids().is_empty());
    assert!(!grids.focus_session_terminal_for_devtools("one"));
}
