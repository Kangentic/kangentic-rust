//! What starts a task's agent: the engine of each project, the automations of its columns, and the start itself.
//!
//! [`StartSide::new`] always makes the worktrees of tasks. The starts are there only with [`LiveAgents`].

use std::collections::HashMap;
use std::error::Error;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_accounts::service::accounts::{self, AccountsOfApp, SpawnAccounts, StopOnAgent};
use kangentic_agent_bridge::BridgedAgents;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::prompt::agent_reply::{AgentReply, TurnUserMessages};
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::node_path::ProcessDirectory;
use kangentic_agent_core::adapter::Feature;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_agent_launch::launch::{
    ShimLauncher, TurnMessageReading, can_read_turn_user_messages,
};
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_automations::adapters::{RunScriptAdapter, SystemWebhooks, WebhookAdapter};
use kangentic_automations::app::Failure;
use kangentic_automations::stop_script::{
    ProbedTask, ScriptRun, StopScriptHost, StopScriptParts, StopScripts,
};
use kangentic_automations::turn_end::TurnReader;
use kangentic_automations::turn_end::turn_app::{TurnQuery, TurnTranscripts};
use kangentic_automations::{
    AutomationFailureNotices, AutomationRegistry, AutomationRunner, ConditionChecks,
};
use kangentic_browser_sessions::registry::PaneUnregisterReason;
use kangentic_config::config::BoardConfigManager;
use kangentic_database::SystemStamps;
use kangentic_git_core::Git;
use kangentic_git_core::process::spawn_with_abort::{SpawnTarget, SpawnWithAbortOptions};
use kangentic_ipc_handlers::register_all::ipc_context::IpcContext;
use kangentic_ipc_handlers::sessions::reported_starts::ReportedStarts;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::{
    AgentSpawns, AppStarts, AutoSpawns, ProjectEngines, ProjectVerifiers, StartServices,
};
use kangentic_ipc_task_lifecycle::agents::spawn_failure::{self, LaunchReports};
use kangentic_ipc_task_lifecycle::app::{Agents as _, BackgroundStop, BackgroundStopper};
use kangentic_ipc_task_lifecycle::messages::auto_command_outcome::AutoCommandOutcomes;
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::OwedMessages;
use kangentic_ipc_task_lifecycle::tasks::task_windows::SessionBrowsers;
use kangentic_ipc_task_lifecycle::worktrees::task_git::TaskGit;
use kangentic_pty_lifecycle::spawn::agent_start_refused::AgentStartRefusedError;
use kangentic_pty_output::process_tag::reap::TaskProbe;
use kangentic_pty_sessions::manager::{SessionManager, StartError, TaskOfReap};
use kangentic_pty_sessions::reports::launch::{
    LaunchReporter, PreflightError, PreflightFailure, is_expected_before_start,
};
use kangentic_pty_sessions::typing::slash_command::is_slash_command;
use kangentic_retrieval_index::remote_targets::{RemoteTargets, collect_remote_targets};
use kangentic_retrieval_index::shell_pane_service::ShellPaneService;
use kangentic_retrieval_index::worker::calls::{CallError, CallTimeout, RetrievalCalls, call};
use kangentic_retrieval_worker::agents::WorkerAgents;
use kangentic_retrieval_worker::worker::requests::{
    Anchor, ReadFinalReply, ReadTurnUserMessages, TrailFacts,
};
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_transition_engine::transition_engine::ProjectStartHosts;
use serde_json::Value;

use super::agents::AgentSide;
use super::starting::Starting;
use super::turn_ends::RerunsLater;
use crate::browser::browsers::BrowserSide;
use crate::desk::{Desk, DeskError, Result};
use crate::git::{GitSide, NoUsage, Writers};
use crate::outside::LogUntilQuit;
use crate::pty::live::LiveAgents;
use crate::pty::spawn_helper::spawn_helper;
use crate::shared::{OnTheDesk, Shared};
use crate::transition_engine::task_side::task_git;
use kangentic_pty_session_access::typing::{TokenOf, milliseconds};

/// Where a task's agent works, and what starts it there. Made once for the whole app.
pub struct StartSide {
    pub git: TaskGit,
    /// Hears of a start that failed before it had a terminal.
    pub launches: Rc<dyn LaunchReports>,
    /// `None` where no agent starts.
    pub live: Option<LiveStarts>,
}

/// The starts, where agents may start.
#[derive(Clone)]
pub struct LiveStarts {
    pub spawns: AgentSpawns,
    pub autos: AutoSpawns,
    /// Reads what was said in a turn.
    pub reader: Rc<TurnReader>,
    /// Gets what it needs from `turn_ends.rs`.
    pub reruns: RerunsLater,
    /// The Stop script of each project, before what a task left running is ended.
    pub stop_scripts: Rc<StopScripts>,
    /// The plain shells beside the tasks.
    pub shells: ShellPaneService,
}

/// What [`StartSide::new`] is made of.
pub struct StartsFrom<'a> {
    pub context: &'a Rc<IpcContext>,
    pub starting: &'a Starting,
    pub known: &'a AgentSide,
    pub git: &'a GitSide,
    pub browsers: &'a BrowserSide,
    /// The agent that judges the condition of an automation.
    pub writers: &'a Writers,
    /// The search worker, which reads what an agent wrote.
    pub index: Arc<dyn RetrievalCalls>,
    pub live: Option<&'a LiveAgents>,
}

impl StartSide {
    /// Has to come before anything that keeps `shared.agents.starts` or `shared.agents.resumes`, because it puts the
    /// real ones there.
    pub fn new(desk: &Desk, shared: &mut Shared, from: &StartsFrom<'_>) -> Result<Self> {
        let stop_scripts = from
            .live
            .map(|live| stop_scripts(desk, shared, (from.git, from.browsers.of_tasks()), live));
        if let Some(scripts) = &stop_scripts {
            shared.agents.stop_scripts = Rc::new(Rc::clone(scripts));
        }
        let launches: Rc<dyn LaunchReports> = match from.live {
            Some(live) => Rc::new(Reported {
                launches: Rc::clone(&live.side.launches),
                starts: desk.message_reports.starts.clone(),
            }),
            None => Rc::new(BeforeAgents::new(
                Arc::new(LogUntilQuit(Arc::clone(&desk.quitting))),
                desk.message_reports.starts.clone(),
            )),
        };
        let git = task_git(desk, shared, from.git, &launches);
        let live = match from.live.zip(stop_scripts) {
            Some((live, scripts)) => Some(live_starts(
                desk,
                shared,
                from,
                live,
                (&git, scripts),
                &launches,
            )?),
            None => None,
        };
        if let Some(live) = &live {
            shared.agents.starts = Rc::new(live.autos.clone());
            shared.agents.resumes = Rc::new(live.spawns.engines.clone());
            shared.agents.reruns = Rc::new(live.reruns.clone());
        }
        Ok(Self {
            git,
            launches,
            live,
        })
    }

    /// The starts for a part that also works without them.
    pub fn spawns(&self) -> Option<AgentSpawns> {
        self.live.as_ref().map(|live| live.spawns.clone())
    }
}

fn live_starts(
    desk: &Desk,
    shared: &Shared,
    from: &StartsFrom<'_>,
    live: &LiveAgents,
    (git, stop_scripts): (&TaskGit, Rc<StopScripts>),
    launches: &Rc<dyn LaunchReports>,
) -> Result<LiveStarts> {
    let agents = &shared.agents;
    let window = Rc::new(shared.window.clone());
    let plain_git = from.git.worktrees.git().clone();
    let apps = AppStarts {
        host: Rc::clone(&live.prompts),
        worker: Arc::clone(&from.index),
        git: plain_git.clone(),
        notices: Rc::clone(&git.notices),
        recaps: Rc::clone(&shared.messaging.recaps),
        typed: Rc::clone(&live.typing.typed),
    };
    let platform = Platform::current();
    let starts = StartServices {
        timers: Rc::clone(&desk.timers),
        agents: Rc::clone(&agents.agents),
        sessions: live.sessions.clone(),
        accounts: Rc::new(spawn_accounts(&live.agents, &agents.accounts)),
        hosts: Rc::new(ProjectStartHosts {
            resolver: desk.hosts.get().map(|hosting| hosting.launches.clone()),
            hosts: desk.hosts.project_hosts(),
            files: desk.hosts.files().clone(),
            disk: Arc::new(SystemFiles),
            cli_targets: Arc::clone(&from.known.targets),
        }),
        apps: Rc::new(apps),
        holds: Rc::clone(&live.side.holds),
        is_slash_command: Rc::new(is_slash_command),
        shims: Arc::new(ShimLauncher::new(
            Arc::clone(&from.starting.off_main),
            Arc::new(SystemFiles),
            live.side.hook_node.read_environment(),
            platform,
        )),
        cli_targets: Arc::clone(&from.known.targets),
        disk: SessionDisk {
            files: Arc::new(SystemFiles),
            platform,
        },
        app_folder: Rc::new(ProcessDirectory),
    };
    let registry = AutomationRegistry::with_all(
        RunScriptAdapter {
            find_helper: Rc::new(spawn_helper),
            off_main: Arc::clone(&from.starting.off_main),
            platform,
            timers: Rc::clone(&desk.timers),
            background: Rc::new(OnTheDesk),
        },
        WebhookAdapter {
            webhooks: Rc::new(
                SystemWebhooks::new()
                    .map_err(std::io::Error::other)
                    .map_err(DeskError::from)?,
            ),
        },
    );
    let engines = ProjectEngines {
        repos: shared.repos(),
        settings: Rc::new(shared.settings.clone()),
        board: Rc::new(shared.settings.clone()),
        tools: from.context.clone(),
        starts,
        runner: AutomationRunner {
            registry: Rc::new(registry),
            databases: Rc::new(shared.projects.clone()),
            timers: Rc::clone(&desk.timers),
            stamps: Rc::new(SystemStamps),
            sent_runs: Rc::clone(&shared.sent_runs),
            paste_errors: Rc::clone(&agents.paste_errors),
            reports: shared.reports.clone(),
        },
        checks: ConditionChecks::new(Rc::clone(&from.writers.agent) as _),
    };
    let reader = TurnReader::new(
        Rc::new(shared.projects.clone()),
        Rc::new(SystemStamps),
        Rc::new(WorkerTranscripts {
            calls: Arc::clone(&from.index),
            registry: Arc::clone(&from.known.registry),
            agents: WorkerAgents {
                registry: Arc::clone(&from.known.registry),
                places: from.known.targets.clone(),
            },
        }),
        Rc::clone(&live.typing.typed),
        Rc::clone(&desk.timers),
    );
    let spawns = AgentSpawns {
        engines,
        verifiers: ProjectVerifiers {
            repos: shared.repos(),
            agents: Rc::clone(&agents.agents),
            timers: Rc::clone(&desk.timers),
        },
        variables: Rc::clone(&agents.variables),
        profiles: Rc::clone(&git.profiles),
        workflows: Rc::new(shared.workflows.clone()),
        sessions: Rc::clone(&agents.typing),
        held: Rc::clone(&shared.messaging.held),
        typing: Rc::clone(&shared.messaging.messages),
        messages: Rc::clone(&agents.background_messages),
        owed: OwedMessages {
            repos: shared.repos(),
            sessions: Rc::clone(&agents.sessions),
            outcomes: AutoCommandOutcomes {
                repos: shared.repos(),
                window: window.clone(),
                reports: shared.reports.clone(),
            },
            sent_runs: Rc::clone(&shared.sent_runs),
            messages: Rc::clone(&agents.background_messages),
        },
        passes: Rc::clone(&shared.messaging.passes),
        recaps: Rc::clone(&shared.messaging.recaps),
        replies: Rc::new(Rc::clone(&reader)),
        commits: Rc::new(plain_git),
        notices: Rc::new(shared.notices.clone()),
        failures: Rc::new(AutomationFailureNotices::new(Rc::clone(&desk.timers))),
        failure_window: window,
        blocked: Rc::clone(&git.notices),
        launches: Rc::clone(launches),
        usage: Arc::new(NoUsage),
        progress: Rc::clone(&git.progress),
        background: Rc::new(OnTheDesk),
        reports: shared.reports.clone(),
    };
    let autos = AutoSpawns {
        spawns: spawns.clone(),
        git: git.clone(),
        locks: Rc::new(shared.locks.clone()),
        resumes: Rc::new(shared.resumes.clone()),
    };
    Ok(LiveStarts {
        spawns,
        autos,
        reader,
        reruns: RerunsLater::default(),
        stop_scripts,
        shells: live.shells.clone(),
    })
}

fn stop_scripts(
    desk: &Desk,
    shared: &Shared,
    (git, browsers): (&GitSide, SessionBrowsers),
    live: &LiveAgents,
) -> Rc<StopScripts> {
    StopScripts::new(StopScriptParts {
        host: Rc::new(ScriptsInBox {
            git: git.worktrees.git().clone(),
            boards: shared.settings.board_files.clone(),
            manager: Rc::clone(&live.side.manager),
            browsers,
        }),
        state: Rc::new(shared.running.clone()),
        databases: Rc::new(shared.projects.clone()),
        settings: Rc::new(shared.settings.clone()),
        projects: Rc::new(shared.projects.clone()),
        window: Rc::new(shared.window.clone()),
        held: Rc::clone(&shared.messaging.held),
        timers: Rc::clone(&desk.timers),
        background: Rc::new(OnTheDesk),
    })
}

/// What a Stop script asks of the app. Its programs run in the test container, and a preview refuses them.
struct ScriptsInBox {
    git: Git,
    boards: BoardConfigManager,
    manager: Rc<SessionManager>,
    browsers: SessionBrowsers,
}

impl StopScriptHost for ScriptsInBox {
    fn stop_script(&self, project_path: &str) -> Option<String> {
        self.boards.stop_script_for_path(Path::new(project_path))
    }

    fn run_script(
        &self,
        run: ScriptRun,
    ) -> LocalBoxFuture<'static, std::result::Result<(), Failure>> {
        let git = self.git.clone();
        Box::pin(async move {
            let stop = TokenOf::from(&run.signal);
            let target = SpawnTarget {
                command: &run.command,
                args: None,
                cwd: &run.folder,
                label: run.label,
                signal_kill_asserts_timeout: false,
            };
            let options = SpawnWithAbortOptions {
                signal: Some(stop.token.clone()),
                env: Some(run.env),
                ..SpawnWithAbortOptions::within(milliseconds(run.timeout_ms))
            };
            git.spawn_with_abort(target, options).await?;
            Ok(())
        })
    }

    fn folder_exists(&self, folder: &str) -> LocalBoxFuture<'static, bool> {
        let folder = folder.to_owned();
        Box::pin(async move { tokio::fs::metadata(folder).await.is_ok() })
    }

    fn probe(
        &self,
        project_path: &str,
        tasks: Vec<ProbedTask>,
        connections: bool,
    ) -> LocalBoxFuture<'static, std::result::Result<Option<Vec<TaskProbe>>, Failure>> {
        let tasks = tasks.into_iter().map(|task| TaskOfReap {
            id: task.id,
            worktree_path: task.worktree_path,
        });
        let probing =
            self.manager
                .probe_task_processes(Some(project_path), tasks.collect(), connections);
        Box::pin(async move { Ok(probing.await) })
    }

    fn close_offscreen_pages(&self, task_id: &str) -> usize {
        let reason = PaneUnregisterReason::LaneDestroyed;
        self.browsers.lanes.destroy_for_owner(task_id, reason)
            + self.browsers.design.close(task_id, reason)
    }
}

fn spawn_accounts(agents: &BridgedAgents, service: &AccountsOfApp) -> SpawnAccounts {
    let stoppers = agents.names().into_iter().filter_map(|name| {
        let stopper = agents.get(&name)?.background_stopper()?;
        Some((name, stopper))
    });
    SpawnAccounts {
        service: Arc::clone(service),
        stop: stop_on_agent(stoppers.collect()),
    }
}

/// An agent that has no stopper has no session in the background either.
fn stop_on_agent(stoppers: HashMap<String, BackgroundStopper>) -> Arc<StopOnAgent> {
    Arc::new(move |asked: accounts::BackgroundStop| {
        let Some(stopper) = stoppers.get(&asked.agent) else {
            return Box::pin(async { Ok(false) });
        };
        stopper(BackgroundStop {
            agent_session_id: asked.agent_session_id,
            cli_path: asked.cli_path,
            env: asked.env,
        })
    })
}

/// Why the session manager refused a start, if it did. An error that the engine passed on has lost its kind.
fn refusal_in(error: &(dyn Error + 'static)) -> Option<AgentStartRefusedError> {
    std::iter::successors(Some(error), |error: &&'_ (dyn Error + 'static)| {
        (*error).source()
    })
    .find_map(|error| error.downcast_ref::<StartError>()?.refusal().cloned())
}

/// `agent-launch-report.ts`, for the starts that end before the session manager is asked.
struct Reported {
    launches: Rc<LaunchReporter>,
    starts: ReportedStarts,
}

impl LaunchReports for Reported {
    fn preflight(&self, failure: spawn_failure::PreflightFailure<'_>) {
        self.launches.report_preflight_failure(PreflightFailure {
            cause: failure.cause,
            error: Some(PreflightError {
                refusal: refusal_in(failure.error),
                ..self.starts.report(failure.error).into()
            }),
            agent: failure.agent,
            agent_cli_version: None,
            start_path: failure.start_path,
            is_already_counted: failure.already_counted,
        });
    }
}

/// The same where no agent starts. A task's folder can still fail to be made there.
struct BeforeAgents {
    reporter: ChokepointReporter,
    starts: ReportedStarts,
}

impl BeforeAgents {
    fn new(reports: Arc<dyn ErrorReports>, starts: ReportedStarts) -> Self {
        let reporter = ChokepointReporter::new("agent_launch", reports);
        Self {
            reporter: reporter.only(|error| !is_expected_before_start(error)),
            starts,
        }
    }
}

impl LaunchReports for BeforeAgents {
    fn preflight(&self, failure: spawn_failure::PreflightFailure<'_>) {
        tracing::error!("[launch] {}: {}", failure.cause, failure.error);
        let tags = [("stage", "preflight"), ("cause", failure.cause)];
        let details = ChokepointDetails {
            tags: tags
                .map(|(name, word)| (name.to_owned(), word.to_owned()))
                .into(),
            // The words of `LaunchReporter`, so that both are one kind of failure.
            fingerprint: Some(
                ["agent-launch", "preflight", failure.cause]
                    .map(str::to_owned)
                    .into(),
            ),
            ..ChokepointDetails::default()
        };
        let error = self.starts.report(failure.error);
        self.reporter.report(&error, details);
    }
}

/// `retrievalClient`, for the two questions about a turn.
struct WorkerTranscripts {
    calls: Arc<dyn RetrievalCalls>,
    registry: Arc<AgentRegistry>,
    agents: WorkerAgents,
}

type Read<T> = LocalBoxFuture<'static, std::result::Result<Option<T>, CallError>>;

fn asked(query: TurnQuery) -> (TrailFacts, Option<Anchor>) {
    let since = query.since.map(|anchor: TranscriptAnchor| Anchor {
        agent_session_id: anchor.agent_session_id,
        byte_offset: anchor.byte_offset,
        opens_conversation: anchor.opens_conversation,
    });
    let facts = TrailFacts {
        session_type: query.session_type,
        agent_session_id: query.agent_session_id,
        cwd: query.cwd,
        cli_target: query.cli_target,
        transcript_path: query.transcript_path,
    };
    (facts, since)
}

fn within(timeout_ms: f64) -> CallTimeout {
    CallTimeout::After(milliseconds(timeout_ms))
}

/// The worker is of this program, so an answer always has its shape. One without it counts as none.
fn read<T: serde::de::DeserializeOwned>(answer: Value) -> Option<T> {
    serde_json::from_value(answer).unwrap_or_default()
}

impl WorkerTranscripts {
    fn remote_targets(&self) -> RemoteTargets {
        collect_remote_targets(&self.agents)
    }
}

impl TurnTranscripts for WorkerTranscripts {
    fn final_reply(&self, query: TurnQuery, timeout_ms: f64) -> Read<AgentReply> {
        let (facts, since) = asked(query);
        let request = ReadFinalReply {
            facts,
            since,
            remote_targets: self.remote_targets(),
        };
        let answer = call(&*self.calls, &request, within(timeout_ms));
        answer.map(|answer| answer.map(read)).boxed_local()
    }

    fn user_messages(&self, query: TurnQuery, timeout_ms: f64) -> Read<TurnUserMessages> {
        let (facts, since) = asked(query);
        let request = ReadTurnUserMessages {
            facts,
            since,
            remote_targets: self.remote_targets(),
        };
        let answer = call(&*self.calls, &request, within(timeout_ms));
        answer.map(|answer| answer.map(read)).boxed_local()
    }

    fn reports_user_messages(&self, session_type: &str) -> Option<bool> {
        let adapter = self.registry.get_by_session_type(session_type)?;
        Some(can_read_turn_user_messages(TurnMessageReading {
            parses_transcript_window: adapter.has(Feature::ParsesTranscriptWindow),
            // Every agent has it.
            locates_session_history_file: true,
            reads_queued_user_messages: adapter.has(Feature::ReadsQueuedUserMessages),
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::Mutex;

    use kangentic_agent_common::shared::child_env::Environment;
    use kangentic_analytics::analytics::caught::Caught;
    use kangentic_analytics::analytics::handled_report::ReportDetails;
    use kangentic_git_core::worktree::worktree_errors::{ScriptEnd, WorktreeSetupScriptError};
    use kangentic_git_worktrees::WorktreeError;
    use kangentic_shared_types::LaunchStartPath;

    use super::*;

    /// Keeps the source, the stage and the cause of each report.
    #[derive(Default)]
    struct Kept(Mutex<Vec<String>>);

    impl ErrorReports for Kept {
        fn report_handled_error(&self, _error: &Caught, details: ReportDetails) -> bool {
            let words = ["source", "stage", "cause"].map(|name| details.tags[name].as_str());
            self.0.lock().unwrap().push(words.join(" "));
            true
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    #[tokio::test]
    async fn a_background_session_is_ended_by_its_own_agent_and_by_no_other() {
        let stopper: BackgroundStopper = Arc::new(|stop: BackgroundStop| {
            let is_ours = (&*stop.agent_session_id, &*stop.cli_path) == ("s-1", "/bin/one");
            Box::pin(async move { Ok(is_ours && stop.env.is_some()) })
        });
        let stop = stop_on_agent(HashMap::from([("one".to_owned(), stopper)]));
        for (agent, is_ended) in [("one", true), ("other", false)] {
            let asked = accounts::BackgroundStop {
                agent: agent.to_owned(),
                agent_session_id: "s-1".to_owned(),
                cli_path: "/bin/one".to_owned(),
                env: Some(Environment::default()),
            };
            assert_eq!(stop(asked).await.unwrap(), is_ended, "{agent}");
        }
    }

    #[test]
    fn a_start_that_fails_where_no_agent_runs_is_reported_once_and_a_script_that_said_no_is_not() {
        let kept = Arc::new(Kept::default());
        let launches = BeforeAgents::new(kept.clone(), ReportedStarts::default());
        let fails = |error: &(dyn Error + 'static)| {
            launches.preflight(spawn_failure::PreflightFailure {
                cause: "worktree",
                error,
                agent: None,
                start_path: LaunchStartPath::Board,
                already_counted: false,
            });
        };
        let said_no = ScriptEnd {
            exit_code: Some(3),
            ..ScriptEnd::default()
        };
        let refused = WorktreeSetupScriptError::new("no", said_no, None);
        fails(&WorktreeError::from(Box::new(refused)));
        assert!(kept.0.lock().unwrap().is_empty());
        fails(&io::Error::from(io::ErrorKind::PermissionDenied));
        fails(&io::Error::from(io::ErrorKind::PermissionDenied));
        assert_eq!(*kept.0.lock().unwrap(), ["agent_launch preflight worktree"]);
    }
}
