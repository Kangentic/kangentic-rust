//! What the diff needs of the rest of the app. A window that shows one gives a [`ChangesApp`] to its components: the
//! board's window, a task's own window, and the one a single file has to itself.

use std::future::Future;
use std::ops::Deref;
use std::rc::Rc;

use dioxus::core::CapturedError;
use dioxus::prelude::*;
use kangentic_core_link::Request;
use kangentic_diff_editor::page::Error;
use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts,
};
use kangentic_ui_app::browser_page::deep_stack;
use kangentic_ui_app::diff_viewer::monaco_error_funnel::MonacoErrorFunnel;
use kangentic_ui_app::error_reporting::{BoundaryReportTags, ErrorReporting};
use kangentic_ui_app::index::report_boundary_error;
use kangentic_ui_hooks::window::HooksWindow;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::{Running, Subscription, start};
use kangentic_ui_stores_board::screen::ask;
use kangentic_ui_utils_board::diff_scroll_memory::DiffScrollMemory;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;

use crate::diff_content::{DiffReads, ImageDecoder};
use crate::diff_viewer_snapshot::DiffViewerSnapshot;
use crate::pixel_diff_client::PixelDiffs;

/// The parts of a [`ChangesApp`].
pub struct ChangesParts {
    pub core: Core,
    pub window: Rc<dyn HooksWindow>,
    pub configs: Configs,
    pub images: Rc<dyn ImageDecoder>,
    /// How far each file was scrolled. One for the whole window.
    pub scrolls: DiffScrollMemory,
    pub elsewhere: Rc<dyn Elsewhere>,
}

/// The app, as the diff sees it. A clone is the same one.
#[derive(Clone)]
pub struct ChangesApp(Rc<Inner>);

struct Inner {
    parts: ChangesParts,
    pixel_diffs: PixelDiffs,
}

impl PartialEq for ChangesApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for ChangesApp {
    type Target = ChangesParts;

    fn deref(&self) -> &ChangesParts {
        &self.0.parts
    }
}

/// Gives the app to every component below.
pub fn use_changes_app_provider(app: impl FnOnce() -> ChangesApp) -> ChangesApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_changes_app() -> ChangesApp {
    use_context::<ChangesApp>()
}

impl ChangesApp {
    #[must_use]
    pub fn new(parts: ChangesParts) -> Self {
        Self(Rc::new(Inner {
            parts,
            pixel_diffs: PixelDiffs::default(),
        }))
    }

    pub(crate) fn pixel_diffs(&self) -> &PixelDiffs {
        &self.0.pixel_diffs
    }

    /// Runs work up to its first wait at once, and the rest whatever becomes of the component that started it.
    pub fn start<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> Running<T> {
        start(|rest| self.window.spawn(rest), work)
    }

    /// Asks the core at once. Drop what comes back when no answer is needed.
    pub fn ask<Message: Request>(
        &self,
        message: Message,
    ) -> Running<Result<Message::Answer, CaughtError>> {
        ask(&self.core, |rest| self.window.spawn(rest), message)
    }

    #[must_use]
    pub fn reads(&self) -> DiffReads {
        DiffReads {
            core: self.core.clone(),
            images: Rc::clone(&self.images),
        }
    }
}

/// Reads how a viewer stands now, for the report of a failure in it. Nothing while none shows.
pub type SnapshotReader = Rc<dyn Fn() -> Option<DiffViewerSnapshot>>;

/// Where the failures of a diff go. [`WindowReports`] is the real one.
pub trait Elsewhere {
    /// `registerDiffViewerSnapshotReader`: a report asks every viewer that shows, until what comes back is dropped.
    fn register_snapshot_reader(&self, _reader: SnapshotReader) -> Subscription {
        Subscription::new(|| {})
    }

    /// A viewer failed while it was used. Monaco hands this to its `onUnexpectedError`, which
    /// `monaco-error-funnel.ts` reports with the snapshots.
    fn viewer_failed(&self, _error: &Error) {}

    /// The boundary around a diff caught an error, which goes out with `boundary: diff`.
    fn diff_boundary_caught(&self, _error: &CapturedError) {}

    /// `reportRendererFailure(area, op, error)`
    fn report_renderer_failure(
        &self,
        _area: &'static str,
        _operation: &'static str,
        _error: &CaughtError,
    ) {
    }
}

/// Hands the failures to the reports of the window.
pub struct WindowReports {
    pub reporting: ErrorReporting,
    pub funnel: Rc<MonacoErrorFunnel>,
    pub failures: Rc<RendererFailures>,
}

impl Elsewhere for WindowReports {
    fn register_snapshot_reader(&self, reader: SnapshotReader) -> Subscription {
        let read = move || Ok(reader().map(|snapshot| snapshot.into_iter().collect()));
        self.funnel
            .register_diff_viewer_snapshot_reader(Rc::new(read))
    }

    fn viewer_failed(&self, error: &Error) {
        self.funnel.handle(&CaughtError {
            name: Some("Error".to_owned()),
            message: error.to_string(),
            ..CaughtError::default()
        });
    }

    fn diff_boundary_caught(&self, error: &CapturedError) {
        report_boundary_error(
            &self.reporting,
            error,
            &BoundaryReportTags::DIFF,
            &deep_stack(),
        );
    }

    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        error: &CaughtError,
    ) {
        self.failures
            .report_renderer_failure(area, operation, error, HandledErrorContexts::new());
    }
}
