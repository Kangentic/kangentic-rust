//! What the app hands an adapter, until the crate of `agent-adapter.ts` has it.

use std::io;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_print::{CliPrintError, CliRuns};
use kangentic_agent_common::agent::cli::cli_target::{CliTarget, CliTargets, ReadEnvironment};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::agent::prompt::answer_run_directory::{
    AnswerDirectories, AnswerDirectoryError,
};
use kangentic_agent_common::agent::wsl_distro::WslFactsError;
use kangentic_agent_common::shared::paths::quote_multiline_arg;
use kangentic_agent_launch::answer::AnswerStreamEvent;
use kangentic_agent_launch::disk::Disk;
use kangentic_boards_shared::outside::Http;
use kangentic_shared_domain::utils::is_unix_like_shell;
use kangentic_shared_types::{
    Number, OrUnknown, PermissionMode, ResolvedExecutionTarget, TranscriptEntry,
};

use super::store::StoreAccess;

/// The parts of `SpawnCommandOptions` these two adapters read.
#[derive(Clone)]
pub struct SpawnOptions<'a> {
    pub agent_path: &'a str,
    pub cwd: &'a str,
    /// The project's own folder, when `cwd` is a worktree of it.
    pub project_root: Option<&'a str>,
    pub permission_mode: OrUnknown<PermissionMode>,
    pub prompt: Option<&'a str>,
    /// The agent's own id of the conversation.
    pub session_id: Option<&'a str>,
    pub resume: bool,
    /// The run ends after its prompt.
    pub non_interactive: bool,
    pub shell: Option<&'a str>,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub events_output_path: Option<&'a str>,
    /// The app's id of the terminal.
    pub pty_session_id: Option<&'a str>,
    /// Where the CLI runs, when that is not this computer.
    pub cli_target: Option<&'a CliTarget>,
    /// The agent's own server, when the session runs there.
    pub execution_target: Option<&'a ResolvedExecutionTarget>,
    pub mcp_server_enabled: Option<bool>,
    pub mcp_server_url: Option<&'a str>,
    pub mcp_server_token: Option<&'a str>,
}

impl<'a> SpawnOptions<'a> {
    #[must_use]
    pub fn new(agent_path: &'a str, cwd: &'a str) -> Self {
        Self {
            agent_path,
            cwd,
            project_root: None,
            permission_mode: PermissionMode::Default.into(),
            prompt: None,
            session_id: None,
            resume: false,
            non_interactive: false,
            shell: None,
            model: None,
            effort: None,
            events_output_path: None,
            pty_session_id: None,
            cli_target: None,
            execution_target: None,
            mcp_server_enabled: None,
            mcp_server_url: None,
            mcp_server_token: None,
        }
    }

    /// `options.sessionId || null`
    pub fn session_id(&self) -> Option<&'a str> {
        full(self.session_id)
    }

    /// `options.prompt || null`
    pub fn prompt(&self) -> Option<&'a str> {
        full(self.prompt)
    }

    /// `options.eventsOutputPath || null`
    pub fn events_output_path(&self) -> Option<&'a str> {
        full(self.events_output_path)
    }
}

/// JavaScript takes an empty text for a missing one.
pub fn full(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// `quotePrompt(prompt, shell)`: a shell of Windows gets single quotes for the double ones in a prompt.
#[must_use]
pub fn quote_prompt(prompt: &str, shell: Option<&str>, platform: Platform) -> String {
    let keeps_double_quotes = full(shell).map_or(!platform.is_windows(), is_unix_like_shell);
    if keeps_double_quotes {
        quote_multiline_arg(prompt, shell, platform)
    } else {
        quote_multiline_arg(&prompt.replace('"', "'"), shell, platform)
    }
}

/// Where a plugin that ships with the app is looked for, in `resolvePluginScript`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginFolders {
    /// The folder of the app's program.
    pub program: String,
    /// The folder the app was started in.
    pub working: String,
}

/// Starts the inbox a run in a distro sends its tool calls through, from the run's folder and its events file.
/// Dropping the answer stops it.
pub type StartHookInbox = Arc<dyn Fn(&str, &str) -> Box<dyn Send> + Send + Sync>;

/// What both adapters are made from. The app has one of each.
#[derive(Clone)]
pub struct AdapterServices {
    pub disk: Arc<dyn Disk>,
    pub store: StoreAccess,
    pub detection: Arc<DetectionServices>,
    pub targets: Arc<CliTargets>,
    pub runs: Arc<CliRuns>,
    pub answers: Arc<AnswerDirectories>,
    /// For the agents that have a server.
    pub http: Arc<dyn Http>,
    pub hook: AgentHook,
    pub start_hook_inbox: StartHookInbox,
    pub plugins: PluginFolders,
    pub platform: Platform,
    pub environment: ReadEnvironment,
    /// The user's home folder.
    pub home: String,
}

/// Why a headless run of an agent gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum AgentRunError {
    /// The WSL distribution the CLI is in could not be read.
    #[error(transparent)]
    Distro(#[from] WslFactsError),
    #[error(transparent)]
    Run(#[from] CliPrintError),
    /// No folder of its own for the run.
    #[error(transparent)]
    Directory(#[from] AnswerDirectoryError),
    /// What lets the run reach the app's tools could not be written.
    #[error(transparent)]
    Tools(#[from] io::Error),
}

/// `AnswerFromContextOptions.retrieval`: the app's own server, which searches for the run.
#[derive(Clone, Copy)]
pub struct AnswerRetrieval<'a> {
    pub url: &'a str,
    pub token: &'a str,
}

/// What `AnswerFromContextOptions` and `SummarizeOptions` hold that these adapters read.
#[derive(Default)]
pub struct AnswerOptions<'a> {
    pub retrieval: Option<AnswerRetrieval<'a>>,
    /// Hears the answer while it is written.
    pub on_event: Option<Box<dyn FnMut(AnswerStreamEvent) + Send>>,
    pub effort: Option<&'a str>,
    /// A folder the caller made for this run.
    pub run_directory: Option<&'a str>,
}

/// How a program ended that the caller ran on a host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteProgramRun {
    pub code: Option<i64>,
    pub stdout: String,
}

/// `ParsedTranscript` of `agent-adapter.ts`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedTranscript {
    pub entries: Vec<TranscriptEntry>,
    pub source_path: Option<String>,
    pub total_position: Option<Number>,
}
