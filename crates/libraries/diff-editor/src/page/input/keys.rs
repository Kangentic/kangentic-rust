//! The focus, the keys and the clipboard. Parts of `nativeEditContext.js`, `standaloneServices.js` and
//! `coreCommands.js`.

use web_sys::{ClipboardEvent, FocusEvent, KeyboardEvent};

use crate::page::Error;
use crate::page::diff::{BOTH, Side, State, at};
use crate::page::document;
use crate::page::dom::listen::Order;
use crate::page::find::key_of;
use crate::page::widgets::aria::{Urgency, tell};
use crate::view::cursor::copied::System;
use crate::view::cursor::cursors::{Cursors, Stretch};
use crate::view::cursor::keys::{Command, Follows, Place, Waiting, command_of, escape};
use crate::view::cursor::{Move, Shown};
use crate::view::pane::ROW_HEIGHT;
use crate::view::scroll::Room;
use crate::view::text::font::Platform;

const ESCAPE: u32 = 27;
const COMPOSING: u32 = 229;

impl Platform {
    pub(in crate::page) fn system(self) -> System {
        match self {
            Self::Windows => System::Windows,
            Self::Mac => System::Mac,
            Self::Linux => System::Linux,
        }
    }
}

/// Where the text scrolls to after a key.
enum Scrolls {
    Nowhere,
    ToMain,
    ToAll,
    /// To the first or the last row of a block of columns.
    ToEnd(Shown),
}

impl State {
    pub(in crate::page) fn listen_to_keys(&mut self) -> Result<(), Error> {
        for side in BOTH {
            let input = self.side(side).input.element.clone();
            // The one that had the focus still is the active element when the whole window loses it.
            for (name, is_focused) in [("focus", true), ("blur", false)] {
                self.hear(&input, name, Order::Usual, move |state, _: &FocusEvent| {
                    state.set_focused(side, is_focused)
                });
            }
            self.hear(
                &input,
                "keydown",
                Order::Usual,
                move |state, event: &KeyboardEvent| {
                    let is_held =
                        matches!(event.key().as_str(), "Control" | "Shift" | "Alt" | "Meta");
                    state.link_key_down(side, event);
                    state.key_down(side, event)?;
                    if is_held {
                        Ok(())
                    } else {
                        state.stop_hovering(side)
                    }
                },
            );
            self.hear(
                &input,
                "keyup",
                Order::Usual,
                move |state, event: &KeyboardEvent| {
                    state.link_key_up(side, event);
                    Ok(())
                },
            );
        }
        // Without a selection of its own the browser sends these to the page, not to what has the focus.
        let page = document()?;
        for name in ["copy", "cut"] {
            self.hear(
                &page,
                name,
                Order::First,
                |state, event: &ClipboardEvent| state.copy(event),
            );
        }
        Ok(())
    }

    pub(in crate::page) fn focus(&mut self, side: Side) -> Result<(), Error> {
        let input = &self.side(side).input.element;
        input.focus()?;
        let is_focused = document()?
            .active_element()
            .is_some_and(|active| **input == active);
        self.set_focused(side, is_focused)
    }

    fn set_focused(&mut self, side: Side, is_focused: bool) -> Result<(), Error> {
        let theme = self.options.theme;
        let view = self.side(side);
        if view.is_focused != is_focused {
            view.is_focused = is_focused;
            view.set_theme(theme);
            self.wants_frame = true;
            self.mark_for_focus(side)?;
            if !is_focused {
                self.check_find_session(side, true)?;
                self.message_loses_focus(side)?;
            }
        }
        Ok(())
    }

    pub(in crate::page) fn key_down(
        &mut self,
        side: Side,
        event: &KeyboardEvent,
    ) -> Result<(), Error> {
        // It is for the list the system shows while a sign is put together.
        if event.key_code() == COMPOSING {
            event.stop_propagation();
        }
        let key = key_of(event);
        let has_find = self.finding[at(side)].find.is_open();
        let command = if key.code == ESCAPE && !(key.ctrl || key.alt || key.meta) {
            let waiting = Waiting {
                has_message: self.telling[at(side)].is_shown(),
                has_find,
                has_cursors: self.pane(side).cursors().has_several(),
                has_selection: !self.pane(side).selection().range().is_empty(),
            };
            escape(key.shift, waiting)
        } else {
            let place = if has_find {
                Place::TextWithFind
            } else {
                Place::Text
            };
            command_of(key, self.platform.system(), place)
        };
        let Some(command) = command else {
            return Ok(());
        };
        event.prevent_default();
        event.stop_propagation();
        self.run(side, command)
    }

    pub(in crate::page) fn run(&mut self, side: Side, command: Command) -> Result<(), Error> {
        self.wants_frame = true;
        if self.run_find(side, command)? || self.run_quick(side, command)? {
            return Ok(());
        }
        match command {
            Command::Refused => return self.refuse_edit(side),
            Command::CloseMessage => return self.close_message(side),
            Command::ToggleTab => return self.toggle_tab(),
            Command::ToLineEnds => return self.go_to_line_ends(side),
            Command::OneCursor => {
                let view = self.side(side);
                view.pane.keep_main_cursor();
                view.reveal_cursors();
                self.see_move(side);
                return tell(Urgency::Status, "Removed secondary cursors");
            }
            _ => {}
        }
        let before = self.pane(side).cursors().clone();
        let shown = self.move_by(side, command);
        // What is only selected and not moved to by the reader does not tell the find widget where to go on from.
        let is_told = !matches!(command, Command::GoToBracket | Command::GoBack);
        if is_told && !self.pane(side).cursors().are_same_in_text(&before) {
            self.see_move(side);
        }
        // A cursor in a hidden line shows it, and only then its row is known.
        self.follow_cursors()?;
        let view = self.side(side);
        match shown {
            Scrolls::Nowhere => {}
            Scrolls::ToMain => view.reveal_main_cursor(),
            Scrolls::ToAll => view.reveal_cursors(),
            Scrolls::ToEnd(shown) => view.reveal_end_of_block(shown, Room::Usual),
        }
        Ok(())
    }

    fn go_to_line_ends(&mut self, side: Side) -> Result<(), Error> {
        let pane = &mut self.side(side).pane;
        let before = pane.cursors().clone();
        pane.go_to_line_ends();
        self.tell_added(side, &before)
    }

    /// Tells a screen reader which cursors are new.
    pub(in crate::page) fn tell_added(
        &mut self,
        side: Side,
        before: &Cursors,
    ) -> Result<(), Error> {
        let added = self.pane(side).cursors().added_since(before);
        added.map_or(Ok(()), |text| tell(Urgency::Status, &text))
    }

    /// The Tab key goes to the next part of the page in a text that cannot be changed anyway.
    fn toggle_tab(&self) -> Result<(), Error> {
        let text = if self.memory.switch_tab() {
            "Pressing Tab will now move focus to the next focusable element"
        } else {
            "Pressing Tab will now insert the tab character"
        };
        tell(Urgency::Alert, text)
    }

    fn move_by(&mut self, side: Side, command: Command) -> Scrolls {
        let view = self.side(side);
        let pane = &mut view.pane;
        let page = pane.page_rows();
        let follows = command.follows(pane.cursors().has_several());
        let further = |down: bool, rows: usize| {
            let distance = i64::try_from(rows * ROW_HEIGHT).unwrap_or(0);
            pane.down().position() + if down { distance } else { -distance }
        };
        let mut stretch = None;
        match command {
            Command::Move { to, selects } => pane.move_cursor(to, selects),
            Command::Stretch(how) => stretch = Some(how),
            Command::StretchPage { down } => {
                stretch = Some(if down {
                    Stretch::Down(page)
                } else {
                    Stretch::Up(page)
                });
            }
            // It scrolls to where the text was then, not to the cursors.
            Command::GoBack => {
                if pane.go_back() {
                    view.forget_reveal();
                }
                return Scrolls::Nowhere;
            }
            Command::MovePage { down, selects } => {
                pane.move_cursor(
                    if down {
                        Move::Down(page)
                    } else {
                        Move::Up(page)
                    },
                    selects,
                );
            }
            Command::ScrollRow { down } => {
                let position = further(down, 1);
                self.scroll(side, None, Some(position));
                return Scrolls::Nowhere;
            }
            Command::ScrollPage { down } => {
                let position = further(down, page);
                self.scroll(side, None, Some(position));
                return Scrolls::Nowhere;
            }
            Command::SelectAll => pane.select_all(),
            Command::SelectNextLine => pane.select_next_line(),
            Command::LetGo => pane.let_go(),
            Command::GoToBracket => pane.go_to_bracket(),
            _ => return Scrolls::Nowhere,
        }
        if let Some(how) = stretch {
            return Scrolls::ToEnd(pane.stretch(how));
        }
        match follows {
            Follows::Nothing => Scrolls::Nowhere,
            Follows::Main => Scrolls::ToMain,
            Follows::All => Scrolls::ToAll,
        }
    }

    fn copy(&mut self, event: &ClipboardEvent) -> Result<(), Error> {
        if self.copy_deleted(event)? {
            return Ok(());
        }
        let system = self.platform.system();
        let family = self.options.font_family.clone();
        let Some(side) = BOTH
            .into_iter()
            .find(|side| self.sides[at(*side)].is_focused)
        else {
            return Ok(());
        };
        let clipboard = event.clipboard_data();
        let clipboard = clipboard.ok_or(Error::Missing("clipboard of a copy"))?;
        let size = usize::try_from(crate::page::diff::FONT_SIZE).unwrap_or(0);
        let copied = self.pane(side).copy((&family, size, ROW_HEIGHT), system);
        event.prevent_default();
        clipboard.set_data("text/plain", &copied.text)?;
        if let Some(html) = &copied.html {
            clipboard.set_data("text/html", html)?;
        }
        if event.type_() == "cut" {
            self.refuse_edit(side)?;
        }
        Ok(())
    }
}
