//! What the app asks of an adapter, as far as Droid and Warp answer it.
//!
//! These are types of `agent-adapter.ts`, which another task ports. Each has only the fields these two adapters read.

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_print::CliPrintError;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::agent::wsl_distro::WslFactsError;
use kangentic_agent_common::shared::paths::quote_multiline_arg;
use kangentic_agent_launch::accounts::KeyFileAccountSupport;
use kangentic_shared_domain::utils::is_unix_like_shell;
use kangentic_shared_types::{AgentDetectionInfoKangenticMcp, PermissionMode, TranscriptEntry};
use serde::{Deserialize, Serialize};

/// `SpawnCommandOptions`: what the command line of a session is built from. An empty text is none.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnCommandOptions {
    pub agent_path: String,
    pub task_id: String,
    pub prompt: Option<String>,
    pub cwd: String,
    pub permission_mode: PermissionMode,
    /// The agent's own id of the conversation.
    pub session_id: Option<String>,
    #[serde(default)]
    pub resume: bool,
    pub status_output_path: Option<String>,
    /// Where the hooks append the session's events.
    pub events_output_path: Option<String>,
    /// Reports the text of each prompt, for a Command Terminal to name itself by.
    #[serde(default)]
    pub capture_prompt_text: bool,
    pub shell: Option<String>,
    /// On unless it says `false`.
    pub mcp_server_enabled: Option<bool>,
    pub mcp_server_url: Option<String>,
    pub mcp_server_token: Option<String>,
    #[serde(default)]
    pub browser_automation_enabled: bool,
    pub model: Option<String>,
    /// The app's own id of the session.
    pub pty_session_id: Option<String>,
    pub system_prompt: Option<String>,
    /// The only folders the agent's tools may write in. Set for a Design agent.
    pub edit_folders: Option<Vec<String>>,
    /// Where the CLI runs when that is not this computer.
    #[serde(skip)]
    pub cli_target: Option<CliTarget>,
}

impl SpawnCommandOptions {
    #[must_use]
    pub fn place(&self) -> Option<&CliPlace> {
        self.cli_target.as_ref().map(CliTarget::place)
    }

    /// The address and the token of the app's MCP server, when the session gets it.
    pub fn mcp_server(&self) -> Option<(&str, &str)> {
        let url = filled(self.mcp_server_url.as_ref())?;
        let token = filled(self.mcp_server_token.as_ref())?;
        (self.mcp_server_enabled != Some(false)).then_some((url, token))
    }
}

/// The text, unless it is empty.
pub fn filled(text: Option<&String>) -> Option<&str> {
    text.map(String::as_str).filter(|text| !text.is_empty())
}

/// The prompt as the last argument of a command line. Outside the shells of Unix a double quote in it becomes a single one.
pub fn quoted_prompt(options: &SpawnCommandOptions, platform: Platform) -> Option<String> {
    let prompt = filled(options.prompt.as_ref())?;
    let shell = filled(options.shell.as_ref());
    let keeps_quotes = shell.map_or(!platform.is_windows(), is_unix_like_shell);
    let shell = options.shell.as_deref();
    Some(if keeps_quotes {
        quote_multiline_arg(prompt, shell, platform)
    } else {
        quote_multiline_arg(&prompt.replace('"', "'"), shell, platform)
    })
}

/// `ParsedTranscript`: a conversation, and the file it is from.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedTranscript {
    pub entries: Vec<TranscriptEntry>,
    pub source_path: String,
}

/// The model and the effort of one headless run, of `SummarizeOptions` and `AnswerFromContextOptions`. An empty
/// text leaves the CLI's own choice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeadlessModel<'a> {
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
}

/// Why a headless run gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum HeadlessRunError {
    #[error(transparent)]
    Distro(#[from] WslFactsError),
    #[error(transparent)]
    Run(#[from] CliPrintError),
}

/// How a prompt reaches a conversation that is resumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResumePromptDelivery {
    CommandLine,
    /// The agent resumes nothing.
    NoResume,
}

/// What tells whether the agent works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityDetection {
    /// Its terminal alone.
    Pty,
    /// Its hooks, and its terminal when they are silent.
    HooksAndPty,
}

/// What an adapter says about its CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDeclaration {
    pub name: &'static str,
    pub display_name: &'static str,
    pub session_type: &'static str,
    /// The names its processes have. Empty when a name would also match another program.
    pub process_names: &'static [&'static str],
    /// The program on a host.
    pub remote_cli_name: &'static str,
    /// The variables an account's key file sets.
    pub key_env_vars: &'static [&'static str],
    /// How the app's MCP server reaches a session.
    pub kangentic_mcp: AgentDetectionInfoKangenticMcp,
    /// The CLI takes an id the app chose.
    pub supports_caller_session_id: bool,
    /// The app learns the id the CLI chose.
    pub captures_interactive_session_id: bool,
    pub resume_prompt_delivery: ResumePromptDelivery,
    pub reports_compaction: bool,
    /// A hook says that the agent has started.
    pub reports_agent_start: bool,
    pub takes_system_prompt: bool,
    pub supports_wsl_cli: bool,
    /// A hook says that a turn has ended.
    pub reports_turn_end: bool,
    /// The empty input box ends a turn that the hooks left open.
    pub idle_prompt_ends_open_turn: bool,
    /// The conversation's id changes with a hook that says so.
    pub follows_session_start_moves: bool,
    pub activity: ActivityDetection,
    /// The modes a session can start in, with their labels.
    pub permissions: &'static [(PermissionMode, &'static str)],
    pub default_permission: PermissionMode,
    /// What is typed to end the agent, one after the other.
    pub exit_sequence: &'static [&'static str],
}

impl AgentDeclaration {
    pub fn key_file_accounts(&self) -> KeyFileAccountSupport {
        KeyFileAccountSupport {
            key_env_vars: self
                .key_env_vars
                .iter()
                .map(|&name| name.to_owned())
                .collect(),
            ..KeyFileAccountSupport::default()
        }
    }
}
