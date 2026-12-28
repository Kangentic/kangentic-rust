//! `src/shared/board/task-description-limit.ts`: how long a task's description may be.

use crate::js::length;

/// In UTF-16 units, as JavaScript counts a text.
pub const TASK_DESCRIPTION_MAX_LENGTH: usize = 27_500;

#[must_use]
pub fn task_description_too_long(overage: usize) -> String {
    format!(
        "The description is over the {TASK_DESCRIPTION_MAX_LENGTH} character limit by {overage}. Shorten it, or attach the rest as a file."
    )
}

/// How far over the limit a description is. One that was over it already may stay as long as it was.
#[must_use]
pub fn task_description_overage(description: &str, previous: Option<&str>) -> usize {
    let written = length(description);
    if previous.is_some_and(|previous| written <= length(previous)) {
        return 0;
    }
    written.saturating_sub(TASK_DESCRIPTION_MAX_LENGTH)
}

/// Why a description is refused, or `None` when it is fine.
#[must_use]
pub fn task_description_refusal(description: &str, previous: Option<&str>) -> Option<String> {
    let overage = task_description_overage(description, previous);
    (overage > 0).then(|| task_description_too_long(overage))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn refuses_a_longer_description() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "task-description-limit") {
            // A letter and how many of it, so the recording stays small.
            let repeated = |argument: usize| {
                let written: Option<(String, usize)> = case.argument(argument);
                written.map(|(letter, count)| letter.repeat(count))
            };
            let description = repeated(0).unwrap();
            let previous = repeated(1);
            case.assert_returns(&(
                task_description_overage(&description, previous.as_deref()),
                task_description_refusal(&description, previous.as_deref()),
            ));
        }
    }
}
