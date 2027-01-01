//! `src/shared/error-reporting/sentry-breadcrumbs.ts`: which breadcrumbs a report keeps, and what is taken out
//! of them first. A crumb nothing here allows is dropped.

use kangentic_shared_types::Number;
use regress::Match;
use serde_json::{Map, Value};
use url::Url;

use super::handled_error_copy::{CaughtError, ERROR_NAME, ErrorCode};
use kangentic_shared_domain::js::Pattern;

/// One step before an error: a log line, a click, a request.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Breadcrumb {
    pub category: Option<String>,
    pub message: Option<String>,
    pub level: Option<String>,
    pub data: Option<Map<String, Value>>,
    /// What a log line was called with. The original has them in `data`, but an error is no JSON. They go
    /// wherever the original drops or replaces `data`.
    pub arguments: Option<Vec<ConsoleArgument>>,
}

/// One argument of a log line.
#[derive(Debug, Clone, PartialEq)]
pub enum ConsoleArgument {
    Text(String),
    Number(Number),
    Bool(bool),
    Error(CaughtError),
    /// An object, a list or nothing. It never reaches a report.
    Other,
}

/// The tags of the log lines a report keeps. Nothing under one of them holds a user's text.
pub const CONSOLE_BREADCRUMB_TAGS: [&str; 10] = [
    "[UPDATER]",
    "[electron-updater]",
    "[SHUTDOWN]",
    "[terminal-webgl]",
    "[gpu]",
    "[GPU-HEALTH]",
    "[APP]",
    "[AGENT-LAUNCH]",
    "[pty-host]",
    "[utility-process]",
];

/// The start of a line another program logs, and a report keeps.
pub const EXTERNAL_CONSOLE_BREADCRUMB_PREFIXES: [&str; 1] = ["Error occurred in handler for '"];

/// The addresses a report may name.
pub const KANGENTIC_URL_PREFIXES: [&str; 5] = [
    "https://github.com/kangentic/",
    "https://api.github.com/repos/kangentic/",
    "https://raw.githubusercontent.com/kangentic/",
    "https://release-assets.githubusercontent.com/",
    "https://objects.githubusercontent.com/",
];

pub const RELAY_DIAL_BREADCRUMB_CATEGORY: &str = "mobile-bridge.relay-dial";

const REDACTED_PATH: &str = "<path>";

static FILE_URL: Pattern = Pattern::with_flags(r#"file:\/\/[^\s"'<>)\]]*"#, "i");
static EXTENDED_LENGTH_PATH: Pattern = Pattern::new(
    r#"\\\\[?.]\\(?:UNC\\|[A-Za-z]:[\\/])(?:[^\\/\r\n"'<>|*?:]*[\\/])*[^\s\\/"'<>|*?:,;)\]]*"#,
);
static WINDOWS_DRIVE_PATH: Pattern = Pattern::new(
    r#"(^|[^A-Za-z0-9])[A-Za-z]:[\\/](?:[^\\/\r\n"'<>|*?:]*[\\/])*[^\s\\/"'<>|*?:,;)\]]*"#,
);
static UNC_PATH: Pattern =
    Pattern::new(r#"\\\\(?:[^\\/\r\n"'<>|*?:]*[\\/])+[^\s\\/"'<>|*?:,;)\]]*"#);
static POSIX_PATH: Pattern =
    Pattern::new(r#"(^|[^\w.~/\\-])\/(?!\/)(?:[^/\r\n"'<>|*?:]*\/)+[^\s/"'<>|*?:,;)\]]*"#);
static ERROR_CODE: Pattern = Pattern::new(r"^(?:[A-Z][A-Z0-9_]{0,63}|-?\d{1,10})$");
static STRIPPED_SELECTOR_ATTRIBUTE: Pattern =
    Pattern::new(r#"\[(title|aria-label|name|alt)="[\s\S]*?"\]"#);
static KEPT_SELECTOR_ATTRIBUTE: Pattern = Pattern::new(r#"\[type="[^"]*"\]"#);
static RELAY_DIAL_ID: Pattern = Pattern::new("^[0-9a-f]{16}$");
static RELAY_DIAL_STACK: Pattern = Pattern::new("^[a-z]{1,16}$");
const RELAY_DIAL_OUTCOMES: [&str; 3] = ["opened", "failed", "timed_out"];
const KEPT_REQUEST_FIELDS: [&str; 3] = ["method", "http.method", "status_code"];
const SUPPRESSED_POWER_MONITOR_EVENTS: [&str; 1] = ["speed-limit-change"];

/// The text with every path in it as `<path>`.
#[must_use]
pub fn redact_paths(text: &str) -> String {
    // What the original's `$1` puts back: the character before the path.
    let after_first_group = |text: &str, found: &Match| {
        let before = found.group(1).map_or("", |range| &text[range]);
        format!("{before}{REDACTED_PATH}")
    };
    let whole = |_: &str, _: &Match| REDACTED_PATH.to_owned();
    let text = FILE_URL.replace_all(text, whole);
    let text = EXTENDED_LENGTH_PATH.replace_all(&text, whole);
    let text = WINDOWS_DRIVE_PATH.replace_all(&text, after_first_group);
    let text = UNC_PATH.replace_all(&text, whole);
    POSIX_PATH.replace_all(&text, after_first_group)
}

/// Whether an event of the power monitor is worth a crumb.
#[must_use]
pub fn keep_power_monitor_breadcrumb(event_name: &str) -> bool {
    !SUPPRESSED_POWER_MONITOR_EVENTS.contains(&event_name)
}

/// The crumb as a report may keep it, or `None` to drop it.
#[must_use]
pub fn filter_breadcrumb(mut crumb: Breadcrumb) -> Option<Breadcrumb> {
    let arguments = crumb.arguments.take();
    let keep = match crumb.category.as_deref()? {
        "console" => keep_console_crumb(&mut crumb, &arguments.unwrap_or_default()),
        "ui.click" | "ui.input" => keep_ui_crumb(&mut crumb),
        "electron" => {
            strip_electron_crumb(&mut crumb);
            true
        }
        // The original keeps all of its data.
        "child-process" => {
            crumb.arguments = arguments;
            true
        }
        "child_process" => {
            strip_node_child_process_crumb(&mut crumb);
            true
        }
        "http" | "electron.net" | "fetch" | "xhr" => {
            strip_request_crumb(&mut crumb);
            true
        }
        RELAY_DIAL_BREADCRUMB_CATEGORY => keep_relay_dial_crumb(&mut crumb),
        _ => false,
    };
    keep.then_some(crumb)
}

fn describe_error(error: &CaughtError) -> String {
    let name = error
        .name
        .as_deref()
        .filter(|name| ERROR_NAME.matches(name))
        .unwrap_or("Error");
    let code = match &error.code {
        None => String::new(),
        Some(ErrorCode::Text(code)) => code.clone(),
        Some(ErrorCode::Number(code)) => code.to_string(),
    };
    if ERROR_CODE.matches(&code) {
        format!("{name}({code})")
    } else {
        name.to_owned()
    }
}

fn is_kept_console_line(line: &str) -> bool {
    let starts_line = |prefix: &&str| line.starts_with(prefix);
    CONSOLE_BREADCRUMB_TAGS.iter().any(starts_line)
        || EXTERNAL_CONSOLE_BREADCRUMB_PREFIXES.iter().any(starts_line)
}

fn keep_console_crumb(crumb: &mut Breadcrumb, arguments: &[ConsoleArgument]) -> bool {
    let Some((ConsoleArgument::Text(line), rest)) = arguments.split_first() else {
        return false;
    };
    if crumb.level.as_deref() == Some("debug") || !is_kept_console_line(line) {
        return false;
    }
    let mut parts = vec![redact_paths(line)];
    parts.extend(rest.iter().filter_map(|argument| match argument {
        // A thrown value with no name is no error, so it is left out like any other object.
        ConsoleArgument::Error(error) => error.name.is_some().then(|| describe_error(error)),
        ConsoleArgument::Number(number) => Some(number.to_string()),
        ConsoleArgument::Bool(value) => Some(value.to_string()),
        ConsoleArgument::Text(_) | ConsoleArgument::Other => None,
    }));
    crumb.message = Some(parts.join(" "));
    crumb.data = Some(Map::from_iter([("logger".to_owned(), "console".into())]));
    true
}

fn keep_ui_crumb(crumb: &mut Breadcrumb) -> bool {
    let Some(message) = &crumb.message else {
        return false;
    };
    let stripped = STRIPPED_SELECTOR_ATTRIBUTE.replace_all(message, |text, found| {
        format!("[{}]", found.group(1).map_or("", |range| &text[range]))
    });
    let without_type = KEPT_SELECTOR_ATTRIBUTE.replace_all(&stripped, |_, _| String::new());
    if without_type.contains('"') {
        return false;
    }
    crumb.message = Some(stripped);
    crumb.data = None;
    true
}

fn strip_electron_crumb(crumb: &mut Breadcrumb) {
    let Some(data) = &crumb.data else {
        return;
    };
    let mut kept = Map::new();
    if let Some(id) = data.get("id").filter(|id| id.is_number()) {
        kept.insert("id".to_owned(), id.clone());
    }
    let url = data.get("url").and_then(Value::as_str);
    if let Some(url) = url.filter(|url| url.starts_with("app:///")) {
        let page = url.split(['?', '#']).next().unwrap_or_default();
        kept.insert("url".to_owned(), page.into());
    }
    crumb.data = Some(kept).filter(|kept| !kept.is_empty());
}

fn strip_node_child_process_crumb(crumb: &mut Breadcrumb) {
    crumb.message = crumb.message.as_deref().map(redact_paths);
    let file = crumb
        .data
        .as_ref()
        .and_then(|data| data.get("spawnfile")?.as_str());
    crumb.data = file.map(|file| {
        let name = file.rsplit(['\\', '/']).next().unwrap_or_default();
        Map::from_iter([("spawnfile".to_owned(), name.into())])
    });
}

/// The address without its query, its fragment and a sign-in, when it is one of Kangentic's.
fn kangentic_url(value: &str) -> Option<String> {
    let parsed = Url::parse(value).ok()?;
    let bare = format!("{}{}", parsed.origin().ascii_serialization(), parsed.path());
    let lower_case = bare.to_lowercase();
    KANGENTIC_URL_PREFIXES
        .iter()
        .any(|prefix| lower_case.starts_with(prefix))
        .then_some(bare)
}

fn strip_request_crumb(crumb: &mut Breadcrumb) {
    let data = crumb.data.take().unwrap_or_default();
    let mut kept = Map::new();
    for field in KEPT_REQUEST_FIELDS {
        let value = data.get(field);
        if let Some(value) = value.filter(|value| value.is_string() || value.is_number()) {
            kept.insert(field.to_owned(), value.clone());
        }
    }
    if let Some(url) = data
        .get("url")
        .and_then(Value::as_str)
        .and_then(kangentic_url)
    {
        kept.insert("url".to_owned(), url.into());
    }
    crumb.data = Some(kept);
    crumb.message = None;
}

fn keep_relay_dial_crumb(crumb: &mut Breadcrumb) -> bool {
    let data = crumb.data.take().unwrap_or_default();
    let text = |key: &str| data.get(key).and_then(Value::as_str);
    let dial_id = text("relay_dial_id").filter(|id| RELAY_DIAL_ID.matches(id));
    let stack = text("stack").filter(|stack| RELAY_DIAL_STACK.matches(stack));
    let outcome = text("outcome").filter(|outcome| RELAY_DIAL_OUTCOMES.contains(outcome));
    let (Some(dial_id), Some(stack), Some(outcome)) = (dial_id, stack, outcome) else {
        return false;
    };
    crumb.message = Some(format!("relay dial {outcome}"));
    crumb.data = Some(Map::from_iter([
        ("relay_dial_id".to_owned(), dial_id.into()),
        ("stack".to_owned(), stack.into()),
        ("outcome".to_owned(), outcome.into()),
    ]));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use proptest::prelude::*;
    use serde::Deserialize;
    use serde_json::json;

    /// A crumb as the recording has it.
    #[derive(Deserialize)]
    struct Recorded {
        category: Option<String>,
        message: Option<String>,
        level: Option<String>,
        data: Option<Map<String, Value>>,
        arguments: Option<Vec<Value>>,
    }

    fn argument(value: Value) -> ConsoleArgument {
        match value {
            Value::String(text) => ConsoleArgument::Text(text),
            Value::Bool(value) => ConsoleArgument::Bool(value),
            Value::Number(number) => ConsoleArgument::Number(Number::new(number.as_f64().unwrap())),
            Value::Object(fields) if fields.contains_key("error") => {
                ConsoleArgument::Error(serde_json::from_value(fields["error"].clone()).unwrap())
            }
            _ => ConsoleArgument::Other,
        }
    }

    #[test]
    fn has_the_same_lists() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "breadcrumb-lists") {
            case.assert_returns(&(
                CONSOLE_BREADCRUMB_TAGS,
                EXTERNAL_CONSOLE_BREADCRUMB_PREFIXES,
                KANGENTIC_URL_PREFIXES,
                RELAY_DIAL_BREADCRUMB_CATEGORY,
            ));
        }
    }

    #[test]
    fn keeps_what_a_report_may_hold() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "filter-breadcrumb") {
            let recorded: Recorded = case.argument(0);
            let kept = filter_breadcrumb(Breadcrumb {
                category: recorded.category,
                message: recorded.message,
                level: recorded.level,
                data: recorded.data,
                arguments: recorded
                    .arguments
                    .map(|arguments| arguments.into_iter().map(argument).collect()),
            });
            assert!(kept.as_ref().is_none_or(|kept| kept.arguments.is_none()));
            case.assert_returns(
                &kept.map(|kept| json!([kept.category, kept.message, kept.level, kept.data])),
            );
        }
    }

    #[test]
    fn hides_every_path() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "redact-paths") {
            case.assert_returns(&redact_paths(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn skips_a_noisy_power_event() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "keep-power-monitor-breadcrumb") {
            case.assert_returns(&keep_power_monitor_breadcrumb(&case.argument::<String>(0)));
        }
    }

    proptest! {
        #[test]
        fn never_keeps_a_home_folder(name in "[a-z]{1,8}", file in "[a-z]{1,8}") {
            for path in [format!(r"C:\Users\{name}\{file}"), format!("/home/{name}/{file}")] {
                prop_assert_eq!(redact_paths(&format!("open {path} failed")), "open <path> failed");
            }
        }
    }
}
