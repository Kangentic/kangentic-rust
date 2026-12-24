//! Keeps the monitor's rows the same rows while nothing in them changed: `monitor-rows.ts`.

use std::collections::HashMap;

use kangentic_shared_types::MonitorSessionRow;

use crate::{Rows, Shared};

/// Whether a card would draw both rows alike.
///
/// The original looks four objects deep and takes any object below that for another one. Only the plan of a
/// step lies that deep, so a row with one counts as changed each time it comes, as it does there.
#[must_use]
pub fn monitor_rows_equal(left: &MonitorSessionRow, right: &MonitorSessionRow) -> bool {
    let mut steps = left.track.iter().flat_map(|track| &track.steps);
    left == right && !steps.any(|step| matches!(step.plan, Some(Some(_))))
}

/// The rows of a new snapshot. A row that did not change stays the row it was, and when none did and the order
/// is the same, so does the list.
#[must_use]
pub fn reconcile_monitor_rows(
    previous: &Rows<MonitorSessionRow>,
    incoming: Vec<MonitorSessionRow>,
) -> Rows<MonitorSessionRow> {
    let known: HashMap<&str, &Shared<MonitorSessionRow>> = previous
        .iter()
        .map(|row| (row.session_id.as_str(), row))
        .collect();
    let next: Vec<Shared<MonitorSessionRow>> = incoming
        .into_iter()
        .map(|row| match known.get(row.session_id.as_str()) {
            Some(held) if monitor_rows_equal(held, &row) => Shared::clone(held),
            _ => Shared::new(row),
        })
        .collect();
    if next == **previous {
        previous.clone()
    } else {
        Shared::new(next)
    }
}
