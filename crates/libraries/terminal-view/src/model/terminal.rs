//! What each character and escape code does to the screen.
//!
//! Follows `common/InputHandler.ts`, `common/services/BufferService.ts` and `common/buffer/BufferSet.ts`
//! of xterm.js, with the options the app gives it. Left out, because the app turns them off: the answers
//! to XTVERSION and to a color scheme query, the kitty keyboard, win32 input and the window codes.
//! Copyright (c) 2014 The xterm.js authors. MIT License.

use std::collections::HashSet;
use std::{iter, mem};

use kangentic_shared_domain::terminal::wcwidth_v11;

use super::CursorStyle;
use super::buffer::Buffer;
use super::charset::Charsets;
use super::color_code::{self, ColorRequest, slot};
use super::line::{Attributes, Line, bg_flag, color};
use super::links::{Link, Links};
use super::parse::{Commands, Parameters, Parser};

const SOFT_HYPHEN: char = '\u{ad}';
const MIN_COLUMNS: usize = 2;
const MIN_ROWS: usize = 1;
/// A repeated letter is printed in parts of about this many bytes.
const REPEATED_PART: usize = 4096;
/// The most bytes one code adds by repeating a letter with marks on it, less what its row already holds of such letters.
/// A mark can join the same cell each time, so without an end a short code could fill the memory.
const MOST_REPEATED: usize = 65_536;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseProtocol {
    #[default]
    None,
    X10,
    Vt200,
    Drag,
    Any,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseEncoding {
    #[default]
    Default,
    Sgr,
    SgrPixels,
}

/// What a program switched on or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is its own switch in the terminal's protocol"
)]
pub struct Modes {
    pub insert: bool,
    pub application_cursor_keys: bool,
    pub application_keypad: bool,
    pub bracketed_paste: bool,
    pub origin: bool,
    pub reverse_wraparound: bool,
    pub send_focus: bool,
    pub synchronized_output: bool,
    pub wraparound: bool,
    /// None is the style in the settings.
    pub cursor_style: Option<CursorStyle>,
    pub cursor_blink: Option<bool>,
}

impl Default for Modes {
    fn default() -> Self {
        Self {
            insert: false,
            application_cursor_keys: false,
            application_keypad: false,
            bracketed_paste: false,
            origin: false,
            reverse_wraparound: false,
            send_focus: false,
            synchronized_output: false,
            wraparound: true,
            cursor_style: None,
            cursor_blink: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Lines of history kept above the screen.
    pub scrollback: usize,
    pub cursor_style: CursorStyle,
    pub cursor_blink: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            scrollback: 1000,
            cursor_style: CursorStyle::Block,
            cursor_blink: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Bell,
    Title(String),
    /// What followed `OSC 52 ;`: the program puts something on the clipboard, or asks what is there.
    Clipboard(String),
    /// Bytes for the program that runs in the terminal.
    Reply(String),
    Colors(Vec<ColorRequest>),
    /// The program asked to hear about focus, so the page sends the state it has now.
    FocusWanted,
    /// The program moved to the other screen, or a reset put the first one back.
    ScreenChanged,
    /// The program asked for mouse reports, or for none. It is told every time, also when nothing changed.
    MouseWanted(MouseProtocol),
    /// Everything was put back to the start.
    Reset,
}

/// What a write did that the content itself no longer shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    /// The line at the top of the view after the last scroll, and the last one before it that differs.
    /// Scrolls while the program held a frame back are not among them.
    pub tops: [Option<i32>; 2],
    /// How many lines there were at the last of those scrolls.
    pub length: usize,
    /// Lines scrolled while the program held a frame back.
    pub scrolled_in_frame: bool,
    pub line_feed: bool,
    pub history_cleared: bool,
    /// The program ended a frame it held back. It can have begun the next one since.
    pub frame_ended: bool,
    /// The program asked for the other screen or the usual one, and xterm shows the cursor from then on.
    pub cursor_started: bool,
}

/// Rows of the screen that changed, first and last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dirty {
    pub first: i32,
    pub last: i32,
}

/// What a saved cursor keeps besides its place. Each screen has its own.
#[derive(Clone, Debug)]
struct Saved {
    fg: u32,
    bg: u32,
    charsets: Charsets,
    origin: bool,
    wraparound: bool,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            fg: 0,
            bg: 0,
            charsets: Charsets::default(),
            origin: false,
            wraparound: true,
        }
    }
}

#[derive(Debug)]
struct Screen {
    buffer: Buffer,
    saved: Saved,
}

/// The width of the character before, and whether it was joined to the one before that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Preceding {
    width: u32,
    joined: bool,
}

impl Preceding {
    const NONE: Self = Self {
        width: 0,
        joined: false,
    };
}

/// The content, apart from the parser, so the parser can call into it.
#[derive(Debug)]
pub struct Content {
    options: Options,
    columns: usize,
    rows: usize,
    normal: Screen,
    alternate: Screen,
    on_alternate: bool,
    attributes: Attributes,
    charsets: Charsets,
    modes: Modes,
    mouse_protocol: MouseProtocol,
    mouse_encoding: MouseEncoding,
    cursor_hidden: bool,
    /// A line feed also goes to the first column.
    new_line_mode: bool,
    /// The reader scrolled up, so new output leaves the view where it is.
    user_scrolling: bool,
    preceding: Preceding,
    links: Links,
    /// `OSC 8` does nothing.
    ignores_links: bool,
    dirty: Option<Dirty>,
    activity: Activity,
    events: Vec<Event>,
}

/// A terminal's content: the output it was given, as lines of cells.
pub struct Terminal {
    parser: Parser,
    content: Content,
}

impl Terminal {
    #[must_use]
    pub fn new(columns: usize, rows: usize, options: Options) -> Self {
        Self {
            parser: Parser::new(),
            content: Content::new(columns.max(MIN_COLUMNS), rows.max(MIN_ROWS), options),
        }
    }

    pub fn write(&mut self, text: &str) {
        self.parser.advance(&mut self.content, text);
    }

    pub fn resize(&mut self, columns: usize, rows: usize) {
        self.content
            .resize(columns.max(MIN_COLUMNS), rows.max(MIN_ROWS));
    }

    /// Empties both screens and the history, and puts the modes back.
    pub fn reset(&mut self) {
        self.content.reset();
    }

    #[must_use]
    pub const fn content(&self) -> &Content {
        &self.content
    }

    pub fn set_scrollback(&mut self, scrollback: usize) {
        if self.content.options.scrollback == scrollback {
            return;
        }
        self.content.options.scrollback = scrollback;
        self.content.normal.buffer.set_scrollback(scrollback);
        self.content.alternate.buffer.set_scrollback(scrollback);
        self.content.mark_all();
    }

    pub const fn set_cursor(&mut self, style: CursorStyle, blink: bool) {
        self.content.options.cursor_style = style;
        self.content.options.cursor_blink = blink;
    }

    pub fn scroll_lines(&mut self, count: i32) {
        self.content.scroll_lines(count);
    }

    /// Leaves out the links a program writes, for a reader that could not write them back.
    pub const fn ignore_links(&mut self) {
        self.content.ignores_links = true;
    }

    /// Cuts the lines of the second screen to its width. xterm keeps what a narrower screen no longer shows.
    pub fn cut_alternate_lines(&mut self) {
        let columns = self.content.columns;
        for line in &mut self.content.alternate.buffer.lines {
            if line.len() > columns {
                line.resize(columns, &Attributes::default());
            }
        }
    }

    /// What happened since the last call.
    pub fn take_events(&mut self) -> Vec<Event> {
        mem::take(&mut self.content.events)
    }

    /// What the writes since the last call did.
    pub fn take_activity(&mut self) -> Activity {
        mem::take(&mut self.content.activity)
    }

    /// Ends a frame the program holds back, when it takes too long to end it itself.
    pub const fn stop_waiting(&mut self) {
        self.content.modes.synchronized_output = false;
    }

    /// The rows of the screen that changed since the last call.
    pub const fn take_dirty(&mut self) -> Option<Dirty> {
        self.content.dirty.take()
    }
}

impl Content {
    fn new(columns: usize, rows: usize, options: Options) -> Self {
        let (normal, alternate) = Self::screens(columns, rows, options.scrollback);
        Self {
            options,
            columns,
            rows,
            normal,
            alternate,
            on_alternate: false,
            attributes: Attributes::default(),
            charsets: Charsets::default(),
            modes: Modes::default(),
            mouse_protocol: MouseProtocol::None,
            mouse_encoding: MouseEncoding::Default,
            cursor_hidden: false,
            new_line_mode: false,
            user_scrolling: false,
            preceding: Preceding::NONE,
            links: Links::new(),
            ignores_links: false,
            dirty: None,
            activity: Activity::default(),
            events: Vec::new(),
        }
    }

    fn screens(columns: usize, rows: usize, scrollback: usize) -> (Screen, Screen) {
        let mut normal = Buffer::new(columns, rows, Some(scrollback));
        normal.fill_viewport(&Attributes::default());
        let alternate = Buffer::new(columns, rows, None);
        (
            Screen {
                buffer: normal,
                saved: Saved::default(),
            },
            Screen {
                buffer: alternate,
                saved: Saved::default(),
            },
        )
    }

    #[must_use]
    pub const fn columns(&self) -> usize {
        self.columns
    }

    #[must_use]
    pub const fn rows(&self) -> usize {
        self.rows
    }

    /// The screen in use.
    #[must_use]
    pub const fn buffer(&self) -> &Buffer {
        if self.on_alternate {
            &self.alternate.buffer
        } else {
            &self.normal.buffer
        }
    }

    /// The first screen, which keeps its history while a program uses the other.
    #[must_use]
    pub const fn normal_buffer(&self) -> &Buffer {
        &self.normal.buffer
    }

    /// The second screen, which is empty while no program uses it.
    #[must_use]
    pub const fn alternate_buffer(&self) -> &Buffer {
        &self.alternate.buffer
    }

    /// What the next character gets.
    #[must_use]
    pub const fn attributes(&self) -> &Attributes {
        &self.attributes
    }

    #[must_use]
    pub const fn is_alternate(&self) -> bool {
        self.on_alternate
    }

    #[must_use]
    pub const fn modes(&self) -> &Modes {
        &self.modes
    }

    #[must_use]
    pub const fn mouse(&self) -> (MouseProtocol, MouseEncoding) {
        (self.mouse_protocol, self.mouse_encoding)
    }

    #[must_use]
    pub const fn is_cursor_hidden(&self) -> bool {
        self.cursor_hidden
    }

    /// The cursor's shape and whether it blinks: what the program chose, else the settings.
    #[must_use]
    pub fn cursor(&self) -> (CursorStyle, bool) {
        (
            self.modes.cursor_style.unwrap_or(self.options.cursor_style),
            self.modes.cursor_blink.unwrap_or(self.options.cursor_blink),
        )
    }

    #[must_use]
    pub fn link(&self, number: u32) -> Option<&Link> {
        self.links.get(number)
    }

    const fn screen_mut(&mut self) -> &mut Screen {
        if self.on_alternate {
            &mut self.alternate
        } else {
            &mut self.normal
        }
    }

    const fn buffer_mut(&mut self) -> &mut Buffer {
        &mut self.screen_mut().buffer
    }

    const fn last_column(&self) -> i32 {
        self.columns as i32 - 1
    }

    const fn last_row(&self) -> i32 {
        self.rows as i32 - 1
    }

    fn reply(&mut self, text: String) {
        self.events.push(Event::Reply(text));
    }

    fn mark(&mut self, first: i32, last: i32) {
        let dirty = self.dirty.get_or_insert(Dirty { first, last });
        dirty.first = dirty.first.min(first);
        dirty.last = dirty.last.max(last);
    }

    fn mark_cursor_row(&mut self) {
        let row = self.buffer().y;
        self.mark(row, row);
    }

    fn mark_margins(&mut self) {
        let (first, last) = (self.buffer().scroll_top, self.buffer().scroll_bottom);
        self.mark(first, last);
    }

    fn mark_all(&mut self) {
        self.mark(0, self.last_row());
    }

    /// What erased cells take: the background color, and no style.
    const fn eraser(&self) -> Attributes {
        Attributes {
            fg: 0,
            bg: self.attributes.bg & (color::MODE_MASK | color::RGB_MASK),
            extended: super::line::Extended {
                underline: 0,
                link: 0,
            },
        }
    }

    fn resize(&mut self, columns: usize, rows: usize) {
        if columns == self.columns && rows == self.rows {
            return;
        }
        self.columns = columns;
        self.rows = rows;
        for buffer in [&mut self.normal.buffer, &mut self.alternate.buffer] {
            buffer.resize(columns, rows);
            buffer.extend_tabs(columns);
        }
        self.mark_all();
    }

    /// The hidden cursor and the new line mode outlive a reset, as they do in xterm.
    pub(super) fn reset(&mut self) {
        (self.normal, self.alternate) =
            Self::screens(self.columns, self.rows, self.options.scrollback);
        self.on_alternate = false;
        self.attributes = Attributes::default();
        self.charsets = Charsets::default();
        self.modes = Modes::default();
        self.mouse_protocol = MouseProtocol::None;
        self.mouse_encoding = MouseEncoding::Default;
        self.user_scrolling = false;
        self.dirty = None;
        self.mark_all();
        self.events.extend([
            Event::ScreenChanged,
            Event::MouseWanted(MouseProtocol::None),
            Event::Reset,
        ]);
    }

    fn want_mouse(&mut self, protocol: MouseProtocol) {
        self.mouse_protocol = protocol;
        self.events.push(Event::MouseWanted(protocol));
    }

    fn scroll_lines(&mut self, count: i32) {
        let buffer = self.buffer();
        let (top, base) = (buffer.display_top, buffer.base);
        if count < 0 {
            if top == 0 {
                return;
            }
            self.user_scrolling = true;
        } else if count.saturating_add(top) >= base {
            self.user_scrolling = false;
        }
        self.buffer_mut().display_top = top.saturating_add(count).min(base).max(0);
        self.mark_all();
    }

    /// Moves the lines between the margins up by one. At the top margin the first line goes to history.
    fn scroll(&mut self, is_wrapped: bool) {
        let eraser = self.eraser();
        let (columns, user_scrolling) = (self.columns, self.user_scrolling);
        let buffer = self.buffer_mut();
        let top = (buffer.base + buffer.scroll_top) as usize;
        let bottom = (buffer.base + buffer.scroll_bottom) as usize;
        if buffer.scroll_top == 0 {
            if !buffer.push_under(bottom, &eraser, is_wrapped) {
                buffer.base += 1;
            } else if user_scrolling {
                buffer.display_top = (buffer.display_top - 1).max(0);
            }
        } else if let Some(mut line) = buffer.lines.remove(top) {
            line.recycle(columns, &eraser, is_wrapped);
            buffer.lines.insert(bottom.min(buffer.lines.len()), line);
        }
        if !user_scrolling {
            buffer.display_top = buffer.base;
        }
        let (top, length) = (Some(buffer.display_top), buffer.lines.len());
        if self.modes.synchronized_output {
            self.activity.scrolled_in_frame = true;
        } else {
            self.activity.length = length;
            if self.activity.tops[0] != top {
                self.activity.tops = [top, self.activity.tops[0]];
            }
        }
        self.mark_margins();
    }

    /// Prints a run of characters with no escape code between them. It arrives in parts that are never empty.
    fn print_run<'a>(&mut self, parts: impl Iterator<Item = &'a str>) {
        let attributes = self.attributes;
        let columns = self.columns as i32;
        let row = self.buffer().y;
        self.mark(row, row);
        let buffer = self.buffer_mut();
        let x = buffer.x;
        // The run overwrites the second half of a wide character, so its first half goes too.
        if x > 0
            && let Some(line) = buffer.line_mut(row)
            && line.width(x as usize - 1) == 2
        {
            line.set_blank(x as usize - 1, &attributes);
        }

        let before = self.preceding;
        for part in parts {
            // A row that does not exist ends the run, and the run then counts as never printed for `repeat`.
            if !self.print_part(part, &attributes) {
                self.preceding = before;
                return;
            }
        }

        let buffer = self.buffer_mut();
        let (row, x) = (buffer.y, buffer.x);
        // The run stopped on the second half of a wide character it overwrote.
        if x < columns
            && let Some(line) = buffer.line_mut(row)
            && line.width(x as usize) == 0
            && !line.has_content(x as usize)
        {
            line.set_blank(x as usize, &attributes);
        }
        self.mark(row, row);
    }

    /// Returns whether every row it had to print on exists.
    fn print_part(&mut self, part: &str, attributes: &Attributes) -> bool {
        let columns = self.columns as i32;
        let plain = self.charsets.is_plain() && !self.modes.insert;
        let mut rest = part;
        while let Some(first) = rest.chars().next() {
            if plain && first.is_ascii() {
                let buffer = self.buffer_mut();
                let room = (columns - buffer.x).max(0) as usize;
                if room > 0 {
                    let (row, x) = (buffer.y, buffer.x as usize);
                    let written = buffer.line_mut(row).map_or(0, |line| {
                        line.write_ascii(x, rest.as_bytes(), room, attributes)
                    });
                    if written > 0 {
                        buffer.x += written as i32;
                        self.preceding = Preceding {
                            width: 1,
                            joined: false,
                        };
                        rest = &rest[written..];
                        continue;
                    }
                }
            }
            if !self.print_one(first, attributes) {
                return false;
            }
            rest = &rest[first.len_utf8()..];
        }
        true
    }

    /// Returns whether the row to print on exists.
    fn print_one(&mut self, code: char, attributes: &Attributes) -> bool {
        if code == SOFT_HYPHEN {
            return true;
        }
        let code = if code < '\u{7f}' {
            self.charsets.translate(code)
        } else {
            code
        };
        let columns = self.columns as i32;
        let mut width = u32::from(wcwidth_v11(code));
        let before = self.preceding;
        let joined = width == 0 && before.width != 0;
        if joined {
            width = before.width;
        }
        self.preceding = Preceding { width, joined };

        // A joined character adds no columns, so it never wraps.
        if !joined && self.buffer().x + width as i32 > columns {
            if self.modes.wraparound {
                if !self.wrap(attributes) {
                    return false;
                }
            } else {
                self.buffer_mut().x = columns - 1;
                if width == 2 {
                    return true;
                }
            }
        }

        let insert = self.modes.insert;
        let buffer = self.buffer_mut();
        let (row, x) = (buffer.y, buffer.x as usize);
        let Some(line) = buffer.line_mut(row) else {
            return false;
        };
        if joined && x > 0 {
            // An empty cell after a wide character is its second half.
            let back = if line.width(x - 1) == 0 { 2 } else { 1 };
            if let Some(column) = x.checked_sub(back) {
                line.add_codepoint(column, code, width);
            }
            return true;
        }
        if insert {
            line.insert_cells(x, width as usize, attributes);
            if line.width(columns as usize - 1) == 2 {
                line.set_blank(columns as usize - 1, attributes);
            }
        }
        line.set(x, u32::from(code), width, attributes);
        for column in x + 1..x + width as usize {
            line.set(column, 0, 0, attributes);
        }
        buffer.x += width.max(1) as i32;
        true
    }

    /// Goes to the start of the next line, which continues this one. Returns whether that line exists.
    fn wrap(&mut self, attributes: &Attributes) -> bool {
        let columns = self.columns;
        let last_row = self.last_row();
        let buffer = self.buffer_mut();
        let left = buffer.x as usize;
        buffer.x = 0;
        buffer.y += 1;
        // Where the line that was just left is now, counted from the cursor.
        let old_row = if buffer.y == buffer.scroll_bottom + 1 {
            buffer.y -= 1;
            let has_height = buffer.scroll_top != buffer.scroll_bottom || buffer.scroll_top == 0;
            self.scroll(true);
            has_height.then_some(-1)
        } else if buffer.y > last_row {
            buffer.y = last_row;
            buffer.set_wrapped(last_row, true);
            Some(0)
        } else {
            let row = buffer.y;
            buffer.set_wrapped(row, true);
            Some(-1)
        };
        let buffer = self.buffer_mut();
        let row = buffer.y;
        if buffer.line(row).is_none() {
            return false;
        }
        if let Some(line) = old_row.and_then(|offset| buffer.line_mut(row + offset)) {
            (left..columns).for_each(|column| line.set_blank(column, attributes));
        }
        true
    }

    fn line_feed(&mut self) {
        self.mark_cursor_row();
        let (columns, last_row, new_line_mode) =
            (self.columns as i32, self.last_row(), self.new_line_mode);
        let buffer = self.buffer_mut();
        if new_line_mode {
            buffer.x = 0;
        }
        buffer.y += 1;
        if buffer.y == buffer.scroll_bottom + 1 {
            buffer.y -= 1;
            self.scroll(false);
        } else if buffer.y > last_row {
            buffer.y = last_row;
        } else {
            let row = buffer.y;
            buffer.set_wrapped(row, false);
        }
        self.activity.line_feed = true;
        let buffer = self.buffer_mut();
        if buffer.x >= columns {
            buffer.x -= 1;
        }
        self.mark_cursor_row();
    }

    fn backspace(&mut self) {
        if !self.modes.reverse_wraparound {
            self.restrict_cursor(self.last_column());
            let buffer = self.buffer_mut();
            buffer.x = (buffer.x - 1).max(0);
            return;
        }
        self.restrict_cursor(self.columns as i32);
        let last_column = self.last_column();
        let buffer = self.buffer_mut();
        let row = buffer.y;
        if buffer.x > 0 {
            buffer.x -= 1;
        } else if row > buffer.scroll_top
            && row <= buffer.scroll_bottom
            && buffer.line(row).is_some_and(|line| line.is_wrapped)
        {
            buffer.set_wrapped(row, false);
            buffer.y -= 1;
            buffer.x = last_column;
            // The last cell is empty when a wide character did not fit there.
            let column = last_column as usize;
            if buffer
                .line(row - 1)
                .is_some_and(|line| line.width(column) != 0 && !line.has_content(column))
            {
                buffer.x -= 1;
            }
        }
        self.restrict_cursor(self.last_column());
    }

    fn restrict_cursor(&mut self, last_column: i32) {
        let (origin, last_row) = (self.modes.origin, self.last_row());
        let buffer = self.buffer_mut();
        buffer.x = buffer.x.max(0).min(last_column);
        let (first, last) = if origin {
            (buffer.scroll_top, buffer.scroll_bottom)
        } else {
            (0, last_row)
        };
        buffer.y = buffer.y.max(first).min(last);
        self.mark_cursor_row();
    }

    fn set_cursor(&mut self, x: i32, y: i32) {
        self.mark_cursor_row();
        let origin = self.modes.origin;
        let buffer = self.buffer_mut();
        buffer.x = x;
        // Both can be as large as a number gets, and the cursor then stops at the edge.
        buffer.y = if origin {
            buffer.scroll_top.saturating_add(y)
        } else {
            y
        };
        self.restrict_cursor(self.last_column());
    }

    /// With origin mode on, xterm adds the top margin to a row that already counts from the screen's top.
    fn move_cursor(&mut self, x: i32, y: i32) {
        self.restrict_cursor(self.last_column());
        let (from_x, from_y) = (self.buffer().x, self.buffer().y);
        self.set_cursor(from_x.saturating_add(x), from_y.saturating_add(y));
    }

    fn cursor_up(&mut self, count: i32) {
        let room = self.buffer().y - self.buffer().scroll_top;
        self.move_cursor(0, -if room >= 0 { room.min(count) } else { count });
    }

    fn cursor_down(&mut self, count: i32) {
        let room = self.buffer().scroll_bottom - self.buffer().y;
        self.move_cursor(0, if room >= 0 { room.min(count) } else { count });
    }

    fn tab(&mut self, count: i32, stop: fn(&Buffer, i32) -> i32) {
        if self.buffer().x >= self.columns as i32 {
            return;
        }
        for _ in 0..count.min(self.columns as i32) {
            self.buffer_mut().x = stop(self.buffer(), self.buffer().x);
        }
    }

    fn edit_cells(&mut self, count: i32, edit: fn(&mut Line, usize, usize, &Attributes)) {
        self.restrict_cursor(self.last_column());
        let eraser = self.eraser();
        let buffer = self.buffer_mut();
        let (row, x) = (buffer.y, buffer.x as usize);
        if let Some(line) = buffer.line_mut(row) {
            edit(line, x, count as usize, &eraser);
        }
    }

    fn erase_cells(&mut self, count: i32) {
        self.restrict_cursor(self.last_column());
        let eraser = self.eraser();
        let buffer = self.buffer_mut();
        let (row, x) = (buffer.y, buffer.x as usize);
        if let Some(line) = buffer.line_mut(row) {
            line.replace_cells(x, x + count as usize, &eraser, false);
        }
    }

    const fn is_outside_margins(&self) -> bool {
        let buffer = self.buffer();
        buffer.y > buffer.scroll_bottom || buffer.y < buffer.scroll_top
    }

    /// Moves cells sideways on every line between the margins.
    fn shift_columns(
        &mut self,
        column: i32,
        count: i32,
        edit: fn(&mut Line, usize, usize, &Attributes),
    ) {
        if self.is_outside_margins() {
            return;
        }
        let eraser = self.eraser();
        let buffer = self.buffer_mut();
        for row in buffer.scroll_top..=buffer.scroll_bottom {
            if let Some(line) = buffer.line_mut(row) {
                line.is_wrapped = false;
                edit(line, column as usize, count as usize, &eraser);
            }
        }
        self.mark_margins();
    }

    /// Takes a line out at one row of the screen and puts a blank one in at another, some times over.
    fn rotate(&mut self, from: i32, to: i32, count: i32, attributes: &Attributes) {
        let columns = self.columns;
        let buffer = self.buffer_mut();
        let (from, to) = ((buffer.base + from) as usize, (buffer.base + to) as usize);
        // Past the height of the region every line is blank already.
        for _ in 0..count.min(from.abs_diff(to) as i32 + 1) {
            if let Some(mut line) = buffer.lines.remove(from) {
                line.recycle(columns, attributes, false);
                buffer.lines.insert(to.min(buffer.lines.len()), line);
            }
        }
    }

    fn move_lines(&mut self, count: i32, insert: bool) {
        self.restrict_cursor(self.last_column());
        if self.is_outside_margins() {
            return;
        }
        let (row, bottom, eraser) = (self.buffer().y, self.buffer().scroll_bottom, self.eraser());
        let (from, to) = if insert { (bottom, row) } else { (row, bottom) };
        self.rotate(from, to, count, &eraser);
        self.mark(row, bottom);
        self.buffer_mut().x = 0;
    }

    fn scroll_margins(&mut self, count: i32, up: bool) {
        let (top, bottom) = (self.buffer().scroll_top, self.buffer().scroll_bottom);
        if up {
            self.rotate(top, bottom, count, &self.eraser());
        } else {
            // xterm leaves the background color out here.
            self.rotate(bottom, top, count, &Attributes::default());
        }
        self.mark_margins();
    }

    fn erase_in_line(
        &mut self,
        row: i32,
        start: i32,
        end: i32,
        clear_wrap: bool,
        respect_protect: bool,
    ) {
        let eraser = self.eraser();
        if let Some(line) = self.buffer_mut().line_mut(row) {
            line.replace_cells(start as usize, end as usize, &eraser, respect_protect);
            if clear_wrap {
                line.is_wrapped = false;
            }
        }
    }

    fn clear_rows(&mut self, rows: std::ops::Range<i32>, respect_protect: bool) {
        let eraser = self.eraser();
        for row in rows {
            if let Some(line) = self.buffer_mut().line_mut(row) {
                line.fill(&eraser, respect_protect);
                line.is_wrapped = false;
            }
        }
    }

    fn erase_display(&mut self, part: u32, respect_protect: bool) {
        self.restrict_cursor(self.columns as i32);
        let (x, y, columns, rows) = (
            self.buffer().x,
            self.buffer().y,
            self.columns as i32,
            self.rows as i32,
        );
        match part {
            0 => {
                self.erase_in_line(y, x, columns, x == 0, respect_protect);
                self.clear_rows(y + 1..rows, respect_protect);
                self.mark(y, rows - 1);
            }
            1 => {
                self.erase_in_line(y, 0, x + 1, true, respect_protect);
                if x + 1 >= columns {
                    // xterm means the line below the cursor, but counts from the top of the history.
                    if let Some(line) = self.buffer_mut().lines.get_mut(y as usize + 1) {
                        line.is_wrapped = false;
                    }
                }
                self.clear_rows(0..y, respect_protect);
                self.mark(0, y);
            }
            2 => {
                self.clear_rows(0..rows, respect_protect);
                self.mark_all();
            }
            3 => {
                let is_normal = !self.on_alternate;
                let buffer = self.buffer_mut();
                let history = buffer.lines.len().saturating_sub(rows as usize);
                if history > 0 {
                    buffer.trim_start(history);
                    buffer.base = (buffer.base - history as i32).max(0);
                    buffer.display_top = (buffer.display_top - history as i32).max(0);
                    if is_normal {
                        self.user_scrolling = false;
                    }
                    self.activity.history_cleared = true;
                    self.mark_all();
                }
            }
            _ => {}
        }
    }

    fn erase_line(&mut self, part: u32, respect_protect: bool) {
        self.restrict_cursor(self.columns as i32);
        let (x, y, columns) = (self.buffer().x, self.buffer().y, self.columns as i32);
        match part {
            0 => self.erase_in_line(y, x, columns, x == 0, respect_protect),
            1 => self.erase_in_line(y, 0, x + 1, false, respect_protect),
            2 => self.erase_in_line(y, 0, columns, true, respect_protect),
            _ => {}
        }
    }

    fn repeat(&mut self, count: i32) {
        if self.preceding == Preceding::NONE {
            return;
        }
        let buffer = self.buffer();
        let mut text = String::new();
        let mut held = 0;
        if let (Some(line), Ok(column)) = (
            buffer.line(buffer.y),
            usize::try_from(buffer.x - self.preceding.width as i32),
        ) {
            line.push_text(column, &mut text);
            held = line.combined_len();
        }
        let mut characters = text.chars();
        let Some(first) = characters.next() else {
            return;
        };
        let width = usize::from(wcwidth_v11(first));
        let count = if width > 0 && characters.next().is_none() {
            self.repeats_that_show(count as usize, width)
        } else {
            // Each mark can join the same cell, so every one of them counts.
            (count as usize).min(MOST_REPEATED.saturating_sub(held) / text.len())
        };
        if count == 0 {
            return;
        }
        let in_part = (REPEATED_PART / text.len()).clamp(1, count);
        let part = text.repeat(in_part);
        let whole = iter::repeat_n(part.as_str(), count / in_part);
        let rest = &part[..count % in_part * text.len()];
        self.print_run(whole.chain(iter::once(rest).filter(|rest| !rest.is_empty())));
    }

    /// The count of a repeated letter with no more than it takes to fill the screen and the history three times. xterm
    /// prints them all, up to 2,147,483,647. Once every row holds the letter, only the place in the last row still
    /// changes, so whole rows are left out. `width` is the letter's own, because after a resize the cell that is
    /// repeated can hold another letter than the last one printed.
    fn repeats_that_show(&self, count: usize, width: usize) -> usize {
        if !self.modes.wraparound {
            // At the end of the row, each one goes over the last or is dropped.
            return count.min(self.columns);
        }
        let in_row = self.columns / width;
        let full = in_row * self.buffer().max_len();
        if count <= full * 3 {
            return count;
        }
        full * 2 + count % full
    }

    fn set_mode(&mut self, mode: u32) {
        match mode {
            1 => self.modes.application_cursor_keys = true,
            2 => self.charsets.all_plain(),
            6 => {
                self.modes.origin = true;
                self.set_cursor(0, 0);
            }
            7 => self.modes.wraparound = true,
            9 => self.want_mouse(MouseProtocol::X10),
            25 => self.cursor_hidden = false,
            45 => self.modes.reverse_wraparound = true,
            66 => self.modes.application_keypad = true,
            1000 => self.want_mouse(MouseProtocol::Vt200),
            1002 => self.want_mouse(MouseProtocol::Drag),
            1003 => self.want_mouse(MouseProtocol::Any),
            1004 => {
                self.modes.send_focus = true;
                self.events.push(Event::FocusWanted);
            }
            1006 => self.mouse_encoding = MouseEncoding::Sgr,
            1016 => self.mouse_encoding = MouseEncoding::SgrPixels,
            1048 => self.save_cursor(),
            47 | 1047 | 1049 => {
                self.activity.cursor_started = true;
                if mode == 1049 {
                    self.save_cursor();
                }
                self.use_alternate();
            }
            2004 => self.modes.bracketed_paste = true,
            2026 => self.modes.synchronized_output = true,
            _ => {}
        }
    }

    fn reset_mode(&mut self, mode: u32) {
        match mode {
            1 => self.modes.application_cursor_keys = false,
            6 => {
                self.modes.origin = false;
                self.set_cursor(0, 0);
            }
            7 => self.modes.wraparound = false,
            9 | 1000 | 1002 | 1003 => self.want_mouse(MouseProtocol::None),
            25 => self.cursor_hidden = true,
            45 => self.modes.reverse_wraparound = false,
            66 => self.modes.application_keypad = false,
            1004 => self.modes.send_focus = false,
            1006 | 1016 => self.mouse_encoding = MouseEncoding::Default,
            1048 => self.restore_cursor(),
            47 | 1047 | 1049 => {
                self.activity.cursor_started = true;
                self.use_normal();
                if mode == 1049 {
                    self.restore_cursor();
                }
            }
            2004 => self.modes.bracketed_paste = false,
            2026 => {
                self.modes.synchronized_output = false;
                self.activity.frame_ended = true;
                self.mark_all();
            }
            _ => {}
        }
    }

    fn use_alternate(&mut self) {
        if !self.on_alternate {
            let eraser = self.eraser();
            let buffer = &mut self.alternate.buffer;
            buffer.fill_viewport(&eraser);
            (buffer.x, buffer.y) = (self.normal.buffer.x, self.normal.buffer.y);
            self.on_alternate = true;
            self.events.push(Event::ScreenChanged);
        }
        self.mark_all();
    }

    fn use_normal(&mut self) {
        if self.on_alternate {
            (self.normal.buffer.x, self.normal.buffer.y) =
                (self.alternate.buffer.x, self.alternate.buffer.y);
            self.alternate.buffer.clear();
            self.on_alternate = false;
            self.events.push(Event::ScreenChanged);
        }
        self.mark_all();
    }

    fn mode_report(&self, mode: u32) -> u8 {
        let modes = &self.modes;
        match mode {
            1 => on_off(modes.application_cursor_keys),
            6 => on_off(modes.origin),
            7 => on_off(modes.wraparound),
            8 => 3,
            9 => on_off(self.mouse_protocol == MouseProtocol::X10),
            12 => on_off(self.options.cursor_blink),
            25 => on_off(!self.cursor_hidden),
            45 => on_off(modes.reverse_wraparound),
            66 => on_off(modes.application_keypad),
            67 | 1005 | 1015 => 4,
            1000 => on_off(self.mouse_protocol == MouseProtocol::Vt200),
            1002 => on_off(self.mouse_protocol == MouseProtocol::Drag),
            1003 => on_off(self.mouse_protocol == MouseProtocol::Any),
            1004 => on_off(modes.send_focus),
            1006 => on_off(self.mouse_encoding == MouseEncoding::Sgr),
            1016 => on_off(self.mouse_encoding == MouseEncoding::SgrPixels),
            1048 => 1,
            47 | 1047 | 1049 => on_off(self.on_alternate),
            2004 => on_off(modes.bracketed_paste),
            2026 => on_off(modes.synchronized_output),
            _ => 0,
        }
    }

    fn soft_reset(&mut self) {
        self.cursor_hidden = false;
        self.attributes = Attributes::default();
        self.modes = Modes::default();
        self.charsets = Charsets::default();
        let last_row = self.last_row();
        let screen = self.screen_mut();
        screen.buffer.scroll_top = 0;
        screen.buffer.scroll_bottom = last_row;
        screen.buffer.saved_x = 0;
        screen.buffer.saved_y = screen.buffer.base;
        // xterm keeps the saved character sets, origin mode and wraparound.
        (screen.saved.fg, screen.saved.bg) = (0, 0);
    }

    fn set_cursor_style(&mut self, style: u32) {
        if style == 0 {
            self.modes.cursor_style = None;
            self.modes.cursor_blink = None;
            return;
        }
        match style {
            1 | 2 => self.modes.cursor_style = Some(CursorStyle::Block),
            3 | 4 => self.modes.cursor_style = Some(CursorStyle::Underline),
            5 | 6 => self.modes.cursor_style = Some(CursorStyle::Bar),
            _ => {}
        }
        self.modes.cursor_blink = Some(style % 2 == 1);
    }

    fn set_margins(&mut self, arguments: &Parameters) {
        let top = arguments.count();
        let rows = self.rows as i32;
        let bottom = match arguments.get(1) as i32 {
            0 => rows,
            bottom => bottom.min(rows),
        };
        if bottom > top {
            let buffer = self.buffer_mut();
            buffer.scroll_top = top - 1;
            buffer.scroll_bottom = bottom - 1;
            self.set_cursor(0, 0);
        }
    }

    fn save_cursor(&mut self) {
        let saved = Saved {
            fg: self.attributes.fg,
            bg: self.attributes.bg,
            charsets: self.charsets.clone(),
            origin: self.modes.origin,
            wraparound: self.modes.wraparound,
        };
        let screen = self.screen_mut();
        screen.buffer.saved_x = screen.buffer.x;
        screen.buffer.saved_y = screen.buffer.base + screen.buffer.y;
        screen.saved = saved;
    }

    fn restore_cursor(&mut self) {
        let screen = self.screen_mut();
        screen.buffer.x = screen.buffer.saved_x;
        screen.buffer.y = (screen.buffer.saved_y - screen.buffer.base).max(0);
        let saved = screen.saved.clone();
        (self.attributes.fg, self.attributes.bg) = (saved.fg, saved.bg);
        self.charsets.restore(&saved.charsets);
        self.modes.origin = saved.origin;
        self.modes.wraparound = saved.wraparound;
        self.restrict_cursor(self.last_column());
    }

    fn next_line(&mut self) {
        self.buffer_mut().x = 0;
        self.index();
    }

    fn index(&mut self) {
        self.restrict_cursor(self.last_column());
        let last_row = self.last_row();
        let buffer = self.buffer_mut();
        buffer.y += 1;
        if buffer.y == buffer.scroll_bottom + 1 {
            buffer.y -= 1;
            self.scroll(false);
        } else {
            buffer.y = buffer.y.min(last_row);
        }
        self.restrict_cursor(self.last_column());
    }

    fn reverse_index(&mut self) {
        self.restrict_cursor(self.last_column());
        let (y, top, bottom) = (
            self.buffer().y,
            self.buffer().scroll_top,
            self.buffer().scroll_bottom,
        );
        if y == top {
            self.rotate(bottom, top, 1, &self.eraser());
            self.mark_margins();
        } else {
            self.buffer_mut().y -= 1;
            self.restrict_cursor(self.last_column());
        }
    }

    fn fill_with_e(&mut self) {
        self.set_cursor(0, 0);
        // The style bits go in without the underline's own color or a link.
        let attributes = Attributes {
            extended: super::line::Extended::default(),
            ..self.attributes
        };
        let (first, rows, columns) = (self.buffer().y, self.rows as i32, self.columns);
        for row in first..first + rows {
            if let Some(line) = self.buffer_mut().line_mut(row) {
                line.is_wrapped = false;
                (0..columns.max(line.len()))
                    .for_each(|column| line.set(column, u32::from('E'), 1, &attributes));
            }
        }
        self.mark_all();
        self.set_cursor(0, 0);
    }

    fn request_colors(&mut self, requests: Vec<ColorRequest>) {
        if !requests.is_empty() {
            self.events.push(Event::Colors(requests));
        }
    }

    fn set_link(&mut self, data: &str) {
        let Some((parameters, uri)) = data.split_once(';') else {
            return;
        };
        let parameters = parameters.trim();
        if uri.is_empty() {
            if parameters.is_empty() {
                self.attributes.extended.link = 0;
                self.attributes.update_extended();
            }
            return;
        }
        let id = parameters
            .split(':')
            .find_map(|part| part.strip_prefix("id="))
            .filter(|id| !id.is_empty());
        if self.links.needs_sweep() {
            let lines = self
                .normal
                .buffer
                .lines
                .iter()
                .chain(&self.alternate.buffer.lines);
            let used: HashSet<u32> = lines.flat_map(Line::links).collect();
            self.links.keep_only(&used);
        }
        self.attributes.extended.link = self.links.add(Link {
            id: id.map(str::to_owned),
            uri: uri.to_owned(),
        });
        self.attributes.update_extended();
    }
}

impl Commands for Content {
    fn print(&mut self, run: &str) {
        self.print_run(iter::once(run));
    }

    fn end_sequence(&mut self) {
        self.preceding = Preceding::NONE;
    }

    fn control(&mut self, code: u8) {
        match code {
            0x07 => self.events.push(Event::Bell),
            0x08 => self.backspace(),
            0x09 => {
                let buffer = self.buffer();
                if buffer.x < self.columns as i32 {
                    self.buffer_mut().x = self.buffer().next_stop(self.buffer().x);
                }
            }
            0x0A..=0x0C => self.line_feed(),
            0x0D => self.buffer_mut().x = 0,
            0x0E => self.charsets.use_level(1),
            0x0F => self.charsets.use_level(0),
            0x84 => self.index(),
            0x85 => self.next_line(),
            0x88 => self.buffer_mut().set_tab(),
            _ => {}
        }
    }

    fn control_sequence(&mut self, arguments: &Parameters, intermediates: &[u8], last: u8) {
        let count = arguments.count();
        match (intermediates, last) {
            (b"", b'@') => self.edit_cells(count, Line::insert_cells),
            (b" ", b'@') => self.shift_columns(0, count, Line::delete_cells),
            (b"", b'A') => self.cursor_up(count),
            (b" ", b'A') => self.shift_columns(0, count, Line::insert_cells),
            (b"", b'B') => self.cursor_down(count),
            (b"", b'C' | b'a') => self.move_cursor(count, 0),
            (b"", b'D') => self.move_cursor(-count, 0),
            (b"", b'E') => {
                self.cursor_down(count);
                self.buffer_mut().x = 0;
            }
            (b"", b'F') => {
                self.cursor_up(count);
                self.buffer_mut().x = 0;
            }
            (b"", b'G' | b'`') => {
                let row = self.buffer().y;
                self.set_cursor(count - 1, row);
            }
            (b"", b'H' | b'f') => self.set_cursor(arguments.get(1).max(1) as i32 - 1, count - 1),
            (b"", b'I') => self.tab(count, Buffer::next_stop),
            (b"", b'Z') => self.tab(count, Buffer::previous_stop),
            (b"" | b"?", b'J') => self.erase_display(arguments.first(), intermediates == b"?"),
            (b"" | b"?", b'K') => self.erase_line(arguments.first(), intermediates == b"?"),
            (b"", b'L') => self.move_lines(count, true),
            (b"", b'M') => self.move_lines(count, false),
            (b"", b'P') => self.edit_cells(count, Line::delete_cells),
            (b"", b'S') => self.scroll_margins(count, true),
            (b"", b'T' | b'^') => self.scroll_margins(count, false),
            (b"", b'X') => self.erase_cells(count),
            (b"", b'b') => self.repeat(count),
            (b"", b'c') if arguments.first() == 0 => self.reply("\x1b[?1;2c".to_owned()),
            (b">", b'c') if arguments.first() == 0 => self.reply("\x1b[>0;276;0c".to_owned()),
            (b"", b'd') => {
                let column = self.buffer().x;
                self.set_cursor(column, count - 1);
            }
            (b"", b'e') => self.move_cursor(0, count),
            (b"", b'g') => match arguments.first() {
                0 => self.buffer_mut().clear_tab(),
                3 => self.buffer_mut().clear_tabs(),
                _ => {}
            },
            (b"", b'h' | b'l') => {
                for mode in arguments.all() {
                    match mode {
                        4 => self.modes.insert = last == b'h',
                        20 => self.new_line_mode = last == b'h',
                        _ => {}
                    }
                }
            }
            (b"?", b'h') => arguments.all().for_each(|mode| self.set_mode(mode)),
            (b"?", b'l') => arguments.all().for_each(|mode| self.reset_mode(mode)),
            (b"", b'm') => self.attributes.apply(arguments),
            (b"" | b"?", b'n') => {
                let private = if intermediates.is_empty() { "" } else { "?" };
                match arguments.first() {
                    5 if private.is_empty() => self.reply("\x1b[0n".to_owned()),
                    6 => self.reply(format!(
                        "\x1b[{private}{};{}R",
                        self.buffer().y + 1,
                        self.buffer().x + 1
                    )),
                    _ => {}
                }
            }
            (b"!", b'p') => self.soft_reset(),
            (b"$", b'p') => {
                let value = match arguments.first() {
                    2 => 4,
                    4 => on_off(self.modes.insert),
                    12 => 3,
                    20 => on_off(self.new_line_mode),
                    _ => 0,
                };
                self.reply(format!("\x1b[{};{value}$y", arguments.first()));
            }
            (b"?$", b'p') => self.reply(format!(
                "\x1b[?{};{}$y",
                arguments.first(),
                self.mode_report(arguments.first())
            )),
            (b" ", b'q') => self.set_cursor_style(arguments.first()),
            (b"\"", b'q') => match arguments.first() {
                1 => self.attributes.bg |= bg_flag::PROTECTED,
                0 | 2 => self.attributes.bg &= !bg_flag::PROTECTED,
                _ => {}
            },
            (b"", b'r') => self.set_margins(arguments),
            (b"", b's') => self.save_cursor(),
            (b"", b'u') => self.restore_cursor(),
            (b"'", b'}') => self.shift_columns(self.buffer().x, count, Line::insert_cells),
            (b"'", b'~') => self.shift_columns(self.buffer().x, count, Line::delete_cells),
            _ => {}
        }
    }

    fn escape_sequence(&mut self, intermediates: &[u8], last: u8) {
        match (intermediates, last) {
            (b"", b'7') => self.save_cursor(),
            (b"", b'8') => self.restore_cursor(),
            (b"", b'D') => self.index(),
            (b"", b'E') => self.next_line(),
            (b"", b'H') => self.buffer_mut().set_tab(),
            (b"", b'M') => self.reverse_index(),
            (b"", b'=') => self.modes.application_keypad = true,
            (b"", b'>') => self.modes.application_keypad = false,
            (b"", b'c') => self.reset(),
            (b"", b'n' | b'}') => self.charsets.use_level(2),
            (b"", b'o' | b'|') => self.charsets.use_level(3),
            (b"", b'~') => self.charsets.use_level(1),
            (b"%", b'@' | b'G') => self.charsets.select_default(),
            (b"#", b'8') => self.fill_with_e(),
            ([slot], flag) => self.charsets.select(*slot, flag),
            _ => {}
        }
    }

    fn request_status(&mut self, setting: &str) {
        let answer = match setting {
            "\"q" => format!(
                "P1$r{}\"q",
                u8::from(self.attributes.bg & bg_flag::PROTECTED != 0)
            ),
            "\"p" => "P1$r61;1\"p".to_owned(),
            "r" => format!(
                "P1$r{};{}r",
                self.buffer().scroll_top + 1,
                self.buffer().scroll_bottom + 1
            ),
            "m" => "P1$r0m".to_owned(),
            " q" => {
                let style = match self.options.cursor_style {
                    CursorStyle::Block => 2,
                    CursorStyle::Underline => 4,
                    CursorStyle::Bar => 6,
                };
                format!("P1$r{} q", style - u8::from(self.options.cursor_blink))
            }
            _ => "P0$r".to_owned(),
        };
        self.reply(format!("\x1b{answer}\x1b\\"));
    }

    fn reads_command(&self, number: u32) -> bool {
        match number {
            8 => !self.ignores_links,
            0 | 2 | 4 | 10..=12 | 52 | 104 | 110..=112 => true,
            _ => false,
        }
    }

    /// Each number here also stands in `reads_command`.
    fn system_command(&mut self, number: u32, data: &str) {
        match number {
            0 | 2 => self.events.push(Event::Title(data.to_owned())),
            4 => {
                let slots: Vec<&str> = data.split(';').collect();
                let requests = slots.chunks_exact(2).filter_map(|pair| {
                    let index = palette_index(pair[0])?;
                    if pair[1] == "?" {
                        Some(ColorRequest::Report(index))
                    } else {
                        Some(ColorRequest::Set(index, color_code::parse(pair[1])?))
                    }
                });
                self.request_colors(requests.collect());
            }
            8 if !self.ignores_links => self.set_link(data),
            10..=12 => {
                let targets = [slot::FOREGROUND, slot::BACKGROUND, slot::CURSOR];
                for (target, text) in targets
                    .into_iter()
                    .skip(number as usize - 10)
                    .zip(data.split(';'))
                {
                    let request = if text == "?" {
                        Some(ColorRequest::Report(target))
                    } else {
                        color_code::parse(text).map(|color| ColorRequest::Set(target, color))
                    };
                    self.request_colors(request.into_iter().collect());
                }
            }
            52 => self.events.push(Event::Clipboard(data.to_owned())),
            104 if data.is_empty() => self.request_colors(vec![ColorRequest::Restore(None)]),
            104 => self.request_colors(
                data.split(';')
                    .filter_map(palette_index)
                    .map(|index| ColorRequest::Restore(Some(index)))
                    .collect(),
            ),
            110 => self.request_colors(vec![ColorRequest::Restore(Some(slot::FOREGROUND))]),
            111 => self.request_colors(vec![ColorRequest::Restore(Some(slot::BACKGROUND))]),
            112 => self.request_colors(vec![ColorRequest::Restore(Some(slot::CURSOR))]),
            _ => {}
        }
    }
}

const fn on_off(value: bool) -> u8 {
    if value { 1 } else { 2 }
}

fn palette_index(text: &str) -> Option<u16> {
    let is_number = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if is_number {
        text.parse().ok().filter(|index| *index < 256)
    } else {
        None
    }
}
