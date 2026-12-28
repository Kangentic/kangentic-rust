//! `session-history-parser.ts`: what a session's `updates.jsonl` says about its use, and the names Grok gives its
//! models.

use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Activity, Number, SessionUsageCost, SessionUsageModel, SessionUsagePatch,
    SessionUsagePatchContextWindow,
};
use serde::Serialize;
use serde_json::Value;

use super::session_paths::grok_home_directory;
use crate::disk::modified_ms;
use crate::json::{Record, filled_text, object, parse, parse_record, text};
use crate::text::{filled, lines};
use crate::{Machine, SessionReading, lock};

/// Grok counts what a session cost in these.
const USD_PER_TICK: f64 = 1e-10;

/// What `models_cache.json` said when it was last read.
struct ModelsCache {
    path: String,
    modified_ms: f64,
    windows: IndexMap<String, f64>,
    display_names: IndexMap<String, String>,
}

/// The models Grok knows, from the file it keeps them in. Every session of the app shares one.
///
/// Kept from the original: it is always the file of this computer, for a Grok elsewhere too.
pub struct GrokModels {
    machine: Machine,
    /// `modelsCacheMemo`
    read: Mutex<Option<Arc<ModelsCache>>>,
}

impl GrokModels {
    #[must_use]
    pub fn new(machine: Machine) -> Self {
        Self {
            machine,
            read: Mutex::default(),
        }
    }

    /// `loadModelsCacheMemo()`: reads the file again once it has changed.
    fn load(&self) -> Option<Arc<ModelsCache>> {
        let (disk, platform) = (&*self.machine.disk, self.machine.platform);
        let path = platform.join(&[
            &grok_home_directory(&self.machine, None),
            "models_cache.json",
        ]);
        let modified_ms = modified_ms(&disk.stat(&path).ok()?);
        let mut read = lock(&self.read);
        if let Some(cache) = read.as_ref()
            && cache.path == path
            && cache.modified_ms == modified_ms
        {
            return Some(Arc::clone(cache));
        }
        let file = parse(&disk.read_text(&path).ok()?)?;
        let models = file.as_object().and_then(|file| object(file, "models"));
        let models = models.map(js::in_property_order).unwrap_or_default();
        let mut cache = ModelsCache {
            path,
            modified_ms,
            windows: IndexMap::new(),
            display_names: IndexMap::new(),
        };
        for (id, model) in models {
            let Some(info) = model.as_object().and_then(|model| object(model, "info")) else {
                continue;
            };
            let window = info.get("context_window").and_then(Value::as_f64);
            if let Some(window) = window.filter(|window| *window > 0.0) {
                cache.windows.insert(id.clone(), window);
            }
            if let Some(name) = filled_text(info, "name") {
                cache.display_names.insert(id.clone(), name.to_owned());
            }
        }
        let cache = Arc::new(cache);
        *read = Some(Arc::clone(&cache));
        Some(cache)
    }

    /// `grokModelContextWindow(modelId)`
    #[must_use]
    pub fn context_window(&self, model_id: &str) -> Option<f64> {
        self.load()?.windows.get(model_id).copied()
    }

    /// `grokCachedModelDisplayName(modelId)`
    #[must_use]
    pub fn cached_display_name(&self, model_id: &str) -> Option<String> {
        self.load()?.display_names.get(model_id).cloned()
    }

    /// `grokModelDisplayName(modelId)`
    #[must_use]
    pub fn display_name(&self, model_id: &str) -> String {
        self.cached_display_name(model_id)
            .unwrap_or_else(|| model_id.to_owned())
    }

    /// `grokModelIdFromDisplayName(displayName)`
    #[must_use]
    pub fn id_from_display_name(&self, display_name: &str) -> Option<String> {
        let cache = self.load()?;
        let shown = js::trim(display_name);
        if shown.is_empty() {
            return None;
        }
        if cache.display_names.contains_key(shown) {
            return Some(shown.to_owned());
        }
        let shown = shown.to_lowercase();
        let mut names = cache.display_names.iter();
        let found = names.find(|(_, name)| js::trim(name).to_lowercase() == shown);
        found.map(|(id, _)| id.clone())
    }

    /// `GrokSessionHistoryParser.parse(content, mode)`: what these lines of `updates.jsonl` say.
    #[must_use]
    pub fn parse_session_history(&self, content: &str) -> GrokSessionReading {
        let mut told = Told::default();
        for line in lines(content).filter(|line| !line.is_empty()) {
            if let Some(entry) = parse_record(line) {
                told.read(&entry);
            }
        }
        let (usage, partial_cost) = self.usage_of(&told);
        GrokSessionReading {
            reading: SessionReading {
                usage,
                events: Vec::new(),
                activity: told.activity,
            },
            partial_cost,
        }
    }

    /// `buildUsage(captured)`
    fn usage_of(&self, told: &Told) -> (Option<SessionUsagePatch>, Option<PartialCost>) {
        if told.model_id.is_none() && told.context_tokens.is_none() && told.cost_usd.is_none() {
            return (None, None);
        }
        let window_size = told
            .model_id
            .as_deref()
            .and_then(|id| self.context_window(id));
        let used = told.context_tokens;
        let context_window = SessionUsagePatchContextWindow {
            used_percentage: used
                .zip(window_size)
                .map(|(used, size)| Number::new(used / size * 100.0)),
            used_tokens: used.map(Number::new),
            total_input_tokens: used.map(Number::new),
            total_output_tokens: told.output_tokens.map(Number::new),
            context_window_size: window_size.map(Number::new),
            ..SessionUsagePatchContextWindow::default()
        };
        let model = told.model_id.as_ref().map(|id| SessionUsageModel {
            display_name: self.display_name(id),
            id: id.clone(),
            effort: None,
            reported_by_agent: Some(true),
        });
        let mut usage = SessionUsagePatch {
            model,
            context_window: (context_window != SessionUsagePatchContextWindow::default())
                .then_some(context_window),
            ..SessionUsagePatch::default()
        };
        let (cost, duration) = (told.cost_usd, told.api_duration_ms);
        let partial_cost = match (cost.map(Number::new), duration.map(Number::new)) {
            (Some(total_cost_usd), Some(total_duration_ms)) => {
                usage.cost = Some(SessionUsageCost {
                    total_cost_usd,
                    total_duration_ms,
                });
                None
            }
            (None, None) => None,
            (total_cost_usd, total_duration_ms) => Some(PartialCost {
                total_cost_usd,
                total_duration_ms,
            }),
        };
        (Some(usage), partial_cost)
    }
}

/// The half of a session's cost that lines told, where they did not tell the other half.
///
/// The original's patch may hold one of the two, and what it lacks stays as it was. [`SessionUsagePatch`] holds
/// both or none.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartialCost {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_cost_usd: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_duration_ms: Option<Number>,
}

/// `SessionHistoryParseResult` of a Grok session.
#[derive(Debug, Clone, PartialEq)]
pub struct GrokSessionReading {
    pub reading: SessionReading,
    /// To be laid over the cost the session has. `reading` then has none.
    pub partial_cost: Option<PartialCost>,
}

/// What the lines read so far said last.
#[derive(Default)]
struct Told {
    model_id: Option<String>,
    context_tokens: Option<f64>,
    output_tokens: Option<f64>,
    cost_usd: Option<f64>,
    api_duration_ms: Option<f64>,
    activity: Option<Activity>,
}

impl Told {
    fn read(&mut self, entry: &Record) {
        let Some(params) = object(entry, "params") else {
            return;
        };
        let number = |record: &Record, key: &str| record.get(key).and_then(Value::as_f64);
        let total = object(params, "_meta").and_then(|meta| number(meta, "totalTokens"));
        self.context_tokens = total.or(self.context_tokens);
        let Some(update) = object(params, "update") else {
            return;
        };
        match text(update, "sessionUpdate") {
            Some("user_message_chunk") => {
                let model = object(update, "_meta").and_then(|meta| filled_text(meta, "modelId"));
                if let Some(model) = model {
                    self.model_id = Some(model.to_owned());
                }
                self.activity = Some(Activity::Thinking);
            }
            Some(
                "agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update",
            ) => {
                self.activity = Some(Activity::Thinking);
            }
            Some("turn_completed") => {
                self.activity = Some(Activity::Idle);
                let Some(usage) = object(update, "usage") else {
                    return;
                };
                self.output_tokens = number(usage, "outputTokens").or(self.output_tokens);
                let cost = number(usage, "costUsdTicks").map(|ticks| ticks * USD_PER_TICK);
                self.cost_usd = cost.or(self.cost_usd);
                self.api_duration_ms = number(usage, "apiDurationMs").or(self.api_duration_ms);
                if filled(self.model_id.as_deref()).is_none()
                    && let Some(models) = object(usage, "modelUsage")
                    && let Some((last, _)) = js::in_property_order(models).last()
                {
                    self.model_id = Some((*last).clone());
                }
            }
            // Once Grok has given up, nothing works on the turn any more.
            Some("retry_state") if text(update, "type") != Some("failed") => {
                self.activity = Some(Activity::Thinking);
            }
            _ => {}
        }
    }
}
