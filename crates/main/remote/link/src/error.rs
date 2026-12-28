//! An error as it crosses the link and the pty host's transport.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use kangentic_shared_types::Number;

use crate::link::host_request_unanswered::HostRequestWait;

/// Yes or no, as an error's link facts write it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YesNo {
    Yes,
    No,
}

impl YesNo {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
        }
    }

    fn read(value: Option<&Value>) -> Option<Self> {
        match value?.as_str()? {
            "yes" => Some(Self::Yes),
            "no" => Some(Self::No),
            _ => None,
        }
    }
}

impl From<bool> for YesNo {
    fn from(yes: bool) -> Self {
        if yes { Self::Yes } else { Self::No }
    }
}

/// An error with the parts a JavaScript `Error` carries between processes.
///
/// Callers tell errors apart by `name` and `code`, on this computer and on the host, so both have to be what
/// the original sends. It has no stack, because a Rust error keeps none.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct RemoteError {
    pub name: String,
    pub message: String,
    pub code: Option<String>,
    pub errno: Option<Number>,
    /// The connection lost bytes for good while the request waited.
    pub host_gap: Option<YesNo>,
    /// The host had acknowledged the request.
    pub host_took_request: Option<YesNo>,
    /// The error this one was made from. It never crosses to another process.
    #[source]
    pub cause: Option<Box<RemoteError>>,
    /// How long a request waited, noted for an error report. It never crosses to another process either.
    pub wait: Option<Box<HostRequestWait>>,
}

impl RemoteError {
    /// `new Error(message)`
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self::named("Error", message)
    }

    #[must_use]
    pub fn named(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            message: message.into(),
            code: None,
            errno: None,
            host_gap: None,
            host_took_request: None,
            cause: None,
            wait: None,
        }
    }

    #[must_use]
    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    #[must_use]
    pub fn with_cause(mut self, cause: RemoteError) -> Self {
        self.cause = Some(Box::new(cause));
        self
    }

    #[must_use]
    pub fn has_code(&self, code: &str) -> bool {
        self.code.as_deref() == Some(code)
    }

    /// `String(error)`: its name, then its message.
    #[must_use]
    pub fn describe(&self) -> String {
        match (self.name.as_str(), self.message.as_str()) {
            (name, "") => name.to_owned(),
            ("", message) => message.to_owned(),
            (name, message) => format!("{name}: {message}"),
        }
    }

    /// `toPtyHostError`: the error as JSON for the other side.
    #[must_use]
    pub fn to_wire(&self) -> Map<String, Value> {
        let mut wire = Map::new();
        wire.insert("message".to_owned(), self.message.as_str().into());
        wire.insert("name".to_owned(), self.name.as_str().into());
        if let Some(code) = &self.code {
            wire.insert("code".to_owned(), code.as_str().into());
        }
        if let Some(errno) = self.errno {
            wire.insert(
                "errno".to_owned(),
                errno
                    .as_i64()
                    .map_or_else(|| Value::from(errno.get()), Value::from),
            );
        }
        for (key, fact) in [
            ("hostGap", self.host_gap),
            ("hostTookRequest", self.host_took_request),
        ] {
            if let Some(fact) = fact {
                wire.insert(key.to_owned(), fact.as_str().into());
            }
        }
        wire
    }

    /// `fromPtyHostError`: the other side's error. A name that is no plain word is left out.
    #[must_use]
    pub fn from_wire(wire: &Map<String, Value>) -> Self {
        let text = |key: &str| wire.get(key).and_then(Value::as_str);
        let mut error = Self::new(text("message").unwrap_or_default());
        if let Some(name) = text("name").filter(|name| is_plain_name(name)) {
            error.name = name.to_owned();
        }
        error.code = text("code").map(str::to_owned);
        error.errno = wire.get("errno").and_then(Value::as_f64).map(Number::new);
        error.host_gap = YesNo::read(wire.get("hostGap"));
        error.host_took_request = YesNo::read(wire.get("hostTookRequest"));
        error
    }
}

/// `/^[A-Za-z_$][\w$]{0,63}$/`
fn is_plain_name(name: &str) -> bool {
    static PLAIN_NAME: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z_$][0-9A-Za-z_$]{0,63}$").ok());
    PLAIN_NAME
        .as_ref()
        .is_some_and(|pattern| pattern.is_match(name))
}
