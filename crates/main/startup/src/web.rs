//! What the app asks of a web server by itself.

use serde_json::Value;

/// What a server answered that was asked for JSON.
#[derive(Debug, Clone, PartialEq)]
pub enum JsonAnswer {
    /// The JSON of a status from 200 to 299.
    Json(Value),
    /// Any other status.
    Status(u16),
}
