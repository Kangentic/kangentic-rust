//! A session's row, which the session manager's crate keeps, as a start and an end see it.

use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_agent_launch::hooks::HookNodeState;
use kangentic_shared_types::{
    AgentAccountKind, ExitSequenceStep, LaunchStartPath, Number, OpeningPromptDelivery, OrUnknown,
    PermissionMode, RendererChoiceSource, ResumeEvidenceSummary, Secret, SessionIdCreationOutcome,
    SessionStatus, ShellPaneOwner, SpawnFolderTrust, SpawnHookTrust, SpawnPluginMajor,
    StartBlockedReason, StoredCliTarget,
};
use serde::Serialize;

use crate::agent_parser::AgentParser;
use crate::pty_handle::{PtyDisposable, PtyHandle};
use crate::spawn::typed_launch::TypedLaunchRoute;

/// The size of a terminal, in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Grid {
    pub cols: u32,
    pub rows: u32,
}

/// What a start puts in a new row, which is every field the original sets there. Any other field of
/// `ManagedSession` starts out empty.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSession {
    pub id: String,
    pub task_id: String,
    pub project_id: String,
    pub shell: String,
    /// Where the shell started.
    pub cwd: String,
    /// The folder the command was built for, which is not `cwd` when the shell could not start there.
    pub command_cwd: String,
    pub started_at: String,
    pub resuming: bool,
    pub transient: bool,
    pub workflow_id: Option<String>,
    pub shell_for: Option<ShellPaneOwner>,
    pub design_agent_for: Option<String>,
    pub command_terminal_slot: Option<String>,
    pub command_terminal_branch: Option<String>,
    /// `None` when the caller did not say, `Some(None)` for the task's main session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isolated_swimlane_id: Option<Option<String>>,
    pub exit_sequence: Vec<ExitSequenceStep>,
    pub permission_mode: Option<OrUnknown<PermissionMode>>,
    #[serde(skip)]
    pub agent_parser: Option<Rc<dyn AgentParser>>,
    #[serde(flatten)]
    pub state: NewSessionState,
}

/// How the start went.
#[derive(Serialize)]
#[serde(
    tag = "status",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum NewSessionState {
    Running(Box<RunningSession>),
    /// There is no terminal, and its exit code is -1.
    #[serde(rename = "exited")]
    Failed {
        start_blocked_reason: Option<StartBlockedReason>,
    },
}

/// What only the row of a terminal that runs has.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningSession {
    #[serde(skip)]
    pub pty: Rc<dyn PtyHandle>,
    pub command_terminal_label: Option<String>,
    pub command_terminal_named_by_user: Option<bool>,
    pub has_user_input: bool,
    pub design_agent_last_turn_ms: Option<Number>,
    pub console_close_is_graceful: bool,
    pub idle_pause_loses_conversation: bool,
    pub host_id: Option<String>,
    pub reports_background_commands: bool,
    pub reports_agent_start: bool,
    pub hooks_run_node: bool,
    pub hook_trust: Option<SpawnHookTrust>,
    pub folder_trust: Option<SpawnFolderTrust>,
    pub plugin_major: Option<SpawnPluginMajor>,
    pub renderer_from: Option<RendererChoiceSource>,
    pub node_on_path_at_spawn: HookNodeState,
    pub agent_name: String,
    pub account_id: Option<String>,
    pub home_account_id: Option<String>,
    pub account_kind: Option<OrUnknown<AgentAccountKind>>,
    pub agent_session_id: Option<String>,
    /// What of the command could be read as a session id. None of it is taken for the agent's own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub quoted_session_ids: Vec<String>,
    pub cli_target: Option<StoredCliTarget>,
    pub last_pty_grid: Grid,
    pub typed_line_bytes: Option<usize>,
    /// Not a launcher's line, and not a host session's.
    pub typed_line: Option<String>,
    /// The line of every start, to compare with what the terminal echoes.
    pub typed_line_echo: Option<String>,
    pub launcher_used: bool,
    pub typed_route: Option<TypedLaunchRoute>,
    pub launcher_path: Option<String>,
    pub start_path: LaunchStartPath,
    pub opening_prompt: Option<OpeningPromptDelivery>,
    pub session_id_creation: Option<SessionIdCreationOutcome>,
    pub minted_agent_session_id: bool,
    pub agent_cli_version: Option<String>,
    pub agent_cli_path: Option<String>,
    pub adapter_env: Option<IndexMap<String, Secret>>,
    pub events_output_path: Option<String>,
    pub resume_evidence: Option<ResumeEvidenceSummary>,
}

/// `SessionAttachment`: ends what an adapter started for a session.
pub type AdapterAttachment = Box<dyn FnOnce()>;

/// `ManagedSession`, as this crate reads and changes one. The same row stays the same object from its start to
/// its end, also when a later session takes its id.
pub trait SessionRow {
    fn id(&self) -> String;
    fn project_id(&self) -> String;
    /// ISO 8601, or empty.
    fn started_at(&self) -> String;
    fn command_cwd(&self) -> String;
    fn agent_parser(&self) -> Option<Rc<dyn AgentParser>>;

    fn status(&self) -> SessionStatus;
    fn set_status(&self, status: SessionStatus);

    fn pty(&self) -> Option<Rc<dyn PtyHandle>>;
    /// `session.pty = null`
    fn clear_pty(&self);
    /// `session.ptyDisposables`
    fn set_pty_disposables(&self, disposables: Vec<PtyDisposable>);

    fn set_adapter_attachment(&self, attachment: AdapterAttachment);
    fn take_adapter_attachment(&self) -> Option<AdapterAttachment>;

    /// `session.intentionalExit === true`
    fn is_intentional_exit(&self) -> bool;
    fn override_exit_code(&self) -> Option<i64>;
    fn set_exit_code(&self, exit_code: i64);
    /// `session.exitedAt`
    fn set_exited_at(&self, now_ms: f64);

    /// `session.removeFromHostAtExit`: the host still has this row's terminal, and forgets it once it ends.
    fn is_removed_from_host_at_exit(&self) -> bool;
    fn remove_from_host_at_exit(&self);

    fn command_terminal_label(&self) -> Option<String>;
    fn command_terminal_named_by_user(&self) -> Option<bool>;
}

/// `SessionRegistry`
pub trait SessionRows {
    fn get(&self, session_id: &str) -> Option<Rc<dyn SessionRow>>;
    /// The task's rows, in the order they were added.
    fn list_by_task_id(&self, task_id: &str) -> Vec<Rc<dyn SessionRow>>;
    /// `registry.set(session.id, session)`. A row with this id is replaced.
    fn add(&self, session: NewSession) -> Rc<dyn SessionRow>;
    fn delete(&self, session_id: &str);
}
