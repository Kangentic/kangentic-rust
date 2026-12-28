//! `src/shared/board/restore-lane-order.ts`: where a restored card lands in its column.

use kangentic_shared_types::Number;

/// The column's ids with the restored one at the slot asked for, or last when there is no such slot.
#[must_use]
pub fn restored_lane_order(
    lane_task_ids: &[String],
    restored_id: &str,
    requested_index: Option<Number>,
) -> Vec<String> {
    let mut ordered: Vec<String> = lane_task_ids
        .iter()
        .filter(|id| *id != restored_id)
        .cloned()
        .collect();
    let slot = requested_index
        .and_then(Number::as_i64)
        .and_then(|index| usize::try_from(index).ok())
        .filter(|index| *index <= ordered.len())
        .unwrap_or(ordered.len());
    ordered.insert(slot, restored_id.to_owned());
    ordered
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn puts_a_card_back() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "restored-lane-order") {
            case.assert_returns(&restored_lane_order(
                &case.argument::<Vec<String>>(0),
                &case.argument::<String>(1),
                case.argument(2),
            ));
        }
        let lane = ["a".to_owned()];
        assert_eq!(
            restored_lane_order(&lane, "b", Some(Number::new(f64::NAN))),
            ["a", "b"]
        );
    }
}
