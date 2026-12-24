//! Where a session that waits for an agent slot stands in line.

use kangentic_shared_domain::sessions::{QueuePlace, queue_place_of};
use kangentic_shared_types::{QueueColumnLine, QueueTask};
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use serde::Serialize;

use crate::frame::use_frame;

/// [`QueuePlace`] with its own copy of the line, so that a component can keep it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum HeldQueuePlace {
    /// It waits for its column, which is at its limit.
    Column {
        position: usize,
        total: usize,
        line: QueueColumnLine,
    },
    /// It waits for any agent slot, in this line.
    Global {
        position: usize,
        total: usize,
        tasks: Vec<QueueTask>,
    },
}

impl From<QueuePlace<'_>> for HeldQueuePlace {
    fn from(place: QueuePlace<'_>) -> Self {
        match place {
            QueuePlace::Column {
                position,
                total,
                line,
            } => Self::Column {
                position,
                total,
                line: line.clone(),
            },
            QueuePlace::Global {
                position,
                total,
                tasks,
            } => Self::Global {
                position,
                total,
                tasks: tasks.iter().copied().cloned().collect(),
            },
        }
    }
}

/// The place of a session. `None` when it waits for nothing, or when there is no session.
#[must_use]
pub fn use_queue_place(session_id: Option<&str>) -> Option<HeldQueuePlace> {
    let snapshot = use_store(&use_frame().sessions, |state| state.queue_snapshot.clone());
    let session_id = session_id.filter(|id| !id.is_empty()).map(str::to_owned);
    use_memo_with((snapshot, session_id), |(snapshot, session_id)| {
        queue_place_of(snapshot, session_id.as_deref()?).map(HeldQueuePlace::from)
    })
}
