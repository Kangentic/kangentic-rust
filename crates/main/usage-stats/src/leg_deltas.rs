//! What each run of a resumed conversation cost by itself.
//!
//! An agent reports the cost and the duration of the whole conversation, so a later run's figure holds the
//! earlier runs' too.

use indexmap::IndexMap;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

/// What one session record last reported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegReading {
    pub record_id: String,
    /// The conversation it belongs to. A run with none stands alone.
    pub lineage_id: Option<String>,
    pub started_at: String,
    pub cumulative_cost_usd: Option<Number>,
    pub cumulative_duration_ms: Option<Number>,
}

/// One record's own part of its conversation's figures.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegShare {
    pub cost_usd: Option<Number>,
    pub duration_ms: Option<Number>,
}

impl LegReading {
    fn is_prior_to(&self, other: &Self) -> bool {
        (&self.started_at, &self.record_id) < (&other.started_at, &other.record_id)
    }
}

/// Each record's share, by record id. A record that reported no cost has none, whatever its duration.
#[must_use]
pub fn leg_deltas(readings: &[LegReading]) -> IndexMap<String, LegShare> {
    let share_of = |reading: &LegReading| {
        if reading.cumulative_cost_usd.is_none() {
            return LegShare {
                cost_usd: None,
                duration_ms: None,
            };
        }
        let priors: Vec<&LegReading> = readings
            .iter()
            .filter(|candidate| {
                reading.lineage_id.is_some()
                    && candidate.lineage_id == reading.lineage_id
                    && candidate.cumulative_cost_usd.is_some()
                    && candidate.is_prior_to(reading)
            })
            .collect();
        LegShare {
            cost_usd: share(reading, &priors, |leg| leg.cumulative_cost_usd),
            duration_ms: share(reading, &priors, |leg| leg.cumulative_duration_ms),
        }
    };
    let mut shares = IndexMap::new();
    for reading in readings {
        shares.insert(reading.record_id.clone(), share_of(reading));
    }
    shares
}

fn share(
    reading: &LegReading,
    priors: &[&LegReading],
    pick: impl Fn(&LegReading) -> Option<Number>,
) -> Option<Number> {
    let own = pick(reading)?.get();
    let baseline = priors
        .iter()
        .filter_map(|prior| pick(prior))
        .fold(0.0, |highest: f64, value| highest.max(value.get()));
    Some((own - baseline).max(0.0).into())
}
