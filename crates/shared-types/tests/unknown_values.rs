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
    assert_eq!(cases.len(), 8);
    for case in &cases {
        let name: String = case.argument(0);
        let is_unknown = match name.as_str() {
            "Swimlane" => {
                let lane: Swimlane = read_and_check(case);
                lane.role.unwrap().known().is_none() && lane.permission_mode.unwrap().known().is_none()
            }
            "AgentExecutionServerAuth" => {
                matches!(read_and_check(case), AgentExecutionServerAuth::Unknown(_))
            }
            "BrowserAnnotationItem" => matches!(read_and_check(case), BrowserAnnotationItem::Unknown(_)),
            "SerializedTileNode" => matches!(read_and_check(case), SerializedTileNode::Unknown(_)),
            "TranscriptEntry" => matches!(read_and_check(case), TranscriptEntry::Unknown(_)),
            "TranscriptBlock" => matches!(read_and_check(case), TranscriptBlock::Unknown(_)),
            _ => false,
        };
        assert!(is_unknown, "{name} was not read as unknown");
    }
}
