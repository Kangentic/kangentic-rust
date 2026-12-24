//! `src/main/agent/shared/answer-session/`: a CLI that stays running and answers one question after another.

pub mod stdin_json_session;

use futures_util::future::BoxFuture;

use crate::SharedAnswer;
use crate::process::NodeError;
use stdin_json_session::AnswerSessionError;

/// `AnswerStreamEvent` of `src/main/agent/shared/cli-answer.ts`
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AnswerStreamEvent {
    /// More of the answer.
    Text { text: String },
    /// The agent uses a tool.
    Tool { name: String },
}

/// Is told how an answer comes along.
pub type OnAnswerEvent = Box<dyn FnMut(AnswerStreamEvent) + Send>;

/// `AnswerSession` of `src/main/agent/agent-adapter.ts`
pub trait AnswerSession: Send + Sync {
    /// The CLI has started, or could not.
    fn ready(&self) -> SharedAnswer<Result<(), NodeError>>;
    /// The CLI has ended, and its output too.
    fn exited(&self) -> SharedAnswer<()>;
    /// Whether it can still be asked.
    fn is_alive(&self) -> bool;
    /// Whether a question is being answered.
    fn is_busy(&self) -> bool;
    /// `ask(prompt, onEvent)`: the question is on its way when this returns.
    fn ask(
        &self,
        prompt: &str,
        on_event: Option<OnAnswerEvent>,
    ) -> BoxFuture<'static, Result<String, AnswerSessionError>>;
    /// Ends the CLI, and the question it was answering.
    fn dispose(&self);
}
