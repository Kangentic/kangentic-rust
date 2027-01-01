//! What a workflow asks of the agents of its tasks, and of the one that plans it. Only with [`LiveAgents`].
//! Elsewhere `kangentic-agent-no-agents` answers.
//!
//! The rules are in `kangentic-workflows`. Here each of its questions goes to the part of the app that knows.

use std::rc::{Rc, Weak};
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_accounts::service;
use kangentic_agent_bridge::{AppAgent, BridgedAgents};
use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_common::agent::cli::npm_shim_target::NpmShims;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_core::adapter::{self, AgentAdapter, Feature};
use kangentic_agent_core::agent_list::{AgentList, workflow_agent_facts};
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_launch::launch::{CreateSessionRequest, FreshAgentSessionId, ShimLaunch};
use kangentic_agent_mcp_http::request::caller_url::append_workflow_agent_caller;
use kangentic_automations::app::InjectionOutcome;
use kangentic_automations::turn_end::{AgentMessages, BackgroundPaste, MovesFromRows, PasteSource};
use kangentic_automations::workflows::{AgentDeliveries, RecoveryMessages, StepJudge};
use kangentic_ipc_handlers::register_all::ipc_context::IpcContext;
use kangentic_ipc_handlers::sessions::session_metrics::SessionMetrics;
use kangentic_ipc_handlers::sessions::session_reconcile::SessionReconcile;
use kangentic_ipc_handlers::tasks::task_lifecycle_lock::TaskLifecycleLocks;
use kangentic_ipc_task_handlers::sessions::own_call_turn_wait::{OwnCalls, OwnTurns};
use kangentic_ipc_task_handlers::sessions::session_pause::{
    PauseOptions, SessionPauses, StillEligible,
};
use kangentic_ipc_task_handlers::sessions::session_resume::{ResumeOptions, SessionResumes};
use kangentic_ipc_task_handlers::task_move::{TaskMover, workflow_error_of};
use kangentic_ipc_task_lifecycle::agents::agent_spawn::{
    AutoSpawnOptions, AutoSpawns, StartServices,
};
use kangentic_ipc_task_lifecycle::agents::spawn_failure::spawn_failure_of;
use kangentic_ipc_task_lifecycle::app::ToolServer as _;
use kangentic_ipc_task_lifecycle::worktrees::task_git::notices::SpawnNotices;
use kangentic_pty_lifecycle::spawn::typed_launch_input::TypedLaunchSource;
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_retrieval_index::remote_targets::collect_remote_targets;
use kangentic_retrieval_index::worker::calls::{CallTimeout, RetrievalCalls, call};
use kangentic_retrieval_worker::agents::WorkerAgents;
use kangentic_retrieval_worker::conversation::indexer::OffTaskRun;
use kangentic_retrieval_worker::worker::requests::RecordOffTaskAgentTurns;
use kangentic_shared_types::{
    AgentAccountKind, AgentDetectionInfo, ExitSequenceStep, LaunchStartPath, OrUnknown, Project,
    Secret, Session, SuspendedBy, Task,
};
use kangentic_transition_engine::resume::held_pause::is_held_pause_source;
use kangentic_transition_engine::resume::resume_prompt_delivery::{
    self as delivery, prompt_may_be_typed_instead, prompt_rides_command_line,
};
use kangentic_transition_engine::transition_engine::{
    LaunchAgent as _, PulledFiles, ResolvedAccount, ResumedConversation,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent::agent_app::{
    AccountResume, Accounts, AgentAdapters, AgentCommand, AgentFacts, AgentLogin, AgentMessage,
    BuiltCommand, HistoryOf, HostFileSync, Hosts, LaunchRules, McpConnection, McpServer, Messages,
    OffTaskAgentTurns, PromptLaunch, SpawnCli, Spending,
};
use kangentic_workflows::app::Deliveries;
use kangentic_workflows::engine::engine_app::TaskStarts;
use kangentic_workflows::service::service_app::{Held, PauseOutcome, TaskAgents};
use kangentic_workflows::turn::turn_app::{
    HungTurn, Judge, MovedMessage, Nudge, Nudges, Replies, TaskMove, TaskMoves, UndeliveredNudge,
};
use tokio_util::sync::CancellationToken;

use crate::agent::agents::AgentSide;
use crate::agent::spawns::{LiveStarts, StartSide};
use crate::desk::Desk;
use crate::ipc::session_messages::{pauses, resumes, task_sessions};
use crate::pty::live::LiveAgents;
use crate::shared::Shared;
use crate::transition_engine::board::BoardSide;
use crate::transition_engine::moves::own_turns;
use kangentic_agent_no_agents::no_agents::NO_SESSION;
use kangentic_pty_session_access::typing::Later;

type Result<T> = std::result::Result<T, WorkflowError>;

/// What [`workflow_parts`] is made of.
pub struct WorkflowAgentsFrom<'a> {
    pub context: &'a Rc<IpcContext>,
    pub live: &'a LiveAgents,
    pub starts: &'a StartSide,
    pub started: &'a LiveStarts,
    pub known: &'a AgentSide,
    pub board: &'a BoardSide,
    /// The search worker, which counts what an agent wrote.
    pub index: Arc<dyn RetrievalCalls>,
}

/// The parts of `kangentic-workflows` that a running agent answers for.
#[derive(Clone)]
pub struct WorkflowParts {
    pub deliveries: Rc<dyn Deliveries>,
    pub mcp_server: Rc<dyn McpServer>,
    pub adapters: Rc<dyn AgentAdapters>,
    pub accounts: Rc<dyn Accounts>,
    pub hosts: Rc<dyn Hosts>,
    pub launch_rules: Rc<dyn LaunchRules>,
    pub spending: Rc<dyn Spending>,
    pub messages: Rc<dyn Messages>,
    pub judge: Rc<dyn Judge>,
    pub moves: Rc<dyn TaskMoves>,
    pub replies: Rc<dyn Replies>,
    pub nudges: Rc<dyn Nudges>,
    pub task_agents: Rc<dyn TaskAgents>,
    pub task_starts: Rc<dyn TaskStarts>,
}

/// What the workflows need and what is made of them.
#[derive(Clone, Default)]
pub struct AfterWorkflows {
    /// Neither keeps the other.
    mover: Later<Weak<TaskMover>>,
    rows: Later<Weak<MovesFromRows>>,
}

impl AfterWorkflows {
    /// The core has one of these, so nobody has set it.
    pub fn mover_is_made(&self, mover: &Rc<TaskMover>) {
        // Set once, here.
        let _ = self.mover.set(Rc::downgrade(mover));
    }

    /// The core has one of these, so nobody has set it.
    pub fn turn_ends_are_made(&self, moves: &Rc<MovesFromRows>) {
        // Set once, here.
        let _ = self.rows.set(Rc::downgrade(moves));
    }
}

/// The parts, from the app's own agents. `after` hears later of what is made of the workflows.
pub fn workflow_parts(
    desk: &Desk,
    shared: &Shared,
    from: &WorkflowAgentsFrom<'_>,
    after: &AfterWorkflows,
) -> WorkflowParts {
    let (live, started) = (from.live, from.started);
    let tasks = task_sessions(shared, &from.board.settings.reconcile);
    let messages = &shared.messaging.messages;
    let progress = Rc::clone(&from.starts.git.progress);
    let agents = Rc::new(WorkflowAgents {
        context: Rc::clone(from.context),
        registry: Arc::clone(&from.known.registry),
        list: from.known.list.clone(),
        agents: live.agents.clone(),
        starts: started.spawns.engines.starts.clone(),
        metrics: Rc::clone(&from.board.metrics),
        remotes: WorkerAgents {
            registry: Arc::clone(&from.known.registry),
            places: from.known.targets.clone(),
        },
        index: Arc::clone(&from.index),
        messages: Rc::clone(messages),
    });
    let of_tasks = Rc::new(AgentsOfTasks {
        pauses: pauses(shared, live, tasks.clone()),
        resumes: resumes(shared, from.starts, started, tasks),
        autos: started.autos.clone(),
        reconcile: from.board.settings.reconcile.clone(),
        notices: Rc::clone(&from.starts.git.notices),
        own_calls: shared.agents.own_calls.clone(),
        own_turns: own_turns(desk, shared),
        locks: shared.locks.clone(),
    });
    WorkflowParts {
        deliveries: Rc::new(AgentDeliveries {
            messages: Rc::clone(messages),
            is_starting: Rc::new(move |task_id| progress.in_flight().contains_key(task_id)),
        }),
        mcp_server: agents.clone(),
        adapters: agents.clone(),
        accounts: agents.clone(),
        hosts: agents.clone(),
        launch_rules: agents.clone(),
        spending: agents.clone(),
        messages: agents,
        judge: Rc::new(StepJudge {
            checks: started.spawns.engines.checks.clone(),
            settings: Rc::new(shared.settings.clone()),
        }),
        moves: Rc::new(MoverLater(Rc::clone(&after.mover))),
        replies: Rc::clone(&started.reader) as _,
        nudges: Rc::new(NudgesLater {
            moves: Rc::clone(&after.rows),
            verifiers: Rc::new(started.spawns.verifiers.clone()),
        }),
        task_agents: of_tasks.clone(),
        task_starts: of_tasks,
    }
}

fn no_agent<T>() -> Result<T> {
    Err(WorkflowError::App(NO_SESSION.into()))
}

fn failed(error: impl std::error::Error + 'static) -> WorkflowError {
    WorkflowError::App(Box::new(error))
}

/// The one mover of the app, which is made of the workflows.
struct MoverLater(Later<Weak<TaskMover>>);

impl TaskMoves for MoverLater {
    fn move_task<'a>(&'a self, task_move: TaskMove<'a>) -> LocalBoxFuture<'a, Result<()>> {
        let mover = self.0.get().and_then(Weak::upgrade);
        Box::pin(async move {
            match mover {
                Some(mover) => TaskMoves::move_task(&*mover, task_move).await,
                None => no_agent(),
            }
        })
    }
}

/// The messages that get a stopped task going, which go through what moves a task for its rows.
struct NudgesLater {
    moves: Later<Weak<MovesFromRows>>,
    verifiers: Rc<dyn kangentic_automations::turn_end::turn_app::InjectionVerifiers>,
}

impl NudgesLater {
    fn made(&self) -> Option<RecoveryMessages> {
        Some(RecoveryMessages {
            moves: self.moves.get()?.upgrade()?,
            verifiers: Rc::clone(&self.verifiers),
        })
    }
}

impl Nudges for NudgesLater {
    fn deliver<'a>(
        &'a self,
        nudge: Nudge<'a>,
        signal: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, std::result::Result<(), UndeliveredNudge>> {
        let messages = self.made();
        Box::pin(async move {
            match messages {
                Some(messages) => messages.deliver(nudge, signal).await,
                None => Err(UndeliveredNudge::Failed(NO_SESSION.to_owned())),
            }
        })
    }

    fn take_moved_message(&self, task_id: &str) -> Option<Box<dyn MovedMessage>> {
        self.made()?.take_moved_message(task_id)
    }
}

/// Pauses the agents of tasks, and brings them back.
struct AgentsOfTasks {
    pauses: SessionPauses,
    resumes: SessionResumes,
    autos: AutoSpawns,
    reconcile: SessionReconcile,
    notices: Rc<SpawnNotices>,
    own_calls: OwnCalls,
    own_turns: OwnTurns,
    locks: TaskLifecycleLocks,
}

impl TaskAgents for AgentsOfTasks {
    fn pause<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        only_session_id: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<PauseOutcome>> {
        let pausing = self.pauses.pause(
            task_id,
            PauseOptions {
                project_id: Some(project_id),
                still_eligible: only_session_id.map(|only| {
                    Box::new(move |session: &Session| session.id == only) as StillEligible<'a>
                }),
                ..PauseOptions::default()
            },
        );
        Box::pin(async move { pausing.await.map_err(workflow_error_of) })
    }

    fn resume<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Session>>> {
        let (notices, project) = (Rc::clone(&self.notices), project_id.to_owned());
        let resuming = self.resumes.resume(
            task_id,
            ResumeOptions {
                project_id: Some(project_id.to_owned()),
                on_failed: Some(Rc::new(move |step, error, task| {
                    let start_path = LaunchStartPath::Workflow;
                    notices.spawn_blocked(task, step, error, Some(&project), start_path);
                    Ok(())
                })),
                ..ResumeOptions::default()
            },
        );
        Box::pin(async move { resuming.await.map_err(workflow_error_of) })
    }

    fn start(
        &self,
        project_id: &str,
        task: &Task,
        swimlane_id: &str,
    ) -> LocalBoxFuture<'static, Result<()>> {
        let (autos, project_id) = (self.autos.clone(), project_id.to_owned());
        let (task_id, title, swimlane_id) =
            (task.id.clone(), task.title.clone(), swimlane_id.to_owned());
        Box::pin(async move {
            let options = AutoSpawnOptions {
                explicit_start: false,
                start_path: Some(LaunchStartPath::Workflow),
            };
            let starting = autos.start(&project_id, &task_id, &title, &swimlane_id, options);
            starting.await.map_err(workflow_error_of)
        })
    }

    fn reconcile(&self, project_id: &str, task_id: &str) -> Result<(Task, Option<Session>)> {
        let reconciled = self
            .reconcile
            .reconcile_task_session_ref(project_id, task_id);
        let reconciled = reconciled.map_err(workflow_error_of)?;
        Ok((reconciled.task, reconciled.live_session))
    }

    fn lock<'a>(&'a self, task_id: &'a str) -> LocalBoxFuture<'a, Held> {
        let place = self.locks.place(task_id);
        Box::pin(async move { Box::new(place.await) as Held })
    }

    fn is_held_pause(&self, suspended_by: SuspendedBy) -> bool {
        is_held_pause_source(Some(&OrUnknown::Known(suspended_by)))
    }

    fn mark_own_call(&self, session_id: &str) -> Held {
        Box::new(self.own_calls.mark(session_id))
    }

    fn wait_for_own_turn<'a>(
        &'a self,
        session_id: &'a str,
        call: &'a str,
    ) -> LocalBoxFuture<'a, Result<()>> {
        let waiting = self.own_turns.wait(session_id, call, None);
        Box::pin(async move {
            waiting.await;
            Ok(())
        })
    }
}

/// What a move failed with. `workflow_error_of` wrapped it.
fn own_error(error: &WorkflowError) -> &(dyn std::error::Error + 'static) {
    match error {
        WorkflowError::App(inner) => &**inner,
        other => other,
    }
}

impl TaskStarts for AgentsOfTasks {
    fn start_blocked(&self, project_id: &str, task: &Task, error: &WorkflowError) -> Result<()> {
        let (step, cause) = spawn_failure_of(own_error(error));
        self.notices.spawn_blocked(
            task,
            step,
            cause,
            Some(project_id),
            LaunchStartPath::Workflow,
        );
        Ok(())
    }
}

/// What the start of a workflow's own agent asks.
struct WorkflowAgents {
    context: Rc<IpcContext>,
    registry: Arc<AgentRegistry>,
    list: AgentList,
    agents: BridgedAgents,
    starts: StartServices,
    metrics: Rc<SessionMetrics>,
    remotes: WorkerAgents,
    index: Arc<dyn RetrievalCalls>,
    messages: Rc<AgentMessages>,
}

impl WorkflowAgents {
    fn adapter(&self, agent: &str) -> Result<&Arc<dyn AgentAdapter>> {
        self.registry.get_or_throw(agent).map_err(failed)
    }

    /// The same agent, as a start of a task has it.
    fn agent(&self, agent: &str) -> Result<Rc<AppAgent>> {
        match self.agents.find(agent) {
            Some(agent) => Ok(agent),
            None => no_agent(),
        }
    }
}

pub fn secret(environment: Environment) -> IndexMap<String, Secret> {
    environment
        .into_iter()
        .map(|(name, value)| (name, Secret(value)))
        .collect()
}

pub fn plain(environment: &IndexMap<String, Secret>) -> Environment {
    environment
        .iter()
        .map(|(name, value)| (name.clone(), value.0.clone()))
        .collect()
}

fn whole_options(command: &AgentCommand) -> adapter::SpawnCommandOptions {
    let command = command.clone();
    adapter::SpawnCommandOptions {
        prompt: command.prompt,
        project_root: Some(command.project_root),
        session_id: command.session_id,
        resume: command.resume,
        status_output_path: Some(command.status_output_path),
        events_output_path: Some(command.events_output_path),
        shell: Some(command.shell),
        mcp_server_enabled: Some(command.mcp_server_enabled),
        mcp_server_url: Some(command.mcp_server.url),
        mcp_server_token: Some(command.mcp_server.token.0),
        browser_automation_enabled: command.browser_automation_enabled,
        model: command.model,
        effort: command.effort,
        read_only: command.read_only,
        readable_directories: command.readable_directories,
        pty_session_id: Some(command.pty_session_id),
        cli_target: command.cli_target,
        account: command.account.map(|account| service::ResolvedAccount {
            id: account.id,
            agent: account.agent,
            kind: account.kind,
            env: plain(&account.env),
        }),
        session_start_context: command.session_start_context,
        ..adapter::SpawnCommandOptions::new(
            command.agent_path,
            command.task_id,
            command.cwd,
            command.permission_mode,
        )
    }
}

/// The start of a task knows a login by its kind, so one of a kind that this version does not know has none there.
fn login_of(account: &AgentLogin) -> Option<ResolvedAccount> {
    Some(ResolvedAccount {
        id: account.id.clone(),
        agent: account.agent.clone(),
        kind: account.kind.known()?,
        env: plain(&account.env),
    })
}

fn conversation(history: HistoryOf<'_>) -> adapter::Conversation {
    adapter::Conversation {
        place: history.place.cloned(),
        reported_path: history.reported_path.map(str::to_owned),
        ..adapter::Conversation::new(history.agent_session_id, history.cwd)
    }
}

impl McpServer for WorkflowAgents {
    fn connection(&self, project_id: &str, workflow_id: &str) -> Option<McpConnection> {
        let server = self.context.connection(project_id)?;
        Some(McpConnection {
            url: append_workflow_agent_caller(Some(&server.url), workflow_id)?,
            token: server.token,
        })
    }
}

impl AgentAdapters for WorkflowAgents {
    fn facts(&self, agent: &str) -> Option<AgentFacts> {
        let adapter = self.registry.get(agent)?;
        let facts = adapter.facts();
        Some(AgentFacts {
            display_name: facts.display_name.to_owned(),
            session_type: facts.session_type.to_owned(),
            workflow_agent: workflow_agent_facts(facts),
            supports_readable_directories: facts.has(Feature::SupportsReadableDirectories),
            supports_read_only_launch: facts.has(Feature::SupportsReadOnlyLaunch),
            describes_startup_failure: facts.has(Feature::DescribesStartupFailure),
        })
    }

    fn list<'a>(
        &'a self,
        cli_paths: &'a IndexMap<String, Option<String>>,
    ) -> LocalBoxFuture<'a, Result<Vec<AgentDetectionInfo>>> {
        Box::pin(async move {
            let listed = self.list.list(cli_paths, false).await;
            Ok(listed.map_err(failed)?.to_vec())
        })
    }

    fn mcp_blocked_reason(
        &self,
        agent: &str,
        folder: &str,
        target: Option<&CliTarget>,
    ) -> Option<String> {
        let adapter = self.registry.get(agent)?;
        adapter.kangentic_mcp_blocked_reason(folder, target.map(CliTarget::place))
    }

    fn create_session_id<'a>(
        &'a self,
        agent: &'a str,
        cli_path: &'a str,
        folder: &'a str,
        target: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<FreshAgentSessionId>> {
        Box::pin(async move {
            let created = self
                .adapter(agent)?
                .create_session_id(CreateSessionRequest {
                    cli_path: cli_path.to_owned(),
                    working_directory: folder.to_owned(),
                    place: target.map(|target| target.place().clone()),
                    server: None,
                });
            match created {
                Some(created) => Ok(created.await.map_err(failed)?.into()),
                None => no_agent(),
            }
        })
    }

    fn ensure_trust<'a>(
        &'a self,
        agent: &'a str,
        folder: &'a str,
        target: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let trusting = self
                .adapter(agent)?
                .ensure_trust(folder, target.map(CliTarget::place));
            trusting.await.map_err(failed)
        })
    }

    fn first_prompt_may_be_typed(&self, agent: &str, command: &AgentCommand) -> bool {
        let adapter = self.registry.get(agent);
        adapter.is_some_and(|adapter| adapter.first_prompt_may_be_typed(&whole_options(command)))
    }

    fn build_command(&self, agent: &str, command: &AgentCommand) -> Result<String> {
        let adapter = self.adapter(agent)?;
        adapter
            .build_command(&whole_options(command))
            .map_err(failed)
    }

    fn session_env(
        &self,
        agent: &str,
        command: &AgentCommand,
    ) -> Result<Option<IndexMap<String, Secret>>> {
        let own = self.adapter(agent)?.build_env(&whole_options(command));
        let account = command.account.as_ref().and_then(login_of);
        let whole = self
            .starts
            .accounts
            .session_env(own.map_err(failed)?, account.as_ref());
        Ok(whole.map(secret))
    }

    fn exit_sequence(&self, agent: &str) -> Option<Vec<ExitSequenceStep>> {
        Some(self.registry.get(agent)?.facts().exit_sequence.clone())
    }

    /// No agent looks at the code it ended with.
    fn describe_startup_failure(
        &self,
        agent: &str,
        output: &str,
        _exit_code: i64,
    ) -> Option<String> {
        self.registry.get(agent)?.describe_startup_failure(output)
    }

    fn release_command_hold(&self, agent: &str, folder: &str, session_id: &str) {
        let parser = self.agents.find(agent).map(|agent| agent.parser());
        self.starts
            .holds
            .release(parser.as_deref(), folder, session_id);
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "a limit in milliseconds has far fewer than 53 bits"
    )]
    fn hung_turn(&self, agent: &str) -> Option<HungTurn> {
        let hung = self.registry.get(agent)?.facts().hung_turn.as_ref()?;
        Some(HungTurn {
            quiet_limit_ms: hung.quiet_limit_ms as f64,
            interrupt_keys: hung.interrupt_keys.to_owned(),
        })
    }

    fn locate_history_file<'a>(
        &'a self,
        agent: &'a str,
        history: HistoryOf<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<String>>> {
        Box::pin(async move {
            let locating = self
                .adapter(agent)?
                .locate_session_history_file(conversation(history));
            locating.await.map_err(failed)
        })
    }

    fn newest_subagent_write(&self, agent: &str, history: HistoryOf<'_>) -> Option<f64> {
        let adapter = self.registry.get(agent)?;
        let written = adapter.stat_subagent_transcripts(&conversation(history))?;
        Some(written.max_mtime_ms.get())
    }
}

impl Accounts for WorkflowAgents {
    fn for_spawn<'a>(
        &'a self,
        agent: &'a str,
        account_id: Option<&'a str>,
        resume: Option<AccountResume<'a>>,
    ) -> LocalBoxFuture<'a, Option<AgentLogin>> {
        let resume = resume.map(|resume| ResumedConversation {
            agent_session_id: resume.agent_session_id,
            cwd: resume.cwd,
        });
        let resolving = self
            .starts
            .accounts
            .resolve(agent, account_id, None, resume);
        Box::pin(async move {
            let account = resolving.await?;
            Some(AgentLogin {
                id: account.id,
                agent: account.agent,
                kind: OrUnknown::<AgentAccountKind>::Known(account.kind),
                env: secret(account.env),
            })
        })
    }
}

/// The files of a host that one start brought here.
struct Pulled(Rc<dyn PulledFiles>);

impl HostFileSync for Pulled {
    fn abandon(&self) {
        self.0.abandon();
    }

    fn push<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, Result<()>> {
        Box::pin(async move { self.0.push(session_id).await.map_err(failed) })
    }
}

impl Hosts for WorkflowAgents {
    fn resolve_cli<'a>(
        &'a self,
        project_path: &'a str,
        cwd: &'a str,
        agent: &'a str,
        cli_path_override: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<Option<SpawnCli>>> {
        Box::pin(async move {
            let agent = self.agent(agent)?;
            let finding =
                self.starts
                    .hosts
                    .find_cli(Some(project_path), cwd, &*agent, cli_path_override);
            let found = finding.await.map_err(failed)?;
            Ok(found.map(|cli| SpawnCli {
                cli_path: cli.cli_path,
                cli_target: cli.cli_target,
                remote: cli.remote,
                version: cli.version,
            }))
        })
    }

    fn pull_files<'a>(
        &'a self,
        agent: &'a str,
        folder: &'a str,
        target: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<Option<Box<dyn HostFileSync>>>> {
        Box::pin(async move {
            let agent = self.agent(agent)?;
            let place = target.map(CliTarget::place);
            let pulling = self
                .starts
                .hosts
                .pull_files(agent.remote_files(), folder, place);
            let pulled = pulling.await.map_err(failed)?;
            Ok(pulled.map(|files| Box::new(Pulled(files)) as Box<dyn HostFileSync>))
        })
    }

    fn local_folder(&self, project: &Project, folder: &str) -> String {
        let remote = project.remote.as_ref().and_then(Option::as_ref);
        AgentPaths::for_project(&project.path, remote, self.starts.disk.platform).from_agent(folder)
    }
}

impl LaunchRules for WorkflowAgents {
    fn shim<'a>(
        &'a self,
        agent_path: &'a str,
        shell: &'a str,
        prompt: Option<&'a str>,
    ) -> LocalBoxFuture<'a, ShimLaunch> {
        Box::pin(self.starts.shims.resolve(agent_path, Some(shell), prompt))
    }

    fn rides_command_line(&self, launch: PromptLaunch<'_>) -> bool {
        let Some(agent) = self.agents.find(launch.agent) else {
            return false;
        };
        let start = delivery::PromptLaunch {
            agent_path: launch.agent_path,
            shell: launch.shell,
            launch_strategy: launch.strategy,
            may_be_typed: launch.may_be_typed,
            on_host: launch.is_on_host,
            platform: self.starts.disk.platform,
        };
        let is_slash_command = &*self.starts.is_slash_command;
        prompt_rides_command_line(
            is_slash_command,
            &*agent,
            launch.prompt,
            launch.is_resuming,
            &start,
        )
    }

    fn may_be_typed_instead(&self, prompt: &str, is_resuming: bool, may_be_typed: bool) -> bool {
        prompt_may_be_typed_instead(
            &*self.starts.is_slash_command,
            prompt,
            is_resuming,
            may_be_typed,
        )
    }

    fn is_cut_short(&self, built: BuiltCommand<'_>) -> Result<bool> {
        let parser = self.agent(built.agent)?.parser();
        let env = built.env.map(plain);
        let source = TypedLaunchSource {
            agent: Some(&*parser),
            env: env.as_ref(),
            status_output_path: Some(built.status_output_path),
            events_output_path: Some(built.events_output_path),
        };
        let platform = self.starts.disk.platform;
        let shims = NpmShims::new(&*self.starts.disk.files, platform);
        let unread = source.unread_shim_start(
            built.command,
            built.shell,
            built.is_on_host,
            platform,
            &shims,
        );
        Ok(unread.is_some())
    }
}

impl Spending for WorkflowAgents {
    /// It reports its own failure, so it has none to give back.
    fn capture(&self, session: &Session) -> Result<()> {
        self.metrics
            .capture_workflow_agent_usage(&session.project_id, session);
        Ok(())
    }

    fn index_turns(&self, turns: OffTaskAgentTurns) -> LocalBoxFuture<'static, Result<()>> {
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
            remote_targets: collect_remote_targets(&self.remotes),
        };
        let recording = call(&*self.index, &request, CallTimeout::Interactive);
        Box::pin(async move { recording.await.map(drop).map_err(failed) })
    }
}

/// Why a message did not reach its agent. One that was typed counts as there, confirmed or not.
fn why_missed(outcome: InjectionOutcome, reason: Option<&str>) -> Option<&str> {
    let outcome = match outcome {
        InjectionOutcome::Confirmed | InjectionOutcome::Unconfirmed => return None,
        InjectionOutcome::Failed => "failed",
        InjectionOutcome::Aborted => "aborted",
        InjectionOutcome::Cancelled => "cancelled",
    };
    Some(reason.unwrap_or(outcome))
}

impl Messages for WorkflowAgents {
    fn paste(&self, message: AgentMessage, on_missed: Box<dyn FnOnce(&str)>) {
        self.messages.paste_in_background(BackgroundPaste {
            task_id: message.task_id,
            session_id: message.session_id,
            message: message.message,
            on_outcome: Box::new(move |report| {
                if let Some(why) = why_missed(report.outcome, report.reason.as_deref()) {
                    on_missed(why);
                }
            }),
            accept_held: false,
            into_running_turn: false,
            source: PasteSource::Automation,
            on_entered: None,
        });
    }
}

#[cfg(test)]
pub mod tests {
    use futures_util::FutureExt as _;
    use kangentic_agent_common::agent::cli::cli_target::{CliPlace, SshCliPlace};
    use kangentic_automations::turn_end::turn_app::InjectionVerifiers;
    use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
    use kangentic_ipc_task_lifecycle::worktrees::worktree_setup_error::WorktreeSetupError;
    use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
    use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
    use kangentic_shared_types::PermissionMode;

    use super::*;

    pub fn text(text: &str) -> Option<String> {
        Some(text.to_owned())
    }

    fn place() -> CliPlace {
        CliPlace::Ssh(SshCliPlace {
            host_id: "host".to_owned(),
            home: "/home/dev".to_owned(),
            shell_name: "bash".to_owned(),
            local_home: String::new(),
            roots: Vec::new(),
            linux_cli_path: None,
            files: None,
        })
    }

    pub fn login(kind: OrUnknown<AgentAccountKind>) -> AgentLogin {
        let key = ("KEY".to_owned(), Secret("the key".to_owned()));
        AgentLogin {
            id: "account".to_owned(),
            agent: "agent of the account".to_owned(),
            kind,
            env: IndexMap::from([key]),
        }
    }

    /// What a workflow and a design ask of a command line alike.
    pub fn asked_alike(task_id: &str, mode: PermissionMode) -> adapter::SpawnCommandOptions {
        adapter::SpawnCommandOptions {
            project_root: text("/root"),
            session_id: text("conversation"),
            resume: true,
            status_output_path: text("/status"),
            events_output_path: text("/events"),
            shell: text("bash"),
            mcp_server_enabled: Some(true),
            mcp_server_url: text("http://127.0.0.1/mcp"),
            mcp_server_token: text("the token"),
            browser_automation_enabled: true,
            model: text("model"),
            effort: text("effort"),
            pty_session_id: text("session"),
            cli_target: Some(CliTarget::new(place(), "/usr/bin/cli")),
            account: Some(service::ResolvedAccount {
                id: "account".to_owned(),
                agent: "agent of the account".to_owned(),
                kind: OrUnknown::Known(AgentAccountKind::Folder),
                env: Environment::from([("KEY".to_owned(), "the key".to_owned())]),
            }),
            ..adapter::SpawnCommandOptions::new("cli", task_id, "/work", mode)
        }
    }

    /// Read-only, its folders and its mode keep the agent that plans from changing the project.
    #[test]
    fn the_command_of_a_planning_agent_has_all_that_the_workflow_asked_for() {
        let folder = OrUnknown::Known(AgentAccountKind::Folder);
        let target = CliTarget::new(place(), "/usr/bin/cli");
        let command = AgentCommand {
            agent_path: "cli".to_owned(),
            task_id: "workflow".to_owned(),
            prompt: text("Plan it"),
            cwd: "/work".to_owned(),
            permission_mode: PermissionMode::Plan,
            project_root: "/root".to_owned(),
            session_id: text("conversation"),
            resume: true,
            status_output_path: "/status".to_owned(),
            events_output_path: "/events".to_owned(),
            shell: "bash".to_owned(),
            mcp_server_enabled: true,
            browser_automation_enabled: true,
            mcp_server: McpConnection {
                url: "http://127.0.0.1/mcp".to_owned(),
                token: Secret("the token".to_owned()),
            },
            model: text("model"),
            effort: text("effort"),
            read_only: true,
            readable_directories: vec!["/readable".to_owned()],
            pty_session_id: "session".to_owned(),
            cli_target: Some(target),
            account: Some(login(folder)),
            session_start_context: text("Another account"),
        };
        let expected = adapter::SpawnCommandOptions {
            prompt: text("Plan it"),
            read_only: true,
            readable_directories: vec!["/readable".to_owned()],
            session_start_context: text("Another account"),
            ..asked_alike("workflow", PermissionMode::Plan)
        };
        let options = whole_options(&command);
        assert_eq!(format!("{options:?}"), format!("{expected:?}"));
    }

    /// An agent on a login it was not given would spend on another account.
    #[test]
    fn only_a_login_of_a_known_kind_starts_an_agent() {
        let known = login_of(&login(OrUnknown::Known(AgentAccountKind::KeyFile))).unwrap();
        assert_eq!(known.id, "account");
        assert_eq!(known.agent, "agent of the account");
        assert_eq!(known.kind, AgentAccountKind::KeyFile);
        let key = Environment::from([("KEY".to_owned(), "the key".to_owned())]);
        assert_eq!(known.env, key);
        assert_eq!(secret(key), login(AgentAccountKind::KeyFile.into()).env);
        let newer = OrUnknown::Unknown("of a newer version".to_owned());
        assert!(login_of(&login(newer)).is_none());
    }

    #[test]
    fn a_conversation_is_looked_for_where_its_agent_ran() {
        let place = place();
        let found = conversation(HistoryOf {
            agent_session_id: "conversation",
            cwd: "/work",
            place: Some(&place),
            reported_path: Some("/reported"),
        });
        let expected = adapter::Conversation {
            agent_session_id: "conversation".to_owned(),
            cwd: "/work".to_owned(),
            place: Some(place),
            reported_path: text("/reported"),
        };
        assert_eq!(found, expected);
    }

    /// The card names the step that failed, which it finds only in the app's own error.
    #[test]
    fn a_start_that_failed_names_its_step_and_its_cause() {
        let setup = WorktreeSetupError::new("no space left".into());
        for (error, step, cause) in [
            (
                WorkflowError::App(Box::new(setup)),
                SpawnFailureStep::Worktree,
                "no space left",
            ),
            (
                WorkflowError::App("no such program".into()),
                SpawnFailureStep::Agent,
                "no such program",
            ),
            (
                WorkflowError::Refused("not now".to_owned()),
                SpawnFailureStep::Agent,
                "not now",
            ),
        ] {
            let (found, why) = spawn_failure_of(own_error(&error));
            assert_eq!(found.as_str(), step.as_str());
            assert_eq!(why.to_string(), cause);
        }
    }

    /// A message that was typed is not told as lost, or the workflow would say it again.
    #[test]
    fn only_a_message_that_was_not_typed_was_missed() {
        for (outcome, reason, why) in [
            (InjectionOutcome::Confirmed, Some("late"), None),
            (InjectionOutcome::Unconfirmed, None, None),
            (InjectionOutcome::Failed, None, Some("failed")),
            (InjectionOutcome::Aborted, None, Some("aborted")),
            (InjectionOutcome::Cancelled, None, Some("cancelled")),
            (
                InjectionOutcome::Failed,
                Some("it exited"),
                Some("it exited"),
            ),
        ] {
            assert_eq!(why_missed(outcome, reason), why, "{outcome:?}");
        }
    }

    struct NoVerifiers;

    impl InjectionVerifiers for NoVerifiers {
        fn for_agent(&self, _: &str, _: Option<&str>, _: &str) -> Option<CommandVerifier> {
            None
        }
    }

    /// A workflow that took either for done would wait for an agent that never got it.
    #[test]
    fn no_task_is_moved_or_nudged_before_the_parts_that_do_it_are_made() {
        let after = AfterWorkflows::default();
        let mover = MoverLater(Rc::clone(&after.mover));
        let moving = mover.move_task(TaskMove {
            project_id: "project",
            project_path: None,
            task_id: "task",
            to_swimlane_id: "column",
            origin: WorkflowMoveOrigin::Workflow,
            reason: "its turn",
            from_turn_end_group: false,
            sent_back_in: None,
        });
        let refused = moving.now_or_never().unwrap().unwrap_err();
        assert_eq!(refused.to_string(), NO_SESSION);

        let nudges = NudgesLater {
            moves: Rc::clone(&after.rows),
            verifiers: Rc::new(NoVerifiers),
        };
        let nudge = Nudge {
            project_id: "project",
            task_id: "task",
            session_id: "session",
            message: "Go on",
            agent: None,
            quiet_give_up_ms: 0.0,
        };
        let signal = CancellationToken::new();
        let delivered = nudges.deliver(nudge, &signal).now_or_never().unwrap();
        let failed = UndeliveredNudge::Failed(NO_SESSION.to_owned());
        assert_eq!(delivered, Err(failed));
        assert!(nudges.take_moved_message("task").is_none());
    }
}
