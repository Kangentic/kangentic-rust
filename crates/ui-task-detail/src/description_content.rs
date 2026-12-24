//! Whether a task has anything for its description strip: `description-content.ts`.

use kangentic_shared_types::Task;

#[must_use]
pub fn task_has_description_content(task: &Task, saved_attachment_count: usize) -> bool {
    !task.description.is_empty()
        || saved_attachment_count > 0
        || task.priority > 0.0
        || !task.labels.is_empty()
}
