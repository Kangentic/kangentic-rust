//! Where a task goes in its column: `task-ordering.ts`.

use kangentic_shared_types::Number;

/// `clampSlot`: a place from 0 to `max_slot`. The last one when the number is no place at all.
pub(crate) fn clamp_slot(requested: f64, max_slot: usize) -> usize {
    if !requested.is_finite() {
        return max_slot;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a cast to a whole number cuts the fraction off and stops at 0, as the original does"
    )]
    let slot = requested as usize;
    slot.min(max_slot)
}

/// `computeReorderedIds`: the ids asked for, then the others in the order they have.
pub(crate) fn compute_reordered_ids(current: &[String], requested: &[String]) -> Vec<String> {
    let others = current.iter().filter(|id| !requested.contains(id));
    requested.iter().chain(others).cloned().collect()
}

/// `computeIdsWithTaskAtSlot`
pub(crate) fn compute_ids_with_task_at_slot(
    current: &[String],
    task_id: &str,
    slot: f64,
) -> Vec<String> {
    let mut ids: Vec<String> = current
        .iter()
        .filter(|id| *id != task_id)
        .cloned()
        .collect();
    let target = clamp_slot(slot, ids.len());
    ids.insert(target, task_id.to_owned());
    ids
}

/// `resolveRawPosition`: the position of the task that has this place now.
pub(crate) fn resolve_raw_position(
    ordered: &[Number],
    ordinal: f64,
    append_position: Number,
) -> Number {
    let slot = clamp_slot(ordinal, ordered.len());
    ordered.get(slot).copied().unwrap_or(append_position)
}
