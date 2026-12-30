//! A value the original's types do not list is kept as it was read, never refused and never changed.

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

/// The page tells entries apart by their key, also ones written by a later version.
#[test]
fn an_entry_that_is_not_known_still_has_a_key_of_its_own() {
    let key = |text: &str| {
        let entry: TranscriptEntry = serde_json::from_str(text).unwrap();
        assert!(matches!(entry, TranscriptEntry::Unknown(_)), "{text}");
        entry.key().into_owned()
    };
    assert_eq!(key(r#"{"kind":"later","uuid":"u1"}"#), "u1");
    assert_eq!(key(r#"{"kind":"later"}"#), "");
    // A result is also named by its call, written as a JavaScript template writes it.
    assert_eq!(
        key(r#"{"kind":"tool_result","toolUseId":5}"#),
        "undefined\u{0}5"
    );
}

/// A patch of the settings can hold a token, so what a log shows of it is only its keys.
#[test]
fn a_patch_of_the_settings_shows_its_keys_and_no_value() {
    let patch: ConfigPatch = serde_json::from_str(r#"{"terminal":{"shell":"secret"}}"#).unwrap();
    assert_eq!(format!("{patch:?}"), r#"ConfigPatch(["terminal"])"#);
}

/// The original writes the icon of an edited prompt before its message, and the team's file is compared as text.
#[test]
fn an_edited_prompt_is_written_with_its_icon_before_its_message() {
    let prompt = OwnPromptEntry {
        id: "a".to_owned(),
        name: "A".to_owned(),
        message: "m".to_owned(),
        icon: Some("i".to_owned()),
        is_as_edited: true,
    };
    assert_eq!(
        serde_json::to_string(&prompt).unwrap(),
        r#"{"id":"a","name":"A","icon":"i","message":"m"}"#
    );
}

/// A field that only ever holds `true` refuses anything else, and says what it takes.
#[test]
fn a_fixed_value_refuses_another_and_names_the_one_it_takes() {
    for (other, said) in [
        ("false", "false instead of true"),
        (r#""yes""#, "expected true"),
    ] {
        let refused = serde_json::from_str::<Is<true>>(other).unwrap_err();
        assert!(refused.to_string().contains(said), "{refused}");
    }
}
