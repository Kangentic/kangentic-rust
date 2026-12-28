//! What the tests of this crate share.

use kangentic_port_fixtures::Case;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::spawn::agent_start_refused::{AgentStartRefusedError, StartRefusal};

pub mod clock;
pub mod disk;
pub mod failures;
pub mod host;
pub mod log;
pub mod main_thread;
pub mod pty;
pub mod reports;
pub mod rows;
pub mod spawn_flow;
pub mod text;
pub mod wsl_hooks;

/// A refusal as the recordings write it.
pub fn recorded_form(error: &AgentStartRefusedError) -> Value {
    let shim = match &error.refusal {
        StartRefusal::BatchShimUnresolved {
            detail,
            refused_for,
        } => {
            json!({ "refusedFor": refused_for, "detail": detail })
        }
        _ => Value::Null,
    };
    json!({
        "name": error.name(),
        "message": error.to_string(),
        "reason": error.reason(),
        "agentName": error.agent_name,
        "shim": shim,
    })
}

/// The steps of a recorded story, which is the case's only argument. A step is written `['name', ...values]`,
/// and `Step` is an enum with a variant for each name.
pub fn steps<Step: DeserializeOwned>(case: &Case) -> Vec<Step> {
    steps_at(case, 0)
}

/// [`steps`], for a story that is another argument.
pub fn steps_at<Step: DeserializeOwned>(case: &Case, index: usize) -> Vec<Step> {
    read_steps(case.argument(index))
}

/// The same, of steps that are part of something else.
pub fn read_steps<Step: DeserializeOwned>(recorded: Vec<Vec<Value>>) -> Vec<Step> {
    let recorded: Vec<(String, Vec<Value>)> = recorded
        .into_iter()
        .map(|mut step| {
            let values = step.split_off(1);
            (step[0].as_str().unwrap().to_owned(), values)
        })
        .collect();
    let step = |(name, mut values): (String, Vec<Value>)| {
        let step = match values.len() {
            0 => json!(name),
            1 => json!({ name: values.remove(0) }),
            _ => json!({ name: values }),
        };
        serde_json::from_value(step).unwrap()
    };
    recorded.into_iter().map(step).collect()
}
