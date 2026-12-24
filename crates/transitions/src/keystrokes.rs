//! Typing commands into a running agent, as `src/main/pty/terminal-submit.ts` does it. The crate of the
//! terminals has these types too, and is not on `main` yet.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

/// How surely the delivery of a command can be confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InjectionVerifyMode {
    /// The app wrote the command, so the conversation has to hold exactly it, with its arguments.
    CommandMatch,
    /// The user wrote it. Exactly this text has to have become a message.
    Submitted,
    /// The agent has nothing that could confirm it.
    None,
}

/// A command, and how its delivery can be confirmed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InjectionCommand {
    pub text: String,
    pub verify: InjectionVerifyMode,
    /// Whether a restart may follow when this command is not confirmed. A missing answer means yes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escalatable: Option<bool>,
}

/// Whether the agent's conversation shows the command, given when its first Enter was pressed.
pub type CommandVerifier =
    Rc<dyn Fn(&str, f64, InjectionVerifyMode) -> LocalBoxFuture<'static, Result<bool, Caught>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InjectionOutcome {
    /// Every command that could be checked was seen.
    Confirmed,
    /// Nothing could be checked. This is no failure.
    Unconfirmed,
    /// A command that could be checked was not seen, or the keys were held for good.
    Failed,
    Aborted,
}

/// What became of one command.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandDelivery {
    pub text: String,
    /// When its first Enter was pressed. A later check has to use this time too.
    pub first_sent_at: Option<Number>,
    pub confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitKeystrokesResult {
    pub outcome: InjectionOutcome,
    /// The commands that could be checked and were never confirmed.
    pub unconfirmed_commands: Vec<String>,
    /// One for each command that was typed, in order.
    pub deliveries: Vec<CommandDelivery>,
    /// What the user had typed and not sent, when it was cleared.
    pub discarded_draft: Option<String>,
    pub interrupted_turn: bool,
    /// Why the keys were held for good.
    #[serde(default)]
    pub held_by: Option<String>,
    /// An Enter most likely answered a permission prompt.
    #[serde(default)]
    pub reached_permission_prompt: bool,
}

#[derive(Clone, Default)]
pub struct SubmitKeystrokesOptions {
    pub freshly_spawned: bool,
    /// What the user has typed and not sent.
    pub pending_draft: Option<String>,
    /// A turn is running, which an Esc would end.
    pub interrupting_turn: bool,
    pub verifier: Option<CommandVerifier>,
    pub signal: CancellationToken,
    /// Who asks, for the log.
    pub source: String,
}

/// `TerminalSubmit`
pub trait Keystrokes {
    /// `submitKeystrokes`: types each command and presses its Enter.
    fn submit_keystrokes(
        &self,
        session_id: &str,
        commands: Vec<InjectionCommand>,
        options: SubmitKeystrokesOptions,
    ) -> LocalBoxFuture<'static, Result<SubmitKeystrokesResult, Caught>>;
}
