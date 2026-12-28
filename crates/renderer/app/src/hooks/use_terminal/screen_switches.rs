//! Where a program's output switches between the normal and the alternate screen.
//!
//! xterm tells its listeners of a switch before it reads what comes after. `kangentic-terminal-view` tells
//! once it has read a whole piece. So the pane gives it a piece that ends at each switch.

/// The modes that switch the screen.
const SCREEN_MODES: [u32; 3] = [47, 1047, 1049];

/// What the last characters may be the start of.
#[derive(Clone, Copy, Debug, Default)]
enum Reading {
    #[default]
    Text,
    /// An escape character.
    Escape,
    /// `ESC [`, with nothing after it.
    Sequence,
    /// `ESC [ ?`, and the number it is at.
    Modes { number: u32, is_screen: bool },
}

/// Reads the output of one terminal. A code may be split over two writes.
#[derive(Debug, Default)]
pub struct ScreenSwitches(Reading);

impl ScreenSwitches {
    /// The output in parts. Each part but the last ends with a code that switches the screen or resets the
    /// terminal. There is always one part, also of no output.
    pub fn split<'a>(&mut self, output: &'a str) -> Vec<&'a str> {
        let mut parts = Vec::new();
        let mut start = 0;
        for (place, character) in output.char_indices() {
            if self.ends_switch(character) {
                let end = place + character.len_utf8();
                parts.push(&output[start..end]);
                start = end;
            }
        }
        if start < output.len() || parts.is_empty() {
            parts.push(&output[start..]);
        }
        parts
    }

    /// One part too many costs nothing, so this does not know of strings, where the same characters mean nothing.
    fn ends_switch(&mut self, character: char) -> bool {
        let (next, is_switch) = match (self.0, character) {
            (_, '\u{1b}') => (Reading::Escape, false),
            (_, '\u{9b}') => (Reading::Sequence, false),
            (Reading::Escape, 'c') => (Reading::Text, true),
            (Reading::Escape, '[') => (Reading::Sequence, false),
            (Reading::Sequence, '?') => (
                Reading::Modes {
                    number: 0,
                    is_screen: false,
                },
                false,
            ),
            (Reading::Modes { number, is_screen }, _) => {
                let is_screen_now = is_screen || SCREEN_MODES.contains(&number);
                match character {
                    '0'..='9' => {
                        let digit = character.to_digit(10).unwrap_or_default();
                        let number = number.saturating_mul(10).saturating_add(digit);
                        (Reading::Modes { number, is_screen }, false)
                    }
                    ';' | ':' => (
                        Reading::Modes {
                            number: 0,
                            is_screen: is_screen_now,
                        },
                        false,
                    ),
                    'h' | 'l' => (Reading::Text, is_screen_now),
                    // These two end the code. A terminal obeys the other control characters inside of it.
                    '\u{18}' | '\u{1a}' => (Reading::Text, false),
                    '\0'..='\u{1f}' | '\u{7f}' => (self.0, false),
                    _ => (Reading::Text, false),
                }
            }
            (reading, '\0'..='\u{17}' | '\u{19}' | '\u{1c}'..='\u{1f}' | '\u{7f}') => {
                (reading, false)
            }
            _ => (Reading::Text, false),
        };
        self.0 = next;
        is_switch
    }
}
