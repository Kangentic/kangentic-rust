//! Whether the app approves an agent's plan, kept beside each session in the file that the agent's hook reads. Only
//! where `may_start.rs` lets agents start.
//!
//! The writer waits for a read of its file and holds a lock while it reads a board, so it never works on the desk's
//! thread. What it reads there it asks for, one question at a time.

use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_core::adapter::Feature;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_launch::plan_approval::{
    AgentChoice, DecisionHost, OpenRead, PlanApprovalDecision, PlanApprovalHost,
    PlanApprovalSpawns, PlanApprovalWriter, PlanBoards, ResolveEffectiveMode, StoredApproval,
    StoredMode, WorkflowMembership, WorkflowNotices, WorkflowStore, WorkflowTasks,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_config::config::app_config;
use kangentic_config::outside::OpenReads as _;
use kangentic_ipc_handlers::board::PlanApprovals;
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_ipc_session_handlers::app_thread::{AppThread, app_thread};
use kangentic_startup::files::{JsonFiles, OpenReads, WriteOptions};

use kangentic_database::SystemStamps;
use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
use kangentic_ipc_helpers::plan_exit_target::plan_exit_target_for;
use kangentic_ipc_helpers::task_profile::BoardProfileList;
use kangentic_protocol::events::event::BoardChange;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_shared_types::{
    BoardProfile, Project, Session, Swimlane, Task, Workflow, WorkflowDraft, WorkflowStepPlan,
};
use kangentic_transition_engine::spawn_preamble::resolve_effective_permission_mode;
use kangentic_workflows::app::Databases as _;
use kangentic_workflows::{WorkflowError, Workflows};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::desk::Desk;
use crate::pty::live::LiveAgents;

use crate::shared::{AppProjects, AppSettings, BoardBus, Shared};

type Writer = Arc<PlanApprovalWriter<PlansFromDesk>>;

/// `refreshPlanApprovals`, for the parts that are made before the writer. Until then nothing waits for one.
#[derive(Clone, Default)]
pub struct WriterLater(Rc<OnceCell<Writer>>);

impl PlanApprovals for WriterLater {
    fn refresh(&self, project_id: Option<&str>) {
        if let Some(writer) = self.0.get() {
            writer.schedule_refresh(project_id);
        }
    }
}

/// What the writer hears of a session, in the order it happened.
enum News {
    Changed(Box<Session>),
    Gone(String),
}

/// See the module.
pub struct PlanSide {
    writer: WriterLater,
    app: PlansFromDesk,
    manager: Rc<SessionManager>,
    board: BoardBus,
    runtime: Handle,
    /// Keeps what the questions are asked of.
    desk: Rc<PlanDesk>,
    live: LiveSpawns,
    heard: Rc<RefCell<Vec<Subscription>>>,
}

/// What the starts of sessions leave for the writer.
type LiveSpawns = Arc<PlanApprovalSpawns>;

impl PlanSide {
    /// Has to be called on the desk's thread, inside its `LocalSet`. `writer` is what the other parts ask.
    pub fn new(
        desk: &Desk,
        shared: &Shared,
        live: &LiveAgents,
        (registry, profiles): (&Arc<AgentRegistry>, &Rc<dyn BoardProfileList>),
        workflows: &Rc<Workflows>,
        writer: WriterLater,
    ) -> Self {
        let on_desk = Rc::new(PlanDesk {
            workflows: Rc::clone(workflows),
            projects: shared.projects.clone(),
            profiles: Rc::clone(profiles),
            manager: Rc::clone(&live.side.manager),
        });
        let (asked, jobs) = app_thread::<PlanDesk>();
        tokio::task::spawn_local(jobs.serve(&on_desk));
        Self {
            writer,
            app: PlansFromDesk {
                desk: asked,
                registry: Arc::clone(registry),
                settings: shared.settings.clone(),
                files: Arc::clone(&desk.writer),
                open_reads: Arc::clone(&desk.open_reads),
            },
            manager: Rc::clone(&live.side.manager),
            board: shared.board.clone(),
            runtime: desk.runtime.clone(),
            desk: on_desk,
            live: Arc::clone(&live.side.holds.plan_approvals),
            heard: Rc::default(),
        }
    }

    /// `startPlanApprovalWriter`
    pub fn start(&self) {
        let writer = {
            // Its timers run on the runtime with the threads, because its passes ask this one.
            let _runtime = self.runtime.enter();
            PlanApprovalWriter::start(
                Arc::new(self.app.clone()),
                Arc::new(SystemFiles),
                Arc::clone(&self.live),
                Platform::current(),
            )
        };
        // The core starts it once.
        let _ = self.writer.0.set(Arc::clone(&writer));
        let (tell, mut told) = unbounded_channel::<News>();
        let working = Arc::clone(&writer);
        self.runtime.spawn(async move {
            while let Some(news) = told.recv().await {
                let writer = Arc::clone(&working);
                let work = tokio::task::spawn_blocking(move || match news {
                    News::Changed(session) => writer.note_session(&session),
                    News::Gone(session_id) => writer.forget_session(&session_id),
                });
                if let Err(error) = work.await {
                    tracing::error!(
                        "[plan-approval] A change of a session was not taken over: {error}"
                    );
                }
            }
        });
        self.hear(&tell);
        let refreshed = Arc::downgrade(&writer);
        self.board.listen(move |project_id, change| {
            if let Some(writer) = refreshed.upgrade() {
                let is_column = change.change == BoardChange::SwimlaneUpdated;
                writer.schedule_refresh(is_column.then_some(project_id));
            }
        });
        let asked = Arc::downgrade(&writer);
        self.manager.set_plan_approval_lookup(move |id| {
            asked.upgrade().is_some_and(|writer| writer.approves(id))
        });
        for session in self.manager.list_sessions() {
            // It hears for as long as the core runs.
            let _ = tell.send(News::Changed(Box::new(session)));
        }
    }

    fn hear(&self, tell: &UnboundedSender<News>) {
        let kinds = [
            EventKind::SessionChanged,
            EventKind::SessionRemoved,
            EventKind::Exit,
        ];
        let events = self.manager.events();
        let hear = |kind| {
            let tell = tell.clone();
            events.on(kind, move |event| {
                let news = match event {
                    ManagerEvent::SessionChanged { session, .. } => News::Changed(session.clone()),
                    ManagerEvent::SessionRemoved { session_id, .. }
                    | ManagerEvent::Exit { session_id, .. } => News::Gone(session_id.clone()),
                    _ => return,
                };
                let _ = tell.send(news);
            })
        };
        self.heard.borrow_mut().extend(kinds.map(hear));
    }

    /// `dispose`. It waits for nothing.
    pub fn ending(&self) -> impl FnOnce() + use<> {
        let (heard, writer) = (Rc::clone(&self.heard), self.writer.clone());
        let desk = Rc::clone(&self.desk);
        move || {
            drop(heard.take());
            if let Some(writer) = writer.0.get() {
                writer.dispose();
            }
            drop(desk);
        }
    }
}

/// What has to be asked on the desk's thread.
struct PlanDesk {
    workflows: Rc<Workflows>,
    projects: AppProjects,
    profiles: Rc<dyn BoardProfileList>,
    manager: Rc<SessionManager>,
}

impl PlanDesk {
    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>, WorkflowError> {
        let database = self.projects.get(project_id)?;
        Ok(TaskRepository::new(&database, &SystemStamps).get_by_id(task_id)?)
    }

    fn columns(&self, project_id: &str) -> Result<Vec<Swimlane>, WorkflowError> {
        let database = self.projects.get(project_id)?;
        Ok(SwimlaneRepository::new(&database, &SystemStamps).list()?)
    }
}

/// Why the desk did not answer, as another thread can have it.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{caught}")]
pub struct PlanFailure {
    caught: Caught,
    is_database: bool,
}

impl PlanFailure {
    fn of(error: &WorkflowError) -> Self {
        Self {
            caught: caught(error),
            is_database: error.is_sqlite(),
        }
    }

    /// Said once the core is on its way out.
    fn closing() -> Self {
        Self {
            caught: Caught::named("Error", "Kangentic is closing."),
            is_database: false,
        }
    }
}

type Answer<T> = Result<T, PlanFailure>;

/// The boards, asked from any thread.
#[derive(Clone)]
pub struct PlansFromDesk {
    desk: AppThread<PlanDesk>,
    registry: Arc<AgentRegistry>,
    settings: AppSettings,
    files: Arc<JsonFiles>,
    open_reads: Arc<OpenReads>,
}

impl PlansFromDesk {
    /// Asks about one board.
    fn try_desk<T: Send + 'static>(
        &self,
        work: impl FnOnce(&PlanDesk) -> Result<T, WorkflowError> + Send + 'static,
    ) -> Answer<T> {
        let answer = self
            .desk
            .ask(move |desk| work(desk).map_err(|error| PlanFailure::of(&error)));
        answer.unwrap_or_else(|| Err(PlanFailure::closing()))
    }

    /// Asks the workflows, which read every board.
    fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Workflows) -> T + Send + 'static,
    ) -> Option<T> {
        self.desk.ask(move |desk| work(&desk.workflows))
    }

    fn try_ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Workflows) -> Result<T, WorkflowError> + Send + 'static,
    ) -> Answer<T> {
        self.try_desk(move |desk| work(&desk.workflows))
    }
}

fn owned(text: Option<&str>) -> Option<String> {
    text.map(str::to_owned)
}

impl PlanBoards for PlansFromDesk {
    fn project(&self, project_id: &str) -> Option<Project> {
        let id = project_id.to_owned();
        self.ask(move |workflows| workflows.project(&id)).flatten()
    }

    fn task_profile(
        &self,
        task_id: &str,
        profile_id: Option<&str>,
        project_path: Option<&str>,
    ) -> Option<BoardProfile> {
        let (task, profile, path) = (task_id.to_owned(), owned(profile_id), owned(project_path));
        self.ask(move |workflows| {
            workflows.task_profile(&task, profile.as_deref(), path.as_deref())
        })
        .flatten()
    }

    fn with_profile(
        &self,
        column: &Swimlane,
        profile: Option<&BoardProfile>,
        columns: &[Swimlane],
    ) -> Swimlane {
        let (asked, profile, columns) = (column.clone(), profile.cloned(), columns.to_vec());
        self.ask(move |workflows| workflows.with_profile(&asked, profile.as_ref(), &columns))
            .unwrap_or_else(|| column.clone())
    }

    fn target_agent(&self, choice: AgentChoice<'_>) -> String {
        let AgentChoice {
            task_override,
            column,
            task,
            project_default,
        } = choice;
        let [task_override, column, task, project_default] =
            [task_override, column, task, project_default].map(owned);
        let agent = self.ask(move |workflows| {
            workflows.target_agent(AgentChoice {
                task_override: task_override.as_deref(),
                column: column.as_deref(),
                task: task.as_deref(),
                project_default: project_default.as_deref(),
            })
        });
        agent.unwrap_or_default()
    }

    fn agent_plans(&self, agent: &str) -> Option<WorkflowStepPlan> {
        let agent = agent.to_owned();
        self.ask(move |workflows| workflows.agent_plans(&agent))
            .flatten()
    }
}

impl WorkflowStore for PlansFromDesk {
    type Failure = PlanFailure;

    fn is_database_failure(failure: &PlanFailure) -> bool {
        failure.is_database
    }

    fn has_database(&self, project_id: &str) -> Answer<bool> {
        let id = project_id.to_owned();
        self.try_ask(move |workflows| workflows.has_database(&id))
    }

    fn columns(&self, project_id: &str) -> Vec<Swimlane> {
        let id = project_id.to_owned();
        self.ask(move |workflows| WorkflowStore::columns(workflows, &id))
            .unwrap_or_default()
    }

    fn workflow(&self, home_project_id: &str, workflow_id: &str) -> Answer<Option<Workflow>> {
        let (home, id) = (home_project_id.to_owned(), workflow_id.to_owned());
        self.try_ask(move |workflows| WorkflowStore::workflow(workflows, &home, &id))
    }

    fn workflow_tasks(&self, home_project_id: &str, workflow_id: &str) -> Answer<WorkflowTasks> {
        let (home, id) = (home_project_id.to_owned(), workflow_id.to_owned());
        self.try_ask(move |workflows| WorkflowStore::workflow_tasks(workflows, &home, &id))
    }

    fn write_adopted_draft(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        draft: &WorkflowDraft,
    ) -> Answer<bool> {
        let (home, id, draft) = (
            home_project_id.to_owned(),
            workflow_id.to_owned(),
            draft.clone(),
        );
        self.try_ask(move |workflows| workflows.write_adopted_draft(&home, &id, &draft))
    }

    fn clear_legacy_plan_approval(&self, home_project_id: &str, workflow_id: &str) -> Answer<()> {
        let (home, id) = (home_project_id.to_owned(), workflow_id.to_owned());
        self.try_ask(move |workflows| workflows.clear_legacy_plan_approval(&home, &id))
    }

    fn set_task_plan_approval(
        &self,
        project_id: &str,
        task_id: &str,
        approval: &StoredApproval,
    ) -> Answer<()> {
        let (project, task, approval) =
            (project_id.to_owned(), task_id.to_owned(), approval.clone());
        self.try_ask(move |workflows| {
            WorkflowStore::set_task_plan_approval(workflows, &project, &task, &approval)
        })
    }

    fn report_adoption(&self, failure: &PlanFailure) {
        let error = failure.caught.clone();
        self.desk.tell(move |desk| {
            desk.workflows
                .report_adoption(&WorkflowError::App(Box::new(error)));
        });
    }
}

impl WorkflowNotices for PlansFromDesk {
    type Failure = PlanFailure;

    fn memberships(&self, project_id: &str) -> Answer<Vec<WorkflowMembership>> {
        let id = project_id.to_owned();
        self.try_ask(move |workflows| workflows.memberships(&id))
    }

    fn project_ids(&self) -> Answer<Vec<String>> {
        self.try_ask(WorkflowNotices::project_ids)
    }

    fn open_workflows(&self, project_id: &str) -> Answer<Vec<Workflow>> {
        let id = project_id.to_owned();
        self.try_ask(move |workflows| WorkflowNotices::open_workflows(workflows, &id))
    }

    fn notify_changed(&self, home_project_id: &str, workflow_id: &str) {
        let (home, id) = (home_project_id.to_owned(), workflow_id.to_owned());
        self.desk
            .tell(move |desk| WorkflowNotices::notify_changed(&*desk.workflows, &home, &id));
    }
}

impl DecisionHost for PlansFromDesk {
    fn task(&self, project_id: &str, task_id: &str) -> Answer<Option<Task>> {
        let (project, id) = (project_id.to_owned(), task_id.to_owned());
        self.try_desk(move |desk| desk.task(&project, &id))
    }

    fn board_columns(&self, project_id: &str) -> Answer<Vec<Swimlane>> {
        let id = project_id.to_owned();
        self.try_desk(move |desk| desk.columns(&id))
    }

    fn workflow_of_task(&self, task: &Task, project_id: &str) -> Answer<Option<Workflow>> {
        let (task, project) = (task.clone(), project_id.to_owned());
        self.try_ask(move |workflows| workflows.workflow_of_task(&task, &project))
    }

    fn board_waits(
        &self,
        project_id: &str,
        columns: &[Swimlane],
        task: &Task,
    ) -> Answer<HashSet<String>> {
        let (project, columns, task) = (project_id.to_owned(), columns.to_vec(), task.clone());
        self.try_ask(move |workflows| Ok(workflows.board_waits(&project, &columns, &task)))
    }

    fn plan_exit_target(
        &self,
        task: &Task,
        columns: &[Swimlane],
        project_path: Option<&str>,
    ) -> Option<Swimlane> {
        let (task, columns, path) = (task.clone(), columns.to_vec(), owned(project_path));
        let target = self.desk.ask(move |desk| {
            let from = &task.swimlane_id;
            // The columns are here already, so nothing can fail to be read.
            plan_exit_target_for(
                &*desk.profiles,
                &task,
                from,
                columns.as_slice(),
                path.as_deref(),
            )
            .ok()
            .flatten()
        });
        target.flatten()
    }

    fn global_permission_mode(&self, project_path: Option<&str>) -> StoredMode {
        let configs = &self.settings.configs;
        app_config(&configs.effective_config(project_path.map(Path::new)))
            .agent
            .permission_mode
    }

    fn effective_mode(&self) -> ResolveEffectiveMode {
        resolve_effective_permission_mode
    }
}

impl PlanApprovalHost for PlansFromDesk {
    fn agent_can_approve(&self, session_id: &str) -> bool {
        let id = session_id.to_owned();
        let name = self
            .desk
            .ask(move |desk| desk.manager.sessions().session_agent_name(&id));
        let adapter = name
            .flatten()
            .and_then(|name| self.registry.get(&name).cloned());
        adapter.is_some_and(|adapter| adapter.has(Feature::SupportsPlanAutoApproval))
    }

    fn open_read_blocking_rename(&self, path: &str) -> Option<OpenRead> {
        self.open_reads.blocking_rename(Path::new(path))
    }

    fn write_decision(&self, path: &str, decision: &PlanApprovalDecision) -> bool {
        let options = WriteOptions {
            create_folder: false,
            ..WriteOptions::default()
        };
        self.files.write(
            Path::new(path),
            &serde_json::json!(decision),
            "plan_approval",
            options,
        )
    }
}
