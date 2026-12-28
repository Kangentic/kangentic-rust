//! The terminal emulator of `kangentic-terminal-view` as the [`Grid`] that `kangentic-pty-output` reads.
//!
//! Both pack colors and styles as xterm.js does, so everything here is handed over as it is.

use kangentic_pty_output::buffer::grid::{Grid, GridLine, GridModes, MouseTracking, Screen, Style};
use kangentic_pty_output::buffer::headless_frame::GridSize;
use kangentic_pty_output::buffer::mode_reset::TerminalCursor;
use kangentic_terminal_view::model::buffer::Buffer;
use kangentic_terminal_view::model::line::Line;
use kangentic_terminal_view::model::{Event, MouseProtocol, Options, Terminal};

/// A terminal without a window.
pub struct ScreenGrid {
    terminal: Terminal,
}

impl ScreenGrid {
    #[must_use]
    pub fn new(size: GridSize) -> Self {
        let options = Options {
            scrollback: size.history,
            // As a window has it, for a program that asks. The shape is a setting of the user that does not come here,
            // so a program hears of the usual block.
            cursor_blink: true,
            ..Options::default()
        };
        let mut terminal = Terminal::new(size.columns, size.rows, options);
        terminal.ignore_links();
        Self { terminal }
    }

    const fn buffer(&self, screen: Screen) -> &Buffer {
        let content = self.terminal.content();
        match screen {
            Screen::Normal => content.normal_buffer(),
            Screen::Alternate => content.alternate_buffer(),
        }
    }
}

/// Rows and columns are signed there, and never below zero between two writes.
fn whole(value: i32) -> usize {
    usize::try_from(value).unwrap_or(0)
}

impl Grid for ScreenGrid {
    type Line<'a> = ScreenLine<'a>;

    fn write(&mut self, text: &str) {
        self.terminal.write(text);
        // Nobody draws this screen or answers its program, so what a write leaves for them would only pile up.
        self.terminal.take_events();
        self.terminal.take_activity();
        self.terminal.take_dirty();
    }

    fn answer(&mut self, question: &str) -> Option<String> {
        self.terminal.write(question);
        let events = self.terminal.take_events().into_iter();
        let answer: String = events
            .filter_map(|event| match event {
                Event::Reply(text) => Some(text),
                _ => None,
            })
            .collect();
        Some(answer).filter(|answer| !answer.is_empty())
    }

    fn resize(&mut self, columns: usize, rows: usize) {
        self.terminal.resize(columns, rows);
    }

    fn cut_alternate_lines(&mut self) {
        self.terminal.cut_alternate_lines();
    }

    fn columns(&self) -> usize {
        self.terminal.content().columns()
    }

    fn rows(&self) -> usize {
        self.terminal.content().rows()
    }

    fn active(&self) -> Screen {
        if self.terminal.content().is_alternate() {
            Screen::Alternate
        } else {
            Screen::Normal
        }
    }

    fn line_count(&self, screen: Screen) -> usize {
        self.buffer(screen).lines.len()
    }

    fn line(&self, screen: Screen, index: usize) -> Option<ScreenLine<'_>> {
        self.buffer(screen).lines.get(index).map(ScreenLine)
    }

    fn base(&self, screen: Screen) -> usize {
        whole(self.buffer(screen).base)
    }

    fn cursor(&self, screen: Screen) -> TerminalCursor {
        let buffer = self.buffer(screen);
        TerminalCursor {
            row: whole(buffer.y),
            col: whole(buffer.x),
        }
    }

    fn margins(&self) -> (usize, usize) {
        let buffer = self.terminal.content().buffer();
        (whole(buffer.scroll_top), whole(buffer.scroll_bottom))
    }

    fn style(&self) -> Style {
        let attributes = self.terminal.content().attributes();
        Style {
            fg: attributes.fg,
            bg: attributes.bg,
            extended: attributes.extended.underline,
        }
    }

    fn modes(&self) -> GridModes {
        let content = self.terminal.content();
        let modes = content.modes();
        GridModes {
            application_cursor_keys: modes.application_cursor_keys,
            application_keypad: modes.application_keypad,
            bracketed_paste: modes.bracketed_paste,
            insert: modes.insert,
            origin: modes.origin,
            reverse_wraparound: modes.reverse_wraparound,
            send_focus: modes.send_focus,
            wraparound: modes.wraparound,
            mouse_tracking: match content.mouse().0 {
                MouseProtocol::None => MouseTracking::None,
                MouseProtocol::X10 => MouseTracking::X10,
                MouseProtocol::Vt200 => MouseTracking::Vt200,
                MouseProtocol::Drag => MouseTracking::Drag,
                MouseProtocol::Any => MouseTracking::Any,
            },
            show_cursor: !content.is_cursor_hidden(),
        }
    }
}

/// One line of a [`ScreenGrid`].
#[derive(Clone, Copy)]
pub struct ScreenLine<'a>(&'a Line);

impl GridLine for ScreenLine<'_> {
    fn cell_count(&self) -> usize {
        self.0.len()
    }

    fn is_wrapped(&self) -> bool {
        self.0.is_wrapped
    }

    fn width(&self, column: usize) -> usize {
        self.0.width(column) as usize
    }

    fn style(&self, column: usize) -> Style {
        self.0
            .cell(column)
            .map_or_else(Style::default, |cell| Style {
                fg: cell.fg,
                bg: cell.bg,
                extended: self.0.extended(column).underline,
            })
    }

    fn push_text(&self, column: usize, text: &mut String) {
        self.0.push_text(column, text);
    }

    fn has_text(&self, column: usize) -> bool {
        self.0.has_content(column)
    }
}
