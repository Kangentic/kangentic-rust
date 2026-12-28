//! What this window reports of its errors, and to whom.
//!
//! The original hands each report to Sentry's SDK. The port sends nothing, so the app gives an [`ErrorService`]
//! that drops what it gets, and `errorReportingEnabled` is off in every build. What a report holds is kept,
//! because it is the promise that no path and no text of a user leaves the computer.

use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::breadcrumbs::{Breadcrumb, filter_breadcrumb};
use kangentic_shared_content::error_reporting::data_collection::{
    DataCollection, SENTRY_DATA_COLLECTION,
};
use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts, HandledErrorCopy, error_name_of, path_free_copy,
};
use kangentic_shared_types::RendererErrorContext;
use kangentic_ui_pop_out::page::PopOutPage;
use kangentic_ui_pop_out::read_descriptor::{read_pop_out_descriptor, read_warm_pop_out_kind};
use kangentic_ui_utils_board::renderer_failure::{RendererFailure, RendererFailures};
use serde::Serialize;

/// Short fixed words that a report is found by. Never content.
pub type ReportTags = IndexMap<String, String>;

/// What a boundary says about itself: `root`, `panel` or `diff`, and for a panel its English name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundaryReportTags {
    pub boundary: &'static str,
    pub panel: Option<String>,
}

impl BoundaryReportTags {
    /// Those of `DiffErrorBoundary`.
    pub const DIFF: Self = Self {
        boundary: "diff",
        panel: None,
    };
}

impl From<&RendererErrorContext> for BoundaryReportTags {
    fn from(context: &RendererErrorContext) -> Self {
        Self {
            boundary: context.boundary.as_str(),
            panel: context.panel.clone(),
        }
    }
}

/// The error of a report.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ReportedError {
    /// As it was caught, with its message. Only for an error whose text is known.
    Caught(CaughtError),
    /// A copy that names no path and no text of a user.
    Copy(HandledErrorCopy),
}

/// What `captureException` gets.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ErrorReport {
    pub error: ReportedError,
    pub tags: ReportTags,
    /// Blocks to read. Nothing is grouped by them.
    pub contexts: HandledErrorContexts,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<Vec<String>>,
}

impl From<RendererFailure> for ErrorReport {
    fn from(failure: RendererFailure) -> Self {
        let tags = failure.tags;
        Self {
            error: ReportedError::Copy(failure.error),
            tags: tags_of([
                ("source", tags.source),
                ("area", tags.area),
                ("op", tags.op),
                ("error_name", &tags.error_name),
            ]),
            contexts: failure.contexts,
            fingerprint: Some(failure.fingerprint.into()),
        }
    }
}

fn tags_of<const COUNT: usize>(tags: [(&str, &str); COUNT]) -> ReportTags {
    let owned = |(name, value): (&str, &str)| (name.to_owned(), value.to_owned());
    tags.into_iter().map(owned).collect()
}

/// What the service is started with.
pub struct ServiceOptions {
    /// Decides about each step that led to an error. Main never sees a window's steps before they are kept.
    pub before_breadcrumb: fn(Breadcrumb) -> Option<Breadcrumb>,
    pub data_collection: DataCollection,
    /// Runs on the tags of every event as it is sent.
    pub before_send: Box<dyn Fn(&mut ReportTags)>,
}

/// Where reports go: `@sentry/electron/renderer`.
pub trait ErrorService {
    /// `init`
    ///
    /// # Errors
    ///
    /// The service did not start, so no failure is handed to it.
    fn start(&self, options: ServiceOptions) -> Result<(), Box<CaughtError>>;
    /// `captureException`
    fn capture(&self, report: ErrorReport);
}

/// The service of the port, which sends nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoErrorService;

impl ErrorService for NoErrorService {
    fn start(&self, _: ServiceOptions) -> Result<(), Box<CaughtError>> {
        Ok(())
    }

    fn capture(&self, _: ErrorReport) {}
}

/// The error reports of one window.
#[derive(Clone)]
pub struct ErrorReporting {
    service: Rc<dyn ErrorService>,
}

impl ErrorReporting {
    #[must_use]
    pub fn new(service: Rc<dyn ErrorService>) -> Self {
        Self { service }
    }

    /// Starts the service when main reports errors, and from then on sends it what `failures` finds.
    pub fn init_renderer_error_reporting(
        &self,
        page: Rc<dyn PopOutPage>,
        failures: &RendererFailures,
    ) {
        if !page.window_start().error_reporting {
            return;
        }
        let options = ServiceOptions {
            before_breadcrumb: filter_breadcrumb,
            data_collection: SENTRY_DATA_COLLECTION,
            // Read for each event: a window built ahead of its open becomes a pop-out later.
            before_send: Box::new(move |tags| {
                tags.insert("window_kind".to_owned(), window_kind(&*page).to_owned());
            }),
        };
        if let Err(error) = self.service.start(options) {
            tracing::error!(
                error = error.message,
                "[ANALYTICS] Failed to initialize renderer error reporting"
            );
            return;
        }
        let service = Rc::clone(&self.service);
        failures.set_sink(Some(Rc::new(move |failure| {
            service.capture(failure.into())
        })));
    }

    /// Reports an error that a boundary caught. `boundary` is what the boundary says of itself.
    ///
    /// The library names no components for an error, so the app has no `component_stack` to give.
    pub fn report_caught_render_error(
        &self,
        error: &CaughtError,
        boundary: Option<&BoundaryReportTags>,
        component_stack: Option<&str>,
        stack_here: &str,
    ) {
        let mut tags = tags_of([("boundary", boundary.map_or("unknown", |tags| tags.boundary))]);
        if let Some(panel) = boundary.and_then(|tags| tags.panel.as_deref()) {
            tags.extend(tags_of([("panel", panel)]));
        }
        tags.extend(tags_of([
            ("source", "react_boundary"),
            ("error_name", error_name_of(error)),
        ]));
        let mut contexts = HandledErrorContexts::new();
        if let Some(stack) = component_stack.filter(|stack| !stack.is_empty()) {
            let names = component_names_of(stack);
            let block = IndexMap::from([("componentStack".to_owned(), names.into())]);
            contexts.insert("react".to_owned(), block);
        }
        self.service.capture(ErrorReport {
            error: ReportedError::Copy(path_free_copy("render", error, stack_here)),
            tags,
            contexts,
            fingerprint: None,
        });
    }

    /// Reports an error that this window caught and got over.
    pub fn report_handled_renderer_error(
        &self,
        error: CaughtError,
        tags: ReportTags,
        contexts: HandledErrorContexts,
        fingerprint: Option<Vec<String>>,
    ) {
        self.service.capture(ErrorReport {
            error: ReportedError::Caught(error),
            tags,
            contexts,
            fingerprint,
        });
    }
}

/// `main`, or the kind of pop-out this window is or was built for.
///
/// The original says `unknown` for a window whose description cannot be read. Reading it cannot fail here.
#[must_use]
pub fn window_kind(page: &dyn PopOutPage) -> &'static str {
    read_pop_out_descriptor(page)
        .map(|descriptor| descriptor.kind())
        .or_else(|| read_warm_pop_out_kind(page))
        .map_or("main", |kind| kind.as_str())
}

/// The longest component stack kept, in characters.
const MAX_COMPONENT_STACK_CHARACTERS: usize = 4000;

/// The names in a component stack, innermost first, one a line. Where each one is in a file is left out,
/// because that is a path on the user's computer.
#[must_use]
pub fn component_names_of(component_stack: &str) -> String {
    let names: Vec<_> = component_stack
        .split('\n')
        .filter_map(component_name)
        .collect();
    let mut names = names.join("\n");
    // A name holds no character of more than one byte.
    names.truncate(MAX_COMPONENT_STACK_CHARACTERS);
    names
}

/// `/^\s*at\s+([A-Za-z_$][\w$.]*)/`
fn component_name(line: &str) -> Option<&str> {
    let after = line.trim_start().strip_prefix("at")?;
    let name = after.trim_start();
    let starts = |first: char| first.is_ascii_alphabetic() || first == '_' || first == '$';
    if name.len() == after.len() || !name.starts_with(starts) {
        return None;
    }
    let goes_on = |next: char| next.is_ascii_alphanumeric() || matches!(next, '_' | '$' | '.');
    name.split(|next| !goes_on(next)).next()
}
