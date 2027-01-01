//! What a Design agent asks of the app: its terminal, its command line, its login and the files of its folder.
//!
//! The rules are in `kangentic-artifacts` and run on any thread. The sessions and the starts live on the desk's
//! thread, so a question goes there, to [`OnDesk`], and its answer comes back.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_bridge::BridgedAgents;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_mcp_http::request::caller_url::append_caller_session;
use kangentic_app_traits::{PartError, Sessions};
use kangentic_artifacts::artifacts::outside::{
    CliQuestion, DesignAccount, DesignAgentHost, DesignerSessions, HostFiles, ResumedOnAccount,
    SessionOutputs, SpawnCli, SpawnPlaces, ToolServer, TurnWrite,
};
use kangentic_artifacts::service::LocalArtifacts;
use kangentic_automations::app::PasteErrors;
use kangentic_automations::turn_end::turn_app::{AgentSessions, TerminalPaste};
use kangentic_automations::turn_end::{OwnerTurns, TypedMessages};
use kangentic_browser_sessions::lanes::design_browser::DesignBrowser;
use kangentic_browser_sessions::registry::PaneUnregisterReason;
use kangentic_git_worktrees::worktrees::Worktrees;
use kangentic_ipc_handlers::register_all::ipc_context::IpcContext;
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_ipc_session_handlers::app_thread::AppThread;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::StartServices;
use kangentic_ipc_task_lifecycle::app::ToolServer as _;
use kangentic_ipc_task_lifecycle::files::session_file_delivery::{RemoveSessionFile, SessionFiles};
use kangentic_pty_sessions::manager::{DataTapHold, SessionManager, StartInput};
use kangentic_pty_sessions::reports::launch::{LaunchReporter, PreflightFailure};
use kangentic_remote_hosts::hosting::remote_host_service::EndSessions;
use kangentic_retrieval_index::remote_targets::collect_remote_targets;
use kangentic_retrieval_index::worker::calls::{CallTimeout, RetrievalCalls, call};
use kangentic_retrieval_worker::agents::WorkerAgents;
use kangentic_retrieval_worker::conversation::indexer::OffTaskRun;
use kangentic_retrieval_worker::worker::requests::RecordOffTaskAgentTurns;
use kangentic_shared_domain::browser::resolve_browser_automation_config;
use kangentic_shared_types::{
    ActivityState, AppConfigBrowserAutomation, LaunchStartPath, Number, OrUnknown, Session,
    SessionUsage, SpawnSessionInput, StoredCliTarget, Task,
};
use kangentic_transition_engine::sessions::session_paths::session_output_paths;
use kangentic_transition_engine::transition_engine::{
    LaunchAgent as _, PulledFiles, ResumedConversation,
};
use kangentic_workflows::Workflows;
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

use crate::agent::no_task_agents::PortsOfTasks;
use crate::agent::tools::StartTried;
use crate::remote::hosts::HostsLater;
use crate::shared::{AppProjects, AppSettings};
use crate::workflows::workflow_agents::secret;
use kangentic_pty_session_access::sessions::SessionsAfar;
use kangentic_pty_session_access::typing::Later;

pub type Result<T> = std::result::Result<T, PartError>;

/// Things that have to stay on the desk's thread, each by the number that another thread has of it.
pub struct Kept<T> {
    next: Cell<u64>,
    things: RefCell<HashMap<u64, T>>,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self {
            next: Cell::new(0),
            things: RefCell::default(),
        }
    }
}

impl<T> Kept<T> {
    pub fn keep(&self, thing: T) -> u64 {
        let number = self.next.get();
        self.next.set(number + 1);
        self.things.borrow_mut().insert(number, thing);
        number
    }

    pub fn take(&self, number: u64) -> Option<T> {
        self.things.borrow_mut().remove(&number)
    }
}

impl<T: Clone> Kept<T> {
    pub fn look(&self, number: u64) -> Option<T> {
        self.things.borrow().get(&number).cloned()
    }
}

/// What has to be asked on the desk's thread.
pub struct OnDesk {
    pub manager: Rc<SessionManager>,
    pub agents: BridgedAgents,
    pub starts: StartServices,
    pub context: Rc<IpcContext>,
    pub tools_tried: StartTried,
    pub launches: Rc<LaunchReporter>,
    pub typing: Rc<dyn AgentSessions>,
    pub paste: Rc<dyn TerminalPaste>,
    pub paste_errors: Rc<dyn PasteErrors>,
    /// What the app typed itself, so that the rest is the owner's.
    pub typed: Rc<TypedMessages>,
    /// Tells the owner's turns from the others. Made later.
    pub owner: Later<Rc<OwnerTurns>>,
    pub files: Rc<SessionFiles>,
    /// Made later, and asked how much memory is free.
    pub workflows: Later<Rc<Workflows>>,
    /// The files of a host that a start brought here.
    pub pulled: Kept<Rc<dyn PulledFiles>>,
    /// The files that were put where an agent reads them.
    pub delivered: Kept<RemoveSessionFile>,
    pub taps: Kept<DataTapHold>,
}

impl OnDesk {
    /// Starts a session of the agent that `input` names.
    pub fn spawn(&self, input: SpawnSessionInput) -> LocalBoxFuture<'static, Result<Session>> {
        let agent = input
            .agent_name
            .as_deref()
            .and_then(|name| self.agents.find(name));
        let agent = agent.map(|agent| (self.agents.as_session_agent())(agent.parser()));
        let started = self.manager.spawn(StartInput {
            agent,
            ..input.into()
        });
        started
            .map(|started| started.map_err(|error| failed(&error)))
            .boxed_local()
    }
}

/// See the module. A copy is the same one.
#[derive(Clone)]
pub struct DesignApp(pub Arc<DesignAppParts>);

pub struct DesignAppParts {
    pub desk: AppThread<OnDesk>,
    pub sessions: SessionsAfar,
    pub registry: Arc<AgentRegistry>,
    pub runtime: Handle,
    pub projects: AppProjects,
    pub settings: AppSettings,
    pub worktrees: Worktrees,
    pub artifacts: LocalArtifacts,
    pub hosts: HostsLater,
    pub ports: PortsOfTasks,
    /// The search worker, which counts what an agent wrote.
    pub index: Arc<dyn RetrievalCalls>,
    pub remotes: WorkerAgents,
    /// The browser of the Design agents, which is made after them.
    pub browser: OnceLock<Arc<DesignBrowser>>,
}

pub fn failed(error: &(dyn Error + 'static)) -> PartError {
    caught(error).into()
}

/// What is said of a question that nobody answers any more.
pub fn closing() -> PartError {
    PartError::Refused("Kangentic is closing.".to_owned())
}

impl DesignApp {
    /// Asks the desk for something that takes a while. The question is there when this returns, and `None` stands for a
    /// desk that is gone.
    pub fn later<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Rc<OnDesk>) -> LocalBoxFuture<'static, T> + Send + 'static,
    ) -> BoxFuture<'static, Option<T>> {
        let (answer, answered) = tokio::sync::oneshot::channel();
        self.0.desk.tell(move |desk| {
            let working = work(desk);
            tokio::task::spawn_local(async move {
                // Nobody waits any more when this fails.
                let _ = answer.send(working.await);
            });
        });
        Box::pin(async move { answered.await.ok() })
    }

    /// The same for something that can fail.
    pub async fn try_later<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Rc<OnDesk>) -> LocalBoxFuture<'static, Result<T>> + Send + 'static,
    ) -> Result<T> {
        self.later(work).await.unwrap_or_else(|| Err(closing()))
    }

    /// Asks the session manager about one session.
    fn of<T: Send + 'static>(
        &self,
        session_id: &str,
        work: impl FnOnce(&Rc<SessionManager>, &str) -> T + Send + 'static,
    ) -> Option<T> {
        self.0
            .sessions
            .of(session_id, |manager, id| Some(work(manager, id)))
    }

    fn tell(
        &self,
        session_id: &str,
        work: impl FnOnce(&Rc<SessionManager>, &str) + Send + 'static,
    ) {
        let id = session_id.to_owned();
        self.0.sessions.0.tell(move |manager| work(manager, &id));
    }
}

#[async_trait]
impl Sessions for DesignApp {
    fn get(&self, session_id: &str) -> Option<Session> {
        Sessions::get(&self.0.sessions, session_id)
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.0.sessions.agent_name(session_id)
    }

    fn project_id(&self, session_id: &str) -> Option<String> {
        self.0.sessions.project_id(session_id)
    }

    fn task_id(&self, session_id: &str) -> Option<String> {
        self.0.sessions.task_id(session_id)
    }

    fn design_agent_for(&self, session_id: &str) -> Option<String> {
        self.0.sessions.design_agent_for(session_id)
    }

    async fn raw_scrollback(
        &self,
        session_id: &str,
        tail_characters: Option<usize>,
    ) -> Result<String> {
        self.0
            .sessions
            .raw_scrollback(session_id, tail_characters)
            .await
    }
}

#[async_trait]
impl DesignerSessions for DesignApp {
    fn list(&self) -> Vec<Session> {
        let list = self.0.sessions.ask(|manager| manager.list_sessions());
        list.unwrap_or_default()
    }

    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.of(session_id, |manager, id| manager.shown_activity(id))
            .flatten()
    }

    fn pending_draft(&self, session_id: &str) -> Option<String> {
        self.of(session_id, |manager, id| manager.pending_draft(id))
            .flatten()
    }

    fn has_background_shells(&self, session_id: &str) -> bool {
        let has_some = self.of(session_id, |manager, id| {
            !manager
                .telemetry()
                .open_work(id)
                .background_shells
                .is_empty()
        });
        has_some.unwrap_or_default()
    }

    fn is_task_open(&self, session_id: &str) -> bool {
        self.of(session_id, |manager, id| manager.is_task_open(id))
            .unwrap_or_default()
    }

    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget> {
        self.of(session_id, |manager, id| manager.cli_target(id))
            .flatten()
    }

    async fn has_agent_left(&self, session_id: &str) -> bool {
        let id = session_id.to_owned();
        let asked = self.later(move |desk| desk.manager.has_agent_left(&id).boxed_local());
        asked.await.unwrap_or_default()
    }

    fn is_launch_line_pending(&self, session_id: &str) -> bool {
        self.of(session_id, |manager, id| manager.is_launch_line_pending(id))
            .unwrap_or_default()
    }

    async fn await_late_launch_line(&self, session_id: &str) -> bool {
        let id = session_id.to_owned();
        let given_up = CancellationToken::new();
        // The caller may let go of this, and then the wait on the desk ends too.
        let _guard = given_up.clone().drop_guard();
        let asked = self.later(move |desk| {
            let waiting = desk.manager.await_late_launch_line(&id);
            async move { given_up.run_until_cancelled(waiting).await == Some(true) }.boxed_local()
        });
        asked.await.unwrap_or_default()
    }

    async fn await_agent_ready(&self, session_id: &str, ceiling: Duration) -> bool {
        let id = session_id.to_owned();
        let asked =
            self.later(move |desk| desk.manager.await_agent_ready(&id, ceiling).boxed_local());
        asked.await.unwrap_or_default()
    }

    async fn await_input_ready(&self, session_id: &str, wait: Duration) -> bool {
        let id = session_id.to_owned();
        let asked = self.later(move |desk| {
            desk.manager
                .await_input_ready(&id, wait, None)
                .boxed_local()
        });
        asked.await.unwrap_or_default()
    }

    async fn await_startup_drawn(&self, session_id: &str) {
        let id = session_id.to_owned();
        let given_up = CancellationToken::new();
        // The caller may let go of this, and then the wait on the desk ends too.
        let _guard = given_up.clone().drop_guard();
        let asked = self.later(move |desk| {
            desk.manager
                .await_startup_drawn(&id, &given_up)
                .boxed_local()
        });
        asked.await;
    }

    fn set_start_stalled(&self, session_id: &str, is_stalled: bool) {
        self.tell(session_id, move |manager, id| {
            manager.set_start_stalled(id, is_stalled);
        });
    }

    fn mark_idle_authoritative(&self, session_id: &str) {
        self.tell(session_id, |manager, id| {
            manager.telemetry().mark_idle_authoritative(id);
        });
    }

    fn note_exited_at_start(&self, session_id: &str, is_unwatched: bool) {
        self.tell(session_id, move |manager, id| {
            manager.note_design_agent_exited_at_start(id, is_unwatched);
        });
    }

    fn note_stalled_at_start(&self, session_id: &str, is_unwatched: bool) {
        self.tell(session_id, move |manager, id| {
            manager.note_design_agent_stalled_at_start(id, is_unwatched);
        });
    }

    async fn shell(&self) -> String {
        let asked = self.later(|desk| desk.manager.shell().boxed_local());
        asked.await.unwrap_or_default()
    }

    async fn spawn(&self, input: SpawnSessionInput) -> Result<Session> {
        self.try_later(move |desk| desk.spawn(input)).await
    }

    fn kill(&self, session_id: &str) {
        self.tell(session_id, |manager, id| manager.kill(id));
    }

    fn await_exit(&self, session_id: &str) -> BoxFuture<'static, ()> {
        let (answer, answered) = tokio::sync::oneshot::channel();
        // In one line with `kill` and `remove`: a session that is gone already has no exit to wait for.
        self.tell(session_id, move |manager, id| {
            let exit = manager.await_exit(id);
            tokio::task::spawn_local(async move {
                exit.await;
                // Nobody waits any more when this fails.
                let _ = answer.send(());
            });
        });
        Box::pin(async move { drop(answered.await) })
    }

    fn remove(&self, session_id: &str) {
        self.tell(session_id, |manager, id| manager.remove(id));
    }

    fn usage(&self, session_id: &str) -> Option<SessionUsage> {
        self.of(session_id, |manager, id| {
            manager.telemetry().usage_of_session(id)
        })
        .flatten()
    }

    fn tool_call_count(&self, session_id: &str) -> Number {
        let count = self.of(session_id, |manager, id| {
            manager.telemetry().tool_call_count(id)
        });
        count.unwrap_or_default()
    }

    fn compaction_count(&self, session_id: &str) -> Number {
        let count = self.of(session_id, |manager, id| {
            manager.telemetry().compaction_count(id)
        });
        count.unwrap_or_default()
    }
}

/// The files of a host that one start brought here. They are on the desk's thread.
struct Pulled {
    app: DesignApp,
    number: u64,
}

#[async_trait]
impl HostFiles for Pulled {
    async fn push_for_spawn(&self, session_id: &str) -> Result<()> {
        let (number, id) = (self.number, session_id.to_owned());
        let pushing = self.app.try_later(move |desk| {
            let files = desk.pulled.look(number);
            async move {
                match files {
                    Some(files) => files.push(&id).await.map_err(PartError::from),
                    None => Ok(()),
                }
            }
            .boxed_local()
        });
        pushing.await
    }

    fn abandon(&self) {
        let number = self.number;
        self.app.0.desk.tell(move |desk| {
            if let Some(files) = desk.pulled.take(number) {
                files.abandon();
            }
        });
    }
}

/// An agent that was let go of with its files still here.
impl Drop for Pulled {
    fn drop(&mut self) {
        let number = self.number;
        self.app
            .0
            .desk
            .tell(move |desk| drop(desk.pulled.take(number)));
    }
}

#[async_trait]
impl SpawnPlaces for DesignApp {
    async fn resolve_cli(&self, question: &CliQuestion) -> Result<Option<SpawnCli>> {
        let question = question.clone();
        let finding = self.try_later(move |desk| {
            let (agent, hosts) = (
                desk.agents.find(&question.agent),
                Rc::clone(&desk.starts.hosts),
            );
            async move {
                let Some(agent) = agent else {
                    return Ok(None);
                };
                let CliQuestion {
                    project_path,
                    cwd,
                    cli_path_override,
                    ..
                } = &question;
                let found = hosts
                    .find_cli(
                        Some(project_path),
                        cwd,
                        &*agent,
                        cli_path_override.as_deref(),
                    )
                    .await?;
                Ok(found.map(|cli| SpawnCli {
                    cli_path: cli.cli_path,
                    cli_target: cli.cli_target,
                    remote: cli.remote,
                    version: cli.version,
                }))
            }
            .boxed_local()
        });
        finding.await
    }

    async fn pull_host_files(
        &self,
        agent: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Result<Option<Box<dyn HostFiles>>> {
        let (agent, cwd, place) = (agent.to_owned(), cwd.to_owned(), place.cloned());
        let pulling = self.try_later(move |desk| {
            let desk = Rc::clone(desk);
            async move {
                let Some(agent) = desk.agents.find(&agent) else {
                    return Ok(None);
                };
                let pulling =
                    desk.starts
                        .hosts
                        .pull_files(agent.remote_files(), &cwd, place.as_ref());
                Ok(pulling.await?.map(|files| desk.pulled.keep(files)))
            }
            .boxed_local()
        });
        Ok(pulling.await?.map(|number| {
            Box::new(Pulled {
                app: self.clone(),
                number,
            }) as Box<dyn HostFiles>
        }))
    }

    async fn end_session_left_running(
        &self,
        host: &str,
        project: &str,
        session: &str,
    ) -> Result<()> {
        // None in a core without agents, which left none on a host either.
        let Some(hosting) = self.0.hosts.get() else {
            return Ok(());
        };
        let only = EndSessions {
            only: Some(HashSet::from([session.to_owned()])),
            ..EndSessions::default()
        };
        let projects = HashSet::from([project.to_owned()]);
        let ending = hosting
            .service
            .end_sessions_left_running(host, &projects, &only);
        ending.await.map(drop).map_err(|error| failed(&error))
    }
}

#[async_trait]
impl DesignAgentHost for DesignApp {
    async fn tool_server(&self, project_id: &str, session_id: &str) -> Option<ToolServer> {
        let project = project_id.to_owned();
        let asked = self.later(move |desk| {
            let desk = Rc::clone(desk);
            async move {
                desk.tools_tried.wait().await;
                let server = desk.context.connection(&project)?;
                Some((server.url, server.token))
            }
            .boxed_local()
        });
        let (url, token) = asked.await.flatten()?;
        Some(ToolServer {
            url: append_caller_session(Some(&url), session_id)?,
            token,
        })
    }

    async fn resolve_account(
        &self,
        agent: &str,
        conversation_account_id: Option<&str>,
        resumed: Option<ResumedOnAccount<'_>>,
    ) -> Option<DesignAccount> {
        let agent = agent.to_owned();
        let account = conversation_account_id.map(str::to_owned);
        let resumed =
            resumed.map(|resumed| (resumed.agent_session_id.to_owned(), resumed.cwd.to_owned()));
        let resolving = self.later(move |desk| {
            let accounts = Rc::clone(&desk.starts.accounts);
            async move {
                let conversation = resumed.is_some().then_some(account.as_deref());
                let resume = resumed
                    .as_ref()
                    .map(|(agent_session_id, cwd)| ResumedConversation {
                        agent_session_id,
                        cwd,
                    });
                accounts.resolve(&agent, None, conversation, resume).await
            }
            .boxed_local()
        });
        let account = resolving.await.flatten()?;
        Some(DesignAccount {
            id: account.id,
            kind: OrUnknown::Known(account.kind),
            env: secret(account.env),
        })
    }

    fn session_outputs(&self, session_directory: &str) -> SessionOutputs {
        let paths = session_output_paths(Platform::current(), session_directory);
        SessionOutputs {
            status: paths.status_output_path,
            events: paths.events_output_path,
        }
    }

    fn browser_automation_enabled(&self, stored: Option<&AppConfigBrowserAutomation>) -> bool {
        resolve_browser_automation_config(stored).enabled
    }

    /// The answer needs three looks at the disk. The caller waits for it, as it does in the original, and the looks run
    /// on a thread of their own, because a runtime cannot wait for itself.
    fn awaits_worktree(&self, task: &Task, project_root: &str, worktrees_enabled: bool) -> bool {
        let (worktrees, runtime) = (&self.0.worktrees, &self.0.runtime);
        let skip = std::thread::scope(|scope| {
            let looking = scope.spawn(|| {
                runtime.block_on(worktrees.worktree_skip_before_base(
                    task,
                    project_root,
                    worktrees_enabled,
                ))
            });
            looking.join()
        });
        matches!(skip, Ok(None))
    }

    fn is_memory_low(&self) -> bool {
        let is_low = self.0.desk.ask(|desk| {
            desk.workflows
                .get()
                .map(|workflows| workflows.memory_reading().low)
        });
        is_low.flatten().unwrap_or_default()
    }

    async fn write_canvas_sheet(&self, project_path: &str, task: &Task) -> Result<()> {
        let artifacts = &self.0.artifacts;
        let place = artifacts.place(project_path)?;
        artifacts.write_task_canvas_sheet(&place, task).await?;
        Ok(())
    }

    fn report_preflight_failure(&self, error: &PartError) {
        let error = error.caught();
        self.0.desk.tell(move |desk| {
            desk.launches.report_preflight_failure(PreflightFailure {
                cause: "design_agent",
                error: Some(error.into()),
                agent: None,
                agent_cli_version: None,
                start_path: LaunchStartPath::DesignAgent,
                is_already_counted: false,
            });
        });
    }

    fn close_design_browser(&self, task_id: &str) -> Result<()> {
        if let Some(browser) = self.0.browser.get() {
            browser.close(task_id, PaneUnregisterReason::LaneDestroyed);
        }
        Ok(())
    }

    fn reported_transcript_path(&self, session_id: &str) -> Option<String> {
        self.of(session_id, |manager, id| {
            manager.telemetry().reported_transcript_path(id)
        })
        .flatten()
    }

    async fn index_turns(&self, turns: &TurnWrite) -> Result<()> {
        let turns = turns.clone();
        let request = RecordOffTaskAgentTurns {
            project_id: turns.project_id,
            run: OffTaskRun {
                session_id: turns.session_id,
                agent_session_id: turns.agent_session_id,
                session_type: turns.session_type,
                cwd: turns.cwd,
                cli_target: turns.cli_target,
                transcript_path: turns.transcript_path,
            },
            remote_targets: collect_remote_targets(&self.0.remotes),
        };
        let recording = call(&*self.0.index, &request, CallTimeout::Interactive);
        recording.await.map(drop).map_err(|error| failed(&error))
    }
}

/// The app after its desk and its sessions are gone, for the tests of what asks it.
#[cfg(test)]
pub mod gone {
    use std::sync::Mutex;

    use kangentic_activity_tracking::{SystemClock, Timers};
    use kangentic_ipc_session_handlers::app_thread::app_thread;
    use kangentic_retrieval_index::worker::calls::CallError;
    use kangentic_run_guard::RunGuard;
    use kangentic_shared_types::Project;
    use serde_json::Value;
    use tokio::task::LocalSet;

    use super::*;
    use crate::agent::agent_parts::AgentParts;
    use crate::agent::agents::{AgentSide, NothingStarts};
    use crate::agent::starting::Starting;
    use crate::artifacts::local_artifacts;
    use crate::desk::Desk;
    use crate::git::GitSide;
    use crate::shared::Shared;
    use kangentic_agent_no_agents::no_agents::NoAgents;
    use kangentic_window::desktop::PageNumbers;

    /// Stands in for the search worker: what it was asked, and what it answers.
    pub struct Index {
        pub asked: Mutex<Vec<(&'static str, Value)>>,
        pub answer: Mutex<std::result::Result<Value, CallError>>,
    }

    impl RetrievalCalls for Index {
        fn send(
            &self,
            method: &'static str,
            params: Value,
            _timeout: CallTimeout,
        ) -> kangentic_config::outside::Later<std::result::Result<Value, CallError>> {
            self.asked.lock().unwrap().push((method, params));
            let answer = self.answer.lock().unwrap().clone();
            Box::pin(async move { answer })
        }

        fn notify_running(&self, _method: &'static str, _params: Value) {}

        fn unavailable_reason(&self) -> Option<String> {
            None
        }
    }

    pub struct Gone {
        pub app: DesignApp,
        pub index: Arc<Index>,
        pub project: Project,
        pub desk: Desk,
        pub shared: Shared,
        pub known: AgentSide,
        pub guard: RunGuard,
        /// Last, because it has the databases of the others.
        pub folder: tempfile::TempDir,
    }

    pub async fn gone() -> Gone {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let starting = Starting::new(&guard, folder.path()).unwrap();
        let known = AgentSide::new(&starting, folder.path(), Arc::new(NothingStarts)).unwrap();
        let (desk, shared, git) = LocalSet::new()
            .run_until(async {
                let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
                let desk = Desk::new(&guard, Handle::current(), timers).unwrap();
                let agents = AgentParts::none(NoAgents);
                let shared = Shared::new(&desk, PageNumbers::default(), agents);
                let git = GitSide::new(&desk, &shared, &starting).unwrap();
                (desk, shared, git)
            })
            .await;
        let index = Arc::new(Index {
            asked: Mutex::default(),
            answer: Mutex::new(Ok(Value::Null)),
        });
        let app = DesignApp(Arc::new(DesignAppParts {
            desk: app_thread().0,
            sessions: SessionsAfar(app_thread().0),
            registry: Arc::clone(&known.registry),
            runtime: Handle::current(),
            projects: shared.projects.clone(),
            settings: shared.settings.clone(),
            worktrees: git.worktrees.clone(),
            artifacts: local_artifacts(&git.worktrees, desk.hosts.project_hosts()),
            hosts: desk.hosts.clone(),
            ports: PortsOfTasks {
                databases: Arc::clone(&desk.databases),
                listeners: Arc::clone(&desk.dev_ports),
            },
            index: index.clone(),
            remotes: WorkerAgents {
                registry: Arc::clone(&known.registry),
                places: known.targets.clone(),
            },
            browser: OnceLock::new(),
        }));
        Gone {
            app,
            index,
            project: desk.first_project().unwrap().unwrap(),
            desk,
            shared,
            known,
            guard,
            folder,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_thing_is_given_back_once_and_no_number_is_used_twice() {
        let kept = Kept::default();
        let (first, second) = (kept.keep("a"), kept.keep("b"));
        assert_eq!(kept.take(first), Some("a"));
        assert_eq!(kept.take(first), None);
        let third = kept.keep("c");
        assert!(third != first && third != second);
        assert_eq!(
            (kept.take(second), kept.take(third)),
            (Some("b"), Some("c"))
        );
    }

    // runs-here: its desk is gone, so what it asks to start is refused.
    #[tokio::test]
    async fn a_core_that_ends_has_nothing_for_a_design_agent() {
        let gone::Gone { app, project, .. } = &gone::gone().await;
        let (app, number) = (app.clone(), 0);
        let pulled = Pulled { app, number };
        let refused = pulled.push_for_spawn("session").await;
        assert_eq!(refused.unwrap_err().to_string(), "Kangentic is closing.");
        let (app, wait) = (&pulled.app, Duration::from_secs(60));
        assert!(!app.await_input_ready("session", wait).await);
        assert!(!app.await_agent_ready("session", wait).await);
        assert!(app.tool_server(&project.id, "session").await.is_none());
        assert!(app.resolve_account("agent", None, None).await.is_none());
        assert!(DesignerSessions::list(app).is_empty());
    }
}
