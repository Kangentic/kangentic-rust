//! `GrokAdapter.runtime`.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agent_grok::Machine;
use kangentic_agent_grok::{
    GrokAdapter, GrokModels, GrokSessionReading, GrokTuiParser, PartialCost,
};
use kangentic_pty_host::core::agent::{StreamParser, StreamTelemetry, TerminalAgent};
use kangentic_pty_lifecycle::readers::session_history_reader::{HistoryParser, HistoryReading};
use kangentic_shared_types::{Number, SessionUsageCost};

use super::reading_of_session;
use crate::parts::{History, Runtime, StatusFile};
use crate::terminal::Reader;

pub(crate) fn runtime(adapter: &Arc<GrokAdapter>) -> Runtime {
    let (locates, parses) = (Arc::clone(adapter), Arc::clone(adapter));
    Runtime {
        status_file: Some(StatusFile::of_events(GrokAdapter::parse_event)),
        history: Some(History {
            locate: Rc::new(move |lookup| {
                let adapter = Arc::clone(&locates);
                Box::pin(async move {
                    let (id, target) = (&lookup.agent_session_id, lookup.cli_target.as_ref());
                    adapter
                        .locate_new_session_history(id, &lookup.cwd, target)
                        .await
                })
            }),
            parser: Rc::new(move |_| parser(&parses)),
            is_full_rewrite: GrokAdapter::SESSION_HISTORY_IS_FULL_REWRITE,
            suppresses_output_guess: true,
        }),
        stream_suppresses_output_guess: GrokAdapter::SUPPRESSES_PTY_FALLBACK,
        ..Runtime::of(ActivitySource::HooksAndPty)
    }
}

/// The lines can tell half of a cost, and the session then keeps the other half. This file is all that tells a Grok
/// session's cost, so what it said so far is what the session has.
fn parser(adapter: &Arc<GrokAdapter>) -> HistoryParser {
    let adapter = Arc::clone(adapter);
    let mut cost = SessionUsageCost {
        total_cost_usd: Number::ZERO,
        total_duration_ms: Number::ZERO,
    };
    Box::new(move |content, _| {
        Ok(with_whole_cost(
            adapter.parse_session_history(content),
            &mut cost,
        ))
    })
}

fn with_whole_cost(told: GrokSessionReading, cost: &mut SessionUsageCost) -> HistoryReading {
    let mut reading = reading_of_session(told.reading);
    if let Some(usage) = &mut reading.usage {
        if let Some(PartialCost {
            total_cost_usd,
            total_duration_ms,
        }) = told.partial_cost
        {
            usage.cost = Some(SessionUsageCost {
                total_cost_usd: total_cost_usd.unwrap_or(cost.total_cost_usd),
                total_duration_ms: total_duration_ms.unwrap_or(cost.total_duration_ms),
            });
        }
        if let Some(told) = &usage.cost {
            cost.clone_from(told);
        }
    }
    reading
}

/// `machine` is where the host reads the file with Grok's models.
pub(crate) fn terminal(machine: Machine) -> Rc<dyn TerminalAgent> {
    let models = Arc::new(GrokModels::new(machine));
    Rc::new(Reader {
        stream: Some(Box::new(move || {
            Box::new(GrokOutput(GrokTuiParser::new(Arc::clone(&models))))
        })),
        ..Reader::of(GrokAdapter::detect_first_output)
    })
}

struct GrokOutput(GrokTuiParser);

impl StreamParser for GrokOutput {
    fn parse_telemetry(&mut self, data: &str) -> StreamTelemetry {
        StreamTelemetry {
            usage: self.0.parse_telemetry(data),
            events: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use kangentic_agent_grok::SessionReading;
    use kangentic_shared_types::SessionUsagePatch;

    use super::*;

    /// `mergeUsage` of the original lays `{ totalDurationMs }` over the cost the session has.
    #[test]
    fn half_a_cost_leaves_the_other_half() {
        let mut cost = SessionUsageCost {
            total_cost_usd: Number::ZERO,
            total_duration_ms: Number::ZERO,
        };
        let mut told = |whole: Option<(f64, f64)>, partial: Option<(Option<f64>, Option<f64>)>| {
            let usage = SessionUsagePatch {
                cost: whole.map(|(usd, ms)| SessionUsageCost {
                    total_cost_usd: Number::new(usd),
                    total_duration_ms: Number::new(ms),
                }),
                ..SessionUsagePatch::default()
            };
            let reading = GrokSessionReading {
                reading: SessionReading {
                    usage: Some(usage),
                    events: Vec::new(),
                    activity: None,
                },
                partial_cost: partial.map(|(usd, ms)| PartialCost {
                    total_cost_usd: usd.map(Number::new),
                    total_duration_ms: ms.map(Number::new),
                }),
            };
            let cost = with_whole_cost(reading, &mut cost)
                .usage
                .and_then(|usage| usage.cost);
            cost.map(|cost| (cost.total_cost_usd.get(), cost.total_duration_ms.get()))
        };
        assert_eq!(told(None, None), None);
        assert_eq!(told(None, Some((None, Some(5.0)))), Some((0.0, 5.0)));
        assert_eq!(told(Some((2.0, 7.0)), None), Some((2.0, 7.0)));
        assert_eq!(told(None, Some((Some(3.0), None))), Some((3.0, 7.0)));
        // A reading that says nothing of the usage gets none from the cost that is kept.
        let silent = GrokSessionReading {
            reading: SessionReading {
                usage: None,
                events: Vec::new(),
                activity: None,
            },
            partial_cost: None,
        };
        assert!(with_whole_cost(silent, &mut cost).usage.is_none());
    }
}
