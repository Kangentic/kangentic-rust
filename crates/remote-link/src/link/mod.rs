//! This computer's end of the link.

use std::time::Duration;

use crate::protocol::messages::PortMessage;

pub mod host_installer;
pub mod host_request_unanswered;
pub mod host_unreachable;
pub mod link_hub;
pub mod port_forward;
pub mod remote_link;
pub mod repeat_safe_request;
pub mod ssh_connection;
pub mod ssh_run;

/// How long the link waits for the answer to a request.
pub const LINK_REQUEST_TIMEOUT: Duration = Duration::from_millis(30_000);

/// What a window's port brings.
#[derive(Debug, Clone, PartialEq)]
pub enum PortInput {
    Message(PortMessage),
    /// The window is gone.
    Closed,
}

pub type PortListener = Box<dyn Fn(PortInput) + Send + Sync>;

/// The channel to one window, which carries terminal traffic past the main process.
///
/// Several links listen to one port, and each hears every message.
pub trait RendererPort: Send + Sync {
    fn post_message(&self, message: PortMessage);

    /// Hear what the window sends from now on. It never calls back inside this call.
    fn listen(&self, listener: PortListener);
}
