//! Linked tasks that run on their own, as the screens show them: `workflow-store.ts`.
//!
//! The original hands an unchanged task, link or summary on from one answer to the next, so that a card
//! compares equal and does not draw again. Those are plain values here, which compare by content, so an
//! answer goes into the state as it comes. A whole list that did not change stays the same list.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use futures_util::FutureExt as _;
use futures_util::future::{self, LocalBoxFuture, join_all};
use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::refusals;
use kangentic_shared_types::{
    Number, PlanApproval, Workflow, WorkflowAgentFailure, WorkflowAgentStatus,
    WorkflowCanvasPosition, WorkflowChangedEvent, WorkflowDeleteFailure, WorkflowDeleteOptions,
    WorkflowDeleteReport, WorkflowDetail, WorkflowFinishedTakeIn, WorkflowJoinCandidate,
    WorkflowListEntry, WorkflowPauseReport, WorkflowResumeReport, WorkflowStartReport,
    WorkflowSummary, WorkflowSupersession, WorkflowTaskInput,
};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::handle::{Latest, handle, state};
use crate::sessions::SessionReplica;
use crate::window::{Answer, Toast, ToastTask, ToastVariant, Window};
use crate::{ById, Rows, Running, Shared};

/// The fields of a [`WorkflowTaskInput`] an edit changes.
pub type WorkflowTaskEdit = Map<String, Value>;

/// What the workflows need besides [`Window`]. Each is `workflows.<name>` of the main process, unless it
/// says otherwise. The first two texts are the project the workflow lives in and the workflow.
pub trait WorkflowWindow: Window {
    /// `list`
    fn list_workflows(&self, project_id: &str) -> Answer<Vec<WorkflowSummary>>;
    /// `listAll`
    fn list_all_workflows(&self) -> Answer<Vec<WorkflowListEntry>>;
    /// `listSupersessions`
    fn list_supersessions(&self, project_id: &str) -> Answer<Vec<WorkflowSupersession>>;
    /// `get`
    fn workflow_detail(&self, project_id: &str, workflow_id: &str) -> Answer<WorkflowDetail>;
    /// `create`
    fn create_workflow(&self, project_id: &str, source_task_id: Option<&str>) -> Answer<Workflow>;
    /// `rename`
    fn rename_workflow(&self, project_id: &str, workflow_id: &str, title: &str)
    -> Answer<Workflow>;
    /// `delete`
    fn delete_workflow(
        &self,
        project_id: &str,
        workflow_id: &str,
        options: Option<&WorkflowDeleteOptions>,
    ) -> Answer<WorkflowDeleteReport>;
    /// `start`
    fn start_workflow(
        &self,
        project_id: &str,
        workflow_id: &str,
        reset_task_ids: &[String],
    ) -> Answer<WorkflowStartReport>;
    /// `pause`
    fn pause_workflow(&self, project_id: &str, workflow_id: &str) -> Answer<WorkflowPauseReport>;
    /// `resume`
    fn resume_workflow(&self, project_id: &str, workflow_id: &str) -> Answer<WorkflowResumeReport>;
    /// `addTask`. Gives the key of the new task.
    fn add_workflow_task(
        &self,
        project_id: &str,
        workflow_id: &str,
        input: &WorkflowTaskInput,
    ) -> Answer<String>;
    /// `updateTask`
    fn update_workflow_task(
        &self,
        project_id: &str,
        workflow_id: &str,
        key: &str,
        edit: &WorkflowTaskEdit,
    ) -> Answer<()>;
    /// `removeTask`
    fn remove_workflow_task(&self, project_id: &str, workflow_id: &str, key: &str) -> Answer<()>;
    /// `setLink`
    fn set_workflow_link(
        &self,
        project_id: &str,
        workflow_id: &str,
        blocker_key: &str,
        blocked_key: &str,
        linked: bool,
    ) -> Answer<()>;
    /// `listJoinCandidates`
    fn list_join_candidates(
        &self,
        project_id: &str,
        workflow_id: &str,
        board_project_id: &str,
    ) -> Answer<Vec<WorkflowJoinCandidate>>;
    /// `addCardBlocker`
    fn add_card_blocker(
        &self,
        project_id: &str,
        workflow_id: &str,
        blocked_key: &str,
        card: &BlockerCard,
    ) -> Answer<()>;
    /// `setRoute`
    fn set_workflow_route(
        &self,
        project_id: &str,
        workflow_id: &str,
        key: &str,
        swimlane_ids: &[String],
    ) -> Answer<()>;
    /// `setWait`
    fn set_workflow_wait(
        &self,
        project_id: &str,
        workflow_id: &str,
        key: &str,
        swimlane_ids: &[String],
    ) -> Answer<()>;
    /// `setTaskPlanApproval`
    fn set_task_plan_approval(
        &self,
        project_id: &str,
        workflow_id: &str,
        key: &str,
        plan_approval: Option<PlanApproval>,
    ) -> Answer<()>;
    /// `setPositions`
    fn set_workflow_positions(
        &self,
        project_id: &str,
        workflow_id: &str,
        positions: Option<&[WorkflowCanvasPosition]>,
    ) -> Answer<()>;
    /// `agentOpen`
    fn open_workflow_agent(
        &self,
        project_id: &str,
        workflow_id: &str,
        grid: Option<TerminalGrid>,
    ) -> Answer<WorkflowAgentStatus>;
    /// `agentResume`
    fn resume_workflow_agent(
        &self,
        project_id: &str,
        workflow_id: &str,
        grid: Option<TerminalGrid>,
    ) -> Answer<WorkflowAgentStatus>;
    /// `agentPause`
    fn pause_workflow_agent(&self, project_id: &str, workflow_id: &str) -> Answer<()>;
}

/// The size of a terminal's pane, in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalGrid {
    pub cols: u16,
    pub rows: u16,
}

/// A board's card that a task of a workflow is to wait for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockerCard {
    pub project_id: String,
    pub task_id: String,
}

/// Why the workflow of a task's window could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WatchedReadFailure {
    /// It does not exist any more.
    Gone,
    /// It could not be read this time.
    Unreadable,
}

/// The card whose links the board draws.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkFocus {
    pub task_id: String,
    pub home_project_id: String,
    pub detail: Shared<WorkflowDetail>,
    /// Whether the links stay until they are closed. Otherwise they go when the pointer leaves the card.
    pub kept: bool,
}

/// A workflow that open windows show.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchedDetail {
    pub home_project_id: String,
    /// How many windows show it.
    pub watchers: usize,
    pub detail: Option<Shared<WorkflowDetail>>,
    pub read_failure: Option<WatchedReadFailure>,
}

state! {
    /// The workflows of the open project's board, of the Workflows page, and of the windows that are open.
    WorkflowsState,
    /// The parts of [`WorkflowsState`].
    WorkflowsField {
        /// The project `summaries` are of.
        project_id: Option<String> = ProjectId "projectId",
        summaries: Shared<Vec<WorkflowSummary>> = Summaries "summaries",
        /// Every workflow of every project, the finished ones too.
        entries: Rows<WorkflowListEntry> = Entries "entries",
        entries_loaded: bool = EntriesLoaded "entriesLoaded",
        entries_load_failed: bool = EntriesLoadFailed "entriesLoadFailed",
        /// What replaced a task of the open project, by the task.
        superseded_by: ById<WorkflowSupersession> = SupersededBy "supersededBy",
        /// The project of the workflow the page has open.
        view_project_id: Option<String> = ViewProjectId "viewProjectId",
        selected_workflow_id: Option<String> = SelectedWorkflowId "selectedWorkflowId",
        detail: Option<Shared<WorkflowDetail>> = Detail "detail",
        selected_task_key: Option<String> = SelectedTaskKey "selectedTaskKey",
        /// The workflows of other projects that the board's cards belong to, by the project.
        home_summaries: ById<Shared<Vec<WorkflowSummary>>> = HomeSummaries "homeSummaries",
        link_focus: Option<Shared<LinkFocus>> = LinkFocus "linkFocus",
        link_focus_loading: bool = LinkFocusLoading "linkFocusLoading",
        watched_details: ById<Shared<WatchedDetail>> = WatchedDetails "watchedDetails",
        /// Why a workflow's agent cannot run, by the workflow.
        agent_unavailable: ById<String> = AgentUnavailable "agentUnavailable",
        agent_setup_needed: ById<bool> = AgentSetupNeeded "agentSetupNeeded",
        agent_starts_on_request: ById<bool> = AgentStartsOnRequest "agentStartsOnRequest",
        agent_pane_session_id: Option<String> = AgentPaneSessionId "agentPaneSessionId",
        agent_pane_collapsed: bool = AgentPaneCollapsed "agentPaneCollapsed",
    }
}

impl WorkflowsState {
    pub fn set_agent_pane_session_id(&mut self, session_id: Option<&str>) {
        self.agent_pane_session_id = session_id.map(str::to_owned);
    }

    pub fn set_agent_pane_collapsed(&mut self, collapsed: bool) {
        self.agent_pane_collapsed = collapsed;
    }

    pub fn select_task(&mut self, task_key: Option<&str>) {
        self.selected_task_key = task_key.map(str::to_owned);
    }

    /// Forgets why a workflow's agent did not start, so that the pane can try again.
    pub fn clear_agent_refusal(&mut self, workflow_id: &str) {
        if !self.agent_unavailable.contains_key(workflow_id)
            && !self.agent_setup_needed.contains_key(workflow_id)
        {
            return;
        }
        self.agent_unavailable.change(|reasons| {
            reasons.shift_remove(workflow_id);
        });
        self.agent_setup_needed.change(|needed| {
            needed.shift_remove(workflow_id);
        });
    }

    fn apply_agent_status(&mut self, workflow_id: &str, status: &WorkflowAgentStatus) {
        fn put<T: Clone>(map: &mut ById<T>, workflow_id: &str, value: Option<T>) {
            map.change(|members| {
                members.shift_remove(workflow_id);
                if let Some(value) = value {
                    members.insert(workflow_id.to_owned(), value);
                }
            });
        }
        let reason = status
            .unavailable
            .clone()
            .filter(|reason| !reason.is_empty());
        put(&mut self.agent_unavailable, workflow_id, reason);
        put(
            &mut self.agent_setup_needed,
            workflow_id,
            status.setup_needed.then_some(true),
        );
        put(
            &mut self.agent_starts_on_request,
            workflow_id,
            status.starts_on_request.then_some(true),
        );
    }

    /// Puts cards where hands dropped them, before the main process has saved it. `None` clears every place.
    fn place_cards(&mut self, positions: Option<&[WorkflowCanvasPosition]>) {
        let Some(detail) = &mut self.detail else {
            return;
        };
        detail.change(|detail| {
            for task in &mut detail.tasks {
                let place = match positions {
                    None => (None, None),
                    // The last of two places for one card counts.
                    Some(places) => match places.iter().rev().find(|place| place.key == task.key) {
                        Some(place) => (Some(rounded(place.x)), Some(rounded(place.y))),
                        None => continue,
                    },
                };
                (task.canvas_x, task.canvas_y) = place;
            }
        });
    }
}

fn rounded(value: Number) -> Number {
    Number::new(js::round(value.get()))
}

/// The summary of one workflow in a list of all.
#[must_use]
pub fn summary_of<'a>(
    entries: &'a [Shared<WorkflowListEntry>],
    workflow_id: Option<&str>,
) -> Option<&'a WorkflowSummary> {
    let workflow_id = workflow_id.filter(|id| !id.is_empty())?;
    entries
        .iter()
        .map(|entry| &entry.summary)
        .find(|summary| summary.workflow.id == workflow_id)
}

/// Every workflow as just read, with the rows and the list of before where nothing changed.
#[must_use]
pub fn share_entries(
    previous: &Rows<WorkflowListEntry>,
    next: Vec<WorkflowListEntry>,
) -> Rows<WorkflowListEntry> {
    let before: HashMap<&str, &Shared<WorkflowListEntry>> = previous
        .iter()
        .map(|entry| (entry.summary.workflow.id.as_str(), entry))
        .collect();
    let shared: Vec<_> = next
        .into_iter()
        .map(
            |entry| match before.get(entry.summary.workflow.id.as_str()) {
                Some(old) if ***old == entry => (*old).clone(),
                _ => Shared::new(entry),
            },
        )
        .collect();
    if !previous.is_empty() && shared == **previous {
        previous.clone()
    } else {
        Shared::new(shared)
    }
}

/// What replaced each task, by the task, or the map of before when nothing changed.
#[must_use]
pub fn share_supersessions(
    previous: &ById<WorkflowSupersession>,
    next: Vec<WorkflowSupersession>,
) -> ById<WorkflowSupersession> {
    let by_source: IndexMap<String, WorkflowSupersession> = next
        .into_iter()
        .map(|supersession| (supersession.source_task_id.clone(), supersession))
        .collect();
    if by_source == **previous {
        previous.clone()
    } else {
        Shared::new(by_source)
    }
}

struct PendingLinks {
    task_id: String,
    kept: bool,
}

/// What the actions remember besides the state.
#[derive(Default)]
pub(crate) struct Memory {
    detail: Latest,
    list: Latest,
    home: Latest,
    supersessions: Latest,
    links: Latest,
    pending_links: RefCell<Option<PendingLinks>>,
    watched: Latest,
    /// The newest read of each workflow that windows show.
    watched_reads: RefCell<HashMap<String, u64>>,
    /// The read of every workflow that runs now. Whoever asks meanwhile waits for it.
    entries_load: RefCell<Option<future::Shared<LocalBoxFuture<'static, ()>>>>,
    /// Whether a read of every workflow is under way.
    entries_loading: Cell<bool>,
    /// Whether somebody asked for the list while it was being read, so it has to be read again.
    entries_rerun: Cell<bool>,
}

handle! {
    /// The workflows, and what can be done with them.
    Workflows: WorkflowsState, WorkflowsField, WorkflowWindow, Memory, SessionReplica
}

/// A window's hold on a workflow in `watched_details`. It ends when it is dropped.
#[must_use = "dropping it ends the watch"]
pub struct DetailWatch {
    workflows: Workflows,
    workflow_id: String,
}

impl Drop for DetailWatch {
    fn drop(&mut self) {
        self.workflows.end_watch(&self.workflow_id);
    }
}

/// The workflow the page has open, with its project.
struct Selected {
    project_id: String,
    workflow_id: String,
}

impl Workflows {
    fn memory(&self) -> &Memory {
        &self.0.memory
    }

    fn selected(&self) -> Option<Selected> {
        let state = self.get();
        let named = |id: &Option<String>| id.clone().filter(|id| !id.is_empty());
        Some(Selected {
            project_id: named(&state.view_project_id)?,
            workflow_id: named(&state.selected_workflow_id)?,
        })
    }

    fn report(&self, title: String, error: &CaughtError, operation: &'static str) {
        self.window().report_failure("workflows", operation, error);
        self.window().toast_failure(title, error, None);
    }

    /// Asks something of the workflow that is open, and says so when it fails. `None` when it failed, or
    /// when no workflow is open.
    fn on_selected<T: 'static>(
        &self,
        failure: String,
        ask: impl FnOnce(&dyn WorkflowWindow, &str, &str) -> Answer<T>,
    ) -> LocalBoxFuture<'static, Option<T>> {
        let asked = self
            .selected()
            .map(|open| ask(self.window(), &open.project_id, &open.workflow_id));
        let this = self.clone();
        Box::pin(async move {
            match asked?.await {
                Ok(value) => Some(value),
                Err(error) => {
                    this.report(failure, &error, "action");
                    None
                }
            }
        })
    }

    /// Whether something asked of the open workflow worked.
    fn done_on_selected<T: 'static>(
        &self,
        failure: String,
        ask: impl FnOnce(&dyn WorkflowWindow, &str, &str) -> Answer<T>,
    ) -> Running<bool> {
        let done = self.on_selected(failure, ask);
        self.start(async move { done.await.is_some() })
    }

    /// Whether a change of any workflow worked.
    fn on_workflow<T: 'static>(&self, failure: String, change: Answer<T>) -> Running<bool> {
        let this = self.clone();
        self.start(async move {
            let result = change.await;
            if let Err(error) = &result {
                this.report(failure, error, "action");
            }
            result.is_ok()
        })
    }

    /// The same change, of the workflow that is open.
    fn in_selected(
        &self,
        change: impl FnOnce(&Self, &str, &str) -> Running<bool>,
    ) -> Running<bool> {
        match self.selected() {
            Some(open) => change(self, &open.project_id, &open.workflow_id),
            None => self.start(future::ready(false)),
        }
    }

    // The agent of a workflow.

    /// Starts or takes up the agent of the open workflow. `grid` is the size of its pane.
    pub fn open_agent(&self, grid: Option<TerminalGrid>) -> Running<()> {
        self.with_agent(
            t!("Couldn't start the workflow agent"),
            "agent_open",
            |window, project, id| window.open_workflow_agent(project, id, grid),
            Self::receive_agent,
        )
    }

    pub fn resume_agent(&self, grid: Option<TerminalGrid>) -> Running<()> {
        self.with_agent(
            t!("Couldn't resume the workflow agent"),
            "agent_resume",
            |window, project, id| window.resume_workflow_agent(project, id, grid),
            Self::receive_agent,
        )
    }

    pub fn pause_agent(&self) -> Running<()> {
        self.with_agent(
            t!("Couldn't pause the workflow agent"),
            "agent_pause",
            |window, project, id| window.pause_workflow_agent(project, id),
            |_, _, ()| {},
        )
    }

    fn with_agent<T: 'static>(
        &self,
        failure: String,
        operation: &'static str,
        ask: impl FnOnce(&dyn WorkflowWindow, &str, &str) -> Answer<T>,
        receive: impl FnOnce(&Self, &str, T) + 'static,
    ) -> Running<()> {
        let Some(open) = self.selected() else {
            return self.start(future::ready(()));
        };
        let answer = ask(self.window(), &open.project_id, &open.workflow_id);
        let this = self.clone();
        self.start(async move {
            match answer.await {
                Ok(value) => receive(&this, &open.workflow_id, value),
                Err(error) => this.report(failure, &error, operation),
            }
        })
    }

    fn receive_agent(&self, workflow_id: &str, mut status: WorkflowAgentStatus) {
        if let Some(session) = status.session.take() {
            self.others().upsert_session(&Shared::new(session));
        }
        self.set(|state| state.apply_agent_status(workflow_id, &status));
    }

    // Reading.

    /// Reads the workflows of the open project, and what replaced its tasks.
    pub fn load_workflows(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            let project_id = this.window().current_project_id();
            let call = this.memory().list.next();
            drop(this.load_supersessions());
            let Some(project_id) = project_id else {
                this.set(|state| {
                    state.project_id = None;
                    state.summaries = Shared::default();
                });
                return;
            };
            let summaries = match this.window().list_workflows(&project_id).await {
                Ok(summaries) => summaries,
                // What is on screen stays, unless it is of another project.
                Err(_) if this.get().project_id.as_ref() == Some(&project_id) => return,
                Err(_) => Vec::new(),
            };
            if this.memory().list.is(call) {
                this.set(|state| {
                    state.project_id = Some(project_id);
                    state.summaries = summaries.into();
                });
            }
        })
    }

    /// Reads every workflow of every project. A call while a read runs has the list read once more after
    /// it, and both calls end then.
    pub fn load_all_workflows(&self) -> Running<()> {
        let under_way = self.memory().entries_load.borrow().clone();
        if let Some(load) = under_way {
            self.memory().entries_rerun.set(true);
            return self.start(load);
        }
        let this = self.clone();
        self.memory().entries_loading.set(true);
        let load = self.start(async move {
            loop {
                this.memory().entries_rerun.set(false);
                this.set(|state| state.entries_load_failed = false);
                let entries = this.window().list_all_workflows().await;
                this.set(|state| match entries {
                    Ok(entries) => {
                        state.entries = share_entries(&state.entries, entries);
                        state.entries_loaded = true;
                        state.entries_load_failed = false;
                    }
                    Err(_) if !state.entries_loaded => state.entries_load_failed = true,
                    // The core has reported it, and the last list stays.
                    Err(_) => {}
                });
                if !this.memory().entries_rerun.get() {
                    break;
                }
            }
            this.memory().entries_loading.set(false);
            this.memory().entries_load.replace(None);
        });
        let load = load.boxed_local().shared();
        if self.memory().entries_loading.get() {
            self.memory().entries_load.replace(Some(load.clone()));
        }
        self.start(load)
    }

    pub fn load_supersessions(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            let project_id = this.window().current_project_id();
            let call = this.memory().supersessions.next();
            let Some(project_id) = project_id else {
                if !this.get().superseded_by.is_empty() {
                    this.set(|state| state.superseded_by = Shared::default());
                }
                return;
            };
            let Ok(supersessions) = this.window().list_supersessions(&project_id).await else {
                return;
            };
            let current = this.window().current_project_id();
            if this.memory().supersessions.is(call) && current.as_ref() == Some(&project_id) {
                this.set(|state| {
                    state.superseded_by = share_supersessions(&state.superseded_by, supersessions);
                });
            }
        })
    }

    /// Reads the workflows of other projects that cards of the board belong to. One that cannot be read is
    /// left out.
    pub fn load_home_summaries(&self, home_project_ids: Vec<String>) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            let own = this.window().current_project_id();
            let wanted: IndexSet<String> = home_project_ids
                .into_iter()
                .filter(|id| !id.is_empty() && Some(id) != own.as_ref())
                .collect();
            let call = this.memory().home.next();
            let loaded: RefCell<IndexMap<String, Shared<Vec<WorkflowSummary>>>> =
                RefCell::default();
            join_all(wanted.into_iter().map(|project_id| {
                let (this, loaded) = (&this, &loaded);
                async move {
                    match this.window().list_workflows(&project_id).await {
                        Ok(summaries) => {
                            loaded.borrow_mut().insert(project_id, summaries.into());
                        }
                        Err(error) => {
                            this.window()
                                .report_failure("workflows", "home_summaries", &error);
                        }
                    }
                }
            }))
            .await;
            if this.memory().home.is(call) {
                this.set(|state| state.home_summaries = Shared::new(loaded.into_inner()));
            }
        })
    }

    /// Reads the workflow the page has open.
    pub fn load_detail(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            let open = this.selected();
            let call = this.memory().detail.next();
            let Some(open) = open else { return };
            let asked = this
                .window()
                .workflow_detail(&open.project_id, &open.workflow_id);
            let Ok(detail) = asked.await else { return };
            let still_open = this.get().selected_workflow_id.as_ref() == Some(&open.workflow_id);
            if !this.memory().detail.is(call) || !still_open {
                return;
            }
            this.set(|state| {
                let selected = state.selected_task_key.take();
                state.selected_task_key =
                    selected.filter(|key| detail.tasks.iter().any(|task| task.key == *key));
                state.detail = Some(detail.into());
            });
        })
    }

    /// Opens a workflow on the page, or none. The same workflow again only moves the selection.
    pub fn select_workflow(
        &self,
        home_project_id: Option<&str>,
        workflow_id: Option<&str>,
        task_key: Option<&str>,
    ) {
        let before = self.get();
        // The original keeps an empty id, and opens nothing for it.
        let opens = workflow_id.is_some_and(|id| !id.is_empty());
        let same = workflow_id.is_some()
            && workflow_id == before.selected_workflow_id.as_deref()
            && home_project_id == before.view_project_id.as_deref();
        self.set(|state| {
            state.select_task(task_key);
            if !same {
                state.view_project_id = home_project_id.filter(|_| opens).map(str::to_owned);
                state.selected_workflow_id = workflow_id.map(str::to_owned);
                state.detail = None;
            }
        });
        if opens && !(same && before.detail.is_some()) {
            drop(self.load_detail());
        }
    }

    /// Reads again what a change of a workflow can have touched.
    pub fn handle_changed(&self, event: &WorkflowChangedEvent) {
        let before = self.get();
        drop(self.load_all_workflows());
        if before.view_project_id.as_ref() == Some(&event.project_id)
            && before.selected_workflow_id.as_ref() == Some(&event.workflow_id)
        {
            drop(self.load_detail());
        }
        if before.project_id.as_ref() == Some(&event.project_id) {
            drop(self.load_workflows());
        } else if before.home_summaries.contains_key(&event.project_id) {
            drop(self.load_home_summaries(before.home_summaries.keys().cloned().collect()));
        }
        if let Some(focus) = &before.link_focus
            && focus.detail.workflow.id == event.workflow_id
        {
            let pending = self
                .memory()
                .pending_links
                .borrow()
                .as_ref()
                .map(|pending| (pending.task_id == focus.task_id, pending.kept));
            // A read of another card's links is not to be replaced by this one.
            if pending.is_none_or(|(same_card, _)| same_card) {
                let kept = pending.map_or(focus.kept, |(_, kept)| kept);
                drop(self.load_links(
                    &focus.task_id,
                    &focus.home_project_id,
                    &event.workflow_id,
                    kept,
                ));
            }
        }
        drop(self.refresh_watched(&event.workflow_id));
    }

    // The links of a card on the board.

    fn load_links(
        &self,
        task_id: &str,
        home_project_id: &str,
        workflow_id: &str,
        kept: bool,
    ) -> Running<()> {
        let call = self.memory().links.next();
        self.memory().pending_links.replace(Some(PendingLinks {
            task_id: task_id.to_owned(),
            kept,
        }));
        self.set(|state| state.link_focus_loading = true);
        let asked = self.window().workflow_detail(home_project_id, workflow_id);
        let (this, task_id, home_project_id) =
            (self.clone(), task_id.to_owned(), home_project_id.to_owned());
        self.start(async move {
            let detail = asked.await;
            if !this.memory().links.is(call) {
                return;
            }
            this.memory().pending_links.replace(None);
            this.set(|state| {
                state.link_focus = detail.ok().map(|detail| {
                    Shared::new(LinkFocus {
                        task_id,
                        home_project_id,
                        detail: detail.into(),
                        kept,
                    })
                });
                state.link_focus_loading = false;
            });
        })
    }

    /// Shows a card's links until they are closed.
    pub fn show_links(
        &self,
        task_id: &str,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Running<()> {
        self.load_links(task_id, home_project_id, workflow_id, true)
    }

    /// Shows a card's links while the pointer is on them. It changes nothing while links are kept.
    pub fn preview_links(
        &self,
        task_id: &str,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Running<()> {
        let state = self.get();
        let shown = state
            .link_focus
            .as_ref()
            .is_some_and(|focus| focus.kept || focus.task_id == task_id);
        let pending = self
            .memory()
            .pending_links
            .borrow()
            .as_ref()
            .is_some_and(|pending| pending.kept || pending.task_id == task_id);
        if shown || pending {
            return self.start(future::ready(()));
        }
        self.load_links(task_id, home_project_id, workflow_id, false)
    }

    pub fn end_preview(&self, task_id: &str) {
        let pending = self
            .memory()
            .pending_links
            .borrow()
            .as_ref()
            .is_some_and(|pending| pending.task_id == task_id && !pending.kept);
        if pending {
            self.clear_links();
            return;
        }
        self.set(|state| {
            let preview = |focus: &Shared<LinkFocus>| focus.task_id == task_id && !focus.kept;
            state.link_focus.take_if(|focus| preview(focus));
        });
    }

    pub fn clear_links(&self) {
        self.memory().links.next();
        self.memory().pending_links.replace(None);
        self.set(|state| {
            state.link_focus = None;
            state.link_focus_loading = false;
        });
    }

    // The workflows windows show.

    /// Keeps a workflow in `watched_details` until what comes back is dropped.
    pub fn watch_detail(&self, home_project_id: &str, workflow_id: &str) -> DetailWatch {
        let before = self.get().watched_details.get(workflow_id).cloned();
        let watched = WatchedDetail {
            home_project_id: home_project_id.to_owned(),
            watchers: before.as_ref().map_or(0, |watched| watched.watchers) + 1,
            detail: before.as_ref().and_then(|watched| watched.detail.clone()),
            read_failure: before.as_ref().and_then(|watched| watched.read_failure),
        };
        let read = before.is_none() || watched.read_failure.is_some();
        self.put_watched(workflow_id, watched);
        if read {
            drop(self.refresh_watched(workflow_id));
        }
        DetailWatch {
            workflows: self.clone(),
            workflow_id: workflow_id.to_owned(),
        }
    }

    fn end_watch(&self, workflow_id: &str) {
        let Some(watched) = self.get().watched_details.get(workflow_id).cloned() else {
            return;
        };
        let last = watched.watchers <= 1;
        if last {
            self.memory().watched_reads.borrow_mut().remove(workflow_id);
        }
        self.set(|state| {
            state.watched_details.change(|details| {
                details.shift_remove(workflow_id);
                if !last {
                    details.insert(
                        workflow_id.to_owned(),
                        watched.with(|watched| watched.watchers -= 1),
                    );
                }
            });
        });
    }

    fn put_watched(&self, workflow_id: &str, watched: WatchedDetail) {
        self.set(|state| {
            state.watched_details.change(|details| {
                details.insert(workflow_id.to_owned(), watched.into());
            });
        });
    }

    /// Reads one workflow that windows show, or does nothing when none does.
    fn refresh_watched(&self, workflow_id: &str) -> Running<()> {
        let Some(watched) = self.get().watched_details.get(workflow_id).cloned() else {
            return self.start(future::ready(()));
        };
        let call = self.memory().watched.next();
        self.memory()
            .watched_reads
            .borrow_mut()
            .insert(workflow_id.to_owned(), call);
        let asked = self
            .window()
            .workflow_detail(&watched.home_project_id, workflow_id);
        let (this, workflow_id) = (self.clone(), workflow_id.to_owned());
        self.start(async move {
            let detail = asked.await;
            if this.memory().watched_reads.borrow().get(&workflow_id) != Some(&call) {
                return;
            }
            let Some(watched) = this.get().watched_details.get(&workflow_id).cloned() else {
                return;
            };
            let mut watched = WatchedDetail::clone(&watched);
            match detail {
                Ok(detail) => {
                    watched.detail = Some(detail.into());
                    watched.read_failure = None;
                }
                Err(error) => {
                    let text = this.window().describe_error(&error);
                    let gone = text.contains(&refusals::not_found(&workflow_id).english());
                    let failure = if gone {
                        WatchedReadFailure::Gone
                    } else {
                        WatchedReadFailure::Unreadable
                    };
                    if watched.read_failure == Some(failure) {
                        return;
                    }
                    watched.read_failure = Some(failure);
                }
            }
            this.put_watched(&workflow_id, watched);
        })
    }

    pub fn load_watched_details(&self) -> Running<()> {
        let state = self.get();
        let reads: Vec<_> = state
            .watched_details
            .keys()
            .map(|id| self.refresh_watched(id))
            .collect();
        self.start(async move {
            join_all(reads).await;
        })
    }

    // Changing the workflow that is open.

    /// Makes a workflow, from a task of the project or from nothing. `None` when it failed.
    pub fn create_workflow(
        &self,
        project_id: &str,
        source_task_id: Option<&str>,
    ) -> Running<Option<Workflow>> {
        let (this, created) = (
            self.clone(),
            self.window().create_workflow(project_id, source_task_id),
        );
        self.start(async move {
            match created.await {
                Ok(workflow) => {
                    this.load_all_workflows().await;
                    Some(workflow)
                }
                Err(error) => {
                    this.report(t!("Couldn't create the workflow"), &error, "create");
                    None
                }
            }
        })
    }

    pub fn rename_workflow(&self, title: &str) -> Running<bool> {
        self.done_on_selected(t!("Couldn't rename the workflow"), |window, project, id| {
            window.rename_workflow(project, id, title)
        })
    }

    pub fn delete_workflow(&self, options: Option<&WorkflowDeleteOptions>) -> Running<bool> {
        let open = self.get().selected_workflow_id.clone();
        let deleted = self
            .on_selected(t!("Couldn't delete the workflow"), |window, project, id| {
                window.delete_workflow(project, id, options)
            });
        let this = self.clone();
        self.start(async move {
            let Some(report) = deleted.await else {
                return false;
            };
            this.tell_not_deleted(&report.failed);
            this.set(|state| {
                if state.selected_workflow_id == open {
                    state.view_project_id = None;
                    state.selected_workflow_id = None;
                    state.detail = None;
                    state.selected_task_key = None;
                }
            });
            future::join(this.load_workflows(), this.load_all_workflows()).await;
            true
        })
    }

    /// Starts the workflow. `reset_task_ids` are the started tasks the person agreed to reset.
    pub fn start_workflow(&self, reset_task_ids: &[String]) -> Running<bool> {
        let started = self.on_selected(t!("Couldn't start the workflow"), |window, project, id| {
            window.start_workflow(project, id, reset_task_ids)
        });
        let this = self.clone();
        self.start(async move {
            let report = started.await;
            match &report {
                Some(report) => this.tell_counted_finished(&report.counted_finished),
                None => drop(this.load_detail()),
            }
            report.is_some()
        })
    }

    pub fn pause_workflow(&self) -> Running<bool> {
        let paused = self.on_selected(t!("Couldn't pause the workflow"), |window, project, id| {
            window.pause_workflow(project, id)
        });
        let this = self.clone();
        self.start(async move {
            let Some(report) = paused.await else {
                return false;
            };
            this.tell_still_running(&report.failed);
            true
        })
    }

    pub fn resume_workflow(&self) -> Running<bool> {
        self.done_on_selected(t!("Couldn't resume the workflow"), |window, project, id| {
            window.resume_workflow(project, id)
        })
    }

    /// Adds a task, selects it, and gives its key. `None` when it failed.
    pub fn add_task(&self, input: &WorkflowTaskInput) -> Running<Option<String>> {
        let added = self.on_selected(t!("Couldn't add the task"), |window, project, id| {
            window.add_workflow_task(project, id, input)
        });
        let this = self.clone();
        self.start(async move {
            let key = added.await?;
            this.set(|state| state.select_task(Some(&key)));
            Some(key)
        })
    }

    pub fn update_task(&self, key: &str, edit: &WorkflowTaskEdit) -> Running<bool> {
        self.done_on_selected(t!("Couldn't save the task"), |window, project, id| {
            window.update_workflow_task(project, id, key, edit)
        })
    }

    pub fn remove_task(&self, key: &str) -> Running<bool> {
        let removed = self.in_selected(|this, project, id| this.remove_task_in(project, id, key));
        let (this, key) = (self.clone(), key.to_owned());
        self.start(async move {
            let removed = removed.await;
            if removed {
                this.set(|state| {
                    state.selected_task_key.take_if(|selected| *selected == key);
                });
            }
            removed
        })
    }

    pub fn set_link(&self, blocker_key: &str, blocked_key: &str, linked: bool) -> Running<bool> {
        self.in_selected(|this, project, id| {
            this.set_link_in(project, id, blocker_key, blocked_key, linked)
        })
    }

    pub fn set_route(&self, key: &str, swimlane_ids: &[String]) -> Running<bool> {
        self.in_selected(|this, project, id| this.set_route_in(project, id, key, swimlane_ids))
    }

    pub fn set_wait(&self, key: &str, swimlane_ids: &[String]) -> Running<bool> {
        self.in_selected(|this, project, id| this.set_wait_in(project, id, key, swimlane_ids))
    }

    pub fn set_task_plan_approval(
        &self,
        key: &str,
        plan_approval: Option<PlanApproval>,
    ) -> Running<bool> {
        self.in_selected(|this, project, id| {
            this.set_task_plan_approval_in(project, id, key, plan_approval)
        })
    }

    /// Puts cards where hands dropped them, at once. `None` goes back to the automatic layout.
    pub fn set_positions(&self, positions: Option<&[WorkflowCanvasPosition]>) -> Running<bool> {
        self.set(|state| state.place_cards(positions));
        let saved = self.on_selected(t!("Couldn't save the layout"), |window, project, id| {
            window.set_workflow_positions(project, id, positions)
        });
        let this = self.clone();
        self.start(async move {
            let saved = saved.await.is_some();
            if !saved {
                drop(this.load_detail());
            }
            saved
        })
    }

    // Changing any workflow.

    pub fn set_task_plan_approval_in(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        key: &str,
        plan_approval: Option<PlanApproval>,
    ) -> Running<bool> {
        self.on_workflow(
            t!("Couldn't change plan approval"),
            self.window()
                .set_task_plan_approval(home_project_id, workflow_id, key, plan_approval),
        )
    }

    pub fn remove_task_in(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        key: &str,
    ) -> Running<bool> {
        self.on_workflow(
            t!("Couldn't remove the task"),
            self.window()
                .remove_workflow_task(home_project_id, workflow_id, key),
        )
    }

    pub fn set_link_in(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        blocker_key: &str,
        blocked_key: &str,
        linked: bool,
    ) -> Running<bool> {
        let failure = if linked {
            t!("Couldn't link the tasks")
        } else {
            t!("Couldn't remove the link")
        };
        self.on_workflow(
            failure,
            self.window().set_workflow_link(
                home_project_id,
                workflow_id,
                blocker_key,
                blocked_key,
                linked,
            ),
        )
    }

    /// The tasks of a board that can join the workflow. None when they could not be read.
    pub fn list_join_candidates(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        board_project_id: &str,
    ) -> Running<Vec<WorkflowJoinCandidate>> {
        let found =
            self.window()
                .list_join_candidates(home_project_id, workflow_id, board_project_id);
        let this = self.clone();
        self.start(async move {
            found.await.unwrap_or_else(|error| {
                this.report(t!("Couldn't list the board's tasks"), &error, "action");
                Vec::new()
            })
        })
    }

    /// Makes a task wait for a card outside the workflow, which joins it.
    pub fn add_card_blocker_in(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        blocked_key: &str,
        card: &BlockerCard,
    ) -> Running<bool> {
        self.on_workflow(
            t!("Couldn't link the tasks"),
            self.window()
                .add_card_blocker(home_project_id, workflow_id, blocked_key, card),
        )
    }

    pub fn set_route_in(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        key: &str,
        swimlane_ids: &[String],
    ) -> Running<bool> {
        self.on_workflow(
            t!("Couldn't change the route"),
            self.window()
                .set_workflow_route(home_project_id, workflow_id, key, swimlane_ids),
        )
    }

    pub fn set_wait_in(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        key: &str,
        swimlane_ids: &[String],
    ) -> Running<bool> {
        self.on_workflow(
            t!("Couldn't change where the task waits"),
            self.window()
                .set_workflow_wait(home_project_id, workflow_id, key, swimlane_ids),
        )
    }

    pub fn set_positions_in(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        positions: &[WorkflowCanvasPosition],
    ) -> Running<bool> {
        self.on_workflow(
            t!("Couldn't save the layout"),
            self.window()
                .set_workflow_positions(home_project_id, workflow_id, Some(positions)),
        )
    }

    // Telling the person.

    fn tell_still_running(&self, failed: &[WorkflowAgentFailure]) {
        if failed.is_empty() {
            return;
        }
        let tasks = numbers(failed.iter().map(|failure| failure.display_id));
        self.window().add_toast(Toast::new(
            ToastVariant::Error,
            t!(
                "{count, plural, one {Couldn't pause # agent} other {Couldn't pause # agents}}",
                count = failed.len()
            ),
            t!("Still running: {tasks}.", tasks = tasks),
        ));
    }

    fn tell_counted_finished(&self, finished: &[WorkflowFinishedTakeIn]) {
        if finished.is_empty() {
            return;
        }
        let tasks = numbers(finished.iter().map(|task| task.display_id));
        let single = match finished {
            [task] => Some(ToastTask {
                project_id: task.project_id.clone(),
                task_id: task.task_id.clone(),
            }),
            _ => None,
        };
        let toast = Toast::new(
            ToastVariant::Info,
            t!(
                "{count, plural, one {Counted # task as finished} other {Counted # tasks as finished}}",
                count = finished.len()
            ),
            t!("Already in Done: {tasks}.", tasks = tasks),
        );
        self.window().add_toast(toast.opening(single));
    }

    fn tell_not_deleted(&self, failed: &[WorkflowDeleteFailure]) {
        for failure in failed {
            let toast = Toast::new(
                ToastVariant::Error,
                t!("Couldn't delete task"),
                t!(
                    "#{displayId} stays in To Do. {reason}",
                    displayId = failure.display_id.to_string(),
                    reason = self.window().as_sentence(&failure.reason)
                ),
            );
            self.window().add_toast(toast.opening(Some(ToastTask {
                project_id: failure.project_id.clone(),
                task_id: failure.task_id.clone(),
            })));
        }
    }
}

/// `#1, #2`
fn numbers(display_ids: impl Iterator<Item = Number>) -> String {
    let texts: Vec<String> = display_ids.map(|id| format!("#{id}")).collect();
    texts.join(", ")
}
