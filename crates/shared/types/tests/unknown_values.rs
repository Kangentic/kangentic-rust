//! A value the original's types do not list is kept as it was read, never refused and never changed.
#![expect(clippy::unwrap_used, reason = "a helper of the test below")]

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::*;
use serde::Serialize;
use serde::de::DeserializeOwned;

fn read_and_check<T: Serialize + DeserializeOwned>(case: &Case) -> T {
    let read: T = serde_json::from_str(&case.argument::<String>(1)).unwrap();
    case.assert_returns(&serde_json::to_string(&read).unwrap());
    read
}

#[test]
fn an_unknown_value_is_kept() {
    let cases = load(env!("CARGO_MANIFEST_DIR"), "unknown-values");
    assert_eq!(cases.len(), 21);
    for case in &cases {
        let name: String = case.argument(0);
        let is_unknown = match name.as_str() {
            "Swimlane" => {
                let lane: Swimlane = read_and_check(case);
                lane.role.unwrap().known().is_none()
                    && lane.permission_mode.unwrap().known().is_none()
            }
            "AgentExecutionServerAuth" => {
                matches!(read_and_check(case), AgentExecutionServerAuth::Unknown(_))
            }
            "BrowserAnnotationItem" => {
                matches!(read_and_check(case), BrowserAnnotationItem::Unknown(_))
            }
            "SerializedTileNode" => matches!(read_and_check(case), SerializedTileNode::Unknown(_)),
            "TranscriptEntry" => matches!(read_and_check(case), TranscriptEntry::Unknown(_)),
            "TranscriptBlock" => matches!(read_and_check(case), TranscriptBlock::Unknown(_)),
            "BoardAutomationConfig" => {
                let row: BoardAutomationConfig = read_and_check(case);
                row.filter.is_some_and(|filter| filter.read().is_none())
                    || row
                        .condition
                        .is_some_and(|condition| condition.read().is_none())
            }
            "BoardConfig" => {
                let board: BoardConfig = read_and_check(case);
                let rows_kept = [
                    board.columns.iter().any(|row| row.read().is_none()),
                    board
                        .actions
                        .iter()
                        .flatten()
                        .any(|row| row.read().is_none()),
                    board
                        .transitions
                        .iter()
                        .flatten()
                        .any(|row| row.read().is_none()),
                    board
                        .shortcuts
                        .iter()
                        .flatten()
                        .any(|row| row.read().is_none()),
                    board
                        .profiles
                        .iter()
                        .flatten()
                        .any(|row| row.read().is_none()),
                ];
                rows_kept == [true; 5]
            }
            "BoardColumnAutomations" => {
                let automations: BoardColumnAutomations = read_and_check(case);
                automations
                    .on_enter
                    .unwrap()
                    .iter()
                    .all(|row| row.read().is_none())
            }
            // Both keys are there and null, which clears what the team file sets.
            "BoardColumnConfig" => {
                let column: BoardColumnConfig = read_and_check(case);
                column.icon == Some(None) && column.plan_exit_target == Some(None)
            }
            _ => false,
        };
        assert!(is_unknown, "{name} was not read as unknown");
    }
}
