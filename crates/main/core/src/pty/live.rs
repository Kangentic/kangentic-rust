//! The sessions that run, for the whole core: only where `may_start.rs` lets agents start.
//!
//! [`LiveAgents::parts`] changes the parts that see the list of sessions all at once. With one of them left behind, a
//! delete would take a worktree away under the agent that works in it.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_bridge::BridgedAgents;
use kangentic_agent_core::adapter::{AgentAdapter, Feature};
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_automations::turn_end::AgentMessages;
use kangentic_boards_gitlab::GitLabAccounts;
use kangentic_config::config::{DiscoveredContextWindow, RuntimeSettings};
use kangentic_i18n::language;
use kangentic_ipc_handlers::browser::captures::Captures;
use kangentic_ipc_handlers::sessions::session_metrics::{TranscriptAgents, TranscriptReads};
use kangentic_ipc_handlers::sessions::sessions_in_app::AppSessionManager;
use kangentic_ipc_session_handlers::app_thread::app_thread;
use kangentic_ipc_session_handlers::sessions::in_app::AppTerminals;
use kangentic_ipc_task_handlers::sessions::own_call_turn_wait::OwnCalls;
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::{
    BackgroundMessages, MessagesInBackground,
};
use kangentic_pr::registry::PullRequestRegistry;
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_retrieval_index::shell_pane_service::ShellPaneService;
use kangentic_run_guard::RunGuard;
use kangentic_shared_types::Number;

use super::handover::Earlier;
use super::session_side::{SessionOutside, SessionSide};
use super::shells::shell_panes;
use crate::agent::agent_parts::AgentParts;
use crate::agent::agents::AgentSide;
use crate::agent::may_start::MayStart;
use crate::agent::prompt_host::PromptHost;
use crate::agent::starting::Starting;
use crate::agent::tools::ServerLater;
use crate::desk::{Desk, Result};
use crate::git::GitSide;
use crate::log::Records;
use crate::projects::NothingRuns;
use crate::shared::{AppProjects, AppSettings};
use kangentic_pty_session_access::sessions::{LiveSessions, SessionsAfar, stop_by_identity};
use kangentic_pty_session_access::typing::{
    Later, LiveKeys, LivePasteErrors, LiveTyping, TypingParts,
};

/// See the module.
pub struct LiveAgents {
    pub side: SessionSide,
    pub typing: TypingParts,
    pub agents: BridgedAgents,
    pub sessions: Rc<LiveSessions>,
    /// The sessions as the crates of the messages ask for them.
    pub app: Rc<AppSessionManager>,
    pub afar: SessionsAfar,
    /// The plain shells beside the tasks.
    pub shells: ShellPaneService,
    pub prompts: Rc<PromptHost>,
    registry: Arc<AgentRegistry>,
    /// Made with Git, which some of this is made before.
    pull_requests: Later<Arc<PullRequestRegistry>>,
    gitlab: Later<GitLabAccounts>,
    /// The server that the agents ask.
    pub tools: ServerLater,
}

impl LiveAgents {
    /// Has to be called on the desk's thread, inside its `LocalSet`.
    pub fn new(
        may_start: MayStart,
        (guard, server, records): (&RunGuard, ServerLater, &Records),
        earlier: Option<Earlier>,
        desk: &Desk,
        starting: &Starting,
        known: &AgentSide,
    ) -> Result<Self> {
        let pull_requests = Later::default();
        let tools = server.clone();
        let side = SessionSide::new(
            may_start,
            SessionOutside {
                home: starting.agents.home.clone(),
                guard: guard.clone(),
                server,
                link: desk.runtime.clone(),
                main: desk.main.clone(),
                off_main: Arc::clone(&starting.off_main),
                pull_requests: Rc::clone(&pull_requests),
                config_dir: desk.databases.paths().config_dir().to_owned(),
                host_files: desk.hosts.files().clone(),
                quitting: Arc::clone(&desk.quitting),
                crashes: Arc::clone(&desk.crashes),
                relays: known.relays.clone(),
                traces: desk.developer.traces(),
                debug_snapshots: records.debug_snapshots(),
            },
            earlier,
        )?;
        let projects = AppProjects::new(desk);
        let own_calls = OwnCalls::default();
        let typing = TypingParts::new(
            LiveTyping {
                manager: Rc::clone(&side.manager),
                keys: Rc::clone(&side.keys),
                main: side.main.clone(),
                own_calls: own_calls.clone(),
                stays_cheap: may_start.has_real_agents(),
            },
            Rc::new(projects.clone()),
            Arc::clone(&side.reporter),
        );
        let agents = BridgedAgents::new(&known.registry, |name| known.adapters.runtime_of(name));
        let terminals = AppTerminals(Rc::clone(&side.manager));
        let sessions = LiveSessions {
            terminals: terminals.clone(),
            agents: agents.clone(),
            keys: Rc::clone(&side.keys),
            own_calls,
        };
        let app = AppSessionManager {
            terminals,
            agent: agents.as_session_agent(),
            scheduler: Rc::clone(&typing.scheduler),
            locale: Rc::new(language),
        };
        let (afar, jobs) = app_thread::<SessionManager>();
        tokio::task::spawn_local(jobs.serve(&side.manager));
        let afar = SessionsAfar(afar);
        let shells = shell_panes(
            &afar,
            &known.homes,
            &projects,
            &desk.hosts,
            desk.runtime.clone(),
        );
        let gitlab = Later::default();
        let prompts = PromptHost {
            projects,
            settings: AppSettings::new(desk),
            workflows: desk.workflows.clone(),
            gitlab: Rc::clone(&gitlab),
            hosts: desk.hosts.clone(),
        };
        Ok(Self {
            side,
            typing,
            agents,
            sessions: Rc::new(sessions),
            app: Rc::new(app),
            afar,
            shells,
            prompts: Rc::new(prompts),
            registry: Arc::clone(&known.registry),
            pull_requests,
            gitlab,
            tools,
        })
    }

    /// Gives what waited for Git its part.
    pub fn git_is_made(&self, git: &GitSide) {
        // Each is set once, because the core has one of these.
        let _ = self.pull_requests.set(Arc::clone(&git.pull_requests));
        let _ = self.gitlab.set(git.clients.gitlab.clone());
        // From here on what holds a worktree is ended only while its number still names the process that was seen.
        let stop = stop_by_identity(
            self.afar.0.clone(),
            SessionManager::stop_process_by_creation_time,
        );
        git.reaper.set_identity_tree_stop(Some(stop));
    }

    /// `none` answers what is not connected here.
    pub fn parts(&self, none: AgentParts, desk: &Desk) -> AgentParts {
        let afar = Arc::new(self.afar.clone());
        AgentParts {
            sessions: self.app.clone(),
            restarted: self.app.clone(),
            metered: self.app.clone(),
            of_panes: self.app.clone(),
            of_projects: Rc::new(self.sessions.terminals.clone()),
            of_workflows: self.sessions.clone(),
            of_tasks: self.side.manager.clone(),
            of_moves: Rc::new(self.sessions.terminals.clone()),
            tool_slots: self.sessions.clone(),
            slots: self.sessions.clone(),
            efforts: self.app.clone(),
            stopped: self.sessions.clone(),
            own_calls: self.sessions.own_calls.clone(),
            runtime: Rc::new(RunningSettings {
                sessions: Rc::clone(&self.side.manager),
                app: NothingRuns::new(desk),
            }),
            cleanup: self.sessions.clone(),
            of_git_actions: afar.clone(),
            of_links: afar.clone(),
            indexed: afar.clone(),
            monitored: afar,
            leftovers: self.sessions.clone(),
            typing: self.typing.sessions.clone(),
            waits: self.typing.sessions.clone(),
            turns: self.typing.sessions.clone(),
            keys: Rc::new(LiveKeys {
                scheduler: Rc::clone(&self.typing.scheduler),
            }),
            paste: self.typing.paste_for_all(),
            paste_errors: Rc::new(LivePasteErrors),
            captures: Rc::new(Captures::new(desk.hosts.git())),
            typed: self.typing.scheduler.clone(),
            keystrokes: self.typing.scheduler.clone(),
            agents: Rc::new(self.agents.clone()),
            transcripts: Rc::new(Transcripts(Arc::clone(&self.registry))),
            variables: self.prompts.clone(),
            live_usage: self.side.manager.clone(),
            ..none
        }
    }

    /// It types with the app's messages, which are made from the parts above.
    pub fn background_messages(&self, messages: &Rc<AgentMessages>) -> Rc<dyn BackgroundMessages> {
        Rc::new(MessagesInBackground {
            scheduler: self.typing.scheduler.clone(),
            messages: Rc::clone(messages),
        })
    }
}

/// What a change of the settings tells the sessions, and what it tells the app without them.
struct RunningSettings {
    sessions: Rc<SessionManager>,
    app: NothingRuns,
}

impl RuntimeSettings for RunningSettings {
    fn set_max_concurrent(&self, limit: Option<Number>) {
        self.sessions.set_max_concurrent(limit.map(Number::get));
    }

    fn set_shell(&self, shell: Option<&str>) {
        self.sessions.set_shell(shell.map(str::to_owned));
    }

    fn set_idle_timeout(&self, minutes: Number) {
        self.sessions.set_idle_timeout(minutes.get());
    }

    fn hydrate_discovered_context_windows(&self, windows: Vec<DiscoveredContextWindow>) {
        let windows = windows
            .iter()
            .map(|window| (window.model_id.as_str(), window.context_window_size));
        self.sessions.hydrate_discovered_context_windows(windows);
    }

    fn apply_stay_awake(&self, on: bool) {
        self.app.apply_stay_awake(on);
    }

    fn apply_auto_update(&self, on: bool) {
        self.app.apply_auto_update(on);
    }

    fn notify_devtools_refresh(&self) {
        self.app.notify_devtools_refresh();
    }
}

/// What the search worker can read of each agent. It has the adapters of its own.
struct Transcripts(Arc<AgentRegistry>);

fn reads(adapter: &dyn AgentAdapter) -> TranscriptReads {
    TranscriptReads {
        agent: adapter.name().to_owned(),
        session_type: adapter.facts().session_type.to_owned(),
        usage: adapter.has(Feature::TranscriptUsage),
        tool_counts: adapter.has(Feature::TranscriptToolCounts),
        tool_result_tokens: adapter.has(Feature::TranscriptToolResultTokens),
        scopes_by_time: adapter.has(Feature::ScopesTranscriptReadsByTime),
    }
}

impl TranscriptAgents for Transcripts {
    fn by_name(&self, name: &str) -> Option<TranscriptReads> {
        self.0.get(name).map(|adapter| reads(&**adapter))
    }

    fn by_session_type(&self, session_type: &str) -> Option<TranscriptReads> {
        let adapter = self.0.get_by_session_type(session_type)?;
        Some(reads(&**adapter))
    }
}
