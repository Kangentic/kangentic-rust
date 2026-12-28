//! Finds a task of the board by its id.

use std::collections::HashMap;

use kangentic_shared_types::Task;

/// Where each task stands in one list of tasks. The owner of the list makes a new one when the list changes,
/// where the original keeps one for each list it has seen.
#[derive(Debug, Clone, Default)]
pub struct BoardTaskIndex {
    places: HashMap<String, usize>,
}

impl BoardTaskIndex {
    /// When an id is there twice, the last one counts.
    #[must_use]
    pub fn new(tasks: &[Task]) -> Self {
        let places = tasks.iter().enumerate();
        Self {
            places: places
                .map(|(place, task)| (task.id.clone(), place))
                .collect(),
        }
    }

    /// The task's place in the list the index was made from.
    #[must_use]
    pub fn place(&self, task_id: &str) -> Option<usize> {
        self.places.get(task_id).copied()
    }

    /// The task, from the same list the index was made from.
    #[must_use]
    pub fn find<'a>(&self, tasks: &'a [Task], task_id: &str) -> Option<&'a Task> {
        tasks.get(self.place(task_id)?)
    }
}
