//! A request, and the ways the original reads its parts.

use std::pin::Pin;

use bytes::Bytes;
use kangentic_browser_cdp::{CommandError, DriverError};
use kangentic_shared_domain::js;
use serde_json::{Map, Value};
use url::Url;

use crate::loose::{in_words, is_truthy, parse_json};
use crate::reply::{Reply, Unexpected};

/// The reply of a route. An `Err` is a reply too, one that ended the route early.
pub(crate) type Answer = Result<Reply, Reply>;

impl From<Unexpected> for Reply {
    fn from(error: Unexpected) -> Self {
        Self::error(500, "internal-error", &error.0)
    }
}

impl From<DriverError> for Reply {
    fn from(error: DriverError) -> Self {
        Unexpected::from(error).into()
    }
}

impl From<CommandError> for Reply {
    fn from(error: CommandError) -> Self {
        Unexpected::from(error).into()
    }
}

/// The body of a request. It is read only when a route asks for it, so a refusal does not wait for it.
pub struct RequestBody(Pin<Box<dyn Future<Output = Option<Bytes>> + Send>>);

impl From<Vec<u8>> for RequestBody {
    fn from(body: Vec<u8>) -> Self {
        Self::new(async { Some(body.into()) })
    }
}

impl RequestBody {
    /// `read` gives `None` when the body breaks off.
    pub fn new(read: impl Future<Output = Option<Bytes>> + Send + 'static) -> Self {
        Self(Box::pin(read))
    }

    /// `readJsonBody(request)`: a blank body is an empty object. `None` for text that is not JSON, and also
    /// for `null`, which the original cannot tell from it.
    pub(super) async fn read(self) -> Option<Value> {
        let body = self.0.await?;
        let text = String::from_utf8_lossy(&body);
        if js::trim(&text).is_empty() {
            return Some(Value::Object(Map::new()));
        }
        parse_json(&text)
            .ok()
            .filter(|value: &Value| !value.is_null())
    }

    pub(super) async fn json(self) -> Result<Value, Reply> {
        let invalid = || Reply::error(400, "invalid-json", "Request body must be valid JSON.");
        self.read().await.ok_or_else(invalid)
    }
}

/// What a request asks.
#[derive(Clone)]
pub(crate) struct Ask {
    /// The method and the path.
    pub route: String,
    pub is_post: bool,
    url: Url,
}

impl Ask {
    pub fn new(method: &str, target: &str) -> Result<Self, Unexpected> {
        let url = Url::parse("http://127.0.0.1").and_then(|base| base.join(target));
        let url = url.map_err(|_| Unexpected("Invalid URL".to_owned()))?;
        Ok(Self {
            route: format!("{method} {}", url.path()),
            is_post: method == "POST",
            url,
        })
    }

    /// `url.searchParams.get(name)`
    pub fn parameter(&self, name: &str) -> Option<String> {
        let mut pairs = self.url.query_pairs();
        pairs.find_map(|(key, value)| (key == name).then(|| value.into_owned()))
    }

    /// A parameter that says something.
    pub fn text(&self, name: &str) -> Option<String> {
        self.parameter(name).filter(|value| !value.is_empty())
    }

    pub fn is_true(&self, name: &str) -> bool {
        self.parameter(name).as_deref() == Some("true")
    }

    /// `clampLimit(url.searchParams.get(name), defaultValue, max)`
    pub fn limit(&self, name: &str, default: u32, max: u32) -> u32 {
        let parsed = self.parameter(name).and_then(|value| js::parse_int(&value));
        match parsed {
            Some(limit) if limit.is_finite() && limit > 0.0 => limit.min(f64::from(max)) as u32,
            _ => default,
        }
    }

    /// The selector a route cannot do without.
    pub fn selector(&self) -> Result<String, Reply> {
        let missing = || {
            Reply::error(
                400,
                "missing-selector",
                "selector query parameter is required.",
            )
        };
        self.text("selector").ok_or_else(missing)
    }
}

/// `clampNumber(value, defaultValue, max)`
pub(crate) fn clamp_number(value: Option<&Value>, default: f64, max: f64) -> f64 {
    let number = value.and_then(Value::as_f64).filter(|number| *number > 0.0);
    number.map_or(default, |number| number.min(max))
}

/// A member that holds text, also when it is empty.
pub(crate) fn string<'body>(body: &'body Value, name: &str) -> Option<&'body str> {
    body.get(name).and_then(Value::as_str)
}

/// A member that holds text and says something.
pub(crate) fn text<'body>(body: &'body Value, name: &str) -> Option<&'body str> {
    string(body, name).filter(|value| !value.is_empty())
}

/// A selector that is given. The driver of the original cuts the space off it first, which fails on anything
/// that is not text.
pub(crate) fn given_selector<'body>(
    body: &'body Value,
    name: &str,
) -> Result<Option<&'body str>, Unexpected> {
    match body.get(name) {
        Some(Value::String(selector)) if !selector.is_empty() => Ok(Some(selector)),
        value if is_truthy(value) => Err(Unexpected("selector.trim is not a function".to_owned())),
        _ => Ok(None),
    }
}

/// A member that says something, in words.
pub(crate) fn given_words(body: &Value, name: &str) -> Option<String> {
    let value = body.get(name).filter(|value| is_truthy(Some(value)))?;
    Some(in_words(Some(value)))
}

/// `value.name` of a value that can be `null`, which throws.
pub(crate) fn member<'value>(
    value: &'value Value,
    name: &str,
) -> Result<Option<&'value Value>, Unexpected> {
    if value.is_null() {
        let error = format!("Cannot read properties of null (reading '{name}')");
        return Err(Unexpected(error));
    }
    Ok(value.get(name))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_the_first_parameter_of_a_name() {
        let ask = Ask::new("GET", "/dom?selector=a%20b+c&selector=d&empty=").unwrap();
        assert_eq!(ask.route, "GET /dom");
        assert_eq!(ask.parameter("selector").as_deref(), Some("a b c"));
        assert_eq!(ask.parameter("empty").as_deref(), Some(""));
        assert_eq!(ask.text("empty"), None);
        assert_eq!(ask.parameter("none"), None);
    }

    #[tokio::test]
    async fn a_body_of_null_counts_as_broken() {
        let read = async |body: &str| RequestBody::from(body.as_bytes().to_vec()).read().await;
        assert_eq!(read(" \n").await, Some(json!({})));
        assert_eq!(read("5").await, Some(json!(5)));
        assert_eq!(read("null").await, None);
        assert_eq!(read("{").await, None);
        assert_eq!(RequestBody::new(async { None }).read().await, None);
    }
}
