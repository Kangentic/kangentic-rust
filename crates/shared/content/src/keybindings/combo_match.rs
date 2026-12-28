//! `src/shared/keybindings/keyboard-combo-match.ts`: whether a key press is a combo.

use serde::{Deserialize, Serialize};

use crate::keybindings::registry::{is_letter, split_combo};

/// A key press, with the names and values of the browser's `KeyboardEvent`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComboKeyState {
    /// What the key writes in the user's keyboard layout.
    pub key: String,
    /// The key's place on the keyboard.
    pub code: String,
    pub ctrl_key: bool,
    pub meta_key: bool,
    pub alt_key: bool,
    pub shift_key: bool,
}

fn key_matches(state: &ComboKeyState, main_key: &str, with_alt: bool) -> bool {
    match main_key {
        "Backquote" => state.code == "Backquote",
        // With Alt a Mac writes another character, so there the key's place counts too.
        letter if is_letter(letter) => {
            state.key.to_lowercase() == letter.to_lowercase()
                || (with_alt
                    && state.code.strip_prefix("Key") == Some(letter.to_uppercase().as_str()))
        }
        "=" => state.key == "=" || state.key == "+",
        _ => state.key == main_key,
    }
}

/// Whether the press is the combo, with no modifier more or less.
#[must_use]
pub fn key_state_matches_combo(state: &ComboKeyState, combo: &str, is_mac: bool) -> bool {
    let (modifiers, main_key) = split_combo(combo);
    let wants = |name: &str| {
        modifiers
            .iter()
            .any(|modifier| modifier.to_lowercase() == name)
    };
    let (wants_mod, wants_ctrl) = (wants("mod"), wants("ctrl"));
    let (wants_alt, wants_shift) = (wants("alt"), wants("shift"));

    let has_mod = if is_mac {
        state.meta_key
    } else {
        state.ctrl_key
    };
    if wants_mod && !has_mod {
        return false;
    }
    if wants_ctrl && (!state.ctrl_key || state.meta_key) {
        return false;
    }
    if !wants_mod && !wants_ctrl && (state.ctrl_key || state.meta_key) {
        return false;
    }
    if wants_alt != state.alt_key {
        return false;
    }
    // `=` is also `+`, which takes Shift on most layouts.
    let is_shift_right = if main_key == "=" {
        !wants_shift || state.shift_key
    } else {
        wants_shift == state.shift_key
    };
    is_shift_right && key_matches(state, main_key, wants_alt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn matches_a_press() {
        // A case is one key and one combo. It answers for each of the 16 sets of modifiers, on a Mac and off.
        for case in load(env!("CARGO_MANIFEST_DIR"), "key-state-matches-combo") {
            let combo: String = case.argument(2);
            let matched: Vec<String> = (0..32)
                .filter(|bits| {
                    let state = ComboKeyState {
                        key: case.argument(0),
                        code: case.argument(1),
                        ctrl_key: bits & 1 != 0,
                        meta_key: bits & 2 != 0,
                        alt_key: bits & 4 != 0,
                        shift_key: bits & 8 != 0,
                    };
                    key_state_matches_combo(&state, &combo, bits & 16 != 0)
                })
                .map(|bits| {
                    let names = [
                        (1, "ctrl"),
                        (2, "meta"),
                        (4, "alt"),
                        (8, "shift"),
                        (16, "mac"),
                    ];
                    let held = names.into_iter().filter(|(bit, _)| bits & bit != 0);
                    held.map(|(_, name)| name).collect::<Vec<_>>().join(" ")
                })
                .collect();
            case.assert_returns(&matched);
        }
    }
}
