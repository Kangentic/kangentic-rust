//! What a session did and used, from what Cursor writes to its terminal: JSON lines in a run that prints, and the
//! status bar on its screen.

use std::sync::Arc;

use kangentic_agent_common::clock::Clock;
use kangentic_agent_launch::terminal::TuiStatusBarReader;
use kangentic_shared_domain::js::{self, in_property_order};
use kangentic_shared_types::{
    EventType, Number, SessionEvent, SessionUsageCost, SessionUsageModel,
    SessionUsagePatchContextWindow,
};

use super::capability_discovery::CursorModels;
use crate::SessionReading;
use crate::events::event;
use crate::json::{Record, count, filled_text, object, parse_record, text};
use crate::text::lines;

/// How many UTF-16 units of a line without an end are kept for the next part.
const MAX_CARRY: usize = 8_192;

/// `CursorStreamParser`, one for each session.
pub struct CursorStreamParser {
    models: Arc<CursorModels>,
    clock: Arc<dyn Clock>,
    carry: String,
    saw_init: bool,
    status_bar: TuiStatusBarReader,
}

impl CursorStreamParser {
    #[must_use]
    pub fn new(models: Arc<CursorModels>, clock: Arc<dyn Clock>) -> Self {
        Self {
            models,
            clock,
            carry: String::new(),
            saw_init: false,
            status_bar: TuiStatusBarReader::new(),
        }
    }

    /// `parseTelemetry(data)`: `None` when the text told nothing.
    pub fn parse_telemetry(&mut self, data: &str) -> Option<SessionReading> {
        let combined = std::mem::take(&mut self.carry) + data;
        let mut whole: Vec<&str> = lines(&combined).collect();
        let tail = whole.pop().unwrap_or_default();
        js::last_units(tail, MAX_CARRY).clone_into(&mut self.carry);

        let mut reading = SessionReading::default();
        for line in whole {
            // The escapes a terminal starts with can stand before the first line.
            let record = line
                .find('{')
                .and_then(|start| parse_record(&line[start..]));
            if let Some(record) = record {
                self.read_record(&record, &mut reading);
            }
        }
        if let Some(status) = self.status_bar.read(data) {
            let usage = reading.usage.get_or_insert_default();
            usage.context_window = Some(SessionUsagePatchContextWindow {
                used_percentage: Some(Number::new(status.percent)),
                ..SessionUsagePatchContextWindow::default()
            });
            if let Some(model) = status.model.filter(|model| !model.is_empty()) {
                usage.model = Some(self.reported_model(&model));
            }
        }
        (reading != SessionReading::default()).then_some(reading)
    }

    fn read_record(&mut self, record: &Record, reading: &mut SessionReading) {
        match (text(record, "type"), text(record, "subtype")) {
            (Some("system"), Some("init")) => {
                self.saw_init = true;
                if let Some(model) = filled_text(record, "model") {
                    reading.usage.get_or_insert_default().model = Some(self.reported_model(model));
                }
            }
            (Some("tool_call"), Some("started")) => {
                reading
                    .events
                    .push(self.tool_event(EventType::ToolStart, record));
            }
            (Some("tool_call"), Some("completed")) => {
                reading
                    .events
                    .push(self.tool_event(EventType::ToolEnd, record));
            }
            (Some("result"), Some("success")) => {
                let duration = count(record, "duration_ms");
                if duration > 0.0 {
                    reading.usage.get_or_insert_default().cost = Some(SessionUsageCost {
                        total_cost_usd: Number::ZERO,
                        total_duration_ms: Number::new(duration),
                    });
                }
                if self.saw_init {
                    reading.events.push(event(self.now(), EventType::Idle));
                }
            }
            _ => {}
        }
    }

    fn now(&self) -> Number {
        Number::new(self.clock.now_ms() as f64)
    }

    fn tool_event(&self, kind: EventType, record: &Record) -> SessionEvent {
        let name = tool_name(record);
        SessionEvent {
            tool: Some(name.to_owned()),
            detail: Some(name.to_owned()),
            ..event(self.now(), kind)
        }
    }

    fn reported_model(&self, display_name: &str) -> SessionUsageModel {
        SessionUsageModel {
            reported_by_agent: Some(true),
            ..self.models.model_shown_as(display_name)
        }
    }
}

/// The tool a call is of: the first key in it, such as `readToolCall`.
fn tool_name(record: &Record) -> &str {
    let call = object(record, "tool_call").map(in_property_order);
    let key = call.and_then(|call| call.first().map(|(key, _)| key.as_str()));
    key.map_or("tool", |key| key.strip_suffix("ToolCall").unwrap_or(key))
}
