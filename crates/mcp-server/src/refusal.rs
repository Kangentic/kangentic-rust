//! Who may call, and which requests are turned away. Nothing here reads or writes.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use url::Url;

use crate::javascript::trim;
use crate::protocol::{
    CONNECTION_CLOSED, INVALID_REQUEST, Message, PARSE_ERROR, PROTOCOL_VERSIONS, error_message, read,
};
use crate::server::NetworkConfig;

/// A request without its body.
#[derive(Debug, Clone, Default)]
pub(crate) struct Head {
    pub(crate) method: String,
    /// The path and query as they came, or a whole address.
    pub(crate) target: String,
    /// Names in lower case, in the order they came.
    pub(crate) headers: Vec<(String, String)>,
}

impl Head {
    /// A header as `Headers.get` reads it: every line of that name, joined.
    fn header(&self, name: &str) -> Option<String> {
        let lines: Vec<&str> = self.lines(name).collect();
        (!lines.is_empty()).then(|| lines.join(", "))
    }

    fn lines<'head>(&'head self, name: &'head str) -> impl Iterator<Item = &'head str> {
        self.headers
            .iter()
            .filter(move |(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The token the request presents: a header of its own, or a bearer token.
    pub(crate) fn token(&self) -> Option<String> {
        if let Some(token) = self.header("x-kangentic-token") {
            return Some(token);
        }
        let authorization = self.lines("authorization").next()?;
        let (scheme, rest) = authorization.split_at_checked(6)?;
        let token = trim(rest);
        let is_bearer = scheme.eq_ignore_ascii_case("bearer") && rest.starts_with(is_space);
        (is_bearer && !token.is_empty() && !token.contains(is_space)).then(|| token.to_owned())
    }
}

fn is_space(character: char) -> bool {
    trim(character.encode_utf8(&mut [0; 4])).is_empty()
}

/// Whether two tokens are the same, in a time that does not depend on where they differ.
pub(crate) fn is_same_token(presented: &str, expected: &str) -> bool {
    let (presented, expected) = (presented.as_bytes(), expected.as_bytes());
    let differences = presented
        .iter()
        .zip(expected)
        .fold(0, |found, (left, right)| found | (left ^ right));
    presented.len() == expected.len() && std::hint::black_box(differences) == 0
}

/// Who calls: a project, and the session of the agent Kangentic started, if it is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub project_id: String,
    pub session_id: Option<String>,
}

/// The address of a request makes no sense.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct InvalidUrl;

/// Reads `/mcp/<project>` or `/mcp/<project>/<session>`. `None` is any other path.
pub(crate) fn caller_of(target: &str) -> Result<Option<Caller>, InvalidUrl> {
    let url = Url::parse("http://127.0.0.1")
        .and_then(|base| base.join(target))
        .map_err(|_| InvalidUrl)?;
    Ok(parse_request_path(url.path()))
}

/// The part of [`caller_of`] that reads the path alone.
pub(crate) fn parse_request_path(path: &str) -> Option<Caller> {
    let mut segments = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned);
    if segments.next()? != "mcp" {
        return None;
    }
    Some(Caller {
        project_id: segments.next()?,
        session_id: segments.next(),
    })
}

/// The names this server may be reached by. A website that points its own name here is refused.
pub(crate) fn allowed_hosts(port: u16, network: &NetworkConfig) -> Vec<String> {
    let mut hosts = vec![
        "127.0.0.1".to_owned(),
        format!("127.0.0.1:{port}"),
        "localhost".to_owned(),
        "[::1]".to_owned(),
    ];
    let others = [
        Some(network.bind_address.as_str()),
        network.callback_host.as_deref(),
    ];
    for host in others
        .into_iter()
        .flatten()
        .filter(|host| !host.is_empty() && *host != "127.0.0.1")
    {
        let host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_owned()
        };
        hosts.extend([host.clone(), format!("{host}:{port}")]);
    }
    hosts
}

/// A request that gets no answer from a tool.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// An error with its status, code and words.
    Error(u16, i32, String),
    /// A method this server has nothing for.
    Method,
}

/// What an accepted request asks for.
#[derive(Debug)]
pub(crate) enum Accepted {
    /// Requests to answer.
    Requests(Vec<Message>),
    /// Messages that want no answer.
    Nothing,
    /// A stream for messages from the server, which never sends one.
    Stream,
    /// The end of a session. The server keeps none.
    Goodbye,
}

/// Checks a request in the order the original's library does. `body` is the JSON of a POST.
pub(crate) fn accept(
    head: &Head,
    body: Option<&Value>,
    allowed_hosts: &[String],
) -> Result<Accepted, Refusal> {
    let host = head.header("host");
    if !host.as_ref().is_some_and(|host| allowed_hosts.contains(host)) {
        let host = host.as_deref().unwrap_or("null");
        return Err(refusal(403, &format!("Invalid Host header: {host}")));
    }
    let accepts = |kind: &str| head.header("accept").is_some_and(|accept| accept.contains(kind));
    match head.method.as_str() {
        "GET" => {
            if !accepts("text/event-stream") {
                return Err(refusal(
                    406,
                    "Not Acceptable: Client must accept text/event-stream",
                ));
            }
            check_version(head)?;
            Ok(Accepted::Stream)
        }
        "DELETE" => {
            check_version(head)?;
            Ok(Accepted::Goodbye)
        }
        "POST" => {
            if !accepts("application/json") || !accepts("text/event-stream") {
                let words = "Not Acceptable: Client must accept both application/json and text/event-stream";
                return Err(refusal(406, words));
            }
            if !head.header("content-type").is_some_and(|kind| is_json(&kind)) {
                return Err(refusal(
                    415,
                    "Unsupported Media Type: Content-Type must be application/json",
                ));
            }
            accept_messages(head, body.unwrap_or(&Value::Null))
        }
        _ => Err(Refusal::Method),
    }
}

fn accept_messages(head: &Head, body: &Value) -> Result<Accepted, Refusal> {
    let invalid = |code, words: &str| Refusal::Error(400, code, words.to_owned());
    let messages = match body {
        Value::Array(messages) if messages.len() > 100 => {
            return Err(invalid(
                INVALID_REQUEST,
                "Invalid Request: Batch must not exceed 100 messages",
            ));
        }
        Value::Array(messages) => messages.as_slice(),
        single => std::slice::from_ref(single),
    };
    let messages: Option<Vec<Message>> = messages.iter().map(read).collect();
    let messages = messages.ok_or_else(|| invalid(PARSE_ERROR, "Parse error: Invalid JSON-RPC message"))?;
    let is_opening =
        |message: &Message| matches!(message, Message::Request(request) if request.opens_connection());
    if messages.iter().any(is_opening) {
        if messages.len() > 1 {
            return Err(invalid(
                INVALID_REQUEST,
                "Invalid Request: Only one initialization request is allowed",
            ));
        }
    } else {
        check_version(head)?;
    }
    if messages
        .iter()
        .any(|message| matches!(message, Message::Request(_)))
    {
        Ok(Accepted::Requests(messages))
    } else {
        Ok(Accepted::Nothing)
    }
}

fn refusal(status: u16, words: &str) -> Refusal {
    Refusal::Error(status, CONNECTION_CLOSED, words.to_owned())
}

fn check_version(head: &Head) -> Result<(), Refusal> {
    match head.header("mcp-protocol-version") {
        Some(version) if !PROTOCOL_VERSIONS.contains(&version.as_str()) => {
            let supported = PROTOCOL_VERSIONS.join(", ");
            let words = format!(
                "Bad Request: Unsupported protocol version: {version} (supported versions: {supported})"
            );
            Err(refusal(400, &words))
        }
        _ => Ok(()),
    }
}

impl Refusal {
    pub(crate) fn status(&self) -> u16 {
        match self {
            Self::Error(status, ..) => *status,
            Self::Method => 405,
        }
    }

    pub(crate) fn body(&self) -> String {
        match self {
            Self::Error(_, code, words) => error_message(*code, words),
            Self::Method => error_message(CONNECTION_CLOSED, "Method not allowed."),
        }
    }
}

/// The parameters of a content type, as the `content-type` package reads them. `None` cannot happen:
/// the pattern is fixed, and a test compiles it.
static PARAMETERS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let word = "[!#$%&'*+.^_`|~0-9A-Za-z-]+";
    let quoted = "\"(?:[\\x0B\\x20\\x21\\x23-\\x5B\\x5D-\\x7E\\u{80}-\\u{FF}]|\\\\[\\x0B\\x20-\\u{FF}])*\"";
    Regex::new(&format!("^(?:; *{word} *= *(?:{quoted}|{word}) *)*$")).ok()
});

/// Whether a `Content-Type` header says JSON, parameters or not.
fn is_json(header: &str) -> bool {
    let (kind, parameters) = header.split_at(header.find(';').unwrap_or(header.len()));
    // A comma means two headers were joined, unless it sits inside a quoted parameter.
    let is_single = || {
        !parameters.contains(',')
            || PARAMETERS
                .as_ref()
                .is_some_and(|pattern| pattern.is_match(parameters))
    };
    trim(kind).eq_ignore_ascii_case("application/json") && is_single()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    #[test]
    fn reads_a_path_as_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "request-paths") {
            let caller = parse_request_path(&case.argument::<String>(0));
            case.assert_returns(&caller.map(|caller| {
                let mut read = json!({ "projectId": caller.project_id });
                if let Some(session_id) = caller.session_id {
                    read["callerSessionId"] = Value::from(session_id);
                }
                read
            }));
        }
    }

    #[test]
    fn allows_the_hosts_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "allowed-hosts") {
            let network: Value = case.argument(1);
            let network = NetworkConfig {
                bind_address: network["bindAddress"].as_str().unwrap().to_owned(),
                callback_host: network["callbackHost"].as_str().map(str::to_owned),
            };
            case.assert_returns(&allowed_hosts(case.argument(0), &network));
        }
    }

    #[test]
    fn compiles_the_parameter_pattern() {
        assert!(PARAMETERS.is_some());
        assert!(is_json("application/json; a=\"b,c\""));
        assert!(!is_json("application/json; a=\"b,c"));
    }
}
