//! The two passes that start a project's sessions, as `kangentic-transition-engine-session-startup` has them.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::{self, Either, LocalBoxFuture, select};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::rejoin_sessions::{RecordAdopterHost, SnapshotOfHost};
use kangentic_remote_hosts::remote_launch::RemoteLaunchResolver;
use kangentic_remote_hosts::report::Reporter;
use kangentic_remote_link::protocol::messages::HelperSnapshot;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_types::{BoardProfile, Project};
use kangentic_transition_engine_session_startup::{
    AutoSpawnOptions, McpEndpoint, RemoteRejoin, ResumeSuspendedOptions, StartupParts,
    StartupProject, auto_spawn_tasks, resume_suspended_sessions,
};
use tokio::sync::{mpsc, oneshot};

use super::{HostSnapshots, ProjectAutoSpawn, ProjectResume};
use crate::app::{Failure, defaults_of};

/// Who takes an agent on a host back.
#[derive(Clone)]
pub struct HostAdopter {
    pub host: Arc<dyn RecordAdopterHost>,
    pub resolver: Option<RemoteLaunchResolver>,
    pub reporter: Arc<dyn Reporter>,
}

/// What the app has for the project with this id.
pub type OfProject<Part> = Rc<dyn Fn(&str) -> Part>;

/// Starts the sessions of a project after the app started.
#[derive(Clone)]
pub struct AppStartup {
    /// What a start asks of the app.
    pub parts_of: OfProject<StartupParts>,
    /// The app's MCP server, as the project's agents reach it. The answer comes once its start was tried.
    pub mcp_of: OfProject<LocalBoxFuture<'static, Option<McpEndpoint>>>,
    pub adopter: HostAdopter,
}

type Asked = (String, oneshot::Sender<Result<HelperSnapshot, HostError>>);

/// The hosts are asked on this thread, and a take-back asks from any.
fn across_threads() -> (SnapshotOfHost, mpsc::UnboundedReceiver<Asked>) {
    let (asks, asked) = mpsc::unbounded_channel::<Asked>();
    let snapshot: SnapshotOfHost = Arc::new(move |host_id| {
        let (answer, answered) = oneshot::channel();
        // When nobody is left to ask, `answered` says so.
        drop(asks.send((host_id.to_owned(), answer)));
        Box::pin(async move {
            answered
                .await
                .unwrap_or_else(|_| Err(HostError::new("the host is not connected")))
        })
    });
    (snapshot, asked)
}

/// The error of a host, which a report tells from a refusal by its kind.
fn host_error(error: Failure) -> HostError {
    match error.downcast::<HostError>() {
        Ok(error) => *error,
        Err(error) if error.is::<RefusalError>() => HostError::refusal(error.to_string()),
        Err(error) => HostError::new(error.to_string()),
    }
}

/// Answers what a take-back asks, one host after the other as it asks them. It never ends.
async fn answer_asks(snapshots: HostSnapshots, mut asked: mpsc::UnboundedReceiver<Asked>) {
    while let Some((host_id, answer)) = asked.recv().await {
        let snapshot = snapshots(&host_id).await.map(|sessions| HelperSnapshot {
            // A take-back reads only the sessions.
            owner_epoch: 0,
            daemon_pid: 0,
            daemon_started_at: String::new(),
            sessions,
            running: None,
        });
        drop(answer.send(snapshot.map_err(host_error)));
    }
    future::pending::<()>().await;
}

impl AppStartup {
    fn project(
        &self,
        project: &Project,
        profiles: Vec<BoardProfile>,
    ) -> impl Future<Output = StartupProject> + use<> {
        let mcp = (self.mcp_of)(&project.id);
        let (id, path, defaults) = (
            project.id.clone(),
            project.path.clone(),
            defaults_of(project),
        );
        async move {
            StartupProject {
                id,
                path,
                defaults,
                profiles,
                mcp: mcp.await,
            }
        }
    }

    /// `resumeSuspendedSessions`
    pub fn resume_suspended(
        &self,
        project: &Project,
        resume: ProjectResume,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let parts = (self.parts_of)(&project.id);
        let project = self.project(project, resume.profiles);
        let adopter = self.adopter.clone();
        Box::pin(async move {
            let project = project.await;
            let (rejoin, answers) = match resume.snapshots {
                None => (None, None),
                Some(snapshots) => {
                    let (snapshot, asked) = across_threads();
                    let HostAdopter {
                        host,
                        resolver,
                        reporter,
                    } = adopter;
                    let rejoin = RemoteRejoin {
                        snapshot,
                        host,
                        resolver,
                        reporter,
                    };
                    (Some(rejoin), Some(answer_asks(snapshots, asked)))
                }
            };
            let told = &*resume.told;
            let options = ResumeSuspendedOptions {
                only_session_ids: resume.only_session_ids.as_ref(),
                on_conversation_expired: Some(&|notice| told.conversation_expired(notice)),
                board_default_base_branch: resume.board_default_base_branch.as_deref(),
                rejoin_remote: rejoin.as_ref(),
                resume_regardless: resume.resume_regardless,
                on_owed_prompt_replayed: Some(&|replay| told.owed_prompt_replayed(&replay)),
                on_messages_owed: Some(&|owed| {
                    // The original counts this as a failed start, though the agent runs by then.
                    if let Err(error) = told.messages_owed(owed) {
                        tracing::error!(
                            "[SESSION_RESUME] Could not type the owed messages: {error}"
                        );
                    }
                }),
            };
            let resuming = Box::pin(resume_suspended_sessions(&parts, &project, options));
            let Some(answers) = answers else {
                return Ok(resuming.await?);
            };
            match select(resuming, Box::pin(answers)).await {
                Either::Left((resumed, _)) => Ok(resumed?),
                Either::Right(((), resuming)) => Ok(resuming.await?),
            }
        })
    }

    /// `autoSpawnTasks`
    pub fn auto_spawn(
        &self,
        project: &Project,
        spawn: ProjectAutoSpawn,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let parts = (self.parts_of)(&project.id);
        let project = self.project(project, spawn.profiles);
        Box::pin(async move {
            let project = project.await;
            let first = spawn.start_first_agent.map(|start| {
                move |agent| -> LocalBoxFuture<'static, Result<(), Caught>> {
                    let starting = start(agent);
                    Box::pin(async move {
                        starting
                            .await
                            .map_err(|error| match error.downcast::<Caught>() {
                                Ok(caught) => *caught,
                                Err(error) => Caught::named("Error", &error.to_string()),
                            })
                    })
                }
            });
            let options = AutoSpawnOptions {
                lost_scope: spawn.lost_scope.as_ref(),
                start_first_agent: first.as_ref().map(|first| first as _),
            };
            Ok(auto_spawn_tasks(&parts, &project, options).await?)
        })
    }
}

impl fmt::Debug for AppStartup {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AppStartup").finish_non_exhaustive()
    }
}
