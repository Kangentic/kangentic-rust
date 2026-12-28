//! The usage counts, in the form the Umami server takes them.

use std::sync::{Arc, Mutex, PoisonError};

use indexmap::IndexMap;
use kangentic_shared_types::Number;
use serde::Serialize;

use crate::js;
use crate::outside::{Clock, Platform};

pub const UMAMI_DESKTOP_WEBSITE_ID: &str = "7c1d6b0e-3f5a-4e2b-9a61-2d8c4f0b9e37";
pub const UMAMI_DEFAULT_URL: &str = "https://analytics.kangentic.com";
pub const UMAMI_DESKTOP_HOSTNAME: &str = "desktop.kangentic.com";
/// How many events wait for the client id. A later one is dropped.
pub const UMAMI_QUEUE_LIMIT: usize = 50;

/// One value of an event.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum PropValue {
    Text(String),
    Number(Number),
    Boolean(bool),
}

impl From<&str> for PropValue {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for PropValue {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<Number> for PropValue {
    fn from(number: Number) -> Self {
        Self::Number(number)
    }
}

impl From<bool> for PropValue {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}

/// What an event says beside its name, in order.
pub type UmamiProps = IndexMap<String, PropValue>;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UmamiPayload {
    pub website: &'static str,
    pub hostname: &'static str,
    pub url: String,
    pub title: String,
    pub language: String,
    pub id: String,
    /// A payload without one is a page view.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<UmamiProps>,
}

/// The whole message.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UmamiSendBody {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub payload: UmamiPayload,
}

impl UmamiSendBody {
    const fn new(payload: UmamiPayload) -> Self {
        Self {
            kind: "event",
            payload,
        }
    }
}

/// Who sends, known once the client id is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UmamiContext {
    pub client_id: String,
    pub version: String,
    pub language: String,
}

/// The server's address, from the value of `KANGENTIC_UMAMI_URL`.
#[must_use]
pub fn resolve_umami_url(override_url: Option<&str>) -> String {
    let url = override_url.map(js::trim).filter(|url| !url.is_empty());
    url.unwrap_or(UMAMI_DEFAULT_URL)
        .trim_end_matches('/')
        .to_owned()
}

/// A browser's name for this computer, which the server reads the system from.
#[must_use]
pub fn build_umami_user_agent(platform: Platform, arch: &str, chrome_version: &str) -> String {
    let system = match (platform, arch) {
        (Platform::Windows, "arm64") => "Windows NT 10.0; ARM64",
        (Platform::Windows, _) => "Windows NT 10.0; Win64; x64",
        (Platform::MacOs, _) => "Macintosh; Intel Mac OS X 10_15_7",
        (Platform::Linux, "arm64") => "X11; Linux aarch64",
        (Platform::Linux, _) => "X11; Linux x86_64",
    };
    format!(
        "Mozilla/5.0 ({system}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{chrome_version} Safari/537.36"
    )
}

/// A page view when there is no `name`, and an event otherwise. `clientId` never goes in the data.
#[must_use]
pub fn build_umami_payload(
    context: &UmamiContext,
    name: Option<&str>,
    props: Option<&UmamiProps>,
) -> UmamiPayload {
    let data = name.and(props).map(|props| {
        let members = props.iter().filter(|(key, _)| *key != "clientId");
        members
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<UmamiProps>()
    });
    UmamiPayload {
        website: UMAMI_DESKTOP_WEBSITE_ID,
        hostname: UMAMI_DESKTOP_HOSTNAME,
        url: format!("/{}", context.version),
        title: context.version.clone(),
        language: context.language.clone(),
        id: context.client_id.clone(),
        name: name.map(str::to_owned),
        data: data.filter(|data| !data.is_empty()),
    }
}

/// The hour a time is in, such as `2026-01-01T23`.
#[must_use]
pub fn hour_key(moment: i64) -> String {
    let mut time = js::iso_time(moment);
    time.truncate(13);
    time
}

/// Whether an event at `moment` needs a page view before it. The server counts a visit by the hour.
#[must_use]
pub fn needs_page_view(last_page_view_hour: Option<&str>, moment: i64) -> bool {
    last_page_view_hour != Some(hour_key(moment).as_str())
}

/// Takes each message, in order.
pub type SendUmamiBody = Box<dyn Fn(UmamiSendBody) + Send + Sync>;

/// Holds events until it knows who sends, and adds a page view to the first of each hour.
pub struct UmamiClient {
    send: SendUmamiBody,
    clock: Arc<dyn Clock>,
    queue_limit: usize,
    state: Mutex<ClientState>,
}

#[derive(Default)]
struct ClientState {
    context: Option<UmamiContext>,
    pending: Vec<(String, Option<UmamiProps>)>,
    last_page_view_hour: Option<String>,
}

impl UmamiClient {
    #[must_use]
    pub fn new(send: SendUmamiBody, clock: Arc<dyn Clock>) -> Self {
        Self::with_queue_limit(send, clock, UMAMI_QUEUE_LIMIT)
    }

    #[must_use]
    pub fn with_queue_limit(
        send: SendUmamiBody,
        clock: Arc<dyn Clock>,
        queue_limit: usize,
    ) -> Self {
        Self {
            send,
            clock,
            queue_limit,
            state: Mutex::default(),
        }
    }

    pub fn track(&self, name: &str, props: Option<UmamiProps>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.context.is_some() {
            self.send_event(&mut state, name, props.as_ref());
        } else if state.pending.len() < self.queue_limit {
            state.pending.push((name.to_owned(), props));
        }
    }

    /// Says who sends, and sends what waited.
    pub fn start(&self, context: UmamiContext) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.context = Some(context);
        for (name, props) in std::mem::take(&mut state.pending) {
            self.send_event(&mut state, &name, props.as_ref());
        }
    }

    /// Runs under the lock, so two events cannot swap places or both bring the hour's page view.
    fn send_event(&self, state: &mut ClientState, name: &str, props: Option<&UmamiProps>) {
        let Some(context) = &state.context else {
            return;
        };
        let moment = self.clock.now();
        if needs_page_view(state.last_page_view_hour.as_deref(), moment) {
            state.last_page_view_hour = Some(hour_key(moment));
            (self.send)(UmamiSendBody::new(build_umami_payload(context, None, None)));
        }
        (self.send)(UmamiSendBody::new(build_umami_payload(
            context,
            Some(name),
            props,
        )));
    }
}

/// The request that would carry one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UmamiRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: String,
}

impl UmamiRequest {
    /// `None` for a body that does not serialize, which none does.
    #[must_use]
    pub fn new(server_url: &str, user_agent: &str, body: &UmamiSendBody) -> Option<Self> {
        let body = kangentic_protocol::wire::json_value::to_json_bytes(body).ok()?;
        Some(Self {
            method: "POST",
            url: format!("{server_url}/api/send"),
            headers: vec![
                ("Content-Type", "application/json".to_owned()),
                ("User-Agent", user_agent.to_owned()),
            ],
            body: String::from_utf8(body).ok()?,
        })
    }
}

/// Where the usage counts go. An answer or a failure changes nothing, so none comes back.
pub trait UsageTransport: Send + Sync {
    fn post(&self, request: UmamiRequest);
}

/// Drops every message. The port has no other one, so it cannot send.
#[derive(Debug, Clone, Copy, Default)]
pub struct UsageTransportOff;

impl UsageTransport for UsageTransportOff {
    fn post(&self, _request: UmamiRequest) {}
}
