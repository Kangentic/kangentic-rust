//! What carries a sealed message to a phone that is not connected.

use std::pin::Pin;

use kangentic_protocol::crypto::push::{PUSH_CLEAR_DATA_KEY, PUSH_ENVELOPE_DATA_KEY};

use kangentic_analytics::outside::BoxError;
use kangentic_analytics::words;

/// Which of the two sealed messages this is. The phone finds it under this key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataKey {
    Envelope,
    Clear,
}

impl DataKey {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Envelope => PUSH_ENVELOPE_DATA_KEY,
            Self::Clear => PUSH_CLEAR_DATA_KEY,
        }
    }
}

words! {
    WakePriority {
        High = "high",
        Normal = "normal",
    }
}

/// One message to one phone. The service in between sees all of it but what is in `blob`.
///
/// There is no `Debug`, because the token is the phone's address.
#[derive(Clone, PartialEq, Eq)]
pub struct WakeMessage {
    /// The phone's address at the service.
    pub token: String,
    pub title: Option<String>,
    pub body: Option<String>,
    pub blob: String,
    pub data_key: DataKey,
    pub priority: WakePriority,
    /// Lets an iPhone open the blob before it shows the notification.
    pub mutable_content: bool,
    /// Wakes an iPhone's app without showing anything.
    pub content_available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WakeResult {
    Delivered,
    /// The phone no longer has the app, or took back its permission.
    DeviceNotRegistered,
    /// The detail can quote the phone's token.
    SendFailed {
        detail: String,
    },
}

pub type Sending = Pin<Box<dyn Future<Output = Result<WakeResult, BoxError>> + Send>>;

pub trait WakeChannel: Send + Sync {
    fn send(&self, message: WakeMessage) -> Sending;
}
