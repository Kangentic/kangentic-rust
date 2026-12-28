//! `ci-log-tail.ts`: the end of a check's log, up to its last error. Lengths are in UTF-16 units.

use std::borrow::Cow;
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::strip_ansi_control_codes;

use crate::js_text;

/// Stands for the lines that did not fit.
pub const EARLIER_LINES_CUT: &str = "[earlier lines cut]";
const ERROR_COMMAND: &str = "##[error]";
const RAW_LOG_WINDOW_UNITS: usize = 1_000_000;

static TIMESTAMP: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z ?", ""));

/// `stripLogTimestamp(line)`
#[must_use]
pub fn strip_log_timestamp(line: &str) -> String {
    TIMESTAMP.replace(line.strip_prefix('\u{FEFF}').unwrap_or(line), "")
}

/// The part of a large log that ends with its last error, so that only that part is cleaned.
fn last_error_window(raw: &str) -> Cow<'_, str> {
    if js::length(raw) <= RAW_LOG_WINDOW_UNITS {
        return raw.into();
    }
    let end = raw
        .rfind(ERROR_COMMAND)
        .and_then(|error_at| Some(error_at + raw[error_at..].find('\n')?))
        .unwrap_or(raw.len());
    let raw = &raw[..end];
    let window = js::last_units(raw, RAW_LOG_WINDOW_UNITS);
    if window.len() == end {
        return window.into();
    }
    match window.find('\n') {
        Some(first_break) => window[first_break + 1..].into(),
        None => js_text::tail(raw, RAW_LOG_WINDOW_UNITS).into(),
    }
}

/// `tailRawLog(raw, stripPrefix, maxChars)`
#[must_use]
pub fn tail_raw_log(raw: &str, strip_prefix: impl Fn(&str) -> String, max_units: usize) -> String {
    let window = last_error_window(raw);
    let mut lines = window.split('\n').peekable();
    let mut stripped = Vec::new();
    while let Some(line) = lines.next() {
        // The last piece has no line end, so a `\r` there is part of the line.
        let has_line_end = lines.peek().is_some();
        let line = line
            .strip_suffix('\r')
            .filter(|_| has_line_end)
            .unwrap_or(line);
        stripped.push(strip_prefix(line));
    }
    tail_to_last_error(&stripped, max_units)
}

/// `tailToLastError(lines, maxChars)`
#[must_use]
pub fn tail_to_last_error<Line: AsRef<str>>(lines: &[Line], max_units: usize) -> String {
    let mut relevant: Vec<String> = lines
        .iter()
        .map(|line| js::trim_end(&strip_ansi_control_codes(line.as_ref())).to_owned())
        .filter(|line| !line.starts_with("##[group]") && !line.starts_with("##[endgroup]"))
        .collect();
    if let Some(last_error) = relevant
        .iter()
        .rposition(|line| line.contains(ERROR_COMMAND))
    {
        relevant.truncate(last_error + 1);
    }
    while relevant.last().is_some_and(String::is_empty) {
        relevant.pop();
    }

    let mut first = relevant.len();
    let mut length = 0;
    while let Some(line) = first.checked_sub(1).map(|index| &relevant[index]) {
        let added = js::length(line) + usize::from(first < relevant.len());
        if length + added > max_units {
            break;
        }
        first -= 1;
        length += added;
    }
    if first == 0 {
        return relevant.join("\n");
    }

    let marker = EARLIER_LINES_CUT.len() + 1;
    while first < relevant.len() && length + marker > max_units {
        length -= js::length(&relevant[first]) + usize::from(relevant.len() - first > 1);
        first += 1;
    }
    match (&relevant[first..], relevant.last()) {
        (tail @ [_, ..], _) => format!("{EARLIER_LINES_CUT}\n{}", tail.join("\n")),
        ([], Some(last)) if max_units > marker => {
            format!(
                "{EARLIER_LINES_CUT}\n{}",
                js_text::head(last, max_units - marker)
            )
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn strips_a_timestamp_like_the_original() {
        for case in kangentic_port_fixtures::load(CRATE, "strip-log-timestamp") {
            case.assert_returns(&strip_log_timestamp(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn tails_lines_like_the_original() {
        for case in kangentic_port_fixtures::load(CRATE, "tail-to-last-error") {
            let lines: Vec<String> = case.argument(0);
            case.assert_returns(&tail_to_last_error(&lines, case.argument(1)));
        }
    }

    #[test]
    fn tails_a_raw_log_like_the_original() {
        for case in kangentic_port_fixtures::load(CRATE, "tail-raw-log") {
            // A log is recorded as its pieces and how often each repeats, because some are megabytes.
            let pieces: Vec<(String, usize)> = case.argument(0);
            let raw: String = pieces
                .iter()
                .map(|(text, times)| text.repeat(*times))
                .collect();
            case.assert_returns(&tail_raw_log(&raw, strip_log_timestamp, case.argument(1)));
        }
    }
}
