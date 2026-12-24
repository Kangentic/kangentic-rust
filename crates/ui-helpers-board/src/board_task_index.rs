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
    #[must_use]
    pub fn new(tasks: &[Task]) -> Self {
        Self::of_ids(tasks.iter().map(|task| task.id.as_str()))
    }

    /// When an id is there twice, the last one counts.
    pub(crate) fn of_ids<'a>(ids: impl Iterator<Item = &'a str>) -> Self {
        Self {
            places: ids
                .enumerate()
                .map(|(place, id)| (id.to_owned(), place))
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

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn finds_the_task_the_original_finds() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "find-board-task") {
            let ids: Vec<String> = case.argument(0);
            let index = BoardTaskIndex::of_ids(ids.iter().map(String::as_str));
            let place = index.place(&case.argument::<String>(1));
            // The recording's tasks are titled by their place.
            case.assert_returns(&place.map(|place| format!("task {place}")));
        }
    }
}
