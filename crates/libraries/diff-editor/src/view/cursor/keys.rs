//! What a key does, by where the keyboard is. The tables are monaco's own, recorded once for each system.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;

use super::Move;
use super::copied::System;
use super::cursors::Stretch;
use crate::view::find::Way;
use crate::view::find::quick::Step;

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
    /// In the field of the box over the text, with the cursor at its end.
    BoxAtEnd,
    /// Anywhere else in that box.
    Box,
    /// On the list in it.
    BoxList,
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
    /// Makes a block of columns larger or smaller.
    Stretch(Stretch),
    /// The same by as many rows as are in view.
    StretchPage {
        down: bool,
    },
    /// Goes back to what was selected before.
    GoBack,
    /// Puts a cursor at the end of each selected line.
    ToLineEnds,
    /// Adds a cursor at the next place of what is selected.
    AddNext,
    /// Selects every place of what is selected.
    SelectSame,
    /// Selects every match of the find widget.
    SelectMatches,
    /// Has the Tab key go to the next part of the page, or not. Only a screen reader is told.
    ToggleTab,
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
    CloseMessage,
    /// Keeps only the main one of several cursors.
    OneCursor,
    /// Opens the box for a line to go to.
    GoToLine,
    /// Something the box over the text does.
    Quick(QuickKey),
    /// It would change the text, so it only says that nothing can.
    Refused,
    /// The browser does it in a field, and the page does not hear of it.
    OfField,
    /// Monaco takes the key, so the page does not get it. A text that cannot be changed stays as it is.
    Nothing,
}

/// Which cursors a text is scrolled to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follows {
    /// None, so it stays where it is.
    Nothing,
    Main,
    All,
}

impl Command {
    /// What the text is scrolled to after a command that moves its cursors.
    #[must_use]
    pub fn follows(self, has_several: bool) -> Follows {
        match self {
            // Words and their parts are only scrolled to while there is one cursor.
            Self::Move {
                to:
                    Move::WordLeft
                    | Move::WordStartLeft
                    | Move::WordRight
                    | Move::WordPartLeft
                    | Move::WordPartRight,
                ..
            } if has_several => Follows::Nothing,
            Self::Move { .. }
            | Self::MovePage { .. }
            | Self::SelectNextLine
            | Self::LetGo
            | Self::OneCursor => Follows::All,
            Self::GoToBracket => Follows::Main,
            _ => Follows::Nothing,
        }
    }
}

/// What a key does in the box over a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickKey {
    /// `stays` leaves the box open.
    Accept {
        stays: bool,
    },
    Close,
    Go(Step),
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
        "addSelectionToNextFindMatch" => Command::AddNext,
        "selectHighlights" => Command::SelectSame,
        "selectAllMatches" => Command::SelectMatches,
        "toggleTabFocusMode" => Command::ToggleTab,
        "gotoLine" => Command::GoToLine,
        _ => return None,
    })
}

fn stretch_command(name: &str) -> Option<Command> {
    Some(match name.strip_prefix("cursorColumnSelect")? {
        "Left" => Command::Stretch(Stretch::Left),
        "Right" => Command::Stretch(Stretch::Right),
        "Up" => Command::Stretch(Stretch::Up(1)),
        "Down" => Command::Stretch(Stretch::Down(1)),
        "PageUp" => Command::StretchPage { down: false },
        // `PageDown`, the last of the six there are.
        _ => Command::StretchPage { down: true },
    })
}

fn quick_command(name: &str) -> Option<Command> {
    Some(Command::Quick(match name.strip_prefix("quickInput.")? {
        "accept" => QuickKey::Accept { stays: false },
        "acceptInBackground" => QuickKey::Accept { stays: true },
        "hide" => QuickKey::Close,
        "first" => QuickKey::Go(Step::First),
        "last" => QuickKey::Go(Step::Last),
        "next" => QuickKey::Go(Step::Next),
        "previous" => QuickKey::Go(Step::Previous),
        "pageNext" => QuickKey::Go(Step::NextPage),
        "pagePrevious" => QuickKey::Go(Step::PreviousPage),
        "nextSeparator" | "nextSeparatorWithQuickAccessFallback" => QuickKey::Go(Step::NextGroup),
        "previousSeparator" | "previousSeparatorWithQuickAccessFallback" => {
            QuickKey::Go(Step::PreviousGroup)
        }
        _ => return None,
    }))
}

fn command(name: &str) -> Command {
    let own = find_command(name).or_else(|| stretch_command(name));
    if let Some(command) = own.or_else(|| quick_command(name)) {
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
            return Command::MovePage {
                down: false,
                selects,
            };
        }
        "cursorPageDown" => {
            return Command::MovePage {
                down: true,
                selects,
            };
        }
        "cursorWordLeft" => Move::WordLeft,
        "cursorWordEndRight" => Move::WordRight,
        "cursorWordPartLeft" => Move::WordPartLeft,
        "cursorWordPartRight" => Move::WordPartRight,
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
        "leaveEditorMessage" => return Command::CloseMessage,
        "removeSecondaryCursors" => return Command::OneCursor,
        "cursorUndo" => return Command::GoBack,
        "editor.action.insertCursorAtEndOfEachLineSelected" => return Command::ToLineEnds,
        "deleteLeft" | "deleteRight" => return Command::Refused,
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
    LazyLock::new(|| tables(include_str!("../../../fixtures/keys-windows.json")));
static MAC: LazyLock<Vec<Table>> =
    LazyLock::new(|| tables(include_str!("../../../fixtures/keys-mac.json")));
static LINUX: LazyLock<Vec<Table>> =
    LazyLock::new(|| tables(include_str!("../../../fixtures/keys-linux.json")));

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
        Place::BoxAtEnd => 4,
        Place::Box => 5,
        Place::BoxList => 6,
    };
    let command = tables.get(index)?.get(&key).copied()?;
    let is_field = matches!(place, Place::Field | Place::BoxAtEnd | Place::Box);
    let is_of_field = is_field && command == Command::SelectAll;
    Some(if is_of_field {
        Command::OfField
    } else {
        command
    })
}

/// What waits for the Escape key in a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Waiting {
    pub has_message: bool,
    pub has_find: bool,
    pub has_cursors: bool,
    pub has_selection: bool,
}

/// What Escape does in a text, or nothing when it is for the page.
#[must_use]
pub fn escape(shift: bool, waiting: Waiting) -> Option<Command> {
    if waiting.has_message && !shift {
        Some(Command::CloseMessage)
    } else if waiting.has_find {
        Some(Command::CloseFind)
    } else if waiting.has_cursors {
        Some(Command::OneCursor)
    } else {
        waiting.has_selection.then_some(Command::LetGo)
    }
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
        assert_eq!(in_text(backspace, System::Windows), Some(Command::Refused));
    }

    /// A command that is not known does nothing, so one that was forgotten would only be missed by whoever presses it.
    #[test]
    fn each_command_of_monaco_is_known_or_does_nothing_here() {
        let recorded = [
            include_str!("../../../fixtures/keys-windows.json"),
            include_str!("../../../fixtures/keys-mac.json"),
            include_str!("../../../fixtures/keys-linux.json"),
        ];
        let mut names = std::collections::BTreeSet::new();
        for recorded in recorded {
            let recorded: Recorded = serde_json::from_str(recorded).unwrap();
            let rows = recorded.cases.into_iter().flat_map(|case| case.output);
            names.extend(rows.map(|row| row.5));
        }
        let unknown = names
            .iter()
            .filter(|name| command(name) == Command::Nothing);
        let missing = [
            "editor.action.accessibleDiffViewer.next",
            "editor.action.accessibleDiffViewer.prev",
            "editor.action.marker.next",
            "editor.action.marker.nextInFiles",
            "editor.action.marker.prev",
            "editor.action.marker.prevInFiles",
            "editor.action.quickCommand",
            "editor.action.smartSelect.expand",
            "editor.action.smartSelect.shrink",
            "first of two keys",
        ];
        // These do nothing in a text that cannot be changed and has no menu, and in a box with no check marks.
        let without_use = [
            "editor.action.insertCursorAbove",
            "editor.action.insertCursorBelow",
            "editor.action.removeBrackets",
            "editor.action.replaceAll",
            "editor.action.replaceOne",
            "editor.action.showContextMenu",
            "editor.action.startFindReplaceAction",
            "quickInput.toggleCheckbox",
            "quickInput.toggleHover",
        ];
        let mut expected = [missing.as_slice(), without_use.as_slice()].concat();
        expected.sort_unstable();
        assert_eq!(unknown.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn escape_does_one_thing_at_a_time() {
        let recorded = include_str!("../../../fixtures/escapes.json");
        let recorded: serde_json::Value = serde_json::from_str(recorded).unwrap();
        for case in recorded["cases"].as_array().unwrap() {
            let has = |name: &str| {
                case["input"][1]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|own| own == name)
            };
            let waiting = Waiting {
                has_message: has("messageVisible"),
                has_find: has("findWidgetVisible"),
                has_cursors: has("editorHasMultipleSelections"),
                has_selection: has("editorHasSelection"),
            };
            let expected = case["output"].as_str().map(command);
            assert_eq!(
                escape(case["input"][0] == true, waiting),
                expected,
                "{waiting:?}"
            );
        }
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
        assert_eq!(
            on_windows(escape, Place::TextWithFind),
            Some(Command::CloseFind)
        );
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
    fn the_box_has_keys_of_its_own() {
        let on_windows = |code, ctrl, place| {
            let key = Key {
                code,
                ctrl,
                ..Key::default()
            };
            command_of(key, System::Windows, place)
        };
        let (enter, escape, right, down, letter_a, letter_g) = (13, 27, 39, 40, 65, 71);
        let quick = |key| Some(Command::Quick(key));
        assert_eq!(
            on_windows(letter_g, true, Place::Text),
            Some(Command::GoToLine)
        );
        assert_eq!(
            on_windows(letter_g, true, Place::Field),
            Some(Command::GoToLine)
        );
        assert_eq!(
            on_windows(letter_g, true, Place::Box),
            Some(Command::GoToLine)
        );
        assert_eq!(
            on_windows(enter, false, Place::Box),
            quick(QuickKey::Accept { stays: false })
        );
        assert_eq!(
            on_windows(escape, false, Place::BoxList),
            quick(QuickKey::Close)
        );
        assert_eq!(
            on_windows(down, false, Place::Box),
            quick(QuickKey::Go(Step::Next))
        );
        assert_eq!(on_windows(right, false, Place::Box), None);
        assert_eq!(
            on_windows(right, false, Place::BoxAtEnd),
            quick(QuickKey::Accept { stays: true })
        );
        assert_eq!(
            on_windows(letter_a, true, Place::Box),
            Some(Command::OfField)
        );
    }

    #[test]
    fn hints_name_the_keys_as_monaco_does() {
        let recorded = [
            (
                System::Windows,
                include_str!("../../../fixtures/key-labels-windows.json"),
            ),
            (
                System::Mac,
                include_str!("../../../fixtures/key-labels-mac.json"),
            ),
            (
                System::Linux,
                include_str!("../../../fixtures/key-labels-linux.json"),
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
