//! One request to the inspection server of a preview.

use std::error::Error;
use std::io;
use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;
use kangentic_agent_mcp_http::tools::browser_capture_file::CapturePrefix;
use kangentic_devtools::preview::instances::Previews;
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_run_guard::{RunGuard, RunRefused};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use reqwest::Client;
use reqwest::redirect::Policy;
use serde::Serialize;
use serde_json::{Map, Value};
use tokio::time::{Instant, timeout};
use url::form_urlencoded::Serializer;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
const DEFAULT_WAIT_MS: f64 = 30_000.0;
/// The longest a timer of Node runs.
const LONGEST_TIMEOUT_MS: f64 = 2_147_483_647.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

/// An argument of the tool that the server gets too.
#[derive(Debug, Clone, Copy)]
pub(super) enum Sent {
    Given(&'static str),
    /// Sent as `true`, or not at all.
    Flag(&'static str),
}

/// How long the server may be silent.
#[derive(Debug, Clone, Copy)]
pub(super) enum Wait {
    Up(Duration),
    /// A second more than the caller lets the server wait for the page.
    AsLongAsAsked,
}

/// What a tool asks the server.
#[derive(Debug)]
pub(super) struct Request {
    method: Method,
    path: &'static str,
    sends: &'static [Sent],
    /// The argument without which nothing is sent along.
    only_with: Option<&'static str>,
    wait: Wait,
    /// The answer is a screenshot, and a copy of it gets this name.
    pub picture: Option<CapturePrefix>,
}

impl Request {
    /// Its arguments go into the address.
    pub fn get(path: &'static str, sends: &'static [Sent]) -> Self {
        Self {
            method: Method::Get,
            path,
            sends,
            only_with: None,
            wait: Wait::Up(DEFAULT_TIMEOUT),
            picture: None,
        }
    }

    /// Its arguments go into the body.
    pub fn post(path: &'static str, sends: &'static [Sent]) -> Self {
        Self {
            method: Method::Post,
            ..Self::get(path, sends)
        }
    }

    pub fn only_with(self, argument: &'static str) -> Self {
        Self {
            only_with: Some(argument),
            ..self
        }
    }

    pub fn wait(self, wait: Wait) -> Self {
        Self { wait, ..self }
    }

    pub fn picture(self, prefix: CapturePrefix) -> Self {
        Self {
            picture: Some(prefix),
            ..self
        }
    }

    fn sent(&self, arguments: &Map<String, Value>) -> Map<String, Value> {
        let sent = self.sends.iter().filter_map(|sent| match *sent {
            Sent::Given(name) => Some((name.to_owned(), arguments.get(name)?.clone())),
            Sent::Flag(name) => (arguments.get(name) == Some(&Value::Bool(true)))
                .then(|| (name.to_owned(), "true".into())),
        });
        sent.collect()
    }

    /// The address and the body.
    pub fn written(&self, arguments: &Map<String, Value>) -> (String, Option<String>) {
        let sent = self.sent(arguments);
        if self.method == Method::Post {
            return (
                self.path.to_owned(),
                Some(js::stringify(&Value::Object(sent))),
            );
        }
        let is_missing =
            |name| matches!(arguments.get(name).and_then(Value::as_str), None | Some(""));
        if self.sends.is_empty() || self.only_with.is_some_and(is_missing) {
            return (self.path.to_owned(), None);
        }
        let mut query = Serializer::new(String::new());
        for (name, value) in js::in_property_order(&sent) {
            match value {
                Value::String(text) => query.append_pair(name, text),
                value => query.append_pair(name, &js::stringify(value)),
            };
        }
        (format!("{}?{}", self.path, query.finish()), None)
    }

    pub fn timeout_ms(&self, arguments: &Map<String, Value>) -> f64 {
        match self.wait {
            Wait::Up(time) => time.as_millis() as f64,
            Wait::AsLongAsAsked => {
                let asked = arguments.get("timeoutMs").and_then(Value::as_f64);
                asked.unwrap_or(DEFAULT_WAIT_MS) + 1000.0
            }
        }
    }
}

/// What goes to a server.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub port: String,
    pub method: Method,
    /// The path, with the arguments of a GET.
    pub path: String,
    /// JSON.
    pub body: Option<String>,
    /// How long the server may be silent.
    pub timeout: Duration,
}

/// What a server answered, whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Why a server gave no whole answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoReply {
    /// It was silent for too long.
    Timeout,
    /// It was not reached, or gave no answer.
    Request(String),
    /// Its answer broke off.
    Response(String),
}

/// The inspection servers of the previews on this computer.
#[async_trait]
pub trait BridgeServers: Send + Sync {
    /// # Errors
    /// When there is no whole answer.
    async fn ask(&self, asked: Asked) -> Result<Reply, NoReply>;
}

/// Why a tool has no answer to give.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub(super) struct BridgeError {
    pub kind: String,
    pub detail: String,
}

impl BridgeError {
    fn new(kind: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            detail: detail.into(),
        }
    }
}

/// How long each part of a call took.
#[derive(Debug, Clone, Copy, Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
#[serde(rename_all = "camelCase")]
pub(super) struct Timing {
    pub resolve_ms: Number,
    pub bridge_round_trip_ms: Number,
    pub parse_ms: Number,
    pub total_ms: Number,
}

#[derive(Debug, Clone)]
pub(super) struct Answered {
    pub result: Result<Value, BridgeError>,
    pub timing: Timing,
}

/// The way from a call to the preview it is about.
pub(super) struct Bridge<'call> {
    pub previews: &'call Previews,
    pub servers: &'call dyn BridgeServers,
    pub guard: &'call RunGuard,
    pub project_path: &'call str,
}

fn milliseconds(time: Duration) -> Number {
    Number::from(time.as_secs_f64() * 1000.0)
}

impl Bridge<'_> {
    pub async fn call(&self, request: &Request, arguments: &Map<String, Value>) -> Answered {
        let started = Instant::now();
        let port = self
            .resolve(arguments.get("instanceId").and_then(Value::as_str))
            .await;
        let resolved = started.elapsed();
        let port = match port {
            Ok(port) => port,
            Err(error) => {
                return Answered {
                    result: Err(error),
                    timing: Timing {
                        resolve_ms: milliseconds(resolved),
                        bridge_round_trip_ms: milliseconds(Duration::ZERO),
                        parse_ms: milliseconds(Duration::ZERO),
                        total_ms: milliseconds(resolved),
                    },
                };
            }
        };
        let (path, body) = request.written(arguments);
        let timeout_ms = request.timeout_ms(arguments);
        let asked_at = Instant::now();
        let reply = self
            .servers
            .ask(Asked {
                port,
                method: request.method,
                path,
                body,
                timeout: Duration::from_secs_f64(
                    timeout_ms.clamp(1.0, LONGEST_TIMEOUT_MS) / 1000.0,
                ),
            })
            .await;
        let round_trip = asked_at.elapsed();
        let read_at = Instant::now();
        let is_whole = reply.is_ok();
        let result = match reply {
            Ok(reply) => read(&reply),
            Err(NoReply::Timeout) => {
                let detail = format!("No response within {}ms.", Number::from(timeout_ms));
                Err(BridgeError::new("timeout", detail))
            }
            Err(NoReply::Request(detail)) => Err(BridgeError::new("request-error", detail)),
            Err(NoReply::Response(detail)) => Err(BridgeError::new("response-error", detail)),
        };
        let parsed = if is_whole {
            read_at.elapsed()
        } else {
            Duration::ZERO
        };
        Answered {
            result,
            timing: Timing {
                resolve_ms: milliseconds(resolved),
                bridge_round_trip_ms: milliseconds(round_trip),
                parse_ms: milliseconds(parsed),
                total_ms: milliseconds(started.elapsed()),
            },
        }
    }

    /// The port of the preview at `instance`, or of the only one that answers in the project.
    async fn resolve(&self, instance: Option<&str>) -> Result<String, BridgeError> {
        if let Some(instance) = instance.filter(|instance| !instance.is_empty()) {
            let (lockfiles, root) = (self.previews.lockfiles.clone(), instance.to_owned());
            let guard = self.guard.clone();
            let looked = tokio::task::spawn_blocking(move || {
                // Before anything is read there. An agent could click and type in the app its owner works in.
                guard.check_project(Path::new(&root))?;
                let found = lockfiles.read(&root).map(|lockfile| {
                    let is_alive = lockfiles.is_alive(&lockfile);
                    (lockfile, is_alive)
                });
                Ok::<_, RunRefused>(found)
            });
            let found = match looked.await {
                Ok(Ok(found)) => found,
                Ok(Err(refused)) => {
                    return Err(BridgeError::new("instance-refused", refused.to_string()));
                }
                Err(_) => None,
            };
            return match found {
                None => Err(BridgeError::new(
                    "no-lockfile",
                    format!("No preview lockfile found at {instance}/.kangentic/preview.lock."),
                )),
                Some((lockfile, false)) => Err(BridgeError::new(
                    "stale-lockfile",
                    format!(
                        "Lockfile at {instance} references PID {} which is no longer running.",
                        lockfile.pid
                    ),
                )),
                Some((lockfile, true)) => Ok(lockfile.port.to_string()),
            };
        }
        let project_path = self.project_path;
        let responding = self.previews.responding(project_path).await;
        match responding.as_slice() {
            [] => Err(BridgeError::new(
                "no-instance",
                format!(
                    "No responding preview instance in {project_path}. Make sure a kangentic dev session is \
                    running and `developer.previewInspectionServer` is on. For a preview in another project or \
                    outside its worktrees folder, pass instanceId (kangentic_devtools_list_instances lists \
                    every one)."
                ),
            )),
            [only] => Ok(only.port.to_string()),
            several => {
                let roots: Vec<_> = several
                    .iter()
                    .map(|found| found.project_root.as_str())
                    .collect();
                Err(BridgeError::new(
                    "multiple-instances",
                    format!(
                        "{} responding instances found. Pass instanceId (worktreePath) to disambiguate. \
                        Candidates: {}.",
                        several.len(),
                        roots.join(", ")
                    ),
                ))
            }
        }
    }
}

/// `String(value)`
pub(super) fn in_words(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Object(_) => "[object Object]".to_owned(),
        Value::Array(items) => {
            let word = |item: &Value| {
                if item.is_null() {
                    String::new()
                } else {
                    in_words(item)
                }
            };
            items.iter().map(word).collect::<Vec<_>>().join(",")
        }
        value => js::stringify(value),
    }
}

/// The answer of a server. One that is no JSON is the text itself.
fn read(reply: &Reply) -> Result<Value, BridgeError> {
    let raw = String::from_utf8_lossy(&reply.body);
    let parsed = if js::trim(&raw).is_empty() {
        Value::Null
    } else {
        parse_json(&raw).unwrap_or_else(|_| Value::String(raw.clone().into_owned()))
    };
    if reply.status < 400 {
        return Ok(parsed);
    }
    let error = parsed.as_object().and_then(|members| members.get("error"));
    let of_error = |name| {
        let value = error.and_then(|error| error.get(name));
        value.filter(|value| !value.is_null()).map(in_words)
    };
    Err(BridgeError {
        kind: of_error("kind").unwrap_or_else(|| format!("http-{}", reply.status)),
        detail: of_error("detail").unwrap_or_else(|| raw.into_owned()),
    })
}

/// The servers, over HTTP.
#[derive(Clone)]
pub struct LocalBridgeServers {
    client: Client,
}

impl LocalBridgeServers {
    /// # Errors
    /// When the system gives no client for HTTP.
    pub fn new() -> Result<Self, reqwest::Error> {
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .build()?;
        Ok(Self { client })
    }
}

/// The words Node has for a request that failed.
fn in_node_words(error: &reqwest::Error, address: &str) -> String {
    let mut cause: Option<&(dyn Error + 'static)> = Some(error);
    while let Some(error) = cause {
        if let Some(error) = error.downcast_ref::<io::Error>() {
            match error.kind() {
                io::ErrorKind::ConnectionRefused => {
                    return format!("connect ECONNREFUSED {address}");
                }
                io::ErrorKind::ConnectionReset => return "read ECONNRESET".to_owned(),
                _ => {}
            }
        }
        cause = error.source();
    }
    // What Node says of a server that ends the connection without an answer.
    if error.is_connect() {
        error.to_string()
    } else {
        "socket hang up".to_owned()
    }
}

#[async_trait]
impl BridgeServers for LocalBridgeServers {
    async fn ask(&self, asked: Asked) -> Result<Reply, NoReply> {
        // Node's `timeout` is about silence, not about the whole answer.
        let silence = asked.timeout;
        let address = format!("127.0.0.1:{}", asked.port);
        let url = format!("http://{address}{}", asked.path);
        let request = match asked.method {
            Method::Get => self.client.get(url),
            Method::Post => self.client.post(url),
        };
        let request = match asked.body {
            Some(body) => request
                .header("Content-Type", "application/json")
                .body(body),
            None => request,
        };
        let sent = timeout(silence, request.send()).await;
        let mut response = sent
            .map_err(|_| NoReply::Timeout)?
            .map_err(|error| NoReply::Request(in_node_words(&error, &address)))?;
        let status = response.status().as_u16();
        let mut body = Vec::new();
        loop {
            let part = timeout(silence, response.chunk()).await;
            match part.map_err(|_| NoReply::Timeout)? {
                Ok(Some(part)) => body.extend_from_slice(&part),
                Ok(None) => return Ok(Reply { status, body }),
                // Node says only this of an answer that broke off.
                Err(_) => return Err(NoReply::Response("aborted".to_owned())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn written(request: &Request, arguments: Value) -> (String, Option<String>) {
        request.written(arguments.as_object().unwrap())
    }

    #[test]
    fn puts_the_arguments_of_a_get_in_the_address() {
        let request = Request::get("/dom", &[Sent::Given("selector"), Sent::Flag("includeBox")]);
        let path = |arguments| written(&request, arguments).0;
        assert_eq!(
            path(
                json!({ "selector": "[data-id=\"a b\"] > é*~", "includeBox": true, "instanceId": "x" })
            ),
            "/dom?selector=%5Bdata-id%3D%22a+b%22%5D+%3E+%C3%A9*%7E&includeBox=true"
        );
        assert_eq!(
            path(json!({ "selector": "a", "includeBox": false })),
            "/dom?selector=a"
        );
        assert_eq!(path(json!({})), "/dom?");
        assert_eq!(
            written(&Request::get("/pty-pipeline", &[]), json!({})).0,
            "/pty-pipeline"
        );
    }

    #[test]
    fn asks_for_a_launch_only_with_one() {
        let request = Request::get("/lag", &[Sent::Given("launch"), Sent::Given("limit")])
            .only_with("launch");
        let path = |arguments| written(&request, arguments).0;
        assert_eq!(path(json!({ "limit": 5 })), "/lag");
        assert_eq!(path(json!({ "launch": "", "limit": 5 })), "/lag");
        assert_eq!(
            path(json!({ "launch": "previous", "limit": 5 })),
            "/lag?launch=previous&limit=5"
        );
    }

    #[test]
    fn puts_the_arguments_of_a_post_in_the_body() {
        let request = Request::post("/click", &[Sent::Given("x"), Sent::Given("button")]);
        let (path, body) = written(
            &request,
            json!({ "button": "left", "x": 1.5, "instanceId": "x" }),
        );
        assert_eq!(path, "/click");
        assert_eq!(body.unwrap(), r#"{"x":1.5,"button":"left"}"#);
        assert_eq!(written(&request, json!({})).1.unwrap(), "{}");
    }

    #[test]
    fn reads_an_answer_as_the_original_does() {
        let read = |status, body: &str| {
            read(&Reply {
                status,
                body: body.as_bytes().to_vec(),
            })
        };
        assert_eq!(read(200, r#"{"a":1}"#), Ok(json!({ "a": 1 })));
        assert_eq!(read(200, " \n"), Ok(Value::Null));
        assert_eq!(read(200, "not json"), Ok(json!("not json")));
        // A text that was cut inside an emoji.
        assert_eq!(
            read(200, r#"{"a":"\ud83d"}"#),
            Ok(json!({ "a": "\u{FFFD}" }))
        );
        let failed = |kind: &str, detail: &str| Err(BridgeError::new(kind, detail));
        assert_eq!(
            read(
                403,
                r#"{"error":{"kind":"unsafe-disabled","detail":"Off."}}"#
            ),
            failed("unsafe-disabled", "Off.")
        );
        assert_eq!(
            read(404, r#"{"error":{}}"#),
            failed("http-404", r#"{"error":{}}"#)
        );
        assert_eq!(
            read(400, r#"{"error":null}"#),
            failed("http-400", r#"{"error":null}"#)
        );
        assert_eq!(
            read(400, r#"{"error":"bad"}"#),
            failed("http-400", r#"{"error":"bad"}"#)
        );
        assert_eq!(
            read(500, r#"["error"]"#),
            failed("http-500", r#"["error"]"#)
        );
        assert_eq!(read(502, "Bad gateway"), failed("http-502", "Bad gateway"));
        assert_eq!(read(500, ""), failed("http-500", ""));
        let in_words = r#"{"error":{"kind":7,"detail":["a",null,{}]}}"#;
        assert_eq!(read(500, in_words), failed("7", "a,,[object Object]"));
    }
}
