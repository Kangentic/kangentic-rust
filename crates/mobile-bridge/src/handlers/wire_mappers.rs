//! Turns the app's rows into what a phone reads.

use kangentic_mobile_protocol::events::payloads::BoardTaskQueuePlace;
use kangentic_shared_domain::sessions::QueuePlace;

/// Where a queued task is in line. `global_max_agents` is the limit the line of all projects waits under. A
/// column has its own.
#[must_use]
pub fn queue_place_wire(place: &QueuePlace<'_>, global_max_agents: Option<f64>) -> BoardTaskQueuePlace {
    let count = |count: usize| u64::try_from(count).unwrap_or(u64::MAX);
    match place {
        QueuePlace::Column {
            position,
            total,
            line,
        } => BoardTaskQueuePlace {
            kind: "column".to_owned(),
            position: count(*position),
            total: count(*total),
            column_name: Some(line.column_name.clone()),
            max_agents: Some(line.max_agents.get()),
        },
        QueuePlace::Global { position, total, .. } => BoardTaskQueuePlace {
            kind: "global".to_owned(),
            position: count(*position),
            total: count(*total),
            column_name: None,
            max_agents: global_max_agents,
        },
    }
}
