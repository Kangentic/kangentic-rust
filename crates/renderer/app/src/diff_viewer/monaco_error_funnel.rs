//! Where a diff viewer hands an error it caught in one of its own listeners.
//!
//! One error is reported as handled, with what every open viewer shows at that moment. A few are known to change
//! nothing and are dropped. Every other one is shown as an error that nobody caught.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::benign_renderer_errors::is_benign_renderer_error;
use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts,
};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_utils_board::page::Clock;
use serde_json::{Value, json};

use crate::error_reporting::ReportTags;

/// How the log line of a handled report starts.
const MONACO_HANDLED_ERROR_LOG_TAG: &str = "[MONACO]";

const LINE_NUMBER_ERROR_MESSAGE: &str = "Illegal value for lineNumber";

/// At most one report in this time. A viewer that fails does so on every step of a scroll.
const HANDLED_REPORT_INTERVAL_MS: i64 = 30_000;

/// What one viewer shows as an error comes: texts, numbers, yes or no, and nothing. Never a path or a line of a
/// file.
pub type DiffViewerSnapshot = IndexMap<String, Value>;

/// Gives a viewer's snapshot, `None` while it shows no comparison, or the error that reading it gave.
pub type DiffViewerSnapshotReader = Rc<dyn Fn() -> Result<Option<DiffViewerSnapshot>, CaughtError>>;

type ReportHandledError = Box<dyn Fn(&CaughtError, ReportTags, HandledErrorContexts)>;

/// The funnel of one window. The original's catch for a report that fails is not here, because a report cannot
/// fail.
pub struct MonacoErrorFunnel {
    readers: Rc<RefCell<IndexMap<usize, DiffViewerSnapshotReader>>>,
    last_reader: Cell<usize>,
    clock: Rc<dyn Clock>,
    default_handler: Box<dyn Fn(&CaughtError)>,
    report_handled: ReportHandledError,
    stack_here: Box<dyn Fn() -> String>,
    is_reporting: Cell<bool>,
    last_reported_at: Cell<Option<i64>>,
    suppressed_since_last_report: Cell<u64>,
}

impl MonacoErrorFunnel {
    /// `stack_here` gives the stack at the call, as deep as it can, so that it reaches whoever began the scroll.
    #[must_use]
    pub fn new(
        clock: Rc<dyn Clock>,
        default_handler: impl Fn(&CaughtError) + 'static,
        report_handled: impl Fn(&CaughtError, ReportTags, HandledErrorContexts) + 'static,
        stack_here: impl Fn() -> String + 'static,
    ) -> Self {
        Self {
            readers: Rc::default(),
            last_reader: Cell::default(),
            clock,
            default_handler: Box::new(default_handler),
            report_handled: Box::new(report_handled),
            stack_here: Box::new(stack_here),
            is_reporting: Cell::default(),
            last_reported_at: Cell::default(),
            suppressed_since_last_report: Cell::default(),
        }
    }

    /// Each open viewer gives its reader, and drops what it gets back as it closes.
    #[must_use = "dropping it takes the reader out"]
    pub fn register_diff_viewer_snapshot_reader(
        &self,
        reader: DiffViewerSnapshotReader,
    ) -> Subscription {
        let id = self.last_reader.get() + 1;
        self.last_reader.set(id);
        self.readers.borrow_mut().insert(id, reader);
        let readers = Rc::clone(&self.readers);
        Subscription::new(move || {
            // In the order they came, which numbers them in a report.
            readers.borrow_mut().shift_remove(&id);
        })
    }

    fn snapshots(&self) -> Vec<DiffViewerSnapshot> {
        let readers: Vec<_> = self.readers.borrow().values().cloned().collect();
        let failed = |error: CaughtError| {
            let failure = ("snapshot_error".to_owned(), error.message.into());
            Some(DiffViewerSnapshot::from([failure]))
        };
        readers
            .iter()
            .filter_map(|reader| reader().unwrap_or_else(failed))
            .collect()
    }

    /// Takes one error that a viewer caught.
    pub fn handle(&self, error: &CaughtError) {
        if is_benign_renderer_error(&error.message) {
            return;
        }
        // One that reading a snapshot raised goes the usual way, or this would never end.
        if !is_monaco_line_number_error(error) || self.is_reporting.get() {
            (self.default_handler)(error);
            return;
        }
        // A clock that was set back counts as time enough, or nothing would be reported until it caught up.
        let since = self.last_reported_at.get().map(|at| self.clock.now() - at);
        if since.is_some_and(|since| (0..HANDLED_REPORT_INTERVAL_MS).contains(&since)) {
            let suppressed = self.suppressed_since_last_report.get();
            self.suppressed_since_last_report.set(suppressed + 1);
            return;
        }
        self.is_reporting.set(true);
        let frames = to_call_site_frames(Some(&(self.stack_here)()));
        let snapshots = self.snapshots();
        let block = |name: &str, value: Value| IndexMap::from([(name.to_owned(), value)]);
        let suppressed = self.suppressed_since_last_report.get();
        let mut contexts = HandledErrorContexts::from([
            ("call_site".to_owned(), block("frames", json!(frames))),
            (
                "funnel".to_owned(),
                block("suppressed_since_last_report", json!(suppressed)),
            ),
        ]);
        let tags = ReportTags::from([
            ("source".to_owned(), "monaco_line_number".to_owned()),
            (
                "hide_unchanged_regions".to_owned(),
                hide_unchanged_regions_tag(&snapshots).to_owned(),
            ),
            ("diff_viewers_live".to_owned(), snapshots.len().to_string()),
        ]);
        let numbered = (1..).map(|number: usize| format!("diff_viewer_{number}"));
        contexts.extend(numbered.zip(snapshots));
        (self.report_handled)(error, tags, contexts.clone());
        self.last_reported_at.set(Some(self.clock.now()));
        self.suppressed_since_last_report.set(0);
        tracing::error!(
            ?contexts,
            "{MONACO_HANDLED_ERROR_LOG_TAG} {LINE_NUMBER_ERROR_MESSAGE}, reported as handled"
        );
        self.is_reporting.set(false);
    }
}

/// Whether this is the one error the funnel reports as handled. It has no name of its own, only its text.
#[must_use]
pub fn is_monaco_line_number_error(error: &CaughtError) -> bool {
    error.name.is_some() && error.message == LINE_NUMBER_ERROR_MESSAGE
}

fn hide_unchanged_regions_tag(snapshots: &[DiffViewerSnapshot]) -> &'static str {
    let any = |state: bool| {
        let says = |snapshot: &DiffViewerSnapshot| {
            snapshot.get("hide_unchanged_regions") == Some(&json!(state))
        };
        snapshots.iter().any(says)
    };
    match (any(true), any(false)) {
        (true, _) => "true",
        (false, true) => "false",
        (false, false) => "unknown",
    }
}

/// What follows a location's last separator, without the `?v=...` of a development server.
fn last_path_segment(location: &str) -> String {
    let start = location
        .rfind(['/', '\\'])
        .map_or(0, |separator| separator + 1);
    let name = &location[start..];
    let Some((before, query)) = name.split_once('?') else {
        return name.to_owned();
    };
    let after = query.find(':').map_or("", |colon| &query[colon..]);
    format!("{before}{after}")
}

/// `/^eval at (.+?) \((.*)\), ([^()]*)$/`: what ran, where that is, and the place in it.
fn eval_location(location: &str) -> Option<(&str, &str, &str)> {
    let rest = location.strip_prefix("eval at ")?;
    let (within, position) = rest.split_at(rest.rfind(['(', ')'])?);
    let position = position.strip_prefix("), ")?;
    // Something runs, so its name has at least one character.
    let first = rest.chars().next()?.len_utf8();
    let opens = first + within.get(first..)?.find(" (")?;
    Some((&within[..opens], &within[opens + 2..], position))
}

fn to_location_basename(location: &str) -> String {
    match eval_location(location) {
        Some((ran, origin, position)) => {
            let (origin, position) = (to_location_basename(origin), last_path_segment(position));
            format!("eval at {ran} ({origin}), {position}")
        }
        None => last_path_segment(location),
    }
}

/// One frame, `name (location)` or only a location. The location is the last group in brackets, found from the
/// end, because one can hold another.
fn reduce_frame_location(frame: &str) -> String {
    if let Some(inner) = frame.strip_suffix(')') {
        let mut depth = 1;
        for (at, character) in inner.char_indices().rev() {
            match character {
                ')' => depth += 1,
                '(' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                let location = to_location_basename(&inner[at + 1..]);
                return format!("{}({location})", &frame[..at]);
            }
        }
    }
    to_location_basename(frame)
}

fn to_call_site_frame(frame: &str) -> String {
    let reduced = reduce_frame_location(frame);
    // Whatever was not understood above loses its name rather than show a folder.
    if reduced.contains(['/', '\\']) {
        last_path_segment(frame)
    } else {
        reduced
    }
}

/// The frames of a stack, each with only the name of its file, so that no folder of the user leaves the
/// computer.
#[must_use]
pub fn to_call_site_frames(stack: Option<&str>) -> Vec<String> {
    stack
        .unwrap_or_default()
        .split('\n')
        .filter_map(|line| line.trim().strip_prefix("at "))
        .map(to_call_site_frame)
        .collect()
}
