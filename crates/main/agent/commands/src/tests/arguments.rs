//! Arguments no recording can hold. A JavaScript object has its members in an order of its own before the original
//! sees it, the recorder stops at JavaScript's own errors, and one stored value differs from the original's.

use kangentic_shared_types::AutomationTrigger;
use serde_json::json;

use super::world::answers;
use crate::automations::read_condition_param;

/// Whole numbers come first in a JavaScript object, wherever the JSON has them.
#[test]
fn members_are_read_in_the_order_of_javascript() {
    let condition = json!({ "text": { "b": 1, "2": 1 } });
    let refusal =
        read_condition_param(Some(&condition), None, AutomationTrigger::TurnEnd).unwrap_err();
    assert!(
        refusal.starts_with("condition.text has an unknown key \"2\""),
        "{refusal}"
    );
    let answers = answers(&[
        ("create_task", json!({ "title": "New" })),
        (
            "link_pr",
            json!({ "taskId": "1", "branch": { "b": 1.0, "2": "é" } }),
        ),
    ]);
    let refusal = answers[1]["error"].as_str().unwrap();
    assert!(
        refusal.starts_with("branch {\"2\":\"é\",\"b\":1} is not a valid git branch name."),
        "{refusal}"
    );
}

/// The original stores the text, and spreads it into the headers as it sends them: `{ ...'a: b' }`.
#[test]
fn headers_given_as_text_are_one_for_each_character() {
    let hook = json!({ "name": "Hook", "type": "webhook", "url": "https://example.com", "headers": "a: b" });
    let answers = answers(&[(
        "set_automations",
        json!({ "column": "Executing", "automations": [hook] }),
    )]);
    let saved = &answers[0]["data"]["automations"][0];
    assert_eq!(saved["url"], json!("https://example.com"));
    assert_eq!(
        saved["headers"],
        json!({ "0": "a", "1": ":", "2": " ", "3": "b" })
    );
}

#[test]
fn a_profile_javascript_fails_on_is_not_saved() {
    let answers = answers(&[
        (
            "create_board_profile",
            json!({ "name": "Fast", "columns": { "Planning": null } }),
        ),
        ("list_board_profiles", json!({})),
        ("create_board_profile", json!({ "name": "Fast" })),
        (
            "update_board_profile",
            json!({ "profile": "Fast", "name": 5, "description": "Lost" }),
        ),
        ("list_board_profiles", json!({})),
    ]);
    assert_eq!(
        answers[0],
        json!("Cannot convert undefined or null to object")
    );
    assert_eq!(answers[1]["data"], json!([]));
    assert_eq!(answers[3], json!("newName.trim is not a function"));
    let profile = &answers[4]["data"][0];
    assert_eq!(profile["name"], json!("Fast"));
    assert_eq!(profile.get("description"), None);
}
