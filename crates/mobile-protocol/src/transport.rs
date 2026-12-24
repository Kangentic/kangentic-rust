//! What carries frames between the desktop and the phone.
//!
//! It moves bytes that are sealed already, or a handshake's own, and knows nothing about what is in them.
//! The relay is one, and a direct connection could take its place with nothing above it changing.

use std::error::Error;
use std::pin::Pin;

wire_enum! {
    TransportState {
        Idle = "idle",
        Connecting = "connecting",
        Connected = "connected",
        Reconnecting = "reconnecting",
        Closed = "closed",
    }
}

/// Stops a listener.
pub type Unsubscribe = Box<dyn FnOnce() + Send>;
pub type TransportError = Box<dyn Error + Send + Sync>;
pub type Connecting<'a> = Pin<Box<dyn Future<Output = Result<(), TransportError>> + Send + 'a>>;
pub type FrameListener = Box<dyn Fn(&[u8]) + Send + Sync>;
pub type StateListener = Box<dyn Fn(TransportState) + Send + Sync>;

pub trait Transport: Send + Sync {
    fn state(&self) -> TransportState;

    fn connect(&self) -> Connecting<'_>;

    /// Sends one frame.
    ///
    /// # Errors
    /// When the transport is not connected.
    fn send(&self, frame: &[u8]) -> Result<(), TransportError>;

    /// Ends the connection at once. A second call does nothing.
    fn close(&self);

    fn on_frame(&self, listener: FrameListener) -> Unsubscribe;

    fn on_state_change(&self, listener: StateListener) -> Unsubscribe;
}
