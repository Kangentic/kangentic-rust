//! Expo's push service, which passes a message on to Google's or Apple's.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::wake_channel::{Sending, WakeChannel, WakeMessage, WakeResult};
use kangentic_analytics::js;
use kangentic_analytics::outside::BoxError;

pub const EXPO_PUSH_ENDPOINT: &str = "https://exp.host/--/api/v2/push/send";
const NETWORK_RETRY_DELAY: Duration = Duration::from_secs(5);

/// The request, ready to send as it is. There is no `Debug`, because the body names the phone's token.
#[derive(Clone, PartialEq, Eq)]
pub struct ExpoRequest {
    pub url: &'static str,
    pub method: &'static str,
    pub headers: [(&'static str, &'static str); 2],
    pub body: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExpoResponse {
    pub status: u16,
    /// `None` when the body is not JSON.
    pub json: Option<Value>,
}

pub type Posting = Pin<Box<dyn Future<Output = Result<ExpoResponse, BoxError>> + Send>>;

/// What posts the request. The error is the network's.
pub trait ExpoPost: Send + Sync {
    fn post(&self, request: ExpoRequest) -> Posting;
}

/// The port sends nothing. This drops every message and answers as the service does for one it took, so
/// that the rest of the app goes on as it would.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExpoPostOff;

impl ExpoPost for ExpoPostOff {
    fn post(&self, _request: ExpoRequest) -> Posting {
        let json = Some(json!({ "data": { "status": "ok" } }));
        Box::pin(async { Ok(ExpoResponse { status: 200, json }) })
    }
}

fn request(message: &WakeMessage) -> ExpoRequest {
    let body = js::object([
        ("to", Some(message.token.as_str().into())),
        ("title", message.title.as_deref().map(Value::from)),
        ("body", message.body.as_deref().map(Value::from)),
        (
            "data",
            Some(json!({ message.data_key.as_str(): message.blob })),
        ),
        ("priority", Some(message.priority.as_str().into())),
        (
            "mutableContent",
            message.mutable_content.then(|| true.into()),
        ),
        (
            "contentAvailable",
            message.content_available.then(|| true.into()),
        ),
    ]);
    ExpoRequest {
        url: EXPO_PUSH_ENDPOINT,
        method: "POST",
        headers: [
            ("content-type", "application/json"),
            ("accept", "application/json"),
        ],
        body: body.to_string(),
    }
}

/// The service answers one message with a ticket, alone or in a list.
fn ticket(json: Option<&Value>) -> &Value {
    let data = json
        .and_then(|json| json.get("data"))
        .unwrap_or(&Value::Null);
    match data {
        Value::Array(tickets) => tickets.first().unwrap_or(&Value::Null),
        ticket => ticket,
    }
}

fn result_of(response: &ExpoResponse) -> WakeResult {
    let ticket = ticket(response.json.as_ref());
    let error = ticket.pointer("/details/error").and_then(Value::as_str);
    if error == Some("DeviceNotRegistered") {
        return WakeResult::DeviceNotRegistered;
    }
    if !(200..300).contains(&response.status) {
        return WakeResult::SendFailed {
            detail: format!("Expo push API responded {}", response.status),
        };
    }
    if js::text_member(ticket, "status") == Some("error") {
        let detail = js::text_member(ticket, "message")
            .or(error)
            .unwrap_or("Expo push ticket reported an error");
        return WakeResult::SendFailed {
            detail: detail.to_owned(),
        };
    }
    WakeResult::Delivered
}

/// Sends through Expo. A failure of the network is tried once more, five seconds later.
pub struct ExpoWakeChannel {
    post: Arc<dyn ExpoPost>,
}

impl ExpoWakeChannel {
    #[must_use]
    pub fn new(post: Arc<dyn ExpoPost>) -> Self {
        Self { post }
    }
}

impl WakeChannel for ExpoWakeChannel {
    fn send(&self, message: WakeMessage) -> Sending {
        let request = request(&message);
        let first = self.post.post(request.clone());
        let post = Arc::clone(&self.post);
        Box::pin(async move {
            let response = match first.await {
                Ok(response) => response,
                Err(_) => {
                    tokio::time::sleep(NETWORK_RETRY_DELAY).await;
                    match post.post(request).await {
                        Ok(response) => response,
                        Err(error) => {
                            return Ok(WakeResult::SendFailed {
                                detail: error.to_string(),
                            });
                        }
                    }
                }
            };
            Ok(result_of(&response))
        })
    }
}
