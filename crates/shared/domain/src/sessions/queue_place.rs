//! What a queued session waits for, and how many are ahead of it.

use std::collections::HashSet;
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_shared_types::{QueueColumnLine, QueueSnapshot, QueueTask};

/// A place in a line. The first is 1.
#[derive(Debug, Clone, PartialEq)]
pub enum QueuePlace<'a> {
    /// It waits for its column, which is at its limit.
    Column {
        position: usize,
        total: usize,
        line: &'a QueueColumnLine,
    },
    /// It waits for any agent slot, in this line.
    Global {
        position: usize,
        total: usize,
        tasks: Arc<[&'a QueueTask]>,
    },
}

/// The places of all queued sessions, by session id.
#[must_use]
pub fn queue_places_of(snapshot: &QueueSnapshot) -> IndexMap<&str, QueuePlace<'_>> {
    let mut places = IndexMap::new();
    // Holds `None` too, once a column holds a task that has no session. The original does the same.
    let mut held_by_column = HashSet::new();
    for line in &snapshot.columns {
        let room = line.max_agents.get() - line.holders.len() as f64;
        for (index, task) in line.waiting.iter().enumerate() {
            if (index as f64) < room {
                continue;
            }
            held_by_column.insert(task.session_id.as_deref());
            if let Some(session_id) = task.session_id.as_deref() {
                places.entry(session_id).or_insert(QueuePlace::Column {
                    position: index + 1,
                    total: line.waiting.len(),
                    line,
                });
            }
        }
    }
    let tasks: Arc<[&QueueTask]> = snapshot
        .global
        .iter()
        .filter(|task| !held_by_column.contains(&task.session_id.as_deref()))
        .collect();
    for (index, task) in tasks.iter().enumerate() {
        if let Some(session_id) = task.session_id.as_deref() {
            places
                .entry(session_id)
                .or_insert_with(|| QueuePlace::Global {
                    position: index + 1,
                    total: tasks.len(),
                    tasks: Arc::clone(&tasks),
                });
        }
    }
    places
}

#[must_use]
pub fn queue_place_of<'a>(snapshot: &'a QueueSnapshot, session_id: &str) -> Option<QueuePlace<'a>> {
    queue_places_of(snapshot).swap_remove(session_id)
}

/// The first queued session of each task and its place, by task id.
#[must_use]
pub fn queue_places_by_task_id(
    snapshot: &QueueSnapshot,
) -> IndexMap<&str, (&QueueTask, QueuePlace<'_>)> {
    let places = queue_places_of(snapshot);
    let mut by_task_id = IndexMap::new();
    for queued in &snapshot.global {
        let session_id = queued.session_id.as_deref().filter(|id| !id.is_empty());
        if let Some(place) = session_id.and_then(|id| places.get(id)) {
            by_task_id
                .entry(queued.task_id.as_str())
                .or_insert_with(|| (queued, place.clone()));
        }
    }
    by_task_id
}
