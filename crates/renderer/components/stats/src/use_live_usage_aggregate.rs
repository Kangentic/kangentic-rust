//! What a group of sessions has used so far.

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::SessionUsage;
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::{Shared, Store};
use serde::Serialize;

use kangentic_ui_hooks::reactive::use_store;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct LiveUsageAggregate {
    /// In dollars.
    pub cost: f64,
    /// Tokens.
    pub input: f64,
    /// Tokens.
    pub output: f64,
    /// How many of the sessions said what they used.
    pub count: usize,
}

impl LiveUsageAggregate {
    #[must_use]
    pub fn add_up(
        session_usage: &IndexMap<String, Shared<SessionUsage>>,
        session_ids: &IndexSet<String>,
    ) -> Self {
        let of_group = session_usage
            .iter()
            .filter(|(id, _)| session_ids.contains(*id));
        of_group.fold(Self::default(), |sum, (_, usage)| Self {
            cost: sum.cost + usage.cost.total_cost_usd.get(),
            input: sum.input + usage.context_window.total_input_tokens.get(),
            output: sum.output + usage.context_window.total_output_tokens.get(),
            count: sum.count + 1,
        })
    }
}

/// `useLiveUsageAggregate`
#[must_use]
pub fn use_live_usage_aggregate(
    sessions: &Store<SessionState>,
    session_ids: IndexSet<String>,
) -> LiveUsageAggregate {
    use_store(sessions, move |state| {
        LiveUsageAggregate::add_up(&state.session_usage, &session_ids)
    })
}
