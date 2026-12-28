//! `stream-parser.ts`: the model and the used context, as Grok's screen shows them.

use std::sync::{Arc, LazyLock};

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::terminal::read_tui_model_name;
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::strip_ansi_control_codes;
use kangentic_shared_types::{
    Number, SessionUsageModel, SessionUsagePatch, SessionUsagePatchContextWindow,
};

use super::session_history::GrokModels;

/// A smaller number after the slash is no context window.
const MIN_WINDOW_TOKENS: f64 = 32_000.0;
/// How much of the last chunk is kept, because the line can arrive in two.
const TAIL: usize = 96;

/// How full the context is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Occupancy {
    percent: f64,
    /// Those used, and all there are.
    tokens: Option<(f64, f64)>,
}

/// Reads one session's output, chunk by chunk.
pub struct GrokTuiParser {
    models: Arc<GrokModels>,
    last_occupancy: Option<Occupancy>,
    last_model: Option<String>,
    tail: String,
    tail_cut: bool,
    /// The last name looked for among Grok's models, and whether it is one.
    last_checked: Option<(String, bool)>,
}

impl GrokTuiParser {
    #[must_use]
    pub const fn new(models: Arc<GrokModels>) -> Self {
        Self {
            models,
            last_occupancy: None,
            last_model: None,
            tail: String::new(),
            tail_cut: false,
            last_checked: None,
        }
    }

    /// `parseTelemetry(data)`: what is new on the screen. It may read Grok's file of models.
    pub fn parse_telemetry(&mut self, data: &str) -> Option<SessionUsagePatch> {
        let (occupancy, model) = self.read_status(data);
        if occupancy.is_none() && model.is_none() {
            return None;
        }
        let context_window = occupancy.map(|occupancy| SessionUsagePatchContextWindow {
            used_percentage: Some(Number::new(occupancy.percent)),
            used_tokens: occupancy.tokens.map(|(used, _)| Number::new(used)),
            context_window_size: occupancy.tokens.map(|(_, window)| Number::new(window)),
            ..SessionUsagePatchContextWindow::default()
        });
        let model = model.map(|display_name| SessionUsageModel {
            id: self
                .models
                .id_from_display_name(&display_name)
                .unwrap_or_else(|| display_name.clone()),
            display_name,
            effort: None,
            reported_by_agent: Some(true),
        });
        Some(SessionUsagePatch {
            model,
            context_window,
            ..SessionUsagePatch::default()
        })
    }

    /// `readTuiStatus(data)`: what this chunk shows that the last one did not.
    fn read_status(&mut self, data: &str) -> (Option<Occupancy>, Option<String>) {
        static PERMISSION: LazyLock<JsRegex> = LazyLock::new(|| {
            JsRegex::new(
                r"\u00b7\s*(?:always-approve|bypass-permissions|bypassPermissions|accept-edits|acceptEdits|dont-ask|dontAsk|never-ask|default|plan|auto)\b",
                "gi",
            )
        });
        let carried = self.tail.len();
        let carried_was_cut = self.tail_cut;
        let scan = std::mem::take(&mut self.tail) + &strip_ansi_control_codes(data);
        let kept = js::last_units(&scan, TAIL);
        if kept.len() < scan.len() {
            // A cut inside an emoji leaves half of it in the original, and that is a character of the line too.
            let half = if js::length(kept) < TAIL {
                "\u{fffd}"
            } else {
                ""
            };
            self.tail = [half, kept].concat();
            self.tail_cut = true;
        } else {
            self.tail.clone_from(&scan);
        }

        let shown = read_occupancy(&scan, carried);
        // `readTuiModelFromPermission(...)`: the model stands before the way it asks for approval.
        let dots = PERMISSION
            .captures_iter(&scan)
            .filter_map(|found| found.get(0));
        let dot = dots.filter(|dot| dot.end() > carried).last();
        let name = dot.and_then(|dot| grok_model_name_before(&scan, dot.start(), carried_was_cut));
        let from_permission = name.filter(|name| self.is_grok_model(name));

        let mut occupancy = shown.map(|(occupancy, _)| occupancy);
        let mut from_percent = None;
        if let Some((Occupancy { tokens: None, .. }, start)) = shown {
            from_percent = grok_model_name_before(&scan, start, carried_was_cut)
                .filter(|name| self.is_grok_model(name));
            // A percentage with no model before it is about something else.
            occupancy = occupancy.filter(|_| from_percent.is_some());
        }
        let model = from_permission.or(from_percent);

        let occupancy = occupancy.filter(|occupancy| self.last_occupancy != Some(*occupancy));
        self.last_occupancy = occupancy.or(self.last_occupancy);
        let model = model.filter(|model| self.last_model.as_ref() != Some(model));
        if model.is_some() {
            self.last_model.clone_from(&model);
        }
        (occupancy, model)
    }

    /// `grokModelNameOrNull(name)`: whether a name is one of Grok's, by its start or by Grok's file of models.
    fn is_grok_model(&mut self, name: &str) -> bool {
        static GROK: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^grok\b", "i"));
        if GROK.is_match(name) {
            return true;
        }
        match &self.last_checked {
            Some((checked, is_grok)) if checked == name => *is_grok,
            _ => {
                let is_grok = self.models.id_from_display_name(name).is_some();
                self.last_checked = Some((name.to_owned(), is_grok));
                is_grok
            }
        }
    }
}

/// `readGrokTuiModelName(...)`: the name without the effort drawn after it.
fn grok_model_name_before(scan: &str, start: usize, scan_start_cut: bool) -> Option<String> {
    static EFFORT: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"(?:\s+\((?:xhigh|high|medium|low)\)|\s+(?:xhigh|high|medium|low))$",
            "i",
        )
    });
    read_tui_model_name(scan, start, scan_start_cut, |line| EFFORT.replace(line, ""))
}

/// `readTuiOccupancy(scan, carriedLength)`, and where it starts. A count of tokens wins over a percentage.
fn read_occupancy(scan: &str, carried: usize) -> Option<(Occupancy, usize)> {
    static FRACTION: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"\b(\d+(?:\.\d+)?)\s*([kKmM])\s*\/\s*(\d+(?:\.\d+)?)\s*([kKmM])\b",
            "g",
        )
    });
    static PERCENT: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"\u00b7\s*(\d+(?:\.\d+)?)\s*%", "g"));
    let fractions = FRACTION.captures_iter(scan).filter_map(|found| {
        let whole = found.get(0).filter(|whole| whole.end() > carried)?;
        let count =
            |number, unit| token_count(found.get(number)?.as_str(), found.get(unit)?.as_str());
        let (used, window) = (count(1, 2)?, count(3, 4)?);
        let occupancy = Occupancy {
            percent: used / window * 100.0,
            tokens: Some((used, window)),
        };
        (window >= MIN_WINDOW_TOKENS && used <= window).then_some((occupancy, whole.start()))
    });
    let percentages = PERCENT.captures_iter(scan).filter_map(|found| {
        let whole = found.get(0).filter(|whole| whole.end() > carried)?;
        let occupancy = Occupancy {
            percent: finite(found.get(1)?.as_str())?.min(100.0),
            tokens: None,
        };
        Some((occupancy, whole.start()))
    });
    fractions.last().or_else(|| percentages.last())
}

fn finite(digits: &str) -> Option<f64> {
    digits
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
}

/// `compactTokenCount(value, unit)`: `1.5M` is 1,500,000.
fn token_count(digits: &str, unit: &str) -> Option<f64> {
    let scale = if unit.eq_ignore_ascii_case("m") {
        1_000_000.0
    } else {
        1_000.0
    };
    Some(js::round(finite(digits)? * scale))
}
