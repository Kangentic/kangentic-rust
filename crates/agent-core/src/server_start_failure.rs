//! Why the server agents connect to did not start.

use std::net::IpAddr;
use std::sync::Mutex;

use kangentic_mcp_server::StartError;
use kangentic_remote_link::node_error::listen_error;

use crate::lock;

/// The app goes on without its server, and the check of the connection shows this text. The app has one.
#[derive(Debug, Default)]
pub struct McpServerStartFailure(Mutex<Option<String>>);

impl McpServerStartFailure {
    /// `recordMcpServerStartFailure(error)`
    pub fn record(&self, error: &StartError) {
        *lock(&self.0) = Some(text_of(error));
    }

    /// `mcpServerStartFailure()`: `None` when it started, or nobody asked it to.
    #[must_use]
    pub fn get(&self) -> Option<String> {
        lock(&self.0).clone()
    }
}

/// The error as Node words it.
fn text_of(error: &StartError) -> String {
    match error {
        // Node listens on `::` when it is given no address.
        StartError::Listen { address, source } if address.is_empty() => {
            listen_error(source, "::").to_string()
        }
        StartError::Listen { address, source } if address.parse::<IpAddr>().is_ok() => {
            listen_error(source, address).to_string()
        }
        // A name that leads to no address of this computer.
        StartError::Listen { address, .. } | StartError::UnknownAddress(address) => {
            format!("getaddrinfo ENOTFOUND {address}")
        }
        StartError::Token(_) => error.to_string(),
    }
}
