//! The focus, the keys and the clipboard. Parts of `nativeEditContext.js`, `standaloneServices.js` and
//! `coreCommands.js`.

use web_sys::{ClipboardEvent, FocusEvent, KeyboardEvent};

use super::diff::{BOTH, Side, State, at};
use super::document;
use super::find::key_of;
use super::font::Platform;
use super::listen::Order;
use super::{Error, side::SideView};
use crate::ranges::Range;
use crate::view::copied::System;
use crate::view::cursor::Move;
use crate::view::keys::{Command, Place, command_of};
use crate::view::pane::ROW_HEIGHT;
use crate::view::scroll::Reveal;

impl Platform {
    pub(super) fn system(self) -> System {
        match self {
            Self::Windows => System::Windows,
            Self::Mac => System::Mac,
            Self::Linux => System::Linux,
        }
    }
}

impl SideView {
    /// Scrolls to the cursor after a key.
    fn show_cursor(&mut self) {
        let cursor = self.pane.cursor_in_rows();
        self.reveal(Range::new(cursor, cursor), Reveal::Near, false, true);
    }
}

impl State {
    pub(super) fn listen_to_keys(&mut self) -> Result<(), Error> {
        for side in BOTH {
            let input = self.side(side).input.element.clone();
            // The one that had the focus still is the active element when the whole window loses it.
            for (name, is_focused) in [("focus", true), ("blur", false)] {
                self.listen(&input, name, Order::Usual, move |state, _: &FocusEvent| {
                    state.set_focused(side, is_focused)
                })?;
            }
            self.listen(
                &input,
                "keydown",
                Order::Usual,
                move |state, event: &KeyboardEvent| {
                    let is_held = matches!(event.key().as_str(), "Control" | "Shift" | "Alt" | "Meta");
                    state.link_key_down(side, event);
                    state.key_down(side, event)?;
                    if is_held {
                        Ok(())
                    } else {
                        state.stop_hovering(side)
                    }
                },
            )?;
            self.listen(
                &input,
                "keyup",
                Order::Usual,
                move |state, event: &KeyboardEvent| {
                    state.link_key_up(side, event);
                    Ok(())
                },
            )?;
        }
        // Without a selection of its own the browser sends these to the page, not to what has the focus.
        let page = document()?;
        for name in ["copy", "cut"] {
            self.listen(&page, name, Order::First, |state, event: &ClipboardEvent| {
                state.copy(event)
            })?;
        }
        Ok(())
    }

    pub(super) fn focus(&mut self, side: Side) -> Result<(), Error> {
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
        }
        Ok(())
    }

    pub(super) fn key_down(&mut self, side: Side, event: &KeyboardEvent) -> Result<(), Error> {
        let place = if self.finding[at(side)].find.is_open() {
            Place::TextWithFind
        } else {
            Place::Text
        };
        let command = command_of(key_of(event), self.platform.system(), place);
        let has_selection = !self.pane(side).selection().range().is_empty();
        let Some(command) = command.filter(|command| *command != Command::LetGo || has_selection) else {
            return Ok(());
        };
        event.prevent_default();
        event.stop_propagation();
        self.run(side, command)
    }

    pub(super) fn run(&mut self, side: Side, command: Command) -> Result<(), Error> {
        self.wants_frame = true;
        if self.run_find(side, command)? {
            return Ok(());
        }
        let before = self.pane(side).selection();
        self.move_by(side, command);
        if self.pane(side).selection() != before {
            self.see_move(side);
        }
        Ok(())
    }

    fn move_by(&mut self, side: Side, command: Command) {
        let view = self.side(side);
        let pane = &mut view.pane;
        let page = pane.page_rows();
        let further = |down: bool, rows: usize| {
            let distance = i64::try_from(rows * ROW_HEIGHT).unwrap_or(0);
            pane.down().position() + if down { distance } else { -distance }
        };
        match command {
            Command::Move { to, selects } => pane.move_cursor(to, selects),
            Command::MovePage { down, selects } => {
                pane.move_cursor(if down { Move::Down(page) } else { Move::Up(page) }, selects);
            }
            Command::ScrollRow { down } => {
                let position = further(down, 1);
                return self.scroll(side, None, Some(position));
            }
            Command::ScrollPage { down } => {
                let position = further(down, page);
                return self.scroll(side, None, Some(position));
            }
            // This one does not scroll to the cursor.
            Command::SelectAll => return pane.select_all(),
            Command::SelectNextLine => pane.select_next_line(),
            Command::LetGo => pane.let_go(),
            Command::GoToBracket => pane.go_to_bracket(),
            _ => return,
        }
        view.show_cursor();
    }

    fn copy(&mut self, event: &ClipboardEvent) -> Result<(), Error> {
        let system = self.platform.system();
        let family = self.options.font_family.clone();
        let Some(view) = self.sides.iter().find(|view| view.is_focused) else {
            return Ok(());
        };
        let Some(clipboard) = event.clipboard_data() else {
            return Ok(());
        };
        let size = usize::try_from(super::diff::FONT_SIZE).unwrap_or(0);
        let copied = view.pane.copy((&family, size, ROW_HEIGHT), system);
        event.prevent_default();
        clipboard.set_data("text/plain", &copied.text)?;
        if let Some(html) = &copied.html {
            clipboard.set_data("text/html", html)?;
        }
        Ok(())
    }
}
