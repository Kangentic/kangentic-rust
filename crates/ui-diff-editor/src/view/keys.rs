//! What a key does while the cursor is in a text. The table is monaco's own, recorded once for each system.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;

use super::copied::System;
use super::cursor::Move;

/// A key with the ones held down beside it. `code` is what the page calls `keyCode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Key {
    pub code: u32,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// `selects` takes the selection along.
    Move {
        to: Move,
        selects: bool,
    },
    /// Moves the cursor up or down by as many rows as are in view.
    MovePage {
        down: bool,
        selects: bool,
    },
    /// Scrolls, and leaves the cursor where it is.
    ScrollRow {
        down: bool,
    },
    ScrollPage {
        down: bool,
    },
    SelectAll,
    SelectNextLine,
    /// Only with a selection. Without one the key belongs to the page.
    LetGo,
    GoToBracket,
    /// Monaco takes the key, so the page does not get it. A text that cannot be changed stays as it is.
    Nothing,
}

type Row = (u32, bool, bool, bool, bool, String);
type Table = HashMap<Key, Command>;

#[derive(Deserialize)]
struct Recorded {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    output: Vec<Row>,
}

fn command(name: &str) -> Command {
    let (name, selects) = name
        .strip_suffix("Select")
        .map_or((name, false), |name| (name, true));
    let to = match name {
        "cursorLeft" => Move::Left,
        "cursorRight" => Move::Right,
        "cursorUp" => Move::Up(1),
        "cursorDown" => Move::Down(1),
        "cursorPageUp" => {
            return Command::MovePage { down: false, selects };
        }
        "cursorPageDown" => return Command::MovePage { down: true, selects },
        "cursorWordLeft" => Move::WordLeft,
        "cursorWordEndRight" => Move::WordRight,
        "cursorHome" => Move::Home,
        "cursorEnd" => Move::End,
        "cursorLineStart" => Move::LineStart,
        "cursorLineEnd" => Move::LineEnd,
        "cursorTop" => Move::Top,
        "cursorBottom" => Move::Bottom,
        "scrollLineUp" => return Command::ScrollRow { down: false },
        "scrollLineDown" => return Command::ScrollRow { down: true },
        "scrollPageUp" => return Command::ScrollPage { down: false },
        "scrollPageDown" => return Command::ScrollPage { down: true },
        "editor.action.selectAll" => return Command::SelectAll,
        "expandLineSelection" => return Command::SelectNextLine,
        "cancelSelection" => return Command::LetGo,
        "editor.action.jumpToBracket" => return Command::GoToBracket,
        _ => return Command::Nothing,
    };
    Command::Move { to, selects }
}

fn table(recorded: &str) -> Table {
    let cases = serde_json::from_str::<Recorded>(recorded).map(|recorded| recorded.cases);
    let rows = cases.unwrap_or_default().into_iter().flat_map(|case| case.output);
    rows.map(|(code, ctrl, shift, alt, meta, name)| {
        let key = Key {
            code,
            ctrl,
            shift,
            alt,
            meta,
        };
        (key, command(&name))
    })
    .collect()
}

static WINDOWS: LazyLock<Table> = LazyLock::new(|| table(include_str!("../../fixtures/keys-windows.json")));
static MAC: LazyLock<Table> = LazyLock::new(|| table(include_str!("../../fixtures/keys-mac.json")));
static LINUX: LazyLock<Table> = LazyLock::new(|| table(include_str!("../../fixtures/keys-linux.json")));

/// What a key does, or nothing when monaco leaves it to the page.
#[must_use]
pub fn command_of(key: Key, system: System) -> Option<Command> {
    let table = match system {
        System::Windows => &WINDOWS,
        System::Mac => &MAC,
        System::Linux => &LINUX,
    };
    table.get(&key).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_system_has_its_own_keys() {
        let word_left = Some(Command::Move {
            to: Move::WordLeft,
            selects: true,
        });
        let left = Key {
            code: 37,
            shift: true,
            ..Key::default()
        };
        let with_ctrl = Key { ctrl: true, ..left };
        let with_alt = Key { alt: true, ..left };
        assert_eq!(command_of(with_ctrl, System::Windows), word_left);
        assert_eq!(command_of(with_ctrl, System::Linux), word_left);
        assert_eq!(command_of(with_alt, System::Mac), word_left);
        // A letter by itself is for the page, and a key that would change the text is not.
        let letter = Key {
            code: 65,
            ..Key::default()
        };
        let backspace = Key {
            code: 8,
            ..Key::default()
        };
        assert_eq!(command_of(letter, System::Windows), None);
        assert_eq!(command_of(backspace, System::Windows), Some(Command::Nothing));
    }
}
