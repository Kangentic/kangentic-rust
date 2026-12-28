//! What a screen reader says about the canvas.

use kangentic_i18n::t;

/// How a card is used with the keyboard. `is_keyboard_off` leaves the arrow keys out.
#[must_use]
pub fn node_description(is_keyboard_off: bool) -> String {
    if is_keyboard_off {
        t!("Press enter or space to select a node. Press escape to cancel.")
    } else {
        t!(
            "Press enter or space to select a node. You can then use the arrow keys to move the node around. Press escape to cancel."
        )
    }
}

/// Where a card stands after an arrow key moved it. `direction` is `left`, `right`, `up` or `down`.
#[must_use]
pub fn moved_text(direction: &str, x: f64, y: f64) -> String {
    let [x, y] = [x, y].map(|place| kangentic_shared_types::Number::new(place).to_string());
    t!(
        "Moved selected node {direction, select, left {left} right {right} up {up} down {down} other {}}. New position, x: {x}, y: {y}",
        direction = direction,
        x = x,
        y = y
    )
}

/// The name of a port.
#[must_use]
pub fn port_label() -> String {
    t!("Handle", context: "canvas link port")
}
