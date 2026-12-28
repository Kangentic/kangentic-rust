//! What the tabs save, ask and say: the cases of the `tests/ui/` specs that are about them. The texts are those the
//! specs expect. What only a browser shows is compared by the walks of `examples/original/walks.ts`.

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a case that does not read as expected fails its test"
)]

mod account_tabs;
mod agent_tab;
#[allow(clippy::unwrap_used, reason = "it is of the tests of that crate")]
#[path = "../../../../artifacts/tests/shared/mod.rs"]
mod artifacts;
#[path = "../../examples/pages/board_desk.rs"]
mod board_desk;
mod config_tabs;
#[path = "../../examples/pages/desk.rs"]
mod desk;
#[allow(clippy::unwrap_used, reason = "it is of the tests of that crate")]
#[path = "../../../../dialogs/forms/tests/shared/mod.rs"]
mod dialogs;
mod dictation_tab;
mod driver;
#[path = "../../../../board/examples/pages/app/keyboard.rs"]
mod keyboard;
mod list_tabs;
mod look_tabs;
mod mobile_devices_tab;
mod notice_tabs;
#[path = "../../../../common/examples/pages/outside.rs"]
mod outside;
mod plain_tabs;
#[path = "../../examples/pages/shown_tabs.rs"]
mod shown_tabs;
mod ssh_tab;

use serde_json::{Value, json};

pub const ALPHA: &str = "C:\\Users\\dev\\one";
pub const BETA: &str = "C:\\Users\\dev\\two";

/// Two projects, with the first one's board and settings open: `OPEN` of `fixtures/record/state.ts`.
pub fn open_project() -> Value {
    let project = |id: &str, name: &str, path: &str| {
        json!({
            "id": id, "name": name, "path": path, "github_url": null, "default_agent": "claude", "default_model": null,
            "default_effort": null, "group_id": null, "position": 0, "last_opened": "2026-06-09T12:00:00.000Z",
            "created_at": "2026-01-05T12:00:00.000Z",
        })
    };
    json!({
        "projects": [project("one", "Alpha", ALPHA), project("two", "Beta", BETA)], "openProject": "one",
        "settingsPath": ALPHA,
    })
}

/// One state over another.
pub fn with(mut state: Value, more: Value) -> Value {
    let Value::Object(more) = more else {
        panic!("a state is an object");
    };
    for (name, value) in more {
        state[name] = value;
    }
    state
}

/// A change of the settings of the person, as main is asked for it.
pub fn saved(change: Value) -> Value {
    json!(["config.set", [change]])
}

/// The whole of what the first project has of its own, as main is asked to write it.
pub fn saved_in_alpha(overrides: Value) -> Value {
    json!(["config.setProjectOverridesByPath", [ALPHA, overrides]])
}
