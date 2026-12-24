//! Every store of a window, and what the crates below ask of them together.

use std::ops::Deref;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_artifact_viewer::bridge::messages::monitor::RevealTask;
use kangentic_shared_types::{PopOutDescriptor, WorkflowSummary};
use kangentic_ui_helpers_board::activity_reason_start::ReasonStarts;
use kangentic_ui_helpers_board::open::{PersistentToastInput, TimedToastInput, Toasts as HelperToasts};
use kangentic_ui_helpers_text::open::{OpeningToast, OpeningToasts};
use kangentic_ui_helpers_text::open_task_from_notification::{TaskWindows, open_task_from_notification};
use kangentic_ui_helpers_text::workflow_refusal::{TaskSessionNow, WorkflowStores};
use kangentic_ui_stores::accounts::Accounts;
use kangentic_ui_stores::agent_drive::AgentDriveState;
use kangentic_ui_stores::announcements::Announcements;
use kangentic_ui_stores::backlog::Backlog;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::dictation::DictationState;
use kangentic_ui_stores::knowledge_graph::KnowledgeGraph;
use kangentic_ui_stores::leftover_processes::LeftoverProcesses;
use kangentic_ui_stores::local_artifacts::LocalArtifacts;
use kangentic_ui_stores::mobile::Mobile;
use kangentic_ui_stores::monitor::Monitor;
use kangentic_ui_stores::pop_out::PopOuts;
use kangentic_ui_stores::pr_sign_in::PrSignIns;
use kangentic_ui_stores::projects::{OpenProjectOutcome, Projects};
use kangentic_ui_stores::sessions::{DetailOptions, SessionNeighbors, SessionReplica};
use kangentic_ui_stores::ssh::SshHosts;
use kangentic_ui_stores::toasts::{Callback, ToastStay, Toasts};
use kangentic_ui_stores::updater::Updater;
use kangentic_ui_stores::usage_dashboard::UsageDashboard;
use kangentic_ui_stores::workflows::Workflows;
use kangentic_ui_stores::workflows_page::{WorkflowOrigin, WorkflowsPage};
use kangentic_ui_stores_board::pop_out::read_descriptor::is_pop_out_window;
use kangentic_ui_stores_board::{Board, Sessions, Store, Subscription};

use super::{AppWindow, AppWindowParts};
use crate::helper_toasts::{persistent_toast, timed_toast};

/// The stores of a window. A clone is the same ones.
#[derive(Clone)]
pub struct AppStores(Rc<Stores>);

/// The parts of [`AppStores`]. Each has the name of its file in `src/renderer/stores/`.
pub struct Stores {
    pub window: Rc<AppWindow>,
    pub accounts: Accounts,
    pub agent_drive: Store<AgentDriveState>,
    pub announcements: Announcements,
    pub backlog: Backlog,
    pub board: Board,
    pub configs: Configs,
    pub dictation: Store<DictationState>,
    pub knowledge_graph: KnowledgeGraph,
    pub leftover_processes: LeftoverProcesses,
    pub local_artifacts: LocalArtifacts,
    pub mobile: Mobile,
    pub monitor: Monitor,
    pub pop_outs: PopOuts,
    pub pr_sign_ins: PrSignIns,
    pub projects: Projects,
    /// The session store: its list, and what keeps it in step with the main process.
    pub replica: SessionReplica,
    /// The same store: a task's panels, and the Command Terminals.
    pub sessions: Sessions,
    pub ssh_hosts: SshHosts,
    pub toasts: Toasts,
    pub updater: Updater,
    pub usage_dashboard: UsageDashboard,
    pub workflows: Workflows,
    pub workflows_page: WorkflowsPage,
    _kept: [Subscription; 2],
}

impl Deref for AppStores {
    type Target = Stores;

    fn deref(&self) -> &Stores {
        &self.0
    }
}

impl PartialEq for AppStores {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl AppStores {
    /// Makes the stores of a window, all empty. The window and they hold each other, so they are there for as
    /// long as the page is.
    ///
    /// `system_prefers_dark` is what `(prefers-color-scheme: dark)` answers now.
    #[must_use]
    pub fn start(parts: AppWindowParts, system_prefers_dark: bool) -> Self {
        let window = AppWindow::new(parts);
        let configs = Configs::new(Store::default(), window.clone());
        configs.set(|state| state.system_prefers_dark = system_prefers_dark);
        let toasts = Toasts::new(Store::default(), window.clone(), configs.clone());
        let projects = Projects::new(Store::default(), window.clone(), configs.clone());
        let pop_outs = PopOuts::new(Store::default(), window.clone());
        let reasons = Rc::new(ReasonStarts::default());
        let usage_dashboard = UsageDashboard::new(Store::default(), window.clone(), configs.clone());
        let updater = Updater::new(Store::default(), window.clone());
        let neighbors = SessionNeighbors {
            configs: configs.clone(),
            updater: updater.clone(),
            reasons: reasons.clone(),
        };
        let replica = SessionReplica::new(Store::default(), window.clone(), neighbors);
        let sessions = Sessions::new(replica.store().clone(), window.clone());
        replica.register_lifecycle_hooks(&sessions, projects.session_hooks());
        let workflows = Workflows::new(Store::default(), window.clone(), replica.clone());
        let board = Board::new(Store::default(), replica.store().clone(), window.clone());
        let stores = Self(Rc::new(Stores {
            accounts: Accounts::new(Store::default(), window.clone()),
            agent_drive: Store::default(),
            announcements: Announcements::new(Store::default(), window.clone()),
            backlog: Backlog::new(Store::default(), window.clone(), board.clone()),
            board,
            dictation: Store::default(),
            knowledge_graph: KnowledgeGraph::new(Store::default(), window.clone()),
            leftover_processes: LeftoverProcesses::new(Store::default(), window.clone()),
            local_artifacts: LocalArtifacts::new(Store::default(), window.clone()),
            mobile: Mobile::new(Store::default(), window.clone()),
            monitor: Monitor::new(Store::default(), window.clone(), reasons),
            pr_sign_ins: PrSignIns::new(Store::default(), window.clone()),
            replica,
            sessions,
            ssh_hosts: SshHosts::new(Store::default(), window.clone(), projects.clone()),
            toasts,
            updater,
            _kept: [usage_dashboard.follow_settings(), configs.follow_appearance()],
            usage_dashboard,
            workflows_page: WorkflowsPage::new(
                Store::default(),
                window.clone(),
                (workflows.clone(), pop_outs.clone()),
            ),
            workflows,
            configs,
            pop_outs,
            projects,
            window: window.clone(),
        }));
        // It is empty: nobody else has this window yet.
        let _ = window.stores.set(stores.clone());
        stores
    }

    /// The open project's id.
    #[must_use]
    pub fn project_id(&self) -> Option<String> {
        self.projects.get().current_id().map(str::to_owned)
    }

    pub(super) fn as_workflows(&self) -> Rc<dyn WorkflowStores> {
        Rc::new(self.clone())
    }

    /// `openTaskFromNotification`
    pub(crate) fn open_task(&self, project_id: &str, task_id: &str) {
        let windows: Rc<dyn TaskWindows> = Rc::new(self.clone());
        open_task_from_notification(&windows, &*self.window.parts.spawn, project_id, task_id);
    }

    /// A click that opens a task.
    pub(crate) fn opens_task(&self, project_id: String, task_id: String) -> Callback {
        let stores = self.clone();
        Callback::new(move || stores.open_task(&project_id, &task_id))
    }

    /// Where a workflow is opened from, read before anything closes (`currentWorkflowOrigin`).
    fn workflow_origin(&self) -> Option<WorkflowOrigin> {
        if self.workflows_page.get().page_open {
            return None;
        }
        let monitor = PopOutDescriptor::Monitor {};
        if self.monitor.get().monitor_open && !self.pop_outs.get().is_open(&monitor) {
            return Some(WorkflowOrigin::Monitor);
        }
        let project_id = self.project_id().filter(|id| !id.is_empty())?;
        Some(WorkflowOrigin::Board { project_id })
    }
}

impl WorkflowStores for AppStores {
    fn current_project_id(&self) -> Option<String> {
        self.project_id()
    }

    fn summaries(&self) -> Rc<Vec<WorkflowSummary>> {
        Rc::new(self.workflows.get().summaries.to_vec())
    }

    fn home_summaries(&self) -> Rc<IndexMap<String, Vec<WorkflowSummary>>> {
        let state = self.workflows.get();
        let homes = state.home_summaries.iter();
        Rc::new(
            homes
                .map(|(id, summaries)| (id.clone(), summaries.to_vec()))
                .collect(),
        )
    }

    fn session_of_task(&self, task_id: &str) -> Option<TaskSessionNow> {
        let state = self.replica.get();
        let session = state.session_by_task_id.get(task_id)?;
        Some(TaskSessionNow {
            status: session.status,
            activity: state.session_activity.get(&session.id).copied(),
        })
    }

    fn is_starting(&self, task_id: &str) -> bool {
        self.replica.get().spawn_progress.contains_key(task_id)
    }

    fn open_workflow(&self, home_project_id: &str, workflow_id: &str, task_id: Option<&str>) {
        let origin = self.workflow_origin();
        self.workflows_page
            .open_workflow(home_project_id, workflow_id, task_id, origin);
    }

    fn show_links(&self, task_id: &str, home_project_id: &str, workflow_id: &str) {
        drop(self.workflows.show_links(task_id, home_project_id, workflow_id));
    }
}

impl TaskWindows for AppStores {
    fn is_pop_out_window(&self) -> bool {
        is_pop_out_window(&*self.window.parts.pop_out)
    }

    fn reveal_task(&self, project_id: &str, task_id: &str) {
        self.window.tell(RevealTask {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
        });
    }

    fn request_hide_command_bar(&self) {
        self.replica.set(|state| state.request_hide_command_bar());
    }

    fn current_project_id(&self) -> Option<String> {
        self.project_id()
    }

    fn set_detail_task_id(&self, task_id: &str) {
        self.replica
            .set_detail_task_id(Some(task_id), DetailOptions::default());
    }

    fn set_pending_open_task_id(&self, task_id: Option<&str>) {
        self.replica
            .set(|state| state.pending_open_task_id = task_id.map(str::to_owned));
    }

    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, bool> {
        let opening = self.projects.open_project(project_id);
        Box::pin(async move { opening.await == OpenProjectOutcome::Opened })
    }
}

impl HelperToasts for AppStores {
    fn add_toast(&self, toast: TimedToastInput) {
        self.toasts.add_toast(timed_toast(toast));
    }

    fn add_persistent_toast(&self, toast: PersistentToastInput) -> String {
        self.toasts.add_toast(persistent_toast(toast))
    }

    fn dismiss_toast(&self, id: &str) {
        self.toasts.set(|toasts| toasts.dismiss_toast(id));
    }

    fn is_toast_shown(&self, id: &str) -> bool {
        self.toasts.get().is_shown(id)
    }
}

impl OpeningToasts for AppStores {
    fn add_opening_toast(&self, opening: OpeningToast) {
        let mut toast = timed_toast(opening.toast);
        let on_open = opening.on_open;
        toast.on_open = Some(Callback::new(move || on_open()));
        if opening.is_persistent {
            toast.stay = ToastStay::Persistent {
                action: None,
                on_dismiss: None,
            };
        }
        self.toasts.add_toast(toast);
    }
}
