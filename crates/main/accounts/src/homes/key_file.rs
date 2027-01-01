//! Reads the API keys an account gets from a file of `NAME=value` lines.

use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;

/// The names and values the file sets, of those the agent reads. Names keep the file's order.
pub type KeyFileValues = IndexMap<String, String>;

static LINE_END: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\r?\n", ""));
static ASSIGNMENT: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^(?:export\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)$", ""));
static COMMENT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\s+#.*$", ""));

fn unquote(value: &str) -> String {
    let trimmed = js::trim(value);
    for quote in ['"', '\''] {
        if let Some((quoted, _)) = trimmed
            .strip_prefix(quote)
            .and_then(|rest| rest.split_once(quote))
        {
            return quoted.to_owned();
        }
    }
    COMMENT.replace(trimmed, "")
}

/// The keys a text sets. An allowed name that ends in `*` allows every name that starts with it.
#[must_use]
pub fn parse_key_file_text(text: &str, allowed: &[String]) -> KeyFileValues {
    let is_allowed = |name: &str| {
        allowed
            .iter()
            .any(|allowed| match allowed.strip_suffix('*') {
                Some(prefix) => !prefix.is_empty() && name.starts_with(prefix),
                None => allowed == name,
            })
    };
    let mut values = KeyFileValues::new();
    for raw_line in LINE_END.split(text) {
        let line = js::trim(raw_line);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (Some(name), Some(raw_value)) = (ASSIGNMENT.group(line, 1), ASSIGNMENT.group(line, 2))
        else {
            continue;
        };
        if !is_allowed(name) {
            continue;
        }
        let value = unquote(raw_value);
        if !value.is_empty() {
            values.insert(name.to_owned(), value);
        }
    }
    values
}

/// The keys the file sets, or `None` when it cannot be read or sets none.
pub fn read_key_file(
    files: &dyn Files,
    file_path: &str,
    allowed: &[String],
) -> Option<KeyFileValues> {
    let text = files.read_text(file_path).ok()?;
    Some(parse_key_file_text(&text, allowed)).filter(|values| !values.is_empty())
}
