//! One session's row.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_activity_tracking::local_time::parse_date;
use kangentic_agent_launch::hooks::HookNodeState;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_pty_host::processes::agent_presence::AgentProcessPresence;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::pty_handle::{PtyDisposable, PtyHandle};
use kangentic_pty_lifecycle::session_row::{
    AdapterAttachment, Grid, NewSession, NewSessionState, SessionRow,
};
use kangentic_pty_lifecycle::spawn::typed_launch::TypedLaunchRoute;
use kangentic_shared_domain::sessions::{self, SessionOwner};
use kangentic_shared_types::{
    AgentAccountKind, ExitSequenceStep, LaunchStartPath, Number, OpeningPromptDelivery, OrUnknown,
    PermissionMode, ProgramStatusFacts, RendererChoiceSource, ResumeEvidenceSummary, Secret,
    Session, SessionIdCreationOutcome, SessionStatus, ShellPaneOwner, SpawnFolderTrust,
    SpawnHookTrust, SpawnPluginMajor, StartBlockedReason, StoredCliTarget, SuspendedBy,
};

use crate::agent::SessionAgent;
use crate::reports::launch::OutputUnreadable;
use crate::reports::network::NetworkState;
use crate::reports::output_class::LaunchOutputClass;
use crate::turns::Answer;
use crate::words::words;

words! {
    /// `LauncherPresence`: whether the script that a long command was put in is on the disk.
    #[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "snake_case"))]
    pub enum LauncherPresence {
        Present = "present",
        Missing = "missing",
        /// The command was typed as it is.
        None = "none",
    }
}

words! {
    /// What first showed that an agent runs.
    #[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "snake_case"))]
    pub enum AgentRanBy {
        AltScreen = "alt_screen",
        Hook = "hook",
        SyntheticEvent = "synthetic_event",
        SessionId = "session_id",
    }
}

/// What the main process knows of one session. What never changes after the start is a plain field.
#[cfg_attr(test, derive(serde::Deserialize))]
#[cfg_attr(
    test,
    serde(rename_all = "camelCase", default = "ManagedSession::placeholder")
)]
pub struct ManagedSession {
    pub id: String,
    pub task_id: String,
    pub project_id: String,
    pub shell: String,
    /// Where the terminal started.
    pub cwd: String,
    /// The folder the agent's command was built for. It is not `cwd` when the start fell back to the home
    /// folder. What the adapter wrote for the session is here.
    pub command_cwd: String,
    pub started_at: String,
    pub resuming: bool,
    pub transient: bool,
    pub workflow_id: Option<String>,
    pub shell_for: Option<ShellPaneOwner>,
    pub design_agent_for: Option<String>,
    pub command_terminal_slot: Option<String>,
    /// `None` when the start did not say, `Some(None)` for the task's main session.
    #[cfg_attr(test, serde(deserialize_with = "crate::testing::present"))]
    pub isolated_swimlane_id: Option<Option<String>>,
    /// What to type to ask the agent to exit.
    pub exit_sequence: Vec<ExitSequenceStep>,
    pub permission_mode: Option<OrUnknown<PermissionMode>>,
    #[cfg_attr(test, serde(skip))]
    pub agent_parser: Option<Rc<dyn AgentParser>>,
    /// The same agent, with what the session manager asks of it.
    #[cfg_attr(
        test,
        serde(
            rename = "agentParser",
            deserialize_with = "crate::testing::agent::recorded"
        )
    )]
    pub agent: Option<Rc<dyn SessionAgent>>,

    pub console_close_is_graceful: bool,
    pub idle_pause_loses_conversation: bool,
    pub host_id: Option<String>,
    pub reports_background_commands: bool,
    pub reports_agent_start: bool,
    pub hooks_run_node: bool,
    pub hook_trust: Option<SpawnHookTrust>,
    pub folder_trust: Option<SpawnFolderTrust>,
    pub plugin_major: Option<SpawnPluginMajor>,
    /// Where the launch's renderer was chosen. `None` when nobody said.
    pub renderer_from: Option<RendererChoiceSource>,
    #[cfg_attr(test, serde(deserialize_with = "crate::testing::agent::recorded_node"))]
    pub node_on_path_at_spawn: Option<HookNodeState>,
    pub agent_name: Option<String>,
    /// The account whose home the agent runs in, which a later sign-in does not change.
    pub home_account_id: Option<String>,
    pub account_kind: Option<OrUnknown<AgentAccountKind>>,
    pub cli_target: Option<StoredCliTarget>,
    pub typed_line_bytes: Option<usize>,
    /// Holds the task's prompt, so no report sends it.
    pub typed_line: Option<String>,
    /// The line of every start, a launcher's and an SSH host's too. It is only compared with what the terminal
    /// echoes, and no report sends it either.
    pub typed_line_echo: Option<String>,
    pub launcher_used: bool,
    #[cfg_attr(
        test,
        serde(deserialize_with = "crate::testing::agent::recorded_route")
    )]
    pub typed_route: Option<TypedLaunchRoute>,
    pub launcher_path: Option<String>,
    pub start_path: Option<LaunchStartPath>,
    pub opening_prompt: Option<OpeningPromptDelivery>,
    pub session_id_creation: Option<SessionIdCreationOutcome>,
    pub minted_agent_session_id: bool,
    pub agent_cli_version: Option<String>,
    pub agent_cli_path: Option<String>,
    pub adapter_env: Option<IndexMap<String, Secret>>,
    pub events_output_path: Option<String>,
    pub resume_evidence: Option<ResumeEvidenceSummary>,

    #[cfg_attr(test, serde(skip))]
    pub pty: RefCell<Option<Rc<dyn PtyHandle>>>,
    #[cfg_attr(test, serde(skip))]
    pub pty_disposables: RefCell<Vec<PtyDisposable>>,
    #[cfg_attr(test, serde(skip))]
    pub adapter_attachment: RefCell<Option<AdapterAttachment>>,
    pub status: Cell<SessionStatus>,
    pub exit_code: Cell<Option<i64>>,
    /// What to report in place of the exit code the system gives.
    pub override_exit_code: Cell<Option<i64>>,
    pub exited_at: Cell<Option<f64>>,
    /// A kill is under way, so the exit is no crash.
    pub intentional_exit: Cell<bool>,
    pub remove_from_host_at_exit: Cell<bool>,
    pub start_blocked_reason: Cell<Option<StartBlockedReason>>,
    pub suspended_by: Cell<Option<SuspendedBy>>,
    pub command_terminal_branch: RefCell<Option<String>>,
    pub command_terminal_label: RefCell<Option<String>>,
    pub command_terminal_named_by_user: Cell<Option<bool>>,
    /// This terminal ends to start again in its slot.
    pub command_terminal_respawn: Cell<bool>,
    /// Somebody typed into the session, or something was pasted into it, by the app too.
    pub has_user_input: Cell<bool>,
    pub start_stalled: Cell<bool>,
    /// Two minutes have passed, and the shell may still run the typed line.
    pub start_slow: Cell<bool>,
    /// The shell's output showed it stopped before the typed line. Never taken back, since the start may have been
    /// judged by it already.
    pub line_wait_over: Cell<bool>,
    /// The start was judged at the end of the longest wait, and its line never ran. It gets no second try.
    pub unrun_line_ceiling_passed: Cell<bool>,
    pub design_agent_turn_started_at: RefCell<Option<String>>,
    pub design_agent_last_turn_ms: Cell<Option<Number>>,
    pub agent_session_id: RefCell<Option<String>>,
    /// What of the texts Kangentic sent could be read as a session id: its command's, then each message's while its id is
    /// unknown. None of it is taken from its output, which shows those texts again.
    pub quoted_session_ids: RefCell<Vec<String>>,
    /// Those of them the host has not been told of. The next write has them with it.
    pub unposted_quoted_session_ids: RefCell<Vec<String>>,
    /// The account the session runs as, which a sign-in in its home can change.
    pub account_id: RefCell<Option<String>>,
    /// The size its terminal last had, a phone's aside.
    pub last_pty_grid: Cell<Option<Grid>>,
    /// A report of its failed start was made, or decided against.
    pub launch_failure_noted: Cell<bool>,
    /// The report that a second try worked was made.
    pub retry_recovery_noted: Cell<bool>,
    /// What the output of a failed start said, once somebody read it.
    #[cfg_attr(test, serde(skip))]
    pub launch_output_read: RefCell<Option<Answer<LaunchOutputClass>>>,
    /// Whether the launch script was there at the end, before the clean-up took it.
    pub launcher_at_end: Cell<Option<LauncherPresence>>,
    /// When the start was seen to have failed, ahead of the ceiling.
    pub launch_failure_identified_at: Cell<Option<f64>>,
    /// When the terminal first printed.
    pub first_output_at: Cell<Option<f64>>,
    /// When it last printed.
    pub last_output_at: Cell<Option<f64>>,
    /// When the shell ran the typed line, which clears the screen.
    pub agent_output_at: Cell<Option<f64>>,
    /// When a program first took the whole screen.
    pub alt_screen_entered_at: Cell<Option<f64>>,
    /// When the agent's own start event came.
    pub agent_start_observed_at: Cell<Option<f64>>,
    /// When the agent said that it ends.
    pub agent_end_signaled_at: Cell<Option<f64>>,
    /// When any hook of the agent was seen, also one this app made up.
    pub agent_hook_observed_at: Cell<Option<f64>>,
    /// When a hook wrote its first line.
    pub agent_hook_line_at: Cell<Option<f64>>,
    /// When the agent's own records first said something.
    pub agent_own_event_at: Cell<Option<f64>>,
    /// When the agent named its session id.
    pub agent_id_reported_at: Cell<Option<f64>>,
    /// When the agent was first known to run.
    pub agent_ran_at: Cell<Option<f64>>,
    /// What showed that it runs.
    pub agent_ran_by: Cell<Option<AgentRanBy>>,
    /// When the cover came off the terminal because the wait was over, and not because the agent was ready.
    pub ready_ceiling_at: Cell<Option<f64>>,
    /// When a prompt first reached the agent.
    pub prompt_observed_at: Cell<Option<f64>>,
    /// The app itself typed a command into the session, key by key. A long text it pastes, which sets only
    /// `has_user_input`, so unset does not mean that nothing was sent.
    pub has_system_submit: Cell<bool>,
    /// What the agent's status records say of its turns.
    pub program_status: Cell<Option<ProgramStatusFacts>>,
    /// The network when the terminal started.
    #[cfg_attr(test, serde(skip))]
    pub network_at_spawn: Cell<Option<NetworkState>>,
    /// The shell ended on its own before it ran or printed anything.
    pub shell_died_before_launch: Cell<bool>,
    /// Whether the agent ran just before the app ended the terminal.
    #[cfg_attr(test, serde(skip))]
    pub agent_process_at_end: RefCell<Option<Answer<AgentProcessPresence>>>,
    /// What the terminal had printed by then.
    #[cfg_attr(test, serde(skip))]
    pub launch_output_at_end: RefCell<Option<Answer<Result<String, OutputUnreadable>>>>,
    /// What the output said when a start that takes long was last looked at.
    #[cfg_attr(test, serde(skip))]
    pub launch_output_seen: RefCell<Option<(LaunchOutputClass, Tags)>>,
    /// The shell of a host was back at its prompt, which is how the failed start was seen. Otherwise the output
    /// named its cause.
    #[cfg_attr(test, serde(skip))]
    pub launch_failure_by_prompt: Cell<bool>,
    /// When a hook said that the agent ends, until one says that it starts.
    pub agent_announced_end_at: Cell<Option<f64>>,
    /// The conversation a session start hook named, and its transcript.
    #[cfg_attr(test, serde(skip))]
    pub session_start_transcript: RefCell<Option<(String, String)>>,
    /// A Design agent was sent something, so what it does from then on is a turn.
    pub design_agent_messaged: Cell<bool>,
    /// Its size changed before its program could see that.
    pub resize_applied_before_tui_ready: Cell<bool>,
    /// The host told of its first output.
    pub first_output_detected: Cell<bool>,
}

impl ManagedSession {
    /// A suspended row that has started nothing. Every other row is made from it.
    pub(crate) fn placeholder() -> Self {
        Self {
            id: String::new(),
            task_id: String::new(),
            project_id: String::new(),
            shell: String::new(),
            cwd: String::new(),
            command_cwd: String::new(),
            started_at: String::new(),
            resuming: false,
            transient: false,
            workflow_id: None,
            shell_for: None,
            design_agent_for: None,
            command_terminal_slot: None,
            isolated_swimlane_id: None,
            exit_sequence: vec![ExitSequenceStep::Keys("\u{3}".to_owned())],
            permission_mode: None,
            agent_parser: None,
            agent: None,
            console_close_is_graceful: false,
            idle_pause_loses_conversation: false,
            host_id: None,
            reports_background_commands: false,
            reports_agent_start: false,
            hooks_run_node: false,
            hook_trust: None,
            folder_trust: None,
            plugin_major: None,
            renderer_from: None,
            node_on_path_at_spawn: None,
            agent_name: None,
            home_account_id: None,
            account_kind: None,
            cli_target: None,
            typed_line_bytes: None,
            typed_line: None,
            typed_line_echo: None,
            launcher_used: false,
            typed_route: None,
            launcher_path: None,
            start_path: None,
            opening_prompt: None,
            session_id_creation: None,
            minted_agent_session_id: false,
            agent_cli_version: None,
            agent_cli_path: None,
            adapter_env: None,
            events_output_path: None,
            resume_evidence: None,
            pty: RefCell::default(),
            pty_disposables: RefCell::default(),
            adapter_attachment: RefCell::default(),
            status: Cell::new(SessionStatus::Suspended),
            exit_code: Cell::default(),
            override_exit_code: Cell::default(),
            exited_at: Cell::default(),
            intentional_exit: Cell::default(),
            remove_from_host_at_exit: Cell::default(),
            start_blocked_reason: Cell::default(),
            suspended_by: Cell::default(),
            command_terminal_branch: RefCell::default(),
            command_terminal_label: RefCell::default(),
            command_terminal_named_by_user: Cell::default(),
            command_terminal_respawn: Cell::default(),
            has_user_input: Cell::default(),
            start_stalled: Cell::default(),
            start_slow: Cell::default(),
            line_wait_over: Cell::default(),
            unrun_line_ceiling_passed: Cell::default(),
            design_agent_turn_started_at: RefCell::default(),
            design_agent_last_turn_ms: Cell::default(),
            agent_session_id: RefCell::default(),
            quoted_session_ids: RefCell::default(),
            unposted_quoted_session_ids: RefCell::default(),
            account_id: RefCell::default(),
            last_pty_grid: Cell::default(),
            launch_failure_noted: Cell::default(),
            retry_recovery_noted: Cell::default(),
            launch_output_read: RefCell::default(),
            launcher_at_end: Cell::default(),
            launch_failure_identified_at: Cell::default(),
            first_output_at: Cell::default(),
            last_output_at: Cell::default(),
            agent_output_at: Cell::default(),
            alt_screen_entered_at: Cell::default(),
            agent_start_observed_at: Cell::default(),
            agent_end_signaled_at: Cell::default(),
            agent_hook_observed_at: Cell::default(),
            agent_hook_line_at: Cell::default(),
            agent_own_event_at: Cell::default(),
            agent_id_reported_at: Cell::default(),
            agent_ran_at: Cell::default(),
            agent_ran_by: Cell::default(),
            ready_ceiling_at: Cell::default(),
            prompt_observed_at: Cell::default(),
            has_system_submit: Cell::default(),
            program_status: Cell::default(),
            network_at_spawn: Cell::default(),
            shell_died_before_launch: Cell::default(),
            agent_process_at_end: RefCell::default(),
            launch_output_at_end: RefCell::default(),
            launch_output_seen: RefCell::default(),
            launch_failure_by_prompt: Cell::default(),
            agent_announced_end_at: Cell::default(),
            session_start_transcript: RefCell::default(),
            design_agent_messaged: Cell::default(),
            resize_applied_before_tui_ready: Cell::default(),
            first_output_detected: Cell::default(),
        }
    }

    /// `toSession`: the row as the renderer sees it.
    #[must_use]
    pub fn to_session(&self) -> Session {
        let shown = |is_set: bool| is_set.then_some(true);
        let is_design_agent = self
            .design_agent_for
            .as_ref()
            .is_some_and(|task| !task.is_empty());
        let pid = self.pty.borrow().as_ref().and_then(|pty| pty.pid());
        Session {
            id: self.id.clone(),
            task_id: self.task_id.clone(),
            project_id: self.project_id.clone(),
            pid: pid.map(Number::from),
            status: self.status.get(),
            shell: self.shell.clone(),
            cwd: self.cwd.clone(),
            started_at: self.started_at.clone(),
            exit_code: self.exit_code.get().map(Number::from),
            resuming: self.resuming,
            transient: shown(self.transient),
            workflow_id: Some(self.workflow_id.clone()),
            shell_for: Some(self.shell_for.clone()),
            design_agent_for: Some(self.design_agent_for.clone()),
            command_terminal_slot: Some(self.command_terminal_slot.clone()),
            command_terminal_branch: Some(self.command_terminal_branch.borrow().clone()),
            command_terminal_label: Some(self.command_terminal_label.borrow().clone()),
            command_terminal_named_by_user: self
                .command_terminal_named_by_user
                .get()
                .filter(|by_user| *by_user),
            command_terminal_respawn: shown(self.command_terminal_respawn.get()),
            has_user_input: shown(self.has_user_input.get()),
            start_stalled: shown(self.start_stalled.get()),
            start_slow: self.shown_start_slow(),
            design_agent_name: is_design_agent.then(|| self.agent_name.clone()),
            design_agent_turn_started_at: self.design_agent_turn_started_at.borrow().clone(),
            design_agent_last_turn_ms: self.design_agent_last_turn_ms.get(),
            permission_mode: self.permission_mode.clone().map(Some),
            start_blocked_reason: self
                .start_blocked_reason
                .get()
                .map(|reason| Some(OrUnknown::Known(reason))),
            suspended_by: self.suspended_by.get().map(|by| Some(OrUnknown::Known(by))),
            isolated_swimlane_id: self.isolated_swimlane_id.clone(),
            agent_session_id: self.agent_session_id.borrow().clone(),
            account_id: self.account_id.borrow().clone(),
        }
    }

    /// `startSlowOf(session)`: only a session that runs has a start to be slow.
    pub(crate) fn shown_start_slow(&self) -> Option<bool> {
        (self.status.get() == SessionStatus::Running && self.start_slow.get()).then_some(true)
    }

    /// `Date.parse(session.startedAt)`
    pub(crate) fn started_at_ms(&self) -> f64 {
        parse_date(&self.started_at, &TimeZone::system())
    }

    /// Whether it runs or waits to.
    #[must_use]
    pub fn is_live(&self) -> bool {
        sessions::is_live_session_status(self.status.get())
    }
}

impl From<NewSession> for ManagedSession {
    fn from(session: NewSession) -> Self {
        let row = Self {
            id: session.id,
            task_id: session.task_id,
            project_id: session.project_id,
            shell: session.shell,
            cwd: session.cwd,
            command_cwd: session.command_cwd,
            started_at: session.started_at,
            resuming: session.resuming,
            transient: session.transient,
            workflow_id: session.workflow_id,
            shell_for: session.shell_for,
            design_agent_for: session.design_agent_for,
            command_terminal_slot: session.command_terminal_slot,
            isolated_swimlane_id: session.isolated_swimlane_id,
            exit_sequence: session.exit_sequence,
            permission_mode: session.permission_mode,
            agent_parser: session.agent_parser,
            command_terminal_branch: RefCell::new(session.command_terminal_branch),
            ..Self::placeholder()
        };
        let running = match session.state {
            NewSessionState::Running(running) => *running,
            NewSessionState::Failed {
                start_blocked_reason,
            } => {
                return Self {
                    status: Cell::new(SessionStatus::Exited),
                    exit_code: Cell::new(Some(-1)),
                    start_blocked_reason: Cell::new(start_blocked_reason),
                    ..row
                };
            }
        };
        Self {
            console_close_is_graceful: running.console_close_is_graceful,
            idle_pause_loses_conversation: running.idle_pause_loses_conversation,
            host_id: running.host_id,
            reports_background_commands: running.reports_background_commands,
            reports_agent_start: running.reports_agent_start,
            hooks_run_node: running.hooks_run_node,
            hook_trust: running.hook_trust,
            folder_trust: running.folder_trust,
            plugin_major: running.plugin_major,
            renderer_from: running.renderer_from,
            node_on_path_at_spawn: Some(running.node_on_path_at_spawn),
            agent_name: Some(running.agent_name),
            home_account_id: running.home_account_id,
            account_kind: running.account_kind,
            cli_target: running.cli_target,
            typed_line_bytes: running.typed_line_bytes,
            typed_line: running.typed_line,
            typed_line_echo: running.typed_line_echo,
            launcher_used: running.launcher_used,
            typed_route: running.typed_route,
            launcher_path: running.launcher_path,
            start_path: Some(running.start_path),
            opening_prompt: running.opening_prompt,
            session_id_creation: running.session_id_creation,
            minted_agent_session_id: running.minted_agent_session_id,
            agent_cli_version: running.agent_cli_version,
            agent_cli_path: running.agent_cli_path,
            adapter_env: running.adapter_env,
            events_output_path: running.events_output_path,
            resume_evidence: running.resume_evidence,
            pty: RefCell::new(Some(running.pty)),
            status: Cell::new(SessionStatus::Running),
            command_terminal_label: RefCell::new(running.command_terminal_label),
            command_terminal_named_by_user: Cell::new(running.command_terminal_named_by_user),
            has_user_input: Cell::new(running.has_user_input),
            design_agent_last_turn_ms: Cell::new(running.design_agent_last_turn_ms),
            agent_session_id: RefCell::new(running.agent_session_id),
            quoted_session_ids: RefCell::new(running.quoted_session_ids),
            account_id: RefCell::new(running.account_id),
            last_pty_grid: Cell::new(Some(running.last_pty_grid)),
            ..row
        }
    }
}

impl SessionOwner for ManagedSession {
    fn is_transient(&self) -> bool {
        self.transient
    }

    fn workflow_id(&self) -> Option<&str> {
        self.workflow_id.as_deref()
    }

    fn shell_for(&self) -> Option<&ShellPaneOwner> {
        self.shell_for.as_ref()
    }

    fn design_agent_for(&self) -> Option<&str> {
        self.design_agent_for.as_deref()
    }
}

impl sessions::SessionRow for ManagedSession {
    fn id(&self) -> &str {
        &self.id
    }

    fn task_id(&self) -> &str {
        &self.task_id
    }

    fn project_id(&self) -> &str {
        &self.project_id
    }

    fn status(&self) -> SessionStatus {
        self.status.get()
    }

    fn started_at(&self) -> &str {
        &self.started_at
    }

    fn command_terminal_slot(&self) -> Option<&str> {
        self.command_terminal_slot.as_deref()
    }
}

impl SessionRow for ManagedSession {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn project_id(&self) -> String {
        self.project_id.clone()
    }

    fn started_at(&self) -> String {
        self.started_at.clone()
    }

    fn command_cwd(&self) -> String {
        self.command_cwd.clone()
    }

    fn agent_parser(&self) -> Option<Rc<dyn AgentParser>> {
        self.agent_parser.clone()
    }

    fn status(&self) -> SessionStatus {
        self.status.get()
    }

    fn set_status(&self, status: SessionStatus) {
        self.status.set(status);
    }

    fn pty(&self) -> Option<Rc<dyn PtyHandle>> {
        self.pty.borrow().clone()
    }

    fn clear_pty(&self) {
        drop(self.pty.take());
    }

    fn set_pty_disposables(&self, disposables: Vec<PtyDisposable>) {
        drop(self.pty_disposables.replace(disposables));
    }

    fn set_adapter_attachment(&self, attachment: AdapterAttachment) {
        drop(self.adapter_attachment.replace(Some(attachment)));
    }

    fn take_adapter_attachment(&self) -> Option<AdapterAttachment> {
        self.adapter_attachment.take()
    }

    fn is_intentional_exit(&self) -> bool {
        self.intentional_exit.get()
    }

    fn override_exit_code(&self) -> Option<i64> {
        self.override_exit_code.get()
    }

    fn set_exit_code(&self, exit_code: i64) {
        self.exit_code.set(Some(exit_code));
    }

    fn set_exited_at(&self, now_ms: f64) {
        self.exited_at.set(Some(now_ms));
    }

    fn is_removed_from_host_at_exit(&self) -> bool {
        self.remove_from_host_at_exit.get()
    }

    fn remove_from_host_at_exit(&self) {
        self.remove_from_host_at_exit.set(true);
    }

    fn command_terminal_label(&self) -> Option<String> {
        self.command_terminal_label.borrow().clone()
    }

    fn command_terminal_named_by_user(&self) -> Option<bool> {
        self.command_terminal_named_by_user.get()
    }
}
