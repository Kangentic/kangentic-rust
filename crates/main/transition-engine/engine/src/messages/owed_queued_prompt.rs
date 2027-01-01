//! The prompt of a resume that was queued and never ran.

use kangentic_shared_domain::js::trim;
use kangentic_shared_types::SessionRecord;

/// The prompt a session's record still owes a task in this column. None once the task is in another one.
#[must_use]
pub fn owed_queued_prompt_of<'a>(
    record: Option<&'a SessionRecord>,
    swimlane_id: &str,
) -> Option<&'a str> {
    let record = record?;
    let owed_in = record.prompt_owed_swimlane_id.as_deref()?;
    if owed_in.is_empty() || owed_in != swimlane_id {
        return None;
    }
    record
        .prompt
        .as_deref()
        .filter(|prompt| !trim(prompt).is_empty())
}
