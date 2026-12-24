//! An agent started while its worktree's setup script still runs, until the task's own start takes it over.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics_push::analytics::caught::Caught;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::short;

/// How long a task's start waits for an early agent to take input.
pub const EARLY_AGENT_INPUT_READY_BUDGET: Duration = Duration::from_secs(15);

/// What may differ between two launches that are otherwise the same one.
const LEFT_OUT_OF_THE_LAUNCH_KEY: [&str; 3] = ["prompt", "mcpServerToken", "taskId"];

/// Names a launch by all its options but three, so that an early agent is taken over only when the task's start
/// would have started the same one. An option added later is in the key by itself.
///
/// `options` is an adapter's `SpawnCommandOptions`, which has to write the original's key names.
///
/// # Errors
/// When the options cannot be written as JSON.
pub fn launch_key_of(agent_name: &str, options: &impl Serialize) -> serde_json::Result<String> {
    let mut entries: Vec<(String, Value)> = match serde_json::to_value(options)? {
        Value::Object(members) => members.into_iter().collect(),
        _ => Vec::new(),
    };
    entries.sort_by(|(left, _), (right, _)| left.encode_utf16().cmp(right.encode_utf16()));
    let mut deciding = Map::new();
    deciding.insert("agentName".to_owned(), agent_name.into());
    deciding.extend(
        entries
            .into_iter()
            .filter(|(key, value)| !LEFT_OUT_OF_THE_LAUNCH_KEY.contains(&key.as_str()) && !value.is_null()),
    );
    serde_json::to_string(&deciding)
}

/// Ends an early agent's session.
pub type Teardown = Box<dyn FnOnce() -> LocalBoxFuture<'static, Result<(), Caught>>>;

/// What an early agent was started as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlyAgent {
    pub session_id: String,
    pub task_id: String,
    pub agent_name: String,
    pub agent_session_id: Option<String>,
    pub command: String,
    pub cwd: String,
    /// See [`launch_key_of`].
    pub launch_key: String,
    /// In milliseconds since 1970.
    pub launched_at: i64,
}

/// An early agent, which is either taken over or thrown away, and only once.
pub struct EarlyAgentHandle {
    pub agent: EarlyAgent,
    settled: Cell<bool>,
    teardown: RefCell<Option<Teardown>>,
}

impl fmt::Debug for EarlyAgentHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EarlyAgentHandle")
            .field("agent", &self.agent)
            .field("settled", &self.is_settled())
            .finish_non_exhaustive()
    }
}

impl EarlyAgentHandle {
    #[must_use]
    pub fn new(agent: EarlyAgent, teardown: Teardown) -> Self {
        Self {
            agent,
            settled: Cell::new(false),
            teardown: RefCell::new(Some(teardown)),
        }
    }

    /// Whether it was taken over or thrown away.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.settled.get()
    }

    /// Takes it over. `false` when that is too late.
    #[must_use]
    pub fn mark_adopted(&self) -> bool {
        !self.settled.replace(true)
    }

    /// Ends its session, unless it was taken over. A failure is only logged.
    pub async fn discard(&self) {
        if self.settled.replace(true) {
            return;
        }
        let teardown = self.teardown.take();
        if let Some(teardown) = teardown
            && let Err(error) = teardown().await
        {
            tracing::warn!(
                "[early-agent] Discarding the early agent of task {} failed: {error}",
                short(&self.agent.task_id)
            );
        }
    }
}
