//! A screen for the tests, over the terminal the windows draw. It has no styles: a grid for the app needs more
//! of that terminal than it tells.

use kangentic_pty_output::buffer::grid::{Grid, GridLine, GridModes, MouseTracking, Screen, Style};
use kangentic_pty_output::buffer::headless_frame::GridSize;
use kangentic_pty_output::buffer::mode_reset::TerminalCursor;
use kangentic_terminal_view::model::buffer::Buffer;
use kangentic_terminal_view::model::line::Line;
use kangentic_terminal_view::model::{Event, Options, Terminal};

pub(crate) struct ScreenGrid(Terminal);

impl ScreenGrid {
    pub(crate) fn new(size: GridSize) -> Self {
        let options = Options {
            scrollback: size.history,
            ..Options::default()
        };
        Self(Terminal::new(size.columns, size.rows, options))
    }

    /// The alternate screen can be read only while it is shown.
    fn buffer(&self, screen: Screen) -> Option<&Buffer> {
        let content = self.0.content();
        match screen {
            Screen::Normal => Some(content.normal_buffer()),
            Screen::Alternate => content.is_alternate().then(|| content.buffer()),
        }
    }
}

pub(crate) struct ScreenLine<'a>(&'a Line);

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

    fn style(&self, _column: usize) -> Style {
        Style::default()
    }

    fn push_text(&self, column: usize, text: &mut String) {
        self.0.push_text(column, text);
    }

    fn has_text(&self, column: usize) -> bool {
        self.0.has_content(column)
    }
}

fn count(value: i32) -> usize {
    usize::try_from(value).unwrap()
}

impl Grid for ScreenGrid {
    type Line<'a> = ScreenLine<'a>;

    fn write(&mut self, text: &str) {
        self.0.write(text);
    }

    fn answer(&mut self, question: &str) -> Option<String> {
        self.0.take_events();
        self.0.write(question);
        self.0
            .take_events()
            .into_iter()
            .find_map(|event| match event {
                Event::Reply(text) => Some(text),
                _ => None,
            })
    }

    fn resize(&mut self, columns: usize, rows: usize) {
        self.0.resize(columns, rows);
    }

    fn cut_alternate_lines(&mut self) {}

    fn columns(&self) -> usize {
        self.0.content().columns()
    }

    fn rows(&self) -> usize {
        self.0.content().rows()
    }

    fn active(&self) -> Screen {
        if self.0.content().is_alternate() {
            Screen::Alternate
        } else {
            Screen::Normal
        }
    }

    fn line_count(&self, screen: Screen) -> usize {
        self.buffer(screen).map_or(0, |buffer| buffer.lines.len())
    }

    fn line(&self, screen: Screen, index: usize) -> Option<ScreenLine<'_>> {
        self.buffer(screen)?.lines.get(index).map(ScreenLine)
    }

    fn base(&self, screen: Screen) -> usize {
        self.buffer(screen).map_or(0, |buffer| count(buffer.base))
    }

    fn cursor(&self, screen: Screen) -> TerminalCursor {
        let (col, row) = self
            .buffer(screen)
            .map_or((0, 0), |buffer| (count(buffer.x), count(buffer.y)));
        TerminalCursor { row, col }
    }

    fn margins(&self) -> (usize, usize) {
        let buffer = self.0.content().buffer();
        (count(buffer.scroll_top), count(buffer.scroll_bottom))
    }

    fn style(&self) -> Style {
        Style::default()
    }

    fn modes(&self) -> GridModes {
        let content = self.0.content();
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
            mouse_tracking: MouseTracking::None,
            show_cursor: !content.is_cursor_hidden(),
        }
    }
}
