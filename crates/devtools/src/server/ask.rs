//! A request, and the ways the original reads its parts.

use kangentic_browser_driver::{CommandError, DriverError};
use kangentic_shared_domain::js;
use serde_json::{Map, Value};
use url::Url;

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

/// A request to the server, with its body read to the end.
#[derive(Clone)]
pub(crate) struct Ask {
    /// The method and the path.
    pub route: String,
    pub is_post: bool,
    url: Url,
    body: Vec<u8>,
}

impl Ask {
    pub fn new(method: &str, target: &str, body: Vec<u8>) -> Result<Self, Unexpected> {
        let url = Url::parse("http://127.0.0.1").and_then(|base| base.join(target));
        let url = url.map_err(|_| Unexpected("Invalid URL".to_owned()))?;
        Ok(Self {
            route: format!("{method} {}", url.path()),
            is_post: method == "POST",
            url,
            body,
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
        let missing = || Reply::error(400, "missing-selector", "selector query parameter is required.");
        self.text("selector").ok_or_else(missing)
    }

    /// `readJsonBody(request)`: a blank body is an empty object. `None` for text that is not JSON, and also
    /// for `null`, which the original cannot tell from it.
    pub fn body(&self) -> Option<Value> {
        let text = String::from_utf8_lossy(&self.body);
        if js::trim(&text).is_empty() {
            return Some(Value::Object(Map::new()));
        }
        serde_json::from_str(&text)
            .ok()
            .filter(|value: &Value| !value.is_null())
    }

    pub fn json(&self) -> Result<Value, Reply> {
        let invalid = || Reply::error(400, "invalid-json", "Request body must be valid JSON.");
        self.body().ok_or_else(invalid)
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

/// `String(value)`
pub(crate) fn in_words(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_owned(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Object(_)) => "[object Object]".to_owned(),
        Some(Value::Array(items)) => {
            let word = |item: &Value| match item {
                Value::Null => String::new(),
                item => in_words(Some(item)),
            };
            items.iter().map(word).collect::<Vec<_>>().join(",")
        }
        Some(value) => js::stringify(value),
    }
}

/// `value.name` of a value that can be `null`, which throws.
pub(crate) fn member<'value>(value: &'value Value, name: &str) -> Result<Option<&'value Value>, Unexpected> {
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

    fn ask(target: &str, body: &str) -> Ask {
        Ask::new("GET", target, body.as_bytes().to_vec()).unwrap()
    }

    #[test]
    fn reads_the_first_parameter_of_a_name() {
        let ask = ask("/dom?selector=a%20b+c&selector=d&empty=", "");
        assert_eq!(ask.route, "GET /dom");
        assert_eq!(ask.parameter("selector").as_deref(), Some("a b c"));
        assert_eq!(ask.parameter("empty").as_deref(), Some(""));
        assert_eq!(ask.text("empty"), None);
        assert_eq!(ask.parameter("none"), None);
    }

    #[test]
    fn a_body_of_null_counts_as_broken() {
        assert_eq!(ask("/", " \n").body(), Some(json!({})));
        assert_eq!(ask("/", "5").body(), Some(json!(5)));
        assert_eq!(ask("/", "null").body(), None);
        assert_eq!(ask("/", "{").body(), None);
    }

    #[test]
    fn puts_any_value_in_words() {
        let words = |value: Value| in_words(Some(&value));
        assert_eq!(in_words(None), "undefined");
        assert_eq!(words(json!(null)), "null");
        assert_eq!(words(json!(1.5)), "1.5");
        assert_eq!(words(json!({ "a": 1 })), "[object Object]");
        assert_eq!(words(json!(["a", null, [1, true]])), "a,,1,true");
    }
}
