use kangentic_i18n::Locale;
use kangentic_shared_domain::command_terminal::*;
use kangentic_shared_types::{COMMAND_RAIL_DEFAULT_WIDTH_PX, CommandTerminalRailState};
use serde_json::{Value, json};

use crate::{assert_constant, each_case, text};

#[test]
fn has_the_same_slots_and_sizes() {
    let slots = [1, 2, 3, 4].map(command_terminal_slot_id);
    assert_constant(
        "command-terminal-constants",
        &json!({
            "max": MAX_COMMAND_TERMINALS,
            "slotTaken": COMMAND_TERMINAL_SLOT_TAKEN_ERROR_NAME,
            "nameLength": COMMAND_TERMINAL_NAME_MAX_LENGTH,
            "slots": slots,
            "rail": [
                COMMAND_RAIL_DEFAULT_WIDTH_PX,
                COMMAND_RAIL_MIN_WIDTH_PX,
                COMMAND_RAIL_MAX_WIDTH_PX,
                COMMAND_RAIL_COLLAPSED_WIDTH_PX,
            ],
        }),
    );
    each_case("command-terminal-slots", |case| {
        let slot = text(case, 0);
        case.assert_returns(&(
            command_terminal_slot_number(slot.as_deref()),
            is_command_terminal_slot_id(slot.as_deref().unwrap_or_default()),
            command_terminal_title(slot.as_deref()).english(),
        ));
    });
}

#[test]
fn names_a_terminal() {
    each_case("command-terminal-display-name", |case| {
        case.assert_returns(&command_terminal_display_name(
            text(case, 0).as_deref(),
            text(case, 1).as_deref(),
            Locale::En,
        ));
    });
    for (fixture, locale) in [
        ("normalize-command-terminal-name", Locale::En),
        ("normalize-command-terminal-name-german", Locale::De),
    ] {
        each_case(fixture, |case| {
            case.assert_returns(&normalize_command_terminal_name(
                text(case, 0).as_deref(),
                text(case, 1).as_deref(),
                locale,
            ));
        });
    }
    each_case("command-terminal-history-name", |case| {
        let (label, prompt) = (text(case, 0), text(case, 1));
        case.assert_returns(&command_terminal_history_name(
            label.as_deref(),
            prompt.as_deref(),
        ));
    });
    assert_eq!(
        command_terminal_display_name(None, Some("slot-3"), Locale::De),
        "Befehlsterminal 3"
    );
}

#[test]
fn sizes_the_rail() {
    each_case("saved-rail-width", |case| {
        let width: Value = case.argument(0);
        case.assert_returns(&saved_rail_width(width.as_f64().map(Into::into)));
    });
    assert_eq!(saved_rail_width(Some(f64::NAN.into())), 300.0);
    assert_eq!(saved_rail_width(Some(f64::INFINITY.into())), 300.0);
    each_case("resolve-rail-width", |case| {
        let saved = CommandTerminalRailState {
            width: case.argument(0),
            collapsed: case.argument(1),
        };
        case.assert_returns(&resolve_rail_width(
            saved,
            case.argument(2),
            case.argument(3),
        ));
    });
}
