//! What the messages to a running agent, and the end of its turn, ask of the rest of the app. Like
//! [`crate::app`], one trait for each part.

use std::any::Any;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::agent_reply::{AgentReply, TurnUserMessages};
use kangentic_agent_launch::board_prompts::{PromptVarsHost, prompt_template_vars_for_task};
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_shared_types::{AutoCommandMode, Session, SessionRecord, StoredCliTarget, SwimlaneRole, Task};

use crate::abort::AbortSignal;
use crate::app::{Failure, InjectionReport};

/// `CommandVerifier`: how an agent's adapter sees that a message went in. This crate only hands it on.
pub type Verifier = Rc<dyn Any>;

/// Hears what became of a message, once.
pub type OnReport = Box<dyn FnOnce(&InjectionReport)>;

/// `sessionManager`, as far as this crate asks it. Whoever has it tells the parts of this crate what its sessions
/// do.
pub trait AgentSessions {
    /// `getSession`
    fn get(&self, session_id: &str) -> Option<Session>;

    /// `findLiveSessionByTaskId`
    fn find_live_by_task(&self, task_id: &str) -> Option<Session>;

    /// `isWritable`
    fn is_writable(&self, session_id: &str) -> bool;

    /// `agentStartPending`: the agent's CLI has not come up yet.
    fn is_agent_starting(&self, session_id: &str) -> bool;

    /// `getSessionAgentName`
    fn agent_name(&self, session_id: &str) -> Option<String>;

    /// `getSessionCommandCwd`
    fn command_folder(&self, session_id: &str) -> Option<String>;

    /// `pasteQueuesMidTurn`: the agent takes a paste while it works.
    fn queues_paste_mid_turn(&self, session_id: &str) -> bool;

    /// `bracketedPasteMode(sessionId) === true`
    fn is_in_bracketed_paste_mode(&self, session_id: &str) -> bool;

    /// `awaitAgentLaunched`: whether it did, within that many milliseconds.
    fn agent_launched(
        &self,
        session_id: &str,
        timeout_ms: f64,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, bool>;

    /// `awaitAgentReady(sessionId, AGENT_READY_CEILING_MS)`
    fn agent_ready(&self, session_id: &str) -> LocalBoxFuture<'static, bool>;

    /// `awaitInputReady`: whether the agent reached its input box within that many milliseconds.
    fn input_ready(
        &self,
        session_id: &str,
        timeout_ms: f64,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, bool>;

    /// `readPendingDraft`: what the user typed and did not send.
    fn read_pending_draft(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>>;

    /// `currentTurnAnchor`: where the turn the agent is in, or its last one, began.
    fn current_turn_anchor(&self, session_id: &str) -> Option<TranscriptAnchor>;
}

/// How the wait for the end of a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnCompletion {
    Completed,
    Timeout,
    Exited,
    Aborted,
}

/// `TurnCompletionOptions`. What is `None` is up to the wait.
#[derive(Debug, Clone, Default)]
pub struct TurnWait {
    pub signal: AbortSignal,
    pub timeout_ms: Option<f64>,
    /// How long the terminal has to be quiet.
    pub quiet_ms: Option<f64>,
    /// A turn that only its background work holds counts as over.
    pub accept_held: bool,
    /// After this long, an idle agent counts even while its terminal still paints.
    pub idle_without_quiet_ms: Option<f64>,
}

/// `turn-completion.ts` and `turn-settled.ts`
pub trait TurnWaits {
    /// `waitForTurnCompletion`. It listens from the call on.
    fn completion(&self, session_id: &str, wait: TurnWait) -> LocalBoxFuture<'static, TurnCompletion>;

    /// `PAINT_GIVE_UP_MS`
    fn paint_give_up_ms(&self) -> f64;
}

/// A message that is typed key by key, and seen to be submitted.
#[derive(Clone)]
pub struct AgentMessage {
    pub task_id: String,
    pub session_id: String,
    pub message: String,
    pub mode: AutoCommandMode,
    pub verifier: Option<Verifier>,
    pub freshly_spawned: bool,
}

/// How the wait for a task's earlier keys ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeysIdle {
    Idle,
    Timeout,
    Aborted,
}

/// `terminalSubmitScheduler`, and `exit-message-delivery.ts` above it.
pub trait KeyScheduler {
    /// `scheduleKeystrokes`
    fn schedule(&self, message: AgentMessage, on_outcome: OnReport);

    /// `deliverExitMessage`: types it and waits. It fails with a refusal of the text `abort_reason` when it is
    /// stopped.
    fn deliver(
        &self,
        message: AgentMessage,
        signal: &AbortSignal,
        abort_reason: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `hasPending`: keys for the task are still to be typed.
    fn has_pending(&self, task_id: &str) -> bool;

    /// `awaitIdle`: until no keys for the task are left.
    fn idle(&self, task_id: &str, timeout_ms: f64, signal: &AbortSignal)
    -> LocalBoxFuture<'static, KeysIdle>;
}

/// `ContentSubmitOptions`, as far as this crate sets them. What is `None` is up to the paste.
#[derive(Default)]
pub struct PasteOptions {
    /// For the log.
    pub source: String,
    pub signal: Option<AbortSignal>,
    /// Nobody watches it, so it waits until the session can take keys.
    pub automated: bool,
    /// `origin: 'person'`
    pub is_from_person: bool,
    /// `bracketed: true`
    pub bracketed: bool,
    pub clearance_timeout_ms: Option<f64>,
    /// `retryEnter: false`
    pub without_second_enter: bool,
    pub verifier: Option<Verifier>,
    /// Runs when Enter was pressed.
    pub on_entered: Option<Box<dyn FnOnce()>>,
}

/// `terminalSubmit`
pub trait TerminalPaste {
    /// `submitContent`: pastes the text and presses Enter.
    fn submit(
        &self,
        session_id: &str,
        content: &str,
        options: PasteOptions,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;
}

/// Small rules that another part of the app has about messages and their tasks.
pub trait MessageRules {
    /// `isSlashCommand`
    fn is_slash_command(&self, message: &str) -> bool;

    /// `withOneGuide`: only the newest Design guide of these texts stays.
    fn with_one_guide(&self, texts: Vec<String>) -> Vec<String>;

    /// `MOVE_MESSAGE_MAX_CHARS`
    fn longest_message(&self) -> usize;

    /// `agentCanRun`
    fn agent_can_run(&self, task: &Task, role: Option<SwimlaneRole>) -> bool;

    /// `isResumeEligible`
    fn can_resume(&self, record: Option<&SessionRecord>) -> bool;
}

/// `TaskAgentState`: what the agent of a task is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskAgentState {
    Running,
    Starting,
    Queued,
    Suspended,
    None,
}

/// The variables a saved prompt is filled with.
pub trait PromptVariables {
    /// `promptTemplateVarsForTask`
    fn for_task(&self, project_id: &str, task: &Task) -> TemplateVars;
}

impl<Host: PromptVarsHost> PromptVariables for Host {
    fn for_task(&self, project_id: &str, task: &Task) -> TemplateVars {
        prompt_template_vars_for_task(self, project_id, task)
    }
}

/// What a comment on changed lines needs besides the message itself.
pub trait CommentHost {
    /// `remoteGitRunnerFor(projectPath) !== null`: the project is on another computer.
    fn is_remote_project(&self, project_path: &str) -> bool;

    /// `agentRegistry.get(agentName)?.getSubmissionVerifier?.('paste')`
    fn paste_verifier(&self, agent_name: &str) -> Option<Verifier>;

    /// `sessionCaptureDir`
    ///
    /// # Errors
    /// When the session's id is not well formed.
    fn capture_folder(&self, project_path: &str, session_id: &str) -> Result<String, Failure>;

    /// `pathForAgent`: the file as an agent in this folder names it.
    fn path_for_agent(&self, agent_folder: &str, file: &str) -> String;

    /// Makes the folder of the file when it is missing, and writes the file.
    fn write_capture(&self, file: &str, text: &str) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// Takes the file away again. A failure changes nothing.
    fn remove_capture(&self, file: &str) -> LocalBoxFuture<'static, ()>;

    /// `crypto.randomBytes(4).toString('hex')`
    fn random_suffix(&self) -> String;
}

/// A turn in the conversation of a session.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnQuery {
    /// Names the agent.
    pub session_type: String,
    pub agent_session_id: String,
    pub cwd: String,
    pub cli_target: Option<StoredCliTarget>,
    pub transcript_path: Option<String>,
    /// Where the turn began.
    pub since: Option<TranscriptAnchor>,
}

/// Why a turn was not read.
#[derive(Debug, thiserror::Error)]
pub enum TurnTranscriptError {
    /// `RetrievalUnavailableError`: the reader is not there now, and may be in a moment.
    #[error("{0}")]
    Unavailable(String),
    #[error("{0}")]
    Failed(String),
}

/// `retrievalClient`, for the two questions about a turn, with the project's folder on its host.
pub trait TurnTranscripts {
    /// `transcript.finalReply`
    fn final_reply(
        &self,
        query: TurnQuery,
        timeout_ms: f64,
    ) -> LocalBoxFuture<'static, Result<Option<AgentReply>, TurnTranscriptError>>;

    /// `transcript.turnUserMessages`. `None` when the agent cannot tell.
    fn user_messages(
        &self,
        query: TurnQuery,
        timeout_ms: f64,
    ) -> LocalBoxFuture<'static, Result<Option<TurnUserMessages>, TurnTranscriptError>>;

    /// `canReadTurnUserMessages` of the agent of that session type. `None` for a type of no agent.
    fn reports_user_messages(&self, session_type: &str) -> Option<bool>;
}

/// A move that a row asked for. Its origin is `automation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowMove {
    pub project_id: String,
    pub project_path: Option<String>,
    pub task_id: String,
    pub to_swimlane_id: String,
    pub reason: String,
    pub from_turn_end_group: bool,
    /// The move is refused when the task is not in this column any more.
    pub expected_from_swimlane_id: String,
    /// `carriesMessage`: a message follows the task.
    pub carries_message: bool,
}

/// `handleTaskMove`, to the end of the target column.
pub trait RowMoves {
    fn move_task(&self, row_move: RowMove) -> LocalBoxFuture<'static, Result<(), Failure>>;
}

/// `resolveInjectionVerifier`
pub trait InjectionVerifiers {
    /// `None` for no agent, and for one the app does not know.
    fn for_agent(&self, project_id: &str, agent: Option<&str>, task_id: &str) -> Option<Verifier>;
}
