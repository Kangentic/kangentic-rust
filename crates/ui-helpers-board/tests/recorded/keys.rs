use kangentic_port_fixtures::Case;
use kangentic_ui_helpers_board::dictation_hold::{PressState, decide_press, hold_end_from_pointer};
use kangentic_ui_helpers_board::keybindings::*;
use serde_json::{Value, json};

use crate::check;

fn pointer(case: &Case) -> PointerInput {
    let event: Value = case.argument(0);
    PointerInput {
        kind: serde_json::from_value(event["type"].clone()).unwrap(),
        button: serde_json::from_value(event["button"].clone()).unwrap(),
        buttons: serde_json::from_value(event["buttons"].clone()).unwrap(),
        is_mouse: event["pointerType"] == "mouse",
    }
}

#[test]
fn shortcuts() {
    check("modifier-key-names", |_| MODIFIER_KEY_NAMES);
    for platform in ["win32", "darwin"] {
        let is_mac = is_mac_platform(platform);
        check(&format!("is-mac-{platform}"), |_| is_mac);
        check(&format!("matches-combo-{platform}"), |case| {
            let (event, combo): (ComboKeyState, String) = (case.argument(0), case.argument(1));
            matches_combo(ComboEvent::Key(&event), &combo, is_mac)
        });
        check(&format!("format-combo-segments-{platform}"), |case| {
            let combo: String = case.argument(0);
            (
                format_combo_segments(&combo, is_mac),
                format_combo(&combo, is_mac),
            )
        });
        check(&format!("combo-from-event-{platform}"), |case| {
            combo_from_event(&case.argument(0), is_mac)
        });
    }
}

#[test]
fn mouse_shortcuts_and_holds() {
    check("pointer-combos", |case| {
        let (event, combo): (_, String) = (pointer(case), case.argument(1));
        json!({
            "press": matches_combo(ComboEvent::Pointer(&event), &combo, false),
            "release": matches_mouse_release(&event, &combo),
            "chord": matches_mouse_chord_press(&event, &combo, false),
            "ofCombo": is_mouse_combo_button(event.button, &combo),
            "holdEnd": hold_end_from_pointer(&event, &combo),
        })
    });
    check("combo-from-pointer", |case| {
        let event = pointer(case);
        (
            combo_from_pointer_event(&event),
            held_mouse_tokens(event.buttons).collect::<Vec<_>>(),
        )
    });
    check("decide-press", |case| {
        decide_press(case.argument::<PressState>(0))
    });
}
