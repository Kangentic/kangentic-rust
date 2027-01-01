//! The shell beside an agent: a task's, or a Command Terminal's (`shell-pane-service.ts`).
//!
//! It is a session of its own that runs no agent. It carries the process tag of its owner, so that ending the
//! owner stops what the shell left running.

use std::sync::{Arc, Mutex};

use kangentic_agent_common::files::Files;
use kangentic_config::outside::Later;
use kangentic_shared_domain::sessions::find_live_command_terminal_session;
use kangentic_shared_types::{
    LaunchStartPath, Session, ShellPaneOwner, SpawnRemote, SpawnSessionInput,
};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use uuid::Uuid;

use crate::app::{Caught, KnownProjects, path_exists};
use crate::store::connection::lock;

#[derive(Debug, Clone, thiserror::Error)]
pub enum ShellPaneError {
    #[error("This Command Terminal is not running.")]
    TerminalNotRunning,
    #[error("This task no longer exists.")]
    TaskGone,
    #[error("This project is not open.")]
    ProjectNotOpen,
    #[error("{}", .0.message)]
    Failed(Caught),
}

impl ShellPaneError {
    /// Whether the app said no on purpose (`RefusalError`), which is never reported.
    #[must_use]
    pub const fn is_refusal(&self) -> bool {
        !matches!(self, Self::Failed(_))
    }
}

impl From<Caught> for ShellPaneError {
    fn from(error: Caught) -> Self {
        Self::Failed(error)
    }
}

/// The sessions of the app, as far as a shell needs them (`SessionManager`).
pub trait ShellSessions: Send + Sync {
    /// `listSessions`
    fn list(&self) -> Vec<Session>;
    /// `findLiveShellPane`
    fn live_shell_pane(&self, project_id: &str, owner: &ShellPaneOwner) -> Option<Session>;
    /// `listShellPanesOfTask`: the ids of every shell the task has, in any status.
    fn shell_panes_of_task(&self, task_id: &str) -> Vec<String>;
    /// `listShellPanes`: the ids of every shell the owner has in the project, in any status.
    fn shell_panes_of(&self, owner: &ShellPaneOwner, project_id: &str) -> Vec<String>;
    fn spawn(&self, input: SpawnSessionInput) -> Later<Result<Session, Caught>>;
    /// Ends once the shell has exited.
    fn end_shell_pane(&self, session_id: &str) -> Later<Result<(), Caught>>;
}

/// A task, as far as its shell needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellTask {
    pub id: String,
    pub worktree_path: Option<String>,
}

/// Where the shells of the app's projects start.
pub trait ShellPlaces: Send + Sync {
    /// `resolveProjectContext(context, projectId).projectPath`
    ///
    /// # Errors
    /// When the app's database cannot be read.
    fn project_path(&self, project_id: &str) -> Result<Option<String>, Caught>;

    /// `getProjectRepos(context, projectId).tasks.getById(taskId)`
    ///
    /// # Errors
    /// When the project's database cannot be read.
    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<ShellTask>, Caught>;

    /// `resolveShellRemote`: the place on a server. None for a project on this computer.
    fn shell_remote(
        &self,
        project_path: &str,
        cwd: &str,
    ) -> Later<Result<Option<SpawnRemote>, Caught>>;
}

type Started = Result<Session, ShellPaneError>;

/// A shell that is being started.
struct StartInFlight {
    project_id: String,
    owner: ShellPaneOwner,
    /// Holds the shell, or why there is none, once that is known.
    outcome: watch::Receiver<Option<Started>>,
}

struct Inner {
    sessions: Arc<dyn ShellSessions>,
    places: Arc<dyn ShellPlaces>,
    projects: Arc<dyn KnownProjects>,
    files: Arc<dyn Files>,
    runtime: Handle,
    /// One for an owner in a project.
    starts: Mutex<Vec<StartInFlight>>,
}

struct ShellPlace {
    cwd: String,
    process_tag: String,
}

/// A clone is the same service, and the app has one.
#[derive(Clone)]
pub struct ShellPaneService(Arc<Inner>);

/// Waits for a start. It fails when the runtime ends before the start does.
async fn outcome_of(mut outcome: watch::Receiver<Option<Started>>) -> Started {
    let started = match outcome.wait_for(Option::is_some).await {
        Ok(started) => started.clone(),
        Err(_) => None,
    };
    started.unwrap_or_else(|| {
        Err(ShellPaneError::Failed(Box::new(
            kangentic_error_reporting::handled_error_copy::CaughtError {
                name: Some("Error".to_owned()),
                message: "The start of the shell was given up.".to_owned(),
                ..Default::default()
            },
        )))
    })
}

impl Inner {
    async fn place_of(
        &self,
        project_id: &str,
        project_path: String,
        owner: &ShellPaneOwner,
    ) -> Result<ShellPlace, ShellPaneError> {
        let task_id = match owner {
            ShellPaneOwner::CommandTerminal { slot } => {
                let sessions = self.sessions.list();
                let terminal = find_live_command_terminal_session(&sessions, project_id, slot)
                    .ok_or(ShellPaneError::TerminalNotRunning)?;
                return Ok(ShellPlace {
                    cwd: project_path,
                    process_tag: terminal.task_id.clone(),
                });
            }
            ShellPaneOwner::Task { task_id } => task_id,
        };
        let task = self
            .places
            .task(project_id, task_id)?
            .ok_or(ShellPaneError::TaskGone)?;
        let worktree = match task.worktree_path.filter(|path| !path.is_empty()) {
            // Only the server can say that a folder there is gone.
            Some(path)
                if self.is_remote(project_id)? || path_exists(&self.files, path.clone()).await =>
            {
                Some(path)
            }
            _ => None,
        };
        Ok(ShellPlace {
            cwd: worktree.unwrap_or(project_path),
            process_tag: task.id,
        })
    }

    fn is_remote(&self, project_id: &str) -> Result<bool, ShellPaneError> {
        let project = self.projects.get(project_id)?;
        Ok(project.is_some_and(|project| project.remote.flatten().is_some()))
    }

    async fn spawn(&self, project_id: &str, owner: &ShellPaneOwner) -> Started {
        // Another start may have ended after its caller looked, and before this one was noted.
        if let Some(live) = self.sessions.live_shell_pane(project_id, owner) {
            return Ok(live);
        }
        let project_path = self.places.project_path(project_id)?;
        let project_path = project_path
            .filter(|path| !path.is_empty())
            .ok_or(ShellPaneError::ProjectNotOpen)?;
        let place = self
            .place_of(project_id, project_path.clone(), owner)
            .await?;
        let remote = self.places.shell_remote(&project_path, &place.cwd).await?;
        let input = shell_input(project_id, owner, place, remote);
        let shell = self.sessions.spawn(input).await?;
        // The task may have been deleted meanwhile, and nothing else would end its shell.
        if let ShellPaneOwner::Task { task_id } = owner
            && self.places.task(project_id, task_id)?.is_none()
        {
            self.sessions.end_shell_pane(&shell.id).await?;
            return Err(ShellPaneError::TaskGone);
        }
        Ok(shell)
    }

    async fn settle_starts(&self, matches: impl Fn(&StartInFlight) -> bool) {
        let pending: Vec<_> = lock(&self.starts)
            .iter()
            .filter(|start| matches(start))
            .map(|start| start.outcome.clone())
            .collect();
        for outcome in pending {
            // One that failed left no shell.
            let _ = outcome_of(outcome).await;
        }
    }

    /// Asks all of them to end before it waits for any. The first that fails is the answer, and the others go on
    /// ending.
    async fn end_all(&self, shells: Vec<String>) -> Result<(), ShellPaneError> {
        let (ended, mut ends) = mpsc::unbounded_channel();
        for shell in &shells {
            let (end, ended) = (self.sessions.end_shell_pane(shell), ended.clone());
            self.runtime.spawn(async move {
                // Nobody waits any more once another has failed.
                let _ = ended.send(end.await);
            });
        }
        drop(ended);
        while let Some(end) = ends.recv().await {
            end?;
        }
        Ok(())
    }
}

fn shell_input(
    project_id: &str,
    owner: &ShellPaneOwner,
    place: ShellPlace,
    remote: Option<SpawnRemote>,
) -> SpawnSessionInput {
    SpawnSessionInput {
        id: None,
        // Never the task's own: the agent and the shell are two sessions.
        task_id: Uuid::new_v4().to_string(),
        project_id: project_id.to_owned(),
        command: String::new(),
        cwd: place.cwd,
        start_path: LaunchStartPath::ShellPane,
        opening_prompt: None,
        session_id_creation: None,
        minted_agent_session_id: None,
        agent_cli_version: None,
        agent_cli_path: None,
        resume_evidence: None,
        env: None,
        status_output_path: None,
        events_output_path: None,
        resuming: None,
        resumed_by: None,
        transient: Some(true),
        workflow_id: None,
        shell_for: Some(Some(owner.clone())),
        design_agent_for: None,
        design_agent_last_turn_ms: None,
        process_tag: Some(place.process_tag),
        command_terminal_slot: None,
        command_terminal_branch: None,
        agent_name: None,
        account_id: None,
        account_kind: None,
        permission_mode: None,
        exit_sequence: Some(Vec::new()),
        agent_session_id: None,
        isolated_swimlane_id: None,
        cols: None,
        rows: None,
        restored_grid: None,
        has_user_input: None,
        shell: None,
        cli_target: None,
        remote,
        seed_idle: None,
        hidden_until_adopted: None,
        input_in_alternate_screen: None,
        renderer_from: None,
    }
}

impl ShellPaneService {
    #[must_use]
    pub fn new(
        sessions: Arc<dyn ShellSessions>,
        places: Arc<dyn ShellPlaces>,
        projects: Arc<dyn KnownProjects>,
        files: Arc<dyn Files>,
        runtime: Handle,
    ) -> Self {
        Self(Arc::new(Inner {
            sessions,
            places,
            projects,
            files,
            runtime,
            starts: Mutex::default(),
        }))
    }

    /// `startShellPane`: the live shell of the owner, or a new one. Two quick presses start one. It starts with
    /// this call, whether or not anyone waits for the answer, so that ending the owner finds it.
    ///
    /// # Errors
    /// When the owner is gone or the shell does not start.
    pub fn start(
        &self,
        project_id: &str,
        owner: &ShellPaneOwner,
    ) -> impl Future<Output = Started> + use<> {
        let live = self.0.sessions.live_shell_pane(project_id, owner);
        let outcome = live.ok_or_else(|| self.begin(project_id, owner));
        async move {
            match outcome {
                Ok(live) => Ok(live),
                Err(starting) => outcome_of(starting).await,
            }
        }
    }

    fn begin(&self, project_id: &str, owner: &ShellPaneOwner) -> watch::Receiver<Option<Started>> {
        let mut starts = lock(&self.0.starts);
        let in_flight = starts
            .iter()
            .find(|start| start.project_id == project_id && start.owner == *owner);
        if let Some(start) = in_flight {
            return start.outcome.clone();
        }
        let (starting, outcome) = watch::channel(None);
        starts.push(StartInFlight {
            project_id: project_id.to_owned(),
            owner: owner.clone(),
            outcome: outcome.clone(),
        });
        drop(starts);
        let service = Arc::clone(&self.0);
        let (project_id, owner) = (project_id.to_owned(), owner.clone());
        self.0.runtime.spawn(async move {
            let started = service.spawn(&project_id, &owner).await;
            lock(&service.starts)
                .retain(|start| start.project_id != project_id || start.owner != owner);
            starting.send_replace(Some(started));
        });
        outcome
    }

    /// `endTaskShellPanes`
    ///
    /// # Errors
    /// When a shell does not end.
    pub async fn end_of_task(&self, task_id: &str) -> Result<(), ShellPaneError> {
        self.0
            .settle_starts(
                |start| matches!(&start.owner, ShellPaneOwner::Task { task_id: owner } if owner == task_id),
            )
            .await;
        let shells = self.0.sessions.shell_panes_of_task(task_id);
        self.0.end_all(shells).await
    }

    /// `endCommandTerminalShellPane`
    ///
    /// # Errors
    /// When a shell does not end.
    pub async fn end_of_command_terminal(
        &self,
        project_id: &str,
        slot: &str,
    ) -> Result<(), ShellPaneError> {
        let owner = ShellPaneOwner::CommandTerminal {
            slot: slot.to_owned(),
        };
        self.0
            .settle_starts(|start| start.project_id == project_id && start.owner == owner)
            .await;
        let shells = self.0.sessions.shell_panes_of(&owner, project_id);
        self.0.end_all(shells).await
    }
}
