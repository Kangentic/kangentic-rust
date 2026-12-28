//! The Command Terminals' slots and names, and the width of their rail.

use kangentic_i18n::{Locale, Text, text};
use kangentic_shared_types::{COMMAND_RAIL_DEFAULT_WIDTH_PX, CommandTerminalRailState, Number};

use crate::js;

/// How many Command Terminals a project can have at once.
pub const MAX_COMMAND_TERMINALS: u8 = 4;

/// The name of the error for a slot that has a terminal already. The window finds it by this name.
pub const COMMAND_TERMINAL_SLOT_TAKEN_ERROR_NAME: &str = "CommandTerminalSlotTakenError";

/// The longest name a Command Terminal can have, in UTF-16 units.
pub const COMMAND_TERMINAL_NAME_MAX_LENGTH: usize = 64;

#[must_use]
pub fn command_terminal_slot_id(slot_number: u8) -> String {
    format!("slot-{slot_number}")
}

/// The number in a slot's id, whether or not there is such a slot.
#[must_use]
pub fn command_terminal_slot_number(slot: Option<&str>) -> Option<Number> {
    let digits = slot?.strip_prefix("slot-")?;
    if !js::is_digits(digits) {
        return None;
    }
    digits.parse().ok().map(Number::new)
}

/// Whether the text is exactly the id of one of the slots.
#[must_use]
pub fn is_command_terminal_slot_id(slot: &str) -> bool {
    (1..=MAX_COMMAND_TERMINALS).any(|number| command_terminal_slot_id(number) == slot)
}

/// The name a terminal has until the user gives it one.
#[must_use]
pub fn command_terminal_title(slot: Option<&str>) -> Text {
    match command_terminal_slot_number(slot) {
        Some(number) => text!("Command Terminal {slotNumber}", slotNumber = number.get()),
        None => text!("Command Terminal"),
    }
}

/// The user's own name for the terminal, or its title in `locale`. For an agent or a log, that is English.
#[must_use]
pub fn command_terminal_display_name(
    label: Option<&str>,
    slot: Option<&str>,
    locale: Locale,
) -> String {
    match label.map(js::trim) {
        Some(label) if !label.is_empty() => label.to_owned(),
        _ => command_terminal_title(slot).in_language(locale),
    }
}

/// What to save for a name the user typed. `None` clears the name, for an empty text and for the title the
/// terminal has anyway, in English or in `locale`.
#[must_use]
pub fn normalize_command_terminal_name(
    raw: Option<&str>,
    slot: Option<&str>,
    locale: Locale,
) -> Option<String> {
    let joined = js::join_spaces(raw.unwrap_or_default());
    let line = js::trim(js::first_units(
        js::trim(&joined),
        COMMAND_TERMINAL_NAME_MAX_LENGTH,
    ));
    let title = command_terminal_title(slot);
    (!line.is_empty() && line != title.english() && line != title.in_language(locale))
        .then(|| line.to_owned())
}

/// The name of an earlier conversation: the terminal's, or the first thing typed into it.
#[must_use]
pub fn command_terminal_history_name<'a>(
    label: Option<&'a str>,
    first_prompt: Option<&'a str>,
) -> Option<&'a str> {
    label.or(first_prompt)
}

pub const COMMAND_RAIL_MIN_WIDTH_PX: Number = Number::new(200.0);
pub const COMMAND_RAIL_MAX_WIDTH_PX: Number = Number::new(400.0);
/// How wide the folded rail is.
pub const COMMAND_RAIL_COLLAPSED_WIDTH_PX: Number = Number::new(37.0);

/// A width from the settings that is safe to use. Pass `None` for anything that is not a number.
#[must_use]
pub fn saved_rail_width(width: Option<Number>) -> Number {
    match width.map(Number::get).filter(|width| width.is_finite()) {
        Some(width) => Number::new(js::round(width).clamp(
            COMMAND_RAIL_MIN_WIDTH_PX.get(),
            COMMAND_RAIL_MAX_WIDTH_PX.get(),
        )),
        None => COMMAND_RAIL_DEFAULT_WIDTH_PX,
    }
}

/// How wide to draw the rail so the terminals beside it keep at least `terminal_floor_width`. A
/// `row_width` of zero means the row has no size yet.
#[must_use]
pub fn resolve_rail_width(
    saved: CommandTerminalRailState,
    row_width: Number,
    terminal_floor_width: Number,
) -> Number {
    if saved.collapsed {
        return COMMAND_RAIL_COLLAPSED_WIDTH_PX;
    }
    let width = saved_rail_width(Some(saved.width));
    if row_width <= 0.0 {
        return width;
    }
    let room = (row_width - terminal_floor_width).get().floor();
    Number::new(width.get().min(room).max(COMMAND_RAIL_MIN_WIDTH_PX.get()))
}
