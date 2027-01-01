//! The terminals on the screen as the dev tools see them, and a log of what happened to them.
//!
//! Both work only in a build for development. In any other, nothing is kept and every answer is empty.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use kangentic_shared_types::Number;
use serde::Serialize;
use serde_json::{Value, json};

use crate::js;
use crate::page::{Clock, Element};
use crate::registration::{Registration, Registry};
use crate::terminal::terminal_capture_registry::{ReadableTerminal, read_viewport_lines};

/// The log keeps this many events.
const TRACE_RING_SIZE: usize = 300;

/// One thing that happened to a terminal.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererTraceEvent {
    pub ts: i64,
    /// Always `renderer`. The terminal host logs events of its own beside these.
    pub source: &'static str,
    pub session_id: Option<String>,
    pub event: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<Value>,
}

/// The log of what happened to terminals.
pub struct TerminalTrace {
    is_dev: bool,
    clock: Rc<dyn Clock>,
    events: RefCell<VecDeque<RendererTraceEvent>>,
}

impl TerminalTrace {
    #[must_use]
    pub fn new(is_dev: bool, clock: Rc<dyn Clock>) -> Self {
        Self {
            is_dev,
            clock,
            events: RefCell::default(),
        }
    }

    /// Adds an event (`traceTerminalRenderer`).
    pub fn trace_terminal_renderer(&self, session_id: Option<&str>, event: &str) {
        self.add(session_id, event, || None);
    }

    /// Adds an event with details, which are worked out only when the log is on.
    pub fn trace_with(
        &self,
        session_id: Option<&str>,
        event: &str,
        detail: impl FnOnce() -> Value,
    ) {
        self.add(session_id, event, || Some(detail()));
    }

    fn add(&self, session_id: Option<&str>, event: &str, detail: impl FnOnce() -> Option<Value>) {
        if !self.is_dev {
            return;
        }
        let event = RendererTraceEvent {
            ts: self.clock.now(),
            source: "renderer",
            session_id: session_id.map(str::to_owned),
            event: event.to_owned(),
            detail: detail(),
        };
        let mut events = self.events.borrow_mut();
        events.push_back(event);
        if events.len() > TRACE_RING_SIZE {
            events.pop_front();
        }
    }

    /// The events, oldest first.
    #[must_use]
    pub fn read(&self) -> Vec<RendererTraceEvent> {
        self.events.borrow().iter().cloned().collect()
    }
}

/// A terminal on the screen.
pub trait MountedTerminal: ReadableTerminal {
    type Element: Element;
    /// `None` before the terminal is on the page.
    fn element(&self) -> Option<Self::Element>;
    fn focus(&self);
}

/// The part of the app a terminal is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TerminalSurface {
    BoardWindow,
    MonitorWindow,
    CommandWindow,
    BottomPanel,
    /// The original names it and never gives it.
    Detached,
    Unknown,
}

fn resolve_surface(element: Option<&impl Element>) -> TerminalSurface {
    const PLACES: [(&str, TerminalSurface); 4] = [
        ("#monitor-detail-layer-root", TerminalSurface::MonitorWindow),
        (
            "#command-terminal-layer-root",
            TerminalSurface::CommandWindow,
        ),
        ("#window-layer-root", TerminalSurface::BoardWindow),
        (
            "[data-testid=\"terminal-session-pane\"]",
            TerminalSurface::BottomPanel,
        ),
    ];
    let place = element.and_then(|element| {
        PLACES
            .iter()
            .find(|(selector, _)| element.closest(selector).is_some())
    });
    place.map_or(TerminalSurface::Unknown, |(_, surface)| *surface)
}

/// The rows a program scrolls, and how many the terminal has. All empty for a session with no terminal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ScrollRegion {
    pub top: Option<usize>,
    pub bottom: Option<usize>,
    pub rows: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TerminalRect {
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
}

/// One terminal's size in cells beside its size in pixels.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalGridReport {
    pub handle: String,
    pub session_id: Option<String>,
    pub surface: TerminalSurface,
    pub cols: usize,
    pub rows: usize,
    pub host_width: Option<Number>,
    pub host_height: Option<Number>,
    pub viewport_client_width: Option<Number>,
    pub viewport_offset_width: Option<Number>,
    pub screen_width: Option<Number>,
    pub screen_height: Option<Number>,
    /// How far the cells reach past the room for them. Above 0, columns are cut off.
    pub grid_overflow_px: Option<Number>,
    pub wrapped_lines: usize,
    pub non_empty_lines: usize,
    pub alt_screen: Option<bool>,
    pub scroll_region_top: Option<usize>,
    pub scroll_region_bottom: Option<usize>,
}

/// One terminal's text, row by row.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalGridRows {
    pub handle: String,
    pub session_id: Option<String>,
    pub surface: TerminalSurface,
    pub cols: usize,
    pub rows: usize,
    pub alt_screen: Option<bool>,
    pub scroll_region_top: Option<usize>,
    pub scroll_region_bottom: Option<usize>,
    pub cursor_row: Option<usize>,
    pub cursor_column: Option<usize>,
    pub viewport_rows: Vec<String>,
}

struct Registered<Terminal> {
    terminal: Rc<Terminal>,
    session_id: Option<String>,
}

impl<Terminal> Clone for Registered<Terminal> {
    fn clone(&self) -> Self {
        Self {
            terminal: Rc::clone(&self.terminal),
            session_id: self.session_id.clone(),
        }
    }
}

/// The terminals on the screen, in the order they came.
pub struct TerminalGrids<Terminal> {
    registered: Registry<Registered<Terminal>>,
    trace: Rc<TerminalTrace>,
}

impl<Terminal: MountedTerminal + 'static> TerminalGrids<Terminal> {
    #[must_use]
    pub fn new(trace: Rc<TerminalTrace>) -> Self {
        Self {
            registered: Registry::default(),
            trace,
        }
    }

    pub fn register(&self, terminal: Rc<Terminal>, session_id: Option<&str>) -> Registration {
        if !self.trace.is_dev {
            return Registration::default();
        }
        let session_id = session_id.map(str::to_owned);
        let key = self.registered.add(Registered {
            terminal: Rc::clone(&terminal),
            session_id: session_id.clone(),
        });
        self.trace.trace_with(session_id.as_deref(), "mount", || {
            json!({
                "handle": handle(key),
                "cols": terminal.columns(),
                "rows": terminal.rows(),
                "surface": resolve_surface(terminal.element().as_ref()),
            })
        });
        let (registered, trace) = (self.registered.clone(), Rc::clone(&self.trace));
        Registration::new(move || {
            trace.trace_with(
                session_id.as_deref(),
                "dispose",
                || json!({ "handle": handle(key) }),
            );
            registered.remove(key);
        })
    }

    fn of_session(&self, session_id: &str) -> impl Iterator<Item = (u64, Registered<Terminal>)> {
        let mut entries = self.registered.all();
        entries.retain(|(_, entry)| entry.session_id.as_deref() == Some(session_id));
        entries.into_iter()
    }

    #[must_use]
    pub fn read_session_scroll_region(&self, session_id: &str) -> ScrollRegion {
        let read = |(_, entry): (u64, Registered<Terminal>)| {
            let buffer = entry.terminal.buffer();
            ScrollRegion {
                top: buffer.and_then(|buffer| buffer.scroll_top),
                bottom: buffer.and_then(|buffer| buffer.scroll_bottom),
                rows: Some(entry.terminal.rows()),
            }
        };
        self.of_session(session_id)
            .next()
            .map(read)
            .unwrap_or_default()
    }

    /// The session whose terminal holds this element.
    #[must_use]
    pub fn session_id_of_terminal_target(
        &self,
        target: Option<&Terminal::Element>,
    ) -> Option<String> {
        let target = target?;
        self.registered.all().into_iter().find_map(|(_, entry)| {
            let session_id = entry.session_id.filter(|id| !id.is_empty())?;
            entry
                .terminal
                .element()?
                .contains(target)
                .then_some(session_id)
        })
    }

    /// Where the session's cells are in the window.
    #[must_use]
    pub fn read_session_terminal_rect(&self, session_id: &str) -> Option<TerminalRect> {
        self.of_session(session_id).find_map(|(_, entry)| {
            let rect = entry.terminal.element()?.query(".xterm-screen")?.rect();
            rect.has_area().then_some(TerminalRect {
                x: rect.left.into(),
                y: rect.top.into(),
                width: rect.width.into(),
                height: rect.height.into(),
            })
        })
    }

    /// Puts the focus in the session's terminal, and says whether it has one.
    pub fn focus_session_terminal_for_devtools(&self, session_id: &str) -> bool {
        let first = self.of_session(session_id).next();
        if let Some((_, entry)) = &first {
            entry.terminal.focus();
        }
        first.is_some()
    }

    #[must_use]
    pub fn read_terminal_grids(&self) -> Vec<TerminalGridReport> {
        let report = |(key, entry): (u64, Registered<Terminal>)| grid_report(key, entry);
        self.registered.all().into_iter().map(report).collect()
    }

    #[must_use]
    pub fn read_terminal_grid_rows(&self, session_id: &str) -> Vec<TerminalGridRows> {
        self.of_session(session_id)
            .map(|(key, entry)| {
                let Registered {
                    terminal,
                    session_id,
                } = entry;
                let buffer = terminal.buffer();
                let lines = read_viewport_lines(terminal.as_ref()).unwrap_or_default();
                TerminalGridRows {
                    handle: handle(key),
                    session_id,
                    surface: resolve_surface(terminal.element().as_ref()),
                    cols: terminal.columns(),
                    rows: terminal.rows(),
                    alt_screen: buffer.map(|buffer| buffer.is_alternate),
                    scroll_region_top: buffer.and_then(|buffer| buffer.scroll_top),
                    scroll_region_bottom: buffer.and_then(|buffer| buffer.scroll_bottom),
                    cursor_row: buffer.map(|buffer| buffer.cursor_row),
                    cursor_column: buffer.map(|buffer| buffer.cursor_column),
                    viewport_rows: lines
                        .iter()
                        .map(|line| line.trim_end_matches(js::is_space).to_owned())
                        .collect(),
                }
            })
            .collect()
    }
}

fn handle(key: u64) -> String {
    format!("term-{key}")
}

fn grid_report<Terminal: MountedTerminal>(
    key: u64,
    entry: Registered<Terminal>,
) -> TerminalGridReport {
    let Registered {
        terminal,
        session_id,
    } = entry;
    let element = terminal.element();
    let inside = |selector| element.as_ref()?.query(selector);
    let host = element
        .as_ref()
        .and_then(Element::parent)
        .map(|host| host.rect());
    let viewport = inside(".xterm-viewport");
    let screen = inside(".xterm-screen").map(|screen| screen.rect());
    let viewport_client_width = viewport.as_ref().map(Element::client_width);
    let buffer = terminal.buffer();
    let columns = terminal.columns();
    let lines =
        (0..buffer.map_or(0, |buffer| buffer.length)).filter_map(|row| terminal.line(row, columns));
    let pixels = |size: f64| Number::new(js::round(size));
    let (mut wrapped_lines, mut non_empty_lines) = (0, 0);
    for line in lines {
        wrapped_lines += usize::from(line.is_wrapped);
        non_empty_lines += usize::from(!js::trim(&line.text).is_empty());
    }
    TerminalGridReport {
        handle: handle(key),
        session_id,
        surface: resolve_surface(element.as_ref()),
        cols: columns,
        rows: terminal.rows(),
        host_width: host.map(|host| pixels(host.width)),
        host_height: host.map(|host| pixels(host.height)),
        viewport_client_width: viewport_client_width.map(Number::new),
        viewport_offset_width: viewport
            .as_ref()
            .map(Element::offset_width)
            .map(Number::new),
        screen_width: screen.map(|screen| pixels(screen.width)),
        screen_height: screen.map(|screen| pixels(screen.height)),
        grid_overflow_px: screen
            .zip(viewport_client_width)
            .map(|(screen, viewport)| pixels(screen.width - viewport)),
        wrapped_lines,
        non_empty_lines,
        alt_screen: buffer.map(|buffer| buffer.is_alternate),
        scroll_region_top: buffer.and_then(|buffer| buffer.scroll_top),
        scroll_region_bottom: buffer.and_then(|buffer| buffer.scroll_bottom),
    }
}
