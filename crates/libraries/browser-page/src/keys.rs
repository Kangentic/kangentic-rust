//! The keys of a US keyboard.

/// One key as the browser hears it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stroke {
    pub code: &'static str,
    pub key: &'static str,
    /// What it writes. Nothing for a key like `F2`.
    pub text: &'static str,
    /// Its number in Windows, which is `keyCode` in the page.
    pub number: u16,
    /// 1 is left, 2 is right, 3 is the block of numbers.
    pub location: u8,
}

struct Key {
    code: &'static str,
    number: u16,
    key: &'static str,
    /// The key and its number while Shift is held.
    shifted: Option<(&'static str, u16)>,
    location: u8,
}

const fn key(code: &'static str, number: u16, key: &'static str) -> Key {
    Key {
        code,
        number,
        key,
        shifted: None,
        location: 0,
    }
}

const fn both(code: &'static str, number: u16, plain: &'static str, shifted: &'static str) -> Key {
    Key {
        shifted: Some((shifted, number)),
        ..key(code, number, plain)
    }
}

const fn at(location: u8, code: &'static str, number: u16, name: &'static str) -> Key {
    Key {
        location,
        ..key(code, number, name)
    }
}

/// A key of the block of numbers, which moves the cursor without Shift.
const fn pad(
    code: &'static str,
    number: u16,
    name: &'static str,
    digit: &'static str,
    digit_number: u16,
) -> Key {
    Key {
        shifted: Some((digit, digit_number)),
        ..at(3, code, number, name)
    }
}

#[rustfmt::skip]
const KEYS: &[Key] = &[
    key("Escape", 27, "Escape"), key("F1", 112, "F1"), key("F2", 113, "F2"), key("F3", 114, "F3"),
    key("F4", 115, "F4"), key("F5", 116, "F5"), key("F6", 117, "F6"), key("F7", 118, "F7"),
    key("F8", 119, "F8"), key("F9", 120, "F9"), key("F10", 121, "F10"), key("F11", 122, "F11"),
    key("F12", 123, "F12"),
    both("Backquote", 192, "`", "~"), both("Digit1", 49, "1", "!"), both("Digit2", 50, "2", "@"),
    both("Digit3", 51, "3", "#"), both("Digit4", 52, "4", "$"), both("Digit5", 53, "5", "%"),
    both("Digit6", 54, "6", "^"), both("Digit7", 55, "7", "&"), both("Digit8", 56, "8", "*"),
    both("Digit9", 57, "9", "("), both("Digit0", 48, "0", ")"), both("Minus", 189, "-", "_"),
    both("Equal", 187, "=", "+"), both("Backslash", 220, "\\", "|"),
    key("Backspace", 8, "Backspace"), key("Tab", 9, "Tab"),
    both("KeyQ", 81, "q", "Q"), both("KeyW", 87, "w", "W"), both("KeyE", 69, "e", "E"),
    both("KeyR", 82, "r", "R"), both("KeyT", 84, "t", "T"), both("KeyY", 89, "y", "Y"),
    both("KeyU", 85, "u", "U"), both("KeyI", 73, "i", "I"), both("KeyO", 79, "o", "O"),
    both("KeyP", 80, "p", "P"), both("BracketLeft", 219, "[", "{"), both("BracketRight", 221, "]", "}"),
    key("CapsLock", 20, "CapsLock"),
    both("KeyA", 65, "a", "A"), both("KeyS", 83, "s", "S"), both("KeyD", 68, "d", "D"),
    both("KeyF", 70, "f", "F"), both("KeyG", 71, "g", "G"), both("KeyH", 72, "h", "H"),
    both("KeyJ", 74, "j", "J"), both("KeyK", 75, "k", "K"), both("KeyL", 76, "l", "L"),
    both("Semicolon", 186, ";", ":"), both("Quote", 222, "'", "\""), key("Enter", 13, "Enter"),
    at(1, "ShiftLeft", 16, "Shift"),
    both("KeyZ", 90, "z", "Z"), both("KeyX", 88, "x", "X"), both("KeyC", 67, "c", "C"),
    both("KeyV", 86, "v", "V"), both("KeyB", 66, "b", "B"), both("KeyN", 78, "n", "N"),
    both("KeyM", 77, "m", "M"), both("Comma", 188, ",", "<"), both("Period", 190, ".", ">"),
    both("Slash", 191, "/", "?"),
    at(2, "ShiftRight", 16, "Shift"), at(1, "ControlLeft", 17, "Control"), at(1, "MetaLeft", 91, "Meta"),
    at(1, "AltLeft", 18, "Alt"), key("Space", 32, " "), at(2, "AltRight", 18, "Alt"),
    key("AltGraph", 225, "AltGraph"), at(2, "MetaRight", 92, "Meta"), key("ContextMenu", 93, "ContextMenu"),
    at(2, "ControlRight", 17, "Control"),
    key("PrintScreen", 44, "PrintScreen"), key("ScrollLock", 145, "ScrollLock"), key("Pause", 19, "Pause"),
    key("PageUp", 33, "PageUp"), key("PageDown", 34, "PageDown"), key("Insert", 45, "Insert"),
    key("Delete", 46, "Delete"), key("Home", 36, "Home"), key("End", 35, "End"),
    key("ArrowLeft", 37, "ArrowLeft"), key("ArrowUp", 38, "ArrowUp"), key("ArrowRight", 39, "ArrowRight"),
    key("ArrowDown", 40, "ArrowDown"),
    key("AudioVolumeMute", 173, "AudioVolumeMute"), key("AudioVolumeDown", 174, "AudioVolumeDown"),
    key("AudioVolumeUp", 175, "AudioVolumeUp"), key("MediaTrackNext", 176, "MediaTrackNext"),
    key("MediaTrackPrevious", 177, "MediaTrackPrevious"), key("MediaPlayPause", 179, "MediaPlayPause"),
    key("NumLock", 144, "NumLock"),
    at(3, "NumpadDivide", 111, "/"), at(3, "NumpadMultiply", 106, "*"), at(3, "NumpadSubtract", 109, "-"),
    pad("Numpad7", 36, "Home", "7", 103), pad("Numpad8", 38, "ArrowUp", "8", 104),
    pad("Numpad9", 33, "PageUp", "9", 105), pad("Numpad4", 37, "ArrowLeft", "4", 100),
    pad("Numpad5", 12, "Clear", "5", 101), pad("Numpad6", 39, "ArrowRight", "6", 102),
    at(3, "NumpadAdd", 107, "+"),
    pad("Numpad1", 35, "End", "1", 97), pad("Numpad2", 40, "ArrowDown", "2", 98),
    pad("Numpad3", 34, "PageDown", "3", 99), pad("Numpad0", 45, "Insert", "0", 96),
    pad("NumpadDecimal", 46, "Delete", ".", 110), at(3, "NumpadEnter", 13, "Enter"),
];

impl Key {
    fn stroke(&self, is_shifted: bool) -> Stroke {
        let (key, number) = match self.shifted {
            Some(shifted) if is_shifted => shifted,
            _ => (self.key, self.number),
        };
        let text = match key {
            "Enter" => "\r",
            _ if key.chars().count() == 1 => key,
            _ => "",
        };
        Stroke {
            code: self.code,
            key,
            text,
            number,
            location: self.location,
        }
    }
}

/// The key with this name: its place (`KeyA`, `ShiftLeft`), or what it writes or does (`a`, `A`, `Enter`, `Shift`).
///
/// Only a place gives another letter while Shift is held. `a` stays `a`.
pub(crate) fn stroke(name: &str, is_shift_held: bool) -> Option<Stroke> {
    if let Some(key) = KEYS.iter().find(|key| key.code == name) {
        return Some(key.stroke(is_shift_held));
    }
    let code = match name {
        "Shift" => "ShiftLeft",
        "Control" => "ControlLeft",
        "Alt" => "AltLeft",
        "Meta" => "MetaLeft",
        "\n" | "\r" => "Enter",
        _ => "",
    };
    if let Some(key) = KEYS.iter().find(|key| key.code == code) {
        return Some(key.stroke(false));
    }
    let written = KEYS.iter().filter(|key| key.location == 0);
    written.clone().find_map(|key| {
        if key.key == name && name.chars().count() == 1 {
            return Some(key.stroke(false));
        }
        let is_shifted = key.shifted.is_some_and(|(shifted, _)| shifted == name);
        is_shifted.then(|| key.stroke(true))
    })
}

/// What a Mac does with a key in a field. Its browser hears that from the system, which no test has.
pub(crate) fn mac_command(modifiers: &str, code: &str) -> Option<&'static str> {
    Some(match (modifiers, code) {
        ("" | "Shift", "Backspace") => "deleteBackward",
        ("", "Delete") => "deleteForward",
        ("", "ArrowLeft") => "moveLeft",
        ("", "ArrowRight") => "moveRight",
        ("", "ArrowUp") => "moveUp",
        ("", "ArrowDown") => "moveDown",
        ("Shift", "ArrowLeft") => "moveLeftAndModifySelection",
        ("Shift", "ArrowRight") => "moveRightAndModifySelection",
        ("Shift", "ArrowUp") => "moveUpAndModifySelection",
        ("Shift", "ArrowDown") => "moveDownAndModifySelection",
        ("Alt", "ArrowLeft") => "moveWordLeft",
        ("Alt", "ArrowRight") => "moveWordRight",
        ("Alt", "Backspace") => "deleteWordBackward",
        ("Meta", "ArrowLeft") => "moveToLeftEndOfLine",
        ("Meta", "ArrowRight") => "moveToRightEndOfLine",
        ("Meta", "Backspace") => "deleteToBeginningOfLine",
        ("Meta", "KeyA") => "selectAll",
        ("Meta", "KeyC") => "copy",
        ("Meta", "KeyX") => "cut",
        ("Meta", "KeyV") => "paste",
        ("Meta", "KeyZ") => "undo",
        ("Shift+Meta", "KeyZ") => "redo",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_stays_as_it_is_written_and_a_place_follows_shift() {
        assert_eq!(stroke("a", true).map(|key| key.key), Some("a"));
        assert_eq!(stroke("KeyA", true).map(|key| key.key), Some("A"));
        assert_eq!(stroke("A", false).map(|key| key.code), Some("KeyA"));
        assert_eq!(stroke("1", false).map(|key| key.code), Some("Digit1"));
        assert_eq!(stroke("+", false).map(|key| key.code), Some("Equal"));
        assert_eq!(stroke("Enter", false).map(|key| key.text), Some("\r"));
        assert_eq!(stroke("nothing", false), None);
    }

    #[test]
    fn a_place_has_its_number_and_its_side() {
        let shifted = pad("Numpad7", 36, "Home", "7", 103).stroke(true);
        assert_eq!(Some(shifted), stroke("Numpad7", true));
        assert_eq!(
            (shifted.key, shifted.number, shifted.location),
            ("7", 103, 3)
        );
        let right = at(2, "ShiftRight", 16, "Shift").stroke(false);
        assert_eq!(Some(right), stroke("ShiftRight", false));
        let letter = both("KeyA", 65, "a", "A").stroke(true);
        assert_eq!((letter.key, letter.number), ("A", 65));
        assert_eq!(Some(key("F2", 113, "F2").stroke(true)), stroke("F2", true));
    }

    /// The names are those of Playwright 1.66.1.
    #[test]
    fn a_mac_edits_a_text_with_its_own_keys() {
        for (held, code, wanted) in [
            ("", "Backspace", "deleteBackward"),
            ("Shift", "Backspace", "deleteBackward"),
            ("", "Delete", "deleteForward"),
            ("", "ArrowLeft", "moveLeft"),
            ("", "ArrowRight", "moveRight"),
            ("", "ArrowUp", "moveUp"),
            ("", "ArrowDown", "moveDown"),
            ("Shift", "ArrowLeft", "moveLeftAndModifySelection"),
            ("Shift", "ArrowRight", "moveRightAndModifySelection"),
            ("Shift", "ArrowUp", "moveUpAndModifySelection"),
            ("Shift", "ArrowDown", "moveDownAndModifySelection"),
            ("Alt", "ArrowLeft", "moveWordLeft"),
            ("Alt", "ArrowRight", "moveWordRight"),
            ("Alt", "Backspace", "deleteWordBackward"),
            ("Meta", "ArrowLeft", "moveToLeftEndOfLine"),
            ("Meta", "ArrowRight", "moveToRightEndOfLine"),
            ("Meta", "Backspace", "deleteToBeginningOfLine"),
            ("Meta", "KeyA", "selectAll"),
            ("Meta", "KeyC", "copy"),
            ("Meta", "KeyX", "cut"),
            ("Meta", "KeyV", "paste"),
            ("Meta", "KeyZ", "undo"),
            ("Shift+Meta", "KeyZ", "redo"),
        ] {
            assert_eq!(mac_command(held, code), Some(wanted), "{held} {code}");
        }
        assert_eq!(mac_command("", "KeyA"), None);
    }
}
