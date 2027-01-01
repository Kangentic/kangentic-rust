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
use kangentic_ipc_task_lifecycle::agents::plan_exit_target::plan_exit_target_for;
use kangentic_ipc_task_lifecycle::tasks::task_profile::BoardProfileList;
use kangentic_protocol::events::event::BoardChange;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_shared_types::{
    BoardProfile, Project, Session, Swimlane, Task, Workflow, WorkflowDraft, WorkflowStepPlan,
};
use kangentic_transition_engine::spawn::spawn_preamble::resolve_effective_permission_mode;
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
}

/// Those of every board, because a plan may be approved on any of them.
fn columns_of_all_boards(
    projects: &AppProjects,
    project_id: &str,
) -> Result<Vec<Swimlane>, WorkflowError> {
    let database = projects.get(project_id)?;
    Ok(SwimlaneRepository::new(&database, &SystemStamps).list_all()?)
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

    fn project_columns(&self, project_id: &str) -> Answer<Vec<Swimlane>> {
        let id = project_id.to_owned();
        self.try_desk(move |desk| columns_of_all_boards(&desk.projects, &id))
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

#[cfg(test)]
mod tests {
    use kangentic_shared_types::{PermissionMode, PlanApproval};
    use serde_json::{Value, json};

    use super::*;
    use crate::artifacts::design_app::gone::{Gone, gone};

    /// What the writer has once the desk is gone, and a task and the columns of its board from before.
    struct Closing {
        folder: tempfile::TempDir,
        project: std::path::PathBuf,
        plans: PlansFromDesk,
        task: Task,
        columns: Vec<Swimlane>,
    }

    async fn closing() -> Closing {
        let Gone {
            project,
            desk,
            shared,
            known,
            folder,
            ..
        } = gone().await;
        let database = shared.projects.get(&project.id).unwrap();
        let columns = SwimlaneRepository::new(&database, &SystemStamps)
            .list_home()
            .unwrap();
        let input = json!({
            "title": "Paint it", "description": "", "swimlane_id": columns[0].id,
        });
        let task = TaskRepository::new(&database, &SystemStamps)
            .create(serde_json::from_value(input).unwrap())
            .unwrap();
        let plans = PlansFromDesk {
            desk: app_thread().0,
            registry: known.registry,
            settings: shared.settings.clone(),
            files: Arc::clone(&desk.writer),
            open_reads: Arc::clone(&desk.open_reads),
        };
        Closing {
            folder,
            project: project.path.into(),
            plans,
            task,
            columns,
        }
    }

    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn a_plan_on_another_board_finds_its_column() {
        let Gone {
            project,
            shared,
            folder: _folder,
            ..
        } = gone().await;
        let add = "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugs', 1, 0, 't');
            INSERT INTO swimlanes (id, board_id, name, position, created_at) VALUES ('triage', 'bugs', 'Triage', 0, 't')";
        let database = shared.projects.get(&project.id).unwrap();
        database.execute_batch(add).unwrap();
        drop(database);
        let columns = columns_of_all_boards(&shared.projects, &project.id).unwrap();
        let on_bugs = columns.iter().filter(|column| column.board_id == "bugs");
        let on_bugs: Vec<&str> = on_bugs.map(|column| column.id.as_str()).collect();
        assert_eq!(on_bugs, ["triage"]);
        assert!(columns.len() > 1, "the first board is there too");
    }

    fn says_closing<T>(answer: Answer<T>) -> bool {
        answer.is_err_and(|failure| {
            failure.to_string() == "Kangentic is closing."
                && !PlansFromDesk::is_database_failure(&failure)
        })
    }

    /// An empty answer would read as "the board has no such column or task", and a plan could be approved by it.
    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn nobody_approves_a_plan_for_a_board_that_cannot_be_asked_any_more() {
        let Closing {
            folder: _folder,
            plans,
            task,
            columns,
            ..
        } = closing().await;
        assert!(!plans.agent_can_approve("session"));
        let draft = WorkflowDraft {
            tasks: Vec::new(),
            links: Vec::new(),
        };
        let approval = StoredApproval::Known(PlanApproval::Automatic);
        let unanswered = [
            ("the database", says_closing(plans.has_database("p"))),
            ("the workflow", says_closing(plans.workflow("p", "w"))),
            ("its tasks", says_closing(plans.workflow_tasks("p", "w"))),
            (
                "the draft",
                says_closing(plans.write_adopted_draft("p", "w", &draft)),
            ),
            (
                "the old column",
                says_closing(plans.clear_legacy_plan_approval("p", "w")),
            ),
            (
                "the task's own answer",
                says_closing(plans.set_task_plan_approval("p", &task.id, &approval)),
            ),
            ("the members", says_closing(plans.memberships("p"))),
            ("the projects", says_closing(plans.project_ids())),
            ("open workflows", says_closing(plans.open_workflows("p"))),
            ("the task", says_closing(plans.task("p", &task.id))),
            ("the columns", says_closing(plans.project_columns("p"))),
            (
                "the task's workflow",
                says_closing(plans.workflow_of_task(&task, "p")),
            ),
            (
                "where a person moves it",
                says_closing(plans.board_waits("p", &columns, &task)),
            ),
        ];
        for (question, is_refused) in unanswered {
            assert!(is_refused, "{question}");
        }

        assert_eq!(plans.project("p"), None);
        assert_eq!(plans.task_profile(&task.id, None, None), None);
        assert_eq!(plans.agent_plans("claude"), None);
        assert_eq!(plans.plan_exit_target(&task, &columns, None), None);
        assert_eq!(plans.with_profile(&columns[1], None, &columns), columns[1]);
        assert!(plans.columns("p").is_empty());
        let choice = AgentChoice {
            task_override: Some("claude"),
            column: None,
            task: None,
            project_default: None,
        };
        assert_eq!(plans.target_agent(choice), "");
    }

    /// The hook of the agent reads this file. A folder that is gone belongs to a session that ended.
    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn a_decision_is_written_only_into_a_folder_that_is_there() {
        let Closing { folder, plans, .. } = closing().await;
        let decision = PlanApprovalDecision {
            approve: true,
            mode: StoredMode::Known(PermissionMode::AcceptEdits),
            detail: Some("Moved to Executing".to_owned()),
        };
        let file = folder.path().join("decision.json");
        assert!(plans.write_decision(&file.display().to_string(), &decision));
        let written: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let expected = json!({
            "approve": true, "mode": "acceptEdits", "detail": "Moved to Executing",
        });
        assert_eq!(written, expected);

        let gone = folder.path().join("ended");
        let file = gone.join("decision.json");
        assert!(!plans.write_decision(&file.display().to_string(), &decision));
        assert!(!gone.exists());
    }

    /// After an approval the agent goes on in this mode, and a project may be stricter than the app.
    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn an_agent_goes_on_in_the_mode_of_its_project_or_of_the_app() {
        let Closing {
            folder: _own,
            project,
            plans,
            ..
        } = closing().await;
        let app = plans.global_permission_mode(None);
        assert_eq!(app, StoredMode::Known(PermissionMode::AcceptEdits));
        std::fs::create_dir_all(project.join(".kangentic")).unwrap();
        let settings = json!({ "agent": { "permissionMode": "dontAsk" } });
        let file = project.join(".kangentic").join("config.json");
        std::fs::write(file, settings.to_string()).unwrap();
        let strict = plans.global_permission_mode(Some(&project.display().to_string()));
        assert_eq!(strict, StoredMode::Known(PermissionMode::DontAsk));
    }

    /// The writer goes on past a database that cannot be read. Any other failure ends its work.
    #[test]
    fn only_a_failure_of_the_database_counts_as_one() {
        let broken = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(11), None);
        for (error, is_database) in [
            (WorkflowError::from(broken), true),
            (WorkflowError::DatabaseClosed, false),
            (WorkflowError::Refused("no such project".to_owned()), false),
        ] {
            let failure = PlanFailure::of(&error);
            let counts = PlansFromDesk::is_database_failure(&failure);
            assert_eq!(counts, is_database, "{error}");
        }
        let refused = PlanFailure::of(&WorkflowError::Refused("no such project".to_owned()));
        assert_eq!(refused.to_string(), "no such project");
    }
}
