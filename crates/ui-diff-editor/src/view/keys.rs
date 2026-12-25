//! What a key does, by where the keyboard is. The tables are monaco's own, recorded once for each system.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;

use super::copied::System;
use super::cursor::Move;
use super::find::Way;

/// A key with the ones held down beside it. `code` is what the page calls `keyCode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Key {
    pub code: u32,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

/// Where the keyboard is, in the order of the recordings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Text,
    /// In a text while its find widget is open.
    TextWithFind,
    /// On a button of the find widget.
    Widget,
    /// In the field of the find widget.
    Field,
}

/// What can be turned on and off about a search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Case,
    WholeWords,
    Pattern,
    /// Looks only in the selection.
    Scope,
    /// For replacing, which a text that cannot be changed has no use for.
    PreserveCase,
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
    /// Opens the find widget and goes to its field.
    Find,
    /// Looks for the selection, and stays in the text.
    FindSelected,
    FindNext(Way),
    /// The same for what is selected.
    FindSame(Way),
    CloseFind,
    Toggle(Toggle),
    /// Shows another earlier search in the field.
    History(Way),
    /// The browser does it in a field, and the page does not hear of it.
    OfField,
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

fn find_command(name: &str) -> Option<Command> {
    let name = name.strip_prefix("editor.action.").unwrap_or(name);
    Some(match name {
        "actions.find" => Command::Find,
        "actions.findWithSelection" => Command::FindSelected,
        "nextMatchFindAction" => Command::FindNext(Way::Next),
        "previousMatchFindAction" => Command::FindNext(Way::Previous),
        "nextSelectionMatchFindAction" => Command::FindSame(Way::Next),
        "previousSelectionMatchFindAction" => Command::FindSame(Way::Previous),
        "closeFindWidget" => Command::CloseFind,
        "toggleFindCaseSensitive" => Command::Toggle(Toggle::Case),
        "toggleFindWholeWord" => Command::Toggle(Toggle::WholeWords),
        "toggleFindRegex" => Command::Toggle(Toggle::Pattern),
        "toggleFindInSelection" => Command::Toggle(Toggle::Scope),
        "togglePreserveCase" => Command::Toggle(Toggle::PreserveCase),
        "history.showNext" => Command::History(Way::Next),
        "history.showPrevious" => Command::History(Way::Previous),
        "undo" | "redo" => Command::OfField,
        _ => return None,
    })
}

fn command(name: &str) -> Command {
    if let Some(command) = find_command(name) {
        return command;
    }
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

/// The table of each place.
fn tables(recorded: &str) -> Vec<Table> {
    let cases = serde_json::from_str::<Recorded>(recorded).map(|recorded| recorded.cases);
    let cases = cases.unwrap_or_default().into_iter();
    cases.map(|case| table(case.output)).collect()
}

fn table(rows: Vec<Row>) -> Table {
    let rows = rows.into_iter();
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

static WINDOWS: LazyLock<Vec<Table>> =
    LazyLock::new(|| tables(include_str!("../../fixtures/keys-windows.json")));
static MAC: LazyLock<Vec<Table>> = LazyLock::new(|| tables(include_str!("../../fixtures/keys-mac.json")));
static LINUX: LazyLock<Vec<Table>> = LazyLock::new(|| tables(include_str!("../../fixtures/keys-linux.json")));

/// What a key does, or nothing when monaco leaves it to the page.
#[must_use]
pub fn command_of(key: Key, system: System, place: Place) -> Option<Command> {
    let tables = match system {
        System::Windows => &WINDOWS,
        System::Mac => &MAC,
        System::Linux => &LINUX,
    };
    let index = match place {
        Place::Text => 0,
        Place::TextWithFind => 1,
        Place::Widget => 2,
        Place::Field => 3,
    };
    let command = tables.get(index)?.get(&key).copied()?;
    let is_of_field = place == Place::Field && command == Command::SelectAll;
    Some(if is_of_field { Command::OfField } else { command })
}

/// What a hint of the find widget says after the name of what its button does: the key for that.
#[must_use]
pub fn key_label(toggle: Labeled, system: System) -> &'static str {
    let is_mac = system == System::Mac;
    match toggle {
        Labeled::Case if is_mac => " (\u{2325}\u{2318}C)",
        Labeled::Case => " (Alt+C)",
        Labeled::WholeWords if is_mac => " (\u{2325}\u{2318}W)",
        Labeled::WholeWords => " (Alt+W)",
        Labeled::Pattern if is_mac => " (\u{2325}\u{2318}R)",
        Labeled::Pattern => " (Alt+R)",
        Labeled::Previous if is_mac => " (\u{21E7}Enter)",
        Labeled::Previous => " (Shift+Enter)",
        Labeled::Next => " (Enter)",
        Labeled::Scope if is_mac => " (\u{2325}\u{2318}L)",
        Labeled::Scope => " (Alt+L)",
        Labeled::Close => " (Escape)",
    }
}

/// The buttons of the find widget whose hints name a key, in the order of the recordings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Labeled {
    Case,
    WholeWords,
    Pattern,
    Previous,
    Next,
    Scope,
    Close,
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
        let in_text = |key, system| command_of(key, system, Place::Text);
        assert_eq!(in_text(with_ctrl, System::Windows), word_left);
        assert_eq!(in_text(with_ctrl, System::Linux), word_left);
        assert_eq!(in_text(with_alt, System::Mac), word_left);
        // A letter by itself is for the page, and a key that would change the text is not.
        let letter = Key {
            code: 65,
            ..Key::default()
        };
        let backspace = Key {
            code: 8,
            ..Key::default()
        };
        assert_eq!(in_text(letter, System::Windows), None);
        assert_eq!(in_text(backspace, System::Windows), Some(Command::Nothing));
    }

    #[test]
    fn the_find_widget_has_keys_of_its_own() {
        let on_windows = |code, place| {
            let key = Key {
                code,
                ..Key::default()
            };
            command_of(key, System::Windows, place)
        };
        let (enter, escape, up) = (13, 27, 38);
        let to_next = Some(Command::FindNext(Way::Next));
        assert_eq!(on_windows(enter, Place::Field), to_next);
        assert_eq!(on_windows(enter, Place::Widget), None);
        assert_eq!(on_windows(escape, Place::Text), Some(Command::LetGo));
        assert_eq!(on_windows(escape, Place::TextWithFind), Some(Command::CloseFind));
        let to_earlier = Some(Command::History(Way::Previous));
        assert_eq!(on_windows(up, Place::Field), to_earlier);
        let all = Key {
            code: 65,
            ctrl: true,
            ..Key::default()
        };
        let in_field = command_of(all, System::Windows, Place::Field);
        assert_eq!(in_field, Some(Command::OfField));
    }

    #[test]
    fn hints_name_the_keys_as_monaco_does() {
        let recorded = [
            (
                System::Windows,
                include_str!("../../fixtures/key-labels-windows.json"),
            ),
            (System::Mac, include_str!("../../fixtures/key-labels-mac.json")),
            (
                System::Linux,
                include_str!("../../fixtures/key-labels-linux.json"),
            ),
        ];
        let buttons = [
            Labeled::Case,
            Labeled::WholeWords,
            Labeled::Pattern,
            Labeled::Previous,
            Labeled::Next,
            Labeled::Scope,
            Labeled::Close,
        ];
        for (system, recorded) in recorded {
            let recorded: serde_json::Value = serde_json::from_str(recorded).unwrap();
            for (index, button) in buttons.into_iter().enumerate() {
                let label = &recorded["cases"][index]["output"];
                assert_eq!(key_label(button, system), label, "{button:?}, {system:?}");
            }
        }
    }
}
