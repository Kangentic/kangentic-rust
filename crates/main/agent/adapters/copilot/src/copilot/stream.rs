//! The model and the time a session used, from what Copilot writes to its terminal.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, SessionUsageCost, SessionUsageModel, SessionUsagePatch};

use crate::json::{Record, filled_text, number, object, parse_record, text};
use crate::text::lines;

/// How many UTF-16 units of a line without an end are kept for the next part.
const MAX_CARRY: usize = 8_192;

/// `CopilotStreamParser`, one for each session.
#[derive(Debug, Default)]
pub struct CopilotStreamParser {
    carry: String,
    has_model: bool,
}

impl CopilotStreamParser {
    /// `parseTelemetry(data)`, whose answer never holds an event.
    pub fn parse_telemetry(&mut self, data: &str) -> Option<SessionUsagePatch> {
        let mut usage = self.parse_ndjson(data);
        self.has_model |= usage.as_ref().is_some_and(|usage| usage.model.is_some());
        if !self.has_model
            && let Some(model) = match_model_label(&strip_escapes(data))
        {
            usage.get_or_insert_default().model = Some(model);
            self.has_model = true;
        }
        usage
    }

    fn parse_ndjson(&mut self, data: &str) -> Option<SessionUsagePatch> {
        let combined = std::mem::take(&mut self.carry) + data;
        let mut whole: Vec<&str> = lines(&combined).collect();
        let tail = whole.pop().unwrap_or_default();
        js::last_units(tail, MAX_CARRY).clone_into(&mut self.carry);
        let mut usage: Option<SessionUsagePatch> = None;
        for line in whole
            .into_iter()
            .map(js::trim)
            .filter(|line| line.starts_with('{'))
        {
            let Some(entry) = parse_record(line) else {
                continue;
            };
            let model_in =
                |key: &str| object(&entry, "data").and_then(|data| filled_text(data, key));
            let model = match text(&entry, "type") {
                Some("session.tools_updated") => model_in("model"),
                Some("session.model_change") => model_in("newModel"),
                Some("result") => {
                    if let Some(cost) = cost_of(&entry) {
                        usage.get_or_insert_default().cost = Some(cost);
                    }
                    None
                }
                _ => None,
            };
            if let Some(id) = model {
                usage.get_or_insert_default().model = Some(model_of(id));
            }
        }
        usage
    }
}

fn cost_of(result: &Record) -> Option<SessionUsageCost> {
    let duration = number(object(result, "usage")?, "totalApiDurationMs")?;
    (duration > 0.0).then(|| SessionUsageCost {
        total_cost_usd: Number::ZERO,
        total_duration_ms: Number::new(duration),
    })
}

/// A model by its id, with the name the app shows for it.
pub(super) fn model_of(id: &str) -> SessionUsageModel {
    named_model(id, &prettify_model_id(id))
}

fn named_model(id: &str, display_name: &str) -> SessionUsageModel {
    SessionUsageModel {
        id: id.to_owned(),
        display_name: display_name.to_owned(),
        effort: None,
        reported_by_agent: None,
    }
}

/// `stripAnsiEscapes(data)` of this parser, which knows fewer escapes than the app's own.
fn strip_escapes(data: &str) -> String {
    static STEPS: LazyLock<[(JsRegex, &str); 4]> = LazyLock::new(|| {
        [
            (r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)", ""),
            (r"\x1b\[[?]?[0-9;]*[A-Za-z]", ""),
            (r"\x1b[=>]", ""),
            (r"[\x00-\x08\x0b-\x1f\x7f]", " "),
        ]
        .map(|(pattern, replacement)| (JsRegex::new(pattern, "g"), replacement))
    });
    STEPS
        .iter()
        .fold(data.to_owned(), |text, (pattern, replacement)| {
            pattern.replace_all(&text, replacement)
        })
}

/// The names Copilot shows in its terminal. One that is missing here only leaves a session without a model's name.
const MODEL_PATTERNS: [(&str, &str, &str); 15] = [
    (
        "claude-opus-4.6-fast",
        "Claude Opus 4.6 Fast",
        r"Claude[- ]Opus[- ]4\.6[- ]Fast",
    ),
    (
        "claude-opus-4.6",
        "Claude Opus 4.6",
        r"Claude[- ]Opus[- ]4\.6(?!\s*[- ]Fast)",
    ),
    (
        "claude-opus-4.5",
        "Claude Opus 4.5",
        r"Claude[- ]Opus[- ]4\.5",
    ),
    (
        "claude-sonnet-4.6",
        "Claude Sonnet 4.6",
        r"Claude[- ]Sonnet[- ]4\.6",
    ),
    (
        "claude-sonnet-4.5",
        "Claude Sonnet 4.5",
        r"Claude[- ]Sonnet[- ]4\.5",
    ),
    (
        "claude-sonnet-4",
        "Claude Sonnet 4",
        r"Claude[- ]Sonnet[- ]4(?!\.\d)",
    ),
    (
        "claude-haiku-4.5",
        "Claude Haiku 4.5",
        r"Claude[- ]Haiku[- ]4\.5",
    ),
    ("gpt-5.4-mini", "GPT-5.4 mini", r"GPT[- ]5\.4[- ]mini"),
    ("gpt-5.4", "GPT-5.4", r"GPT[- ]5\.4(?!\s*[- ]mini)"),
    ("gpt-5.3-codex", "GPT-5.3 Codex", r"GPT[- ]5\.3[- ]codex"),
    ("gpt-5.2-codex", "GPT-5.2 Codex", r"GPT[- ]5\.2[- ]codex"),
    ("gpt-5.2", "GPT-5.2", r"GPT[- ]5\.2(?!\s*[- ]codex)"),
    ("gpt-5.1", "GPT-5.1", r"GPT[- ]5\.1"),
    ("gpt-5-mini", "GPT-5 mini", r"GPT[- ]5[- ]mini"),
    ("gpt-4.1", "GPT-4.1", r"GPT[- ]4\.1"),
];

fn match_model_label(text: &str) -> Option<SessionUsageModel> {
    static PATTERNS: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
        let patterns = MODEL_PATTERNS.iter();
        patterns
            .map(|(_, _, pattern)| JsRegex::new(pattern, "i"))
            .collect()
    });
    let found = PATTERNS.iter().position(|pattern| pattern.is_match(text))?;
    let (id, display_name, _) = MODEL_PATTERNS[found];
    Some(named_model(id, display_name))
}

/// `prettifyModelId(id)`
#[must_use]
pub fn prettify_model_id(id: &str) -> String {
    static WORD_START: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\b\w", "g"));
    let after = |vendor: &str| {
        let (start, rest) = id.split_at_checked(vendor.len())?;
        start.eq_ignore_ascii_case(vendor).then_some(rest)
    };
    if let Some(rest) = after("gpt-") {
        let version = rest.split_once('-');
        let version =
            version.filter(|(number, _)| number.starts_with(|first: char| first.is_ascii_digit()));
        return match version {
            Some((number, name)) => format!("GPT-{number} {name}"),
            None => format!("GPT-{rest}"),
        };
    }
    if let Some(rest) = after("claude-") {
        let words = rest.replace('-', " ");
        let named = WORD_START.replace_all_with(&words, |start| {
            start
                .get(0)
                .map_or("", |start| start.as_str())
                .to_ascii_uppercase()
        });
        return format!("Claude {named}");
    }
    id.to_owned()
}
