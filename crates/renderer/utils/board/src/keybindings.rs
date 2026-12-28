//! Shortcuts in the window: whether a key or a mouse button fits one, and how one is written.
//!
//! The list of shortcuts is in `kangentic_shared_content::keybindings`. What was `IS_MAC` in the original is
//! the `is_mac` a function takes: the window reads the platform once, with [`is_mac_platform`].

use kangentic_i18n::t;
pub use kangentic_shared_content::keybindings::combo_match::ComboKeyState;
use kangentic_shared_content::keybindings::{
    combo_match::key_state_matches_combo,
    registry::{CLICK_TOKEN, is_mouse_combo, mouse_combo_to_button, normalize_combo},
};
use serde::{Deserialize, Serialize};

use crate::js;

/// Whether `Mod` is Cmd here and not Ctrl. `platform` is Node's word for the system.
#[must_use]
pub fn is_mac_platform(platform: &str) -> bool {
    platform == "darwin"
}

/// The names of keys that only change another key. One pressed alone is no shortcut.
pub const MODIFIER_KEY_NAMES: [&str; 4] = ["Control", "Shift", "Alt", "Meta"];

/// A mouse button a shortcut can use. The left and the right one are not among them.
struct MouseButton {
    token: &'static str,
    /// Its bit in `MouseEvent.buttons`: the buttons that are down.
    flag: u32,
}

const BINDABLE_MOUSE_BUTTONS: [MouseButton; 3] = [
    MouseButton {
        token: "Mouse:Middle",
        flag: 4,
    },
    MouseButton {
        token: "Mouse:Back",
        flag: 8,
    },
    MouseButton {
        token: "Mouse:Forward",
        flag: 16,
    },
];

/// Which pointer event it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PointerEventKind {
    #[serde(rename = "pointerdown")]
    Down,
    #[serde(rename = "pointermove")]
    Move,
    #[serde(rename = "pointerup")]
    Up,
    #[serde(rename = "pointercancel")]
    Cancel,
}

/// What the page says of a pointer event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointerInput {
    pub kind: PointerEventKind,
    /// The button that changed, -1 for none.
    pub button: i32,
    /// The buttons that are down, a bit for each.
    pub buttons: u32,
    /// Whether it is the mouse, and not a finger or a pen.
    pub is_mouse: bool,
}

/// A key or a pointer event.
#[derive(Debug, Clone, Copy)]
pub enum ComboEvent<'a> {
    Key(&'a ComboKeyState),
    Pointer(&'a PointerInput),
}

/// The buttons of `MouseEvent.buttons` a shortcut can use.
pub fn held_mouse_tokens(buttons: u32) -> impl Iterator<Item = &'static str> + Clone {
    BINDABLE_MOUSE_BUTTONS
        .iter()
        .filter(move |entry| buttons & entry.flag != 0)
        .map(|entry| entry.token)
}

/// The token of a `MouseEvent.button`, which is the button that changed.
fn mouse_token_for_button(button: i32) -> Option<&'static str> {
    let mut tokens = BINDABLE_MOUSE_BUTTONS.iter().map(|entry| entry.token);
    tokens.find(|token| mouse_combo_to_button(token).map(i32::from) == Some(button))
}

/// Whether the event shows that a held mouse shortcut was let go, which it is once one of its buttons is up.
///
/// It reads the buttons that are down and not the one that changed. `pointerup` comes only when the last
/// button goes up, so letting Back go while Left is down is a `pointermove`.
#[must_use]
pub fn matches_mouse_release(event: &PointerInput, combo: &str) -> bool {
    is_mouse_combo(combo)
        && event.is_mouse
        && combo
            .split('+')
            .any(|token| held_mouse_tokens(event.buttons).all(|held| held != token))
}

/// Whether a `pointermove` is a press of the shortcut's button while another button was down already.
#[must_use]
pub fn matches_mouse_chord_press(event: &PointerInput, combo: &str, is_mac: bool) -> bool {
    event.kind == PointerEventKind::Move
        && is_mouse_combo_button(event.button, combo)
        && matches_combo(ComboEvent::Pointer(event), combo, is_mac)
}

/// Whether the button is one of a mouse shortcut's.
#[must_use]
pub fn is_mouse_combo_button(button: i32, combo: &str) -> bool {
    mouse_token_for_button(button).is_some_and(|token| combo.split('+').any(|part| part == token))
}

/// Whether the event is this shortcut. A key needs exactly its modifiers, and a mouse shortcut exactly its
/// buttons down.
#[must_use]
pub fn matches_combo(event: ComboEvent<'_>, combo: &str, is_mac: bool) -> bool {
    match event {
        ComboEvent::Pointer(event) if is_mouse_combo(combo) => {
            let held = held_mouse_tokens(event.buttons);
            let mut wanted = combo.split('+');
            held.clone().count() == wanted.clone().count()
                && wanted.all(|token| held.clone().any(|held| held == token))
        }
        ComboEvent::Key(event) if !is_mouse_combo(combo) => {
            key_state_matches_combo(event, combo, is_mac)
        }
        _ => false,
    }
}

/// A modifier as it is written on a key cap. `None` for a word that is no modifier.
fn modifier_label(modifier: &str, is_mac: bool) -> Option<&'static str> {
    let labels = match modifier.to_ascii_lowercase().as_str() {
        "mod" => ("\u{2318}", "Ctrl"),
        "ctrl" => ("\u{2303}", "Ctrl"),
        "alt" => ("\u{2325}", "Alt"),
        "shift" => ("\u{21e7}", "Shift"),
        _ => return None,
    };
    Some(if is_mac { labels.0 } else { labels.1 })
}

fn mouse_combo_label(token: &str) -> String {
    match token {
        "Mouse:Middle" => t!("Middle Click"),
        "Mouse:Back" => t!("Back Click"),
        "Mouse:Forward" => t!("Forward Click"),
        _ => token.to_owned(),
    }
}

fn click_chip() -> String {
    t!(
        "Click",
        context: "mouse button, drawn as a key chip after Ctrl or Cmd"
    )
}

fn main_key_label(key: &str) -> String {
    match key {
        CLICK_TOKEN => click_chip(),
        "ArrowLeft" => "\u{2190}".to_owned(),
        "ArrowRight" => "\u{2192}".to_owned(),
        "ArrowUp" => "\u{2191}".to_owned(),
        "ArrowDown" => "\u{2193}".to_owned(),
        "Backquote" => "`".to_owned(),
        _ if js::length(key) == 1 => key.to_uppercase(),
        _ => key.to_owned(),
    }
}

/// The parts of a shortcut, one for each key cap. An action with no shortcut has none.
#[must_use]
pub fn format_combo_segments(combo: &str, is_mac: bool) -> Vec<String> {
    if combo.is_empty() {
        return Vec::new();
    }
    if combo == CLICK_TOKEN {
        return vec![click_chip()];
    }
    if is_mouse_combo(combo) {
        return combo.split('+').map(mouse_combo_label).collect();
    }
    let mut parts: Vec<&str> = combo.split('+').collect();
    let main_key = parts.pop().unwrap_or_default();
    let modifiers = parts.into_iter();
    let modifiers = modifiers.map(|modifier| {
        modifier_label(modifier, is_mac)
            .unwrap_or(modifier)
            .to_owned()
    });
    modifiers
        .chain(std::iter::once_with(|| main_key_label(main_key)))
        .collect()
}

/// The modifier keys that were down at a click, which is all a click on a link reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the four keys of the page's event"
)]
pub struct ClickModifiers {
    pub ctrl_key: bool,
    pub meta_key: bool,
    pub alt_key: bool,
    pub shift_key: bool,
}

/// A shortcut as one text, for a tip or a label.
#[must_use]
pub fn format_combo(combo: &str, is_mac: bool) -> String {
    format_combo_segments(combo, is_mac).join(if is_mac { "" } else { "+" })
}

/// The shortcut a user pressed to set one. `None` when only a modifier is down.
#[must_use]
pub fn combo_from_event(event: &ComboKeyState, is_mac: bool) -> Option<String> {
    if MODIFIER_KEY_NAMES.contains(&event.key.as_str()) {
        return None;
    }
    let main_key = match event.key.as_str() {
        // By its place, since the character on it depends on the layout.
        _ if event.code == "Backquote" => "Backquote".to_owned(),
        // Shift and `=`.
        "+" => "=".to_owned(),
        key if key.len() == 1 => key.to_ascii_uppercase(),
        key => key.to_owned(),
    };
    let modifiers = [
        (
            "Mod",
            if is_mac {
                event.meta_key
            } else {
                event.ctrl_key
            },
        ),
        // Ctrl of its own on a Mac. Elsewhere it is `Mod`.
        ("Ctrl", is_mac && event.ctrl_key),
        ("Alt", event.alt_key),
        ("Shift", event.shift_key),
    ];
    let modifiers = modifiers.into_iter().filter(|(_, is_down)| *is_down);
    let mut parts: Vec<&str> = modifiers.map(|(name, _)| name).collect();
    parts.push(&main_key);
    Some(normalize_combo(&parts.join("+")))
}

/// The shortcut of the mouse button a user pressed to set one. `None` for the left and the right one.
#[must_use]
pub fn combo_from_pointer_event(event: &PointerInput) -> Option<&'static str> {
    mouse_token_for_button(event.button)
}
