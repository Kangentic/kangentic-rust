//! What the tests of this crate share.

use serde_json::{Value, json};

use crate::spawn::agent_start_refused::{AgentStartRefusedError, StartRefusal};

pub mod disk;
pub mod text;

/// A refusal as the recordings write it.
pub fn recorded_form(error: &AgentStartRefusedError) -> Value {
    let shim = match &error.refusal {
        StartRefusal::BatchShimUnresolved { detail, refused_for } => {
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
