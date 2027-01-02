//! The real app behind the traits of [`app`](crate::app). Nothing is decided here.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_commands::MOVE_MESSAGE_MAX_CHARS;
use kangentic_automations::app::ErrorFacts;
use kangentic_config::config::{BoardConfigManager, ConfigManager, app_config};
use kangentic_config::databases::LentGlobal;
use kangentic_db_repositories::{BacklogRepository, BoardRepository, ProjectGroupRepository};
use kangentic_git_core::Git;
use kangentic_git_core::diff::diff_service::DiffService;
use kangentic_git_core::diff::diff_watcher::DiffWatcher;
use kangentic_ipc_task_lifecycle::agents::column_run_groups::RunGroups;
use kangentic_ipc_task_lifecycle::agents::queue_snapshot::read_queue_snapshot;
use kangentic_ipc_task_lifecycle::app::ColumnSlots;
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_ipc_task_lifecycle::worktrees::default_base_branch::resolve_project_default_base_branch;
use kangentic_pr::PrError;
use kangentic_pr::agent_delivery::AgentDelivery;
use kangentic_pr::git_actions::action_target::GitActionError;
use kangentic_pr::linking::PrLinks;
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use kangentic_shared_types::{
    AppConfig, ArchivedTasksPreview, BacklogTask, GitDiffFilesInput, GitDiffFilesResult,
    GitFileContentInput, GitFileContentResult, Number, PRChecks, PrChecksSendResult, ProjectBoard,
    ProjectGroup, QueueSnapshot, SessionSummary, Swimlane, Task, TaskMoveRecordOrigin, Workflow,
    WorkflowSummary,
};
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_usage_stats::merge_tool_breakdowns;
use kangentic_workflows::WorkflowMove;
use kangentic_workflows::Workflows;
use kangentic_workflows::agent::agent_app::Background;
use kangentic_workflows::app::Projects;
use tokio::sync::mpsc;

use crate::app::{
    Asked, ChecksFailure, PhoneBoards, PhoneDiffs, PhonePullRequests, PhoneWorkflows,
};
use crate::report::caught_error;

/// The databases and the settings of the desktop.
pub struct DesktopBoards {
    pub repos: ProjectRepos,
    pub global: Rc<dyn LentGlobal>,
    pub settings: Rc<ConfigManager>,
    pub board_settings: Rc<BoardConfigManager>,
    pub slots: Rc<dyn ColumnSlots>,
    pub spawn_progress: Rc<SpawnProgress>,
}

impl PhoneBoards for DesktopBoards {
    fn projects(&self) -> &dyn Projects {
        &*self.repos.projects
    }

    fn project_groups(&self) -> Asked<Vec<ProjectGroup>> {
        let mut groups = Vec::new();
        self.global.lend(&mut |global| {
            groups = ProjectGroupRepository::new(global, &*self.repos.stamps).list()?;
            Ok(())
        })?;
        Ok(groups)
    }

    fn boards(&self, project_id: &str) -> Asked<Vec<ProjectBoard>> {
        let database = self.repos.databases.get(project_id)?;
        Ok(BoardRepository::new(&database, &*self.repos.stamps).list()?)
    }

    fn columns(&self, project_id: &str) -> Asked<Vec<Swimlane>> {
        Ok(self.repos.of(Some(project_id))?.swimlanes().list_all()?)
    }

    fn tasks(&self, project_id: &str, column_id: Option<&str>) -> Asked<Vec<Task>> {
        Ok(self.repos.of(Some(project_id))?.tasks().list(column_id)?)
    }

    fn task(&self, project_id: &str, task_id: &str) -> Asked<Option<Task>> {
        Ok(self
            .repos
            .of(Some(project_id))?
            .tasks()
            .get_by_id(task_id)?)
    }

    fn last_move_origin(
        &self,
        project_id: &str,
        task_id: &str,
        swimlane_id: &str,
    ) -> Asked<Option<TaskMoveRecordOrigin>> {
        let repos = self.repos.of(Some(project_id))?;
        let visit = repos.task_moves().current_visit(task_id, swimlane_id)?;
        Ok(visit.and_then(|visit| visit.origin.known()))
    }

    fn archived_tasks(
        &self,
        project_id: &str,
        limit: u64,
        offset: u64,
    ) -> Asked<ArchivedTasksPreview> {
        #[expect(
            clippy::cast_precision_loss,
            reason = "every number of the original is a double"
        )]
        let (limit, offset) = (Number::from(limit as f64), Number::from(offset as f64));
        let repos = self.repos.of(Some(project_id))?;
        Ok(repos.tasks().list_archived_page(limit, offset)?)
    }

    fn session_summary(&self, project_id: &str, task_id: &str) -> Asked<Option<SessionSummary>> {
        let merge = |groups: Vec<Vec<_>>| merge_tool_breakdowns(&groups);
        let repos = self.repos.of(Some(project_id))?;
        Ok(repos.sessions().get_summary_for_task(task_id, &merge)?)
    }

    fn has_session(&self, project_id: &str, session_id: &str) -> Asked<bool> {
        let repos = self.repos.of(Some(project_id))?;
        Ok(repos.sessions().find_by_any_id(session_id)?.is_some())
    }

    fn backlog(&self, project_id: &str) -> Asked<Vec<BacklogTask>> {
        let database = self.repos.databases.get(project_id)?;
        Ok(BacklogRepository::new(&database, &*self.repos.stamps).list()?)
    }

    fn queue(&self) -> Asked<QueueSnapshot> {
        read_queue_snapshot(&self.repos, &*self.slots)
    }

    fn run_groups(&self, project_id: &str) -> RunGroups {
        RunGroups::read(&*self.slots, &self.spawn_progress, project_id)
    }

    fn spawn_progress(&self) -> IndexMap<String, String> {
        self.spawn_progress.in_flight()
    }

    fn settings(&self, project_path: &str) -> AppConfig {
        let project = (!project_path.is_empty()).then(|| Path::new(project_path));
        app_config(&self.settings.effective_config(project))
    }

    fn default_base_branch(&self, project_path: &str) -> String {
        resolve_project_default_base_branch(&self.board_settings, &self.settings, project_path)
    }
}

pub struct DesktopWorkflows(pub Rc<Workflows>);

impl PhoneWorkflows for DesktopWorkflows {
    fn summaries(&self, home_project_id: &str) -> Asked<Vec<WorkflowSummary>> {
        Ok(self.0.list_workflow_summaries(home_project_id)?)
    }

    fn workflow_of_task(&self, task: &Task, project_id: &str) -> Asked<Option<Workflow>> {
        Ok(self.0.workflow_of_task(task, project_id)?)
    }

    fn is_running_step_task(&self, project_id: &str, task_id: &str) -> bool {
        self.0.is_running_step_task(project_id, task_id)
    }

    fn is_task_stopped(&self, task: &Task, column: &Swimlane) -> bool {
        self.0.is_task_stopped(task, column)
    }

    fn refuses_move(&self, project_id: &str, task: &Task, to_swimlane_id: &str) -> Asked<bool> {
        let asked = phone_move_check(project_id, task, to_swimlane_id);
        Ok(self.0.check_move(asked)?.is_some())
    }
}

/// A phone moves as a phone, and never as the task's own agent, which a running workflow would let through.
pub(crate) fn phone_move_check<'move_>(
    project_id: &'move_ str,
    task: &'move_ Task,
    to_swimlane_id: &'move_ str,
) -> WorkflowMove<'move_> {
    WorkflowMove {
        project_id,
        task,
        to_swimlane_id,
        origin: WorkflowMoveOrigin::Mobile,
        mover_is_task_agent: false,
    }
}

pub struct DesktopDiffs {
    git: Git,
    watcher: Arc<DiffWatcher>,
    background: Rc<dyn Background>,
    /// Kept, because each one remembers where a branch left its base.
    services: RefCell<HashMap<String, Rc<DiffService>>>,
}

impl DesktopDiffs {
    /// The phone link has a watcher of its own, because it closes all of its watches when it ends.
    #[must_use]
    pub fn new(git: Git, watcher: Arc<DiffWatcher>, background: Rc<dyn Background>) -> Self {
        Self {
            git,
            watcher,
            background,
            services: RefCell::default(),
        }
    }

    fn service(&self, git_directory: &str) -> Rc<DiffService> {
        let mut services = self.services.borrow_mut();
        let service = services
            .entry(git_directory.to_owned())
            .or_insert_with(|| Rc::new(DiffService::new(self.git.clone(), git_directory)));
        Rc::clone(service)
    }
}

/// What the watcher calls on a thread of the runtime, so that the app's thread hears of it. Nothing is heard once
/// the cell is `false`.
fn on_this_thread(
    background: &dyn Background,
    on_change: Rc<dyn Fn()>,
) -> (impl Fn() + Send + Sync + 'static, Rc<Cell<bool>>) {
    let (sender, mut changes) = mpsc::unbounded_channel();
    let tell = move || {
        // Nobody listens once the phone stopped watching.
        sender.send(()).ok();
    };
    let is_wanted = Rc::new(Cell::new(true));
    let still_wanted = Rc::clone(&is_wanted);
    background.spawn(
        async move {
            while changes.recv().await.is_some() && still_wanted.get() {
                on_change();
            }
        }
        .boxed_local(),
    );
    (tell, is_wanted)
}

impl PhoneDiffs for DesktopDiffs {
    fn files(
        &self,
        git_directory: &str,
        input: GitDiffFilesInput,
    ) -> LocalBoxFuture<'static, Asked<GitDiffFilesResult>> {
        let service = self.service(git_directory);
        async move { Ok(service.get_diff_files(&input).await?) }.boxed_local()
    }

    fn file_content(
        &self,
        git_directory: &str,
        input: GitFileContentInput,
    ) -> LocalBoxFuture<'static, Asked<GitFileContentResult>> {
        let service = self.service(git_directory);
        async move { Ok(service.get_file_content(&input).await?) }.boxed_local()
    }

    fn watch(&self, git_directory: &str, on_change: Rc<dyn Fn()>) -> Box<dyn FnOnce()> {
        let (tell, is_wanted) = on_this_thread(&*self.background, on_change);
        let stop = self.watcher.subscribe(git_directory, Arc::new(tell));
        Box::new(move || {
            is_wanted.set(false);
            stop();
        })
    }

    fn release_under(&self, path_prefix: &str) {
        self.watcher.release_under(path_prefix);
    }

    fn close_all(&self) {
        self.watcher.close_all();
    }
}

pub struct DesktopPullRequests {
    pub links: Rc<PrLinks>,
    pub delivery: Rc<AgentDelivery>,
    pub facts: Rc<dyn ErrorFacts>,
}

fn checks_failure(error: &GitActionError, facts: &dyn ErrorFacts) -> ChecksFailure {
    let caught = match error {
        GitActionError::Platform(PrError::SignInRequired { .. }) => {
            return ChecksFailure::SignInRequired(error.to_string());
        }
        GitActionError::Platform(PrError::Unavailable(_) | PrError::Transient(_)) => {
            return ChecksFailure::HostFailed;
        }
        GitActionError::Refused(refusal) => caught_error(refusal, facts),
        GitActionError::Agents(caught) => caught.clone(),
        other => caught_error(other, facts),
    };
    ChecksFailure::Other(caught)
}

/// The checks of a task's pull request, as the desktop reads them and hands them to the task's agent.
pub(crate) trait TaskChecks {
    fn listed<'call>(
        &'call self,
        task_id: &'call str,
        project_id: Option<&'call str>,
    ) -> LocalBoxFuture<'call, Result<Option<PRChecks>, GitActionError>>;

    fn sent<'call>(
        &'call self,
        task_id: &'call str,
        project_id: Option<&'call str>,
        longest_message: usize,
    ) -> LocalBoxFuture<'call, Result<PrChecksSendResult, GitActionError>>;
}

impl TaskChecks for (Rc<PrLinks>, Rc<AgentDelivery>) {
    fn listed<'call>(
        &'call self,
        task_id: &'call str,
        project_id: Option<&'call str>,
    ) -> LocalBoxFuture<'call, Result<Option<PRChecks>, GitActionError>> {
        self.0
            .list_task_pr_checks(task_id, project_id)
            .boxed_local()
    }

    fn sent<'call>(
        &'call self,
        task_id: &'call str,
        project_id: Option<&'call str>,
        longest_message: usize,
    ) -> LocalBoxFuture<'call, Result<PrChecksSendResult, GitActionError>> {
        self.1
            .send_failed_pr_checks(&self.0, task_id, project_id, longest_message)
            .boxed_local()
    }
}

pub(crate) fn list_checks_for_phone(
    checks: impl TaskChecks + 'static,
    facts: Rc<dyn ErrorFacts>,
    task_id: &str,
    project_id: &str,
) -> LocalBoxFuture<'static, Result<Option<PRChecks>, ChecksFailure>> {
    let (task_id, project_id) = (task_id.to_owned(), project_id.to_owned());
    async move {
        let listed = checks.listed(&task_id, Some(&project_id)).await;
        listed.map_err(|error| checks_failure(&error, &*facts))
    }
    .boxed_local()
}

/// The message goes into an agent, so it names the phone's project and is no longer than a phone's move may carry.
pub(crate) fn send_checks_for_phone(
    checks: impl TaskChecks + 'static,
    facts: Rc<dyn ErrorFacts>,
    task_id: &str,
    project_id: &str,
) -> LocalBoxFuture<'static, Result<PrChecksSendResult, ChecksFailure>> {
    let (task_id, project_id) = (task_id.to_owned(), project_id.to_owned());
    async move {
        let sent = checks.sent(&task_id, Some(&project_id), MOVE_MESSAGE_MAX_CHARS);
        sent.await.map_err(|error| checks_failure(&error, &*facts))
    }
    .boxed_local()
}

impl PhonePullRequests for DesktopPullRequests {
    fn list_checks(
        &self,
        task_id: &str,
        project_id: &str,
    ) -> LocalBoxFuture<'static, Result<Option<PRChecks>, ChecksFailure>> {
        let checks = (Rc::clone(&self.links), Rc::clone(&self.delivery));
        list_checks_for_phone(checks, Rc::clone(&self.facts), task_id, project_id)
    }

    fn send_failed_checks(
        &self,
        task_id: &str,
        project_id: &str,
    ) -> LocalBoxFuture<'static, Result<PrChecksSendResult, ChecksFailure>> {
        let checks = (Rc::clone(&self.links), Rc::clone(&self.delivery));
        send_checks_for_phone(checks, Rc::clone(&self.facts), task_id, project_id)
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::io;
    use std::thread;

    use kangentic_analytics::analytics::caught::Caught;
    use kangentic_error_reporting::refusal::RefusalError;

    use super::*;
    use crate::testing::TestBackground;

    struct Unnamed;

    impl ErrorFacts for Unnamed {
        fn caught(&self, error: &(dyn Error + 'static)) -> Caught {
            Caught::named("Error", &error.to_string())
        }
    }

    fn failure(error: impl Into<GitActionError>) -> ChecksFailure {
        checks_failure(&error.into(), &Unnamed)
    }

    /// What `pull-request-checks.ts` tells apart: the sign-in, a host that cannot be asked, and the rest.
    #[test]
    fn a_phone_learns_why_the_checks_cannot_be_read() {
        let host = "gitlab.com".to_owned();
        let ChecksFailure::SignInRequired(text) = failure(PrError::SignInRequired { host }) else {
            panic!("it has to say where to sign in")
        };
        assert_eq!(text, "Connect gitlab.com in Backlog > Import Tasks.");
        for error in [
            PrError::Unavailable("no gh".to_owned()),
            PrError::Transient("timeout".to_owned()),
        ] {
            assert!(matches!(failure(error), ChecksFailure::HostFailed));
        }

        let other = |error: GitActionError| match failure(error) {
            ChecksFailure::Other(caught) => caught,
            failure => panic!("{failure:?}"),
        };
        let refused = other(RefusalError::new("No check failed.").into());
        assert_eq!(refused.error().message, "No check failed.");
        assert!(refused.facts().is_user_configuration);
        let agents = other(GitActionError::Agents(Caught::named(
            "TypeError",
            "it broke",
        )));
        assert_eq!(agents.error().name.as_deref(), Some("TypeError"));
        let disk = other(io::Error::other("the disk is full").into());
        assert_eq!(disk.error().message, "the disk is full");
    }

    #[test]
    fn a_change_is_heard_on_the_apps_thread_until_the_watch_ends() {
        let background = TestBackground::default();
        let heard = Rc::new(Cell::new(0));
        let counted = Rc::clone(&heard);
        let count = Rc::new(move || counted.set(counted.get() + 1));
        let (tell, is_wanted) = on_this_thread(&background, count);
        let tell = Arc::new(tell);
        let told = Arc::clone(&tell);
        thread::spawn(move || told()).join().unwrap();
        assert_eq!(heard.get(), 0);
        background.run();
        assert_eq!(heard.get(), 1);

        // This one was on its way when the phone stopped watching.
        tell();
        is_wanted.set(false);
        background.run();
        assert_eq!(heard.get(), 1);
    }
}
