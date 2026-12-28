//! What the second half of Claude, Kilo and Ollama share.

pub mod adapter;

use std::sync::{Mutex, MutexGuard, PoisonError};

use kangentic_agent_common::agent::cli_print::{in_current_chat, parse_json_line};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use serde_json::{Map, Value};
use tokio::task::JoinHandle;

/// The value behind a lock. A panic elsewhere leaves it whole, because nothing here panics halfway a change.
pub fn held<T>(state: &Mutex<T>) -> MutexGuard<'_, T> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Does work that waits for the disk on a thread for that.
pub async fn blocking<Answer: Send + 'static>(
    work: impl FnOnce() -> Answer + Send + 'static,
) -> Answer {
    answer_of(tokio::task::spawn_blocking(work)).await
}

/// Work that goes on when its caller stops waiting, as a promise does. It starts at once, for the chat of the caller.
pub fn going_on<Answer: Send + 'static>(
    work: impl Future<Output = Answer> + Send + 'static,
) -> impl Future<Output = Answer> + Send + 'static {
    answer_of(tokio::spawn(in_current_chat(work)))
}

async fn answer_of<Answer>(work: JoinHandle<Answer>) -> Answer {
    match work.await {
        Ok(answer) => answer,
        // The runtime ends before the work did, and with it this wait.
        Err(failure) if failure.is_cancelled() => std::future::pending().await,
        Err(failure) => std::panic::resume_unwind(failure.into_panic()),
    }
}

/// Whether JavaScript counts the value as true.
pub fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// `JSON.parse(line)` for a line that holds an object. [`parse_json_line`] alone also takes a line that starts with a
/// space JSON does not know, such as a byte order mark.
pub fn json_object(line: &str) -> Option<Map<String, Value>> {
    let without_json_spaces = line.trim_matches([' ', '\t', '\r', '\n']);
    (js::trim(line) == without_json_spaces)
        .then(|| parse_json_line(line))
        .flatten()
}

/// A pattern of the original, made once.
#[macro_export]
macro_rules! pattern {
    ($name:ident, $source:expr) => {
        $crate::pattern!($name, $source, "");
    };
    ($name:ident, $source:expr, $flags:expr) => {
        static $name: std::sync::LazyLock<$crate::claude_kilo_ollama::Pattern> =
            std::sync::LazyLock::new(|| $crate::claude_kilo_ollama::Pattern::new($source, $flags));
    };
}
pub use crate::pattern;

/// What [`pattern`] makes.
pub type Pattern = JsRegex;
