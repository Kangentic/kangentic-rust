//! Which terminals are drawn, and which of them with WebGL.

use kangentic_port_fixtures::load;
use kangentic_ui_hooks::terminal::terminal_visibility::{
    TerminalLayer, TerminalVisibilityInput, TerminalVisibilityWindow, compute_occluded_window_ids,
    plan_terminal_visibility,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedWindow {
    window_id: String,
    session_id: Option<String>,
    has_terminal: bool,
    state: String,
    z_index: i32,
    order_index: i32,
    layer: TerminalLayer,
}

#[test]
fn plans_which_terminals_are_drawn_and_how() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "terminal-visibility") {
        let input: Value = case.argument(0);
        let windows: Vec<RecordedWindow> =
            serde_json::from_value(input["windows"].clone()).unwrap();
        let window = |window: RecordedWindow| TerminalVisibilityWindow {
            window_id: window.window_id,
            session_id: window.session_id,
            has_terminal: window.has_terminal,
            is_maximized: window.state == "maximized",
            z_index: window.z_index,
            order_index: window.order_index,
            layer: window.layer,
        };
        let input = TerminalVisibilityInput {
            board_layer_parked: input["boardLayerParked"] == true,
            windows: windows.into_iter().map(window).collect(),
            panel_session_id: input["panelSessionId"].as_str().map(str::to_owned),
            webgl_budget: serde_json::from_value(input["webglBudget"].clone()).unwrap(),
        };
        let occluded = compute_occluded_window_ids(&input.windows);
        case.assert_returns(
            &json!({ "occluded": occluded, "plan": plan_terminal_visibility(&input) }),
        );
    }
}
