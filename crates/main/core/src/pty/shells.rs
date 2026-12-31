//! The plain shell beside a task: what its service asks of the sessions and the projects of this core. Only where
//! `may_start.rs` lets terminals start.

use std::sync::Arc;

use kangentic_agent_common::files::SystemFiles;
use kangentic_analytics::analytics::caught::Caught as CaughtFailure;
use kangentic_config::outside::Later;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_retrieval_index::app::Caught;
use kangentic_retrieval_index::shell_pane_service::{
    ShellPaneService, ShellPlaces, ShellSessions, ShellTask,
};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{Session, ShellPaneOwner, SpawnRemote, SpawnSessionInput};
use kangentic_workflows::app::{Databases, Projects};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use crate::remote::hosts::HostsLater;
use crate::shared::AppProjects;
use crate::startup::own_homes::OwnHomes;
use kangentic_pty_live::sessions::SessionsAfar;

/// The service of the core. It works on threads of its own.
pub fn shell_panes(
    sessions: &SessionsAfar,
    homes: &OwnHomes,
    projects: &AppProjects,
    hosts: &HostsLater,
    runtime: Handle,
) -> ShellPaneService {
    ShellPaneService::new(
        Arc::new(ShellsHere {
            sessions: sessions.clone(),
            homes: homes.clone(),
        }),
        Arc::new(Places {
            projects: projects.clone(),
            hosts: hosts.clone(),
        }),
        Arc::new(projects.clone()),
        Arc::new(SystemFiles),
        runtime,
    )
}

struct ShellsHere {
    sessions: SessionsAfar,
    /// A shell gets the variables of the core as it starts.
    homes: OwnHomes,
}

/// The sessions are gone, so the core ends.
fn ended() -> Caught {
    Box::new(CaughtError {
        name: Some("Error".to_owned()),
        message: "The app is closing".to_owned(),
        ..CaughtError::default()
    })
}

impl ShellSessions for ShellsHere {
    fn list(&self) -> Vec<Session> {
        self.sessions
            .0
            .ask(|manager| manager.list_sessions())
            .unwrap_or_default()
    }

    fn live_shell_pane(&self, project_id: &str, owner: &ShellPaneOwner) -> Option<Session> {
        let (project_id, owner) = (project_id.to_owned(), owner.clone());
        self.sessions
            .0
            .ask(move |manager| manager.live_shell_pane(&project_id, &owner))
            .flatten()
    }

    fn shell_panes_of_task(&self, task_id: &str) -> Vec<String> {
        let task_id = task_id.to_owned();
        let shells = self.sessions.0.ask(move |manager| {
            let shells = manager.shell_panes_of_task(&task_id);
            shells.iter().map(|shell| shell.id.clone()).collect()
        });
        shells.unwrap_or_default()
    }

    fn shell_panes_of(&self, owner: &ShellPaneOwner, project_id: &str) -> Vec<String> {
        let (owner, project_id) = (owner.clone(), project_id.to_owned());
        let shells = self.sessions.0.ask(move |manager| {
            let shells = manager.shell_panes(&owner, Some(&project_id));
            shells.iter().map(|shell| shell.id.clone()).collect()
        });
        shells.unwrap_or_default()
    }

    fn spawn(&self, input: SpawnSessionInput) -> Later<Result<Session, Caught>> {
        let (sessions, homes) = (self.sessions.clone(), self.homes.clone());
        Box::pin(async move {
            homes.settled().await;
            let (answer, answered) = oneshot::channel();
            sessions.0.tell(move |manager| {
                let starting = manager.spawn(input);
                tokio::task::spawn_local(async move {
                    let started = starting.await.map_err(|error| {
                        let failure = CaughtFailure::from(error);
                        Box::new(failure.error().clone())
                    });
                    // Nobody waits any more when this fails.
                    let _ = answer.send(started);
                });
            });
            answered.await.unwrap_or_else(|_| Err(ended()))
        })
    }

    fn end_shell_pane(&self, session_id: &str) -> Later<Result<(), Caught>> {
        let (answer, answered) = oneshot::channel();
        let session_id = session_id.to_owned();
        self.sessions.0.tell(move |manager| {
            let ending = manager.end_shell_pane(&session_id);
            tokio::task::spawn_local(async move {
                ending.await;
                // Nobody waits any more when this fails.
                let _ = answer.send(());
            });
        });
        Box::pin(async move {
            // The sessions are gone when it is let go of, and the shell went with them.
            let _ = answered.await;
            Ok(())
        })
    }
}

struct Places {
    projects: AppProjects,
    hosts: HostsLater,
}

impl ShellPlaces for Places {
    fn project_path(&self, project_id: &str) -> Result<Option<String>, Caught> {
        self.projects
            .context_path(project_id)
            .map_err(|error| known(&error))
    }

    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<ShellTask>, Caught> {
        let connection =
            Databases::get(&self.projects, project_id).map_err(|error| known(&error))?;
        let task = TaskRepository::new(&connection, &SystemStamps).get_by_id(task_id);
        let task = task.map_err(|error| known(&error))?;
        Ok(task.map(|task| ShellTask {
            id: task.id,
            worktree_path: task.worktree_path,
        }))
    }

    fn shell_remote(
        &self,
        project_path: &str,
        cwd: &str,
    ) -> Later<Result<Option<SpawnRemote>, Caught>> {
        let (hosts, project_path, cwd) =
            (self.hosts.clone(), project_path.to_owned(), cwd.to_owned());
        Box::pin(async move {
            let place = hosts.shell_remote(&project_path, &cwd).await;
            place.map_err(|error| known(&error))
        })
    }
}

fn known(error: &(dyn std::error::Error + 'static)) -> Caught {
    Box::new(caught(error).error().clone())
}

#[cfg(test)]
mod tests {
    use kangentic_ipc_session_handlers::app_thread::app_thread;
    use serde_json::json;

    use super::*;
    use crate::artifacts::design_app::gone::gone;

    // runs-here: the sessions are gone, so the shell it asks for is refused.
    #[tokio::test]
    async fn a_core_that_ends_opens_no_shell_and_finds_none() {
        let gone = gone().await;
        let shells = ShellsHere {
            sessions: SessionsAfar(app_thread().0),
            homes: gone.known.homes.clone(),
        };
        let owner = ShellPaneOwner::Task {
            task_id: "task".to_owned(),
        };
        assert!(shells.list().is_empty());
        assert!(shells.live_shell_pane("project", &owner).is_none());
        assert!(shells.shell_panes_of_task("task").is_empty());
        assert!(shells.shell_panes_of(&owner, "project").is_empty());
        let input = json!({
            "taskId": "task", "projectId": "project", "command": "", "cwd": "/work",
            "startPath": "shell_pane",
        });
        let started = shells.spawn(serde_json::from_value(input).unwrap()).await;
        assert_eq!(started.unwrap_err().message, "The app is closing");

        let places = Places {
            projects: gone.shared.projects.clone(),
            hosts: gone.desk.hosts.clone(),
        };
        let refused = places.task("unknown", "task").err().unwrap();
        assert_eq!(refused.message, "No project is currently open");
    }
}
