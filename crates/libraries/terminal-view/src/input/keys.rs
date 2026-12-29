//! What a key press sends.
//!
//! Follows `common/input/Keyboard.ts` of xterm.js. The kitty keyboard and win32 input are left out,
//! because the app turns them off.
//! Copyright (c) 2014 The xterm.js authors. MIT License.

use super::{Held, Platform};

/// A key press as the browser reports it: `KeyboardEvent`'s `key`, `code` and `keyCode`.
#[derive(Clone, Copy, Debug)]
pub struct Key<'a> {
    pub name: &'a str,
    pub code: &'a str,
    pub number: u32,
    pub held: Held,
}

impl Key<'_> {
    /// Shift, Ctrl, Alt or the system key by itself.
    #[must_use]
    pub fn is_modifier(&self) -> bool {
        matches!(self.number, 16..=18 | 91..=93 | 224) || self.name == "Meta"
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Send(String),
    PageUp,
    PageDown,
    SelectAll,
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pressed {
    pub action: Action,
    /// The browser does not get to handle the key as well.
    pub cancel: bool,
}

/// Number keys and punctuation, without and with Shift, on the keyboard xterm assumes.
const fn symbol(number: u32, shift: bool) -> Option<char> {
    let (plain, shifted) = match number {
        48 => ('0', ')'),
        49 => ('1', '!'),
        50 => ('2', '@'),
        51 => ('3', '#'),
        52 => ('4', '$'),
        53 => ('5', '%'),
        54 => ('6', '^'),
        55 => ('7', '&'),
        56 => ('8', '*'),
        57 => ('9', '('),
        186 => (';', ':'),
        187 => ('=', '+'),
        188 => (',', '<'),
        189 => ('-', '_'),
        190 => ('.', '>'),
        191 => ('/', '?'),
        192 => ('`', '~'),
        219 => ('[', '{'),
        220 => ('\\', '|'),
        221 => (']', '}'),
        222 => ('\'', '"'),
        _ => return None,
    };
    Some(if shift { shifted } else { plain })
}

fn character(number: u32) -> Option<String> {
    char::from_u32(number).map(String::from)
}

/// The key's own text, when it is one UTF-16 unit long.
fn single(name: &str) -> Option<&str> {
    (name.encode_utf16().count() == 1).then_some(name)
}

#[must_use]
pub fn press(key: &Key<'_>, application_cursor_keys: bool, platform: Platform) -> Pressed {
    let Held {
        shift,
        alt,
        ctrl,
        meta,
        ..
    } = key.held;
    let modifiers =
        1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl) + 8 * u8::from(meta);
    let is_plain = modifiers == 1;

    let arrow = |last: char| {
        if !is_plain {
            format!("\x1b[1;{modifiers}{last}")
        } else if application_cursor_keys {
            format!("\x1bO{last}")
        } else {
            format!("\x1b[{last}")
        }
    };
    let numbered = |number: u8| {
        if is_plain {
            format!("\x1b[{number}~")
        } else {
            format!("\x1b[{number};{modifiers}~")
        }
    };
    let function = |last: char| {
        if is_plain {
            format!("\x1bO{last}")
        } else {
            format!("\x1b[1;{modifiers}{last}")
        }
    };
    let page = |number: u8| {
        if ctrl {
            format!("\x1b[{number};{modifiers}~")
        } else {
            format!("\x1b[{number}~")
        }
    };
    let after_escape = |text: &str| {
        if alt {
            format!("\x1b{text}")
        } else {
            text.to_owned()
        }
    };

    let mut cancel = false;
    let sent = match key.number {
        0 => {
            let last = match key.name {
                "UIKeyInputUpArrow" => Some('A'),
                "UIKeyInputDownArrow" => Some('B'),
                "UIKeyInputRightArrow" => Some('C'),
                "UIKeyInputLeftArrow" => Some('D'),
                _ => None,
            };
            let start = if application_cursor_keys {
                "\x1bO"
            } else {
                "\x1b["
            };
            last.map(|last| format!("{start}{last}"))
        }
        8 => Some(after_escape(if ctrl { "\x08" } else { "\x7f" })),
        9 if shift => Some("\x1b[Z".to_owned()),
        9 => {
            cancel = true;
            Some("\t".to_owned())
        }
        13 => {
            cancel = true;
            Some(if key.name == "c" && ctrl {
                "\x03".to_owned()
            } else {
                after_escape("\r")
            })
        }
        27 => {
            cancel = true;
            Some(after_escape("\x1b"))
        }
        37..=40 if meta => None,
        37 => Some(arrow('D')),
        38 => Some(arrow('A')),
        39 => Some(arrow('C')),
        40 => Some(arrow('B')),
        45 => (!shift && !ctrl).then(|| "\x1b[2~".to_owned()),
        46 => Some(numbered(3)),
        36 => Some(arrow('H')),
        35 => Some(arrow('F')),
        33 | 34 if shift => {
            let action = if key.number == 33 {
                Action::PageUp
            } else {
                Action::PageDown
            };
            return Pressed { action, cancel };
        }
        33 => Some(page(5)),
        34 => Some(page(6)),
        112 => Some(function('P')),
        113 => Some(function('Q')),
        114 => Some(function('R')),
        115 => Some(function('S')),
        116 => Some(numbered(15)),
        117 => Some(numbered(17)),
        118 => Some(numbered(18)),
        119 => Some(numbered(19)),
        120 => Some(numbered(20)),
        121 => Some(numbered(21)),
        122 => Some(numbered(23)),
        123 => Some(numbered(24)),
        _ if ctrl && !shift && !alt && !meta => with_ctrl(key),
        _ if platform != Platform::Mac && alt && !meta => {
            let text = with_alt(key);
            cancel = key.name == "Dead" && text.is_some() && !is_known_key(key.number);
            text
        }
        _ if platform == Platform::Mac && !alt && !ctrl && !shift && meta => {
            if key.number == 65 {
                return Pressed {
                    action: Action::SelectAll,
                    cancel,
                };
            }
            None
        }
        48.. if !ctrl && !alt && !meta && single(key.name).is_some() => Some(key.name.to_owned()),
        _ if !key.name.is_empty() && ctrl && shift => match key.code {
            "Minus" => Some("\x1f".to_owned()),
            "Digit2" => Some("\0".to_owned()),
            "Digit6" => Some("\x1e".to_owned()),
            _ => None,
        },
        _ => None,
    };
    Pressed {
        action: sent.map_or(Action::Nothing, Action::Send),
        cancel,
    }
}

const fn is_known_key(number: u32) -> bool {
    symbol(number, false).is_some() || matches!(number, 65..=90 | 32)
}

fn with_ctrl(key: &Key<'_>) -> Option<String> {
    match key.number {
        65..=90 => character(key.number - 64),
        32 => character(0),
        51..=55 => character(key.number - 51 + 27),
        56 => character(127),
        _ if key.name == "/" => character(0x1f),
        219 => character(0x1b),
        220 => character(0x1c),
        221 => character(0x1d),
        _ => None,
    }
}

fn with_alt(key: &Key<'_>) -> Option<String> {
    let Held { shift, ctrl, .. } = key.held;
    let text = if let Some(symbol) = symbol(key.number, shift) {
        String::from(symbol)
    } else if matches!(key.number, 65..=90) {
        let letter = if ctrl {
            key.number - 64
        } else {
            key.number + 32
        };
        let text = String::from(char::from(letter as u8));
        if shift { text.to_uppercase() } else { text }
    } else if key.number == 32 {
        String::from(if ctrl { '\0' } else { ' ' })
    } else if key.name == "Dead" {
        let letter: String = key.code.strip_prefix("Key")?.chars().take(1).collect();
        if shift { letter } else { letter.to_lowercase() }
    } else {
        return None;
    };
    Some(format!("\x1b{text}"))
}
