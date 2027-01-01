//! What the screens of this crate need of the rest of the app. Whoever draws one hands a [`WorkflowsApp`] to it with
//! [`use_workflows_app_provider`], and the page of `ui-board`, which has most of the stores.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_stores::knowledge_graph::KnowledgeGraph;
use kangentic_ui_stores::monitor::Monitor;
use kangentic_ui_stores::updater::Updater;
use kangentic_ui_stores::usage_dashboard::UsageDashboard;
use kangentic_ui_utils_board::board::activity_reason_start::ReasonStarts;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_text::input::page_back_registry::PageBacks;
use kangentic_ui_utils_text::minute_clock::MinuteClock;
use kangentic_ui_utils_text::terminal::terminal_find_registry::TerminalFindRegistry;
use kangentic_ui_window_manager::WindowManager;

use crate::open::WorkflowsOthers;

/// The parts of a [`WorkflowsApp`].
pub struct WorkflowsParts {
    /// The stores, the core and the toasts.
    pub board: BoardPage,
    pub monitor: Monitor,
    pub updater: Updater,
    pub graph: KnowledgeGraph,
    pub usage: UsageDashboard,
    /// The task windows over the Workflows page: `window_managers().workflows`.
    pub windows: WindowManager,
    pub overlays: OverlayGate,
    /// The find bar of each terminal, for the button that opens it.
    pub finds: TerminalFindRegistry,
    /// Who takes the mouse's back button.
    pub page_backs: Rc<PageBacks>,
    /// The clock that every label with a time in it shares.
    pub minutes: Rc<MinuteClock>,
    /// Since when each session is in the state it is in. The board has the same one.
    pub reasons: Rc<ReasonStarts>,
    /// What the task that joins the screens gives. See `open.rs`.
    pub others: Rc<dyn WorkflowsOthers>,
}

/// The app, as these screens see it. A clone is the same one.
#[derive(Clone)]
pub struct WorkflowsApp(Rc<Inner>);

struct Inner {
    parts: WorkflowsParts,
    /// The windows that open with the task ready to edit.
    pending_edits: RefCell<HashSet<String>>,
}

impl PartialEq for WorkflowsApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for WorkflowsApp {
    type Target = WorkflowsParts;

    fn deref(&self) -> &WorkflowsParts {
        &self.0.parts
    }
}

impl WorkflowsApp {
    #[must_use]
    pub fn new(parts: WorkflowsParts) -> Self {
        Self(Rc::new(Inner {
            parts,
            pending_edits: RefCell::default(),
        }))
    }

    pub(crate) fn pending_edits(&self) -> &RefCell<HashSet<String>> {
        &self.0.pending_edits
    }
}

/// Gives the app to every component below.
pub fn use_workflows_app_provider(app: impl FnOnce() -> WorkflowsApp) -> WorkflowsApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_workflows_app() -> WorkflowsApp {
    use_context::<WorkflowsApp>()
}
