//! One WebSocket, as far as the relay client needs it.

use std::sync::Arc;

use url::Url;

use kangentic_analytics::outside::BoxError;

/// What happens on a socket. `Closed` comes last, and an `Error` is always followed by it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketEvent {
    Opened,
    /// A binary message. A text one is nothing the relay sends, and is dropped.
    Frame(Vec<u8>),
    /// The relay asked whether this end is there. The answer went out by itself.
    Ping,
    Error(Option<String>),
    Closed {
        code: u16,
        reason: String,
        was_clean: bool,
    },
}

/// Takes the events of one socket, in order.
pub type SocketEvents = Box<dyn Fn(SocketEvent) + Send + Sync>;

/// Why an address is none a WebSocket can have, in the words of Node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    #[error("expected a ws: or wss: url")]
    Scheme,
    #[error("hash")]
    Fragment,
}

impl AddressError {
    pub const NAME: &'static str = "SyntaxError";
}

/// The client holds its lock when it calls one of these, so none of them may call `on_event` before it
/// returns.
pub trait RelaySocket: Send + Sync {
    /// Queues a binary message.
    fn send(&self, frame: Vec<u8>);

    /// Closes the socket once what is queued went out.
    fn close(&self);

    /// The bytes that are queued and did not go out yet.
    fn buffered_amount(&self) -> usize;
}

/// One way to reach the network.
pub trait WebSocketStack: Send + Sync {
    /// Starts to dial, and returns at once. `on_event` is never called from inside this function, because
    /// the client holds its lock here.
    ///
    /// # Errors
    /// When the address is none a WebSocket can have. What goes wrong later is an event.
    fn dial(&self, url: &Url, on_event: SocketEvents) -> Result<Arc<dyn RelaySocket>, BoxError>;
}
