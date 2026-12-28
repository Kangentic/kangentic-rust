//! Whether the Workflows page is open, and on what: `workflows-page-store.ts`.

use kangentic_shared_types::{PopOutDescriptor, PopOutWorkflowsParams};
use serde::Serialize;

use crate::handle::{handle, state};
use crate::pop_out::PopOuts;
use crate::window::{Answer, Window};
use crate::workflows::Workflows;

/// What the page needs besides [`Window`].
pub trait WorkflowsPageWindow: Window {
    /// `closeAllWorkflowWindows`: closes every task window that is open over the page.
    fn close_workflow_windows(&self);
    /// `popOut.focus` with the Workflows window.
    fn focus_workflows_pop_out(&self) -> Answer<()>;
}

/// What the page shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WorkflowsPageView {
    #[default]
    List,
    Workflow {
        home_project_id: String,
        workflow_id: String,
    },
}

/// Where a workflow was opened from, which is where Back goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WorkflowOrigin {
    Board { project_id: String },
    Monitor,
}

state! {
    /// The Workflows page.
    WorkflowsPageState,
    /// The parts of [`WorkflowsPageState`].
    WorkflowsPageField {
        page_open: bool = PageOpen "pageOpen",
        view: WorkflowsPageView = View "view",
        origin: Option<WorkflowOrigin> = Origin "origin",
    }
}

handle! {
    /// The Workflows page, and what opens and closes it.
    WorkflowsPage: WorkflowsPageState, WorkflowsPageField, WorkflowsPageWindow, (), (Workflows, PopOuts)
}

impl WorkflowsPage {
    /// Opens the page on what it showed last.
    pub fn open(&self) {
        let before = self.get();
        if before.page_open {
            return;
        }
        self.set(|state| state.page_open = true);
        if let WorkflowsPageView::Workflow {
            home_project_id,
            workflow_id,
        } = &before.view
        {
            let (workflows, _) = self.others();
            workflows.select_workflow(Some(home_project_id), Some(workflow_id), None);
        }
    }

    pub fn close(&self) {
        self.window().close_workflow_windows();
        self.set(|state| {
            state.page_open = false;
            state.origin = None;
        });
    }

    pub fn show_list(&self) {
        self.window().close_workflow_windows();
        self.set(|state| {
            state.view = WorkflowsPageView::List;
            state.origin = None;
        });
        self.others().0.select_workflow(None, None, None);
    }

    /// Opens the page on a workflow. While the page is in a window of its own, that one comes to the front
    /// and nothing else happens.
    pub fn open_workflow(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        task_key: Option<&str>,
        origin: Option<WorkflowOrigin>,
    ) {
        let (workflows, pop_outs) = self.others();
        if pop_outs.get().is_open(&PopOutDescriptor::Workflows(
            PopOutWorkflowsParams::default(),
        )) {
            drop(self.window().focus_workflows_pop_out());
            return;
        }
        let view = WorkflowsPageView::Workflow {
            home_project_id: home_project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
        };
        if self.get().view != view {
            self.window().close_workflow_windows();
        }
        self.set(|state| {
            state.page_open = true;
            state.view = view;
            state.origin = origin;
        });
        workflows.select_workflow(Some(home_project_id), Some(workflow_id), task_key);
    }

    /// What a click on Workflows in the rail does: opens the page, or goes back to the list.
    pub fn toggle_from_rail(&self) {
        let state = self.get();
        if !state.page_open {
            self.open();
        } else if state.view != WorkflowsPageView::List {
            self.show_list();
        }
    }
}
