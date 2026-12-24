//! Why the server agents connect to did not start.

use std::fmt::Display;
use std::sync::{Mutex, PoisonError};

/// The app goes on without its server, and the check of the connection shows this text. The app has one.
#[derive(Debug, Default)]
pub struct McpServerStartFailure(Mutex<Option<String>>);

impl McpServerStartFailure {
    /// `recordMcpServerStartFailure(error)`
    pub fn record(&self, error: &dyn Display) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(error.to_string());
    }

    /// `mcpServerStartFailure()`: `None` when it started, or nobody asked it to.
    #[must_use]
    pub fn get(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}
