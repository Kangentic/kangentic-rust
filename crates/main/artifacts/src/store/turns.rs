//! Who writes to a task's artifacts when. Changes of one artifact run one after another, and the delete of a
//! task waits for all that began before it and holds back all that comes after.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tokio::runtime::Handle;
use tokio::sync::Semaphore;

use crate::lock;

/// Opens when what holds it ends, however it ends.
#[derive(Clone, Debug)]
struct Gate(Arc<Semaphore>);

impl Gate {
    fn new() -> Self {
        Self(Arc::new(Semaphore::new(0)))
    }

    async fn passed(&self) {
        // It never has a permit. Closing it is what ends the wait.
        let _ = self.0.acquire().await;
    }

    fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Default)]
struct State {
    /// The last change of each artifact, by task and artifact.
    chains: HashMap<(String, String), Gate>,
    /// Every change of a task that has not ended.
    writes: HashMap<String, Vec<Gate>>,
    deletes: HashMap<String, Gate>,
    delete_counts: HashMap<String, u64>,
    /// The folders a save is writing to now, with the artifact folder each belongs in.
    staging: HashMap<String, String>,
}

/// The order of the writes. The app has one, which every store shares, because each is made anew for a call.
#[derive(Default)]
pub struct WriteTurns {
    state: Mutex<State>,
}

/// A place in the order. It ends when it is dropped, and not before the ones it waits for.
pub(super) struct Turn {
    turns: Arc<WriteTurns>,
    task_id: String,
    key: Option<String>,
    before: Vec<Gate>,
    has_begun: AtomicBool,
    gate: Gate,
}

impl Turn {
    pub(super) async fn begun(&self) {
        for gate in &self.before {
            gate.passed().await;
        }
        self.has_begun.store(true, Ordering::Relaxed);
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let before = std::mem::take(&mut self.before);
        if !*self.has_begun.get_mut()
            && !before.is_empty()
            && let Ok(runtime) = Handle::try_current()
        {
            // Its caller gave up while it waited. The next one still has to wait for those before it.
            let place = Self {
                turns: self.turns.clone(),
                task_id: std::mem::take(&mut self.task_id),
                key: self.key.take(),
                before: Vec::new(),
                has_begun: AtomicBool::new(true),
                gate: self.gate.clone(),
            };
            runtime.spawn(async move {
                for gate in &before {
                    gate.passed().await;
                }
                drop(place);
            });
            return;
        }
        let mut state = lock(&self.turns.state);
        if let Some(key) = self.key.take() {
            let place = (self.task_id.clone(), key);
            if state
                .chains
                .get(&place)
                .is_some_and(|last| last.is(&self.gate))
            {
                state.chains.remove(&place);
            }
            if let Some(running) = state.writes.get_mut(&self.task_id) {
                running.retain(|gate| !gate.is(&self.gate));
                if running.is_empty() {
                    state.writes.remove(&self.task_id);
                }
            }
        } else if state
            .deletes
            .get(&self.task_id)
            .is_some_and(|last| last.is(&self.gate))
        {
            state.deletes.remove(&self.task_id);
        }
        drop(state);
        self.gate.0.close();
    }
}

impl WriteTurns {
    /// The next place among the changes with this key.
    pub(super) fn take(self: &Arc<Self>, task_id: &str, key: &str) -> Turn {
        let gate = Gate::new();
        let mut state = lock(&self.state);
        let place = (task_id.to_owned(), key.to_owned());
        let previous = state.chains.insert(place, gate.clone());
        let deleting = state.deletes.get(task_id).cloned();
        state
            .writes
            .entry(task_id.to_owned())
            .or_default()
            .push(gate.clone());
        Turn {
            turns: self.clone(),
            task_id: task_id.to_owned(),
            key: Some(key.to_owned()),
            before: previous.into_iter().chain(deleting).collect(),
            has_begun: AtomicBool::new(false),
            gate,
        }
    }

    /// The place of a delete of the whole task.
    pub(super) fn take_all(self: &Arc<Self>, task_id: &str) -> Turn {
        let gate = Gate::new();
        let mut state = lock(&self.state);
        let mut before = state.writes.get(task_id).cloned().unwrap_or_default();
        before.extend(state.deletes.insert(task_id.to_owned(), gate.clone()));
        Turn {
            turns: self.clone(),
            task_id: task_id.to_owned(),
            key: None,
            before,
            has_begun: AtomicBool::new(false),
            gate,
        }
    }

    /// How often the task was deleted, so a save can tell that it was in between.
    pub(super) fn deletes_of(&self, task_id: &str) -> u64 {
        lock(&self.state)
            .delete_counts
            .get(task_id)
            .copied()
            .unwrap_or(0)
    }

    pub(super) fn count_delete(&self, task_id: &str) {
        *lock(&self.state)
            .delete_counts
            .entry(task_id.to_owned())
            .or_default() += 1;
    }

    pub(super) fn begin_staging(&self, path: &str, parent: &str) {
        lock(&self.state)
            .staging
            .insert(path.to_owned(), parent.to_owned());
    }

    pub(super) fn end_staging(&self, path: &str) {
        lock(&self.state).staging.remove(path);
    }

    pub(super) fn is_staging(&self, path: &str) -> bool {
        lock(&self.state).staging.contains_key(path)
    }

    pub(super) fn is_staged_into(&self, folder: &str) -> bool {
        lock(&self.state)
            .staging
            .values()
            .any(|parent| parent == folder)
    }
}
