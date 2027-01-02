//! A terminal someone reads and types in: its content, how far it is scrolled, the selection, the links
//! under the mouse and the search. It holds no page code. The page hands it events, and does what the
//! list of [`Effect`]s says, in order.
//!
//! An effect can lead to a new event at once: `Focus` makes the browser say that the box has focus. The
//! page then does the effects of that event before it goes on with the list.
//!
//! Follows `browser/CoreBrowserTerminal.ts`, `browser/Viewport.ts` and `browser/services/RenderService.ts`
//! of xterm.js.
//! Copyright (c) 2014, 2019, 2024 The xterm.js authors. MIT License.

mod finder;
mod hover;
mod marks;
mod pointer;
mod typing;

use std::mem;

pub use pointer::MouseEvent;

use crate::find::Mark;
use crate::input::Platform;
use crate::input::compose::{Composition, Later};
use crate::input::mouse::{Reporter, WheelLines};
use crate::input::touch::Touches;
use crate::links::{Ask, Hover, Link};
use crate::model::color_code::ColorRequest;
use crate::model::{Content, CursorStyle, Dirty, Event, MouseProtocol, Terminal};
use crate::scroll::{Bar, Position, Reveal, Scrollbar};
use crate::select::{Range, Selection};
use finder::Finder;
use kangentic_shared_domain::js::round;

/// Something the page waits for on behalf of the view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Timer {
    ShowBar,
    HideBar,
    FindAgain,
    ForgetLines,
    DragScroll,
    /// The program holds a frame back for too long.
    StopWaiting,
    /// The browser has changed the text box by now.
    TextBox(Later),
}

/// A link the mouse is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Which of the page's link finders found it. None is a link the program wrote itself.
    pub finder: Option<usize>,
    pub link: Link,
}

/// What the page has to do.
#[derive(Clone, Debug)]
pub enum Effect {
    /// Text for the program in the terminal.
    Send(String),
    /// Bytes for the program that need not be text.
    SendBytes(Vec<u8>),
    Bell,
    Title(String),
    /// What followed `OSC 52 ;`: the program puts something on the clipboard, or asks what is there. The
    /// page must not answer a question, or any program could read the clipboard.
    Clipboard(String),
    Colors(Vec<ColorRequest>),
    /// Nothing on the screen is what it was, so a blinking cursor starts over.
    Cleared,
    ScreenChanged,
    /// The view moved over the content, or new lines moved the content under it.
    Scrolled,
    SelectionChanged,
    /// How a search ended: which match it is on, and how many there are.
    Found {
        index: Option<usize>,
        count: usize,
    },
    Ask(Ask),
    Enter(Hit),
    Leave(Hit),
    Open(Hit),
    SetText(String),
    /// Select everything in the text box, so the browser's own copy and cut act on it.
    SelectText,
    Focus,
    /// Put the text box under the mouse, for the browser's own menu.
    PlaceTextBox {
        left: f64,
        top: f64,
    },
    /// Call [`View::run`] with the timer after this long. It takes the place of the same timer that still
    /// runs, except a `TextBox` one.
    Start {
        timer: Timer,
        milliseconds: u32,
        repeats: bool,
    },
    Stop(Timer),
    /// Call [`View::frame`] with the next frame.
    Draw,
    /// Call [`View::glide`] with the next frame.
    Glide,
}

/// What the browser may still do with an event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[must_use]
pub struct Outcome {
    pub prevent: bool,
    pub stop: bool,
}

impl Outcome {
    const LEFT: Self = Self {
        prevent: false,
        stop: false,
    };
    const TAKEN: Self = Self {
        prevent: true,
        stop: true,
    };
}

const HIDE_BAR: u32 = 500;
const LONGEST_WAIT: u32 = 1000;

/// Which of the content's rows the next frame draws.
#[derive(Debug, Default)]
struct Redraw {
    rows: Option<Dirty>,
    /// Rows that changed while the program holds the frame back.
    held: Option<Dirty>,
    is_waiting: bool,
    /// The selection or the search changed, which changes no row's content.
    is_marked: bool,
    /// Something else that is no row's content changed. The selection stays as it is drawn now.
    is_restyled: bool,
    is_asked: bool,
    is_hidden: bool,
}

fn join(rows: &mut Option<Dirty>, more: Dirty) {
    let all = rows.get_or_insert(more);
    all.first = all.first.min(more.first);
    all.last = all.last.max(more.last);
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each is its own fact about the keyboard, the mouse or the scrolling"
)]
pub struct View {
    terminal: Terminal,
    platform: Platform,
    cell_width: f64,
    cell_height: f64,
    effects: Vec<Effect>,
    redraw: Redraw,

    position: Position,
    bar: Bar,
    /// The line the reader last scrolled to. As in xterm, scrolling back to it from elsewhere by output
    /// leaves the scrollbar where it is.
    latest: Option<i32>,
    is_sync_queued: bool,
    needs_sync: bool,
    is_syncing: bool,
    is_scrolling: bool,

    selection: Selection,
    shown_selection: Option<Range>,
    /// `Buffer::trimmed` when the selection was last moved up with its lines.
    trimmed: u64,
    can_select: bool,
    is_selecting: bool,
    drag_scroll: i32,
    pressed_at: f64,
    is_box_cursor: bool,

    reporter: Reporter,
    wheel: WheelLines,
    touches: Touches,
    /// Pixels a finger moved that make no whole line yet.
    touch: f64,
    reports_up: bool,
    reports_drag: bool,

    hover: Hover,
    /// How many link finders the page has.
    finders: usize,
    is_web_address: fn(&str) -> bool,

    finder: Finder,

    composition: Composition,
    composing: Option<String>,
    is_focused: bool,
    is_cursor_started: bool,
    key_down_seen: bool,
    key_press_handled: bool,
    dead_key: bool,
}

impl View {
    /// `finders` is how many link finders the page answers an [`Effect::Ask`] for. `is_web_address` says
    /// whether the browser reads a text as an `http` or `https` address, because only such a link of a
    /// program counts as one.
    #[must_use]
    pub fn new(
        terminal: Terminal,
        platform: Platform,
        finders: usize,
        is_web_address: fn(&str) -> bool,
    ) -> Self {
        Self {
            terminal,
            platform,
            cell_width: 0.0,
            cell_height: 0.0,
            effects: Vec::new(),
            redraw: Redraw::default(),
            position: Position::default(),
            bar: Bar::default(),
            latest: None,
            is_sync_queued: false,
            needs_sync: false,
            is_syncing: false,
            is_scrolling: false,
            selection: Selection::default(),
            shown_selection: None,
            trimmed: 0,
            can_select: true,
            is_selecting: false,
            drag_scroll: 0,
            pressed_at: 0.0,
            is_box_cursor: false,
            reporter: Reporter::default(),
            wheel: WheelLines::default(),
            touches: Touches::default(),
            touch: 0.0,
            reports_up: false,
            reports_drag: false,
            hover: Hover::default(),
            finders: finders + 1,
            is_web_address,
            finder: Finder::default(),
            composition: Composition::default(),
            composing: None,
            is_focused: false,
            is_cursor_started: false,
            key_down_seen: false,
            key_press_handled: false,
            dead_key: false,
        }
    }

    #[must_use]
    pub const fn content(&self) -> &Content {
        self.terminal.content()
    }

    /// What the page has to do now, in order.
    pub fn take_effects(&mut self) -> Vec<Effect> {
        mem::take(&mut self.effects)
    }

    /// The size of a cell in CSS pixels. The scrollbar takes the new size in with the next resize or
    /// scroll, as in xterm.
    pub fn set_cell_size(&mut self, width: f64, height: f64) {
        self.cell_width = width;
        self.cell_height = height;
        self.refresh_all();
    }

    pub fn set_scrollback(&mut self, scrollback: usize) {
        self.terminal.set_scrollback(scrollback);
        self.terminal.take_dirty();
        self.follow_trim();
        self.refresh_all();
    }

    /// Draws everything with the next frame, because the colors or the font changed.
    pub fn redraw(&mut self) {
        self.refresh_all();
    }

    pub fn set_cursor(&mut self, style: CursorStyle, blink: bool) {
        self.terminal.set_cursor(style, blink);
        self.refresh_all();
    }

    #[must_use]
    pub fn selection(&self) -> Option<Range> {
        self.selection.range(self.content())
    }

    /// The selection to draw, with its rows counted from the top of the view. As in xterm it stays as it
    /// was when the selection last changed or moved.
    #[must_use]
    pub const fn shown_selection(&self) -> Option<&Range> {
        self.shown_selection.as_ref()
    }

    #[must_use]
    pub fn selected_text(&self) -> String {
        self.selection.text(self.content(), self.platform)
    }

    #[must_use]
    pub fn scrollbar(&self) -> Scrollbar {
        self.bar.scrollbar()
    }

    /// The link to underline.
    #[must_use]
    pub fn hovered(&self) -> Option<&Link> {
        self.hover.current.as_ref().map(|found| &found.link)
    }

    /// The cells to color because of a search.
    pub fn marks(&self) -> impl Iterator<Item = Mark> + '_ {
        self.finder.marks(self.content())
    }

    /// The text an input method has not finished yet.
    #[must_use]
    pub fn composing(&self) -> Option<&str> {
        self.composing.as_deref()
    }

    #[must_use]
    pub const fn is_focused(&self) -> bool {
        self.is_focused
    }

    /// The cursor shows only after the terminal had focus once.
    #[must_use]
    pub const fn is_cursor_started(&self) -> bool {
        self.is_cursor_started
    }

    /// Whether the mouse would select a box, for the shape of the pointer.
    #[must_use]
    pub const fn is_box_cursor(&self) -> bool {
        self.is_box_cursor
    }

    /// Whether the program reads the mouse, for the shape of the pointer.
    #[must_use]
    pub const fn is_mouse_read(&self) -> bool {
        !self.can_select
    }

    pub fn write(&mut self, text: &str) {
        let buffer = self.content().buffer();
        let cursor = (buffer.x, buffer.y);
        let mut rows = Some(Dirty {
            first: buffer.y,
            last: buffer.y,
        });
        self.terminal.write(text);
        self.handle_events();
        self.follow_trim();

        let activity = self.terminal.take_activity();
        self.is_cursor_started |= activity.cursor_started;
        if activity.frame_ended && self.is_held_back() {
            // The next frame began already, and it gets the full time.
            self.redraw.is_waiting = false;
        }
        self.needs_sync |= activity.scrolled_in_frame;
        let has_moved = activity.tops[0].is_some();
        if has_moved {
            self.measure(activity.length);
            let place = activity
                .tops
                .into_iter()
                .flatten()
                .find(|top| Some(*top) != self.latest);
            if let Some(top) = place {
                self.set_position(self.position.moved(f64::from(top) * self.cell_height));
            }
        }
        if has_moved || activity.scrolled_in_frame || activity.history_cleared {
            self.queue_sync();
            self.redraw_marks();
            self.effects.push(Effect::Scrolled);
        }

        if let Some(dirty) = self.terminal.take_dirty() {
            join(&mut rows, dirty);
        }
        let buffer = self.content().buffer();
        let below = buffer.base - buffer.display_top;
        if activity.line_feed || (buffer.x, buffer.y) != cursor {
            self.finder.lines.forget();
        }
        let last_row = self.last_row();
        if self.redraw.held.is_some() && !self.is_held_back() {
            self.refresh_all();
        }
        if let Some(rows) = rows
            && rows.first + below <= last_row
        {
            self.refresh(Dirty {
                first: rows.first + below,
                last: (rows.last + below).min(last_row),
            });
        }
        self.find_again_soon();
    }

    pub fn resize(&mut self, columns: usize, rows: usize) {
        let before = (self.content().columns(), self.content().rows());
        self.terminal.resize(columns, rows);
        self.terminal.take_dirty();
        let now = (self.content().columns(), self.content().rows());
        if now == before {
            return;
        }
        self.follow_trim();
        self.refresh_all();
        self.leave_link(None);
        self.hover.was_resized = true;
        self.queue_sync();
        // Another width moves the text to other cells. A search goes on from its match, and finds that again.
        let loses_text = self.selection().is_some() && !self.finder.searches_again();
        if now.1 != before.1 || loses_text {
            self.clear_selection();
        }
        self.finder.lines.forget();
        self.find_again_soon();
    }

    /// Empties the terminal and puts it back to the start.
    pub fn reset(&mut self) {
        self.terminal.reset();
        self.terminal.take_dirty();
        self.handle_events();
    }

    fn handle_events(&mut self) {
        let asked = self.redraw.rows;
        for event in self.terminal.take_events() {
            match event {
                Event::Bell => self.effects.push(Effect::Bell),
                Event::Title(title) => self.effects.push(Effect::Title(title)),
                Event::Clipboard(data) => self.effects.push(Effect::Clipboard(data)),
                Event::Reply(text) => self.effects.push(Effect::Send(text)),
                Event::Colors(requests) => self.effects.push(Effect::Colors(requests)),
                Event::FocusWanted => self.report_focus(),
                Event::ScreenChanged => {
                    self.clear_selection();
                    self.trimmed = self.content().buffer().trimmed;
                    self.sync(self.content().buffer().display_top);
                    self.latest = None;
                    self.queue_sync();
                    if !self.content().is_alternate() {
                        self.finder.drop_alternate_marks();
                    }
                    self.refresh_all();
                    self.effects
                        .extend([Effect::Cleared, Effect::ScreenChanged]);
                }
                Event::MouseWanted(protocol) => self.want_mouse(protocol),
                Event::Reset => {
                    self.reporter.reset();
                    self.wheel.reset();
                    self.touch = 0.0;
                    self.clear_selection();
                    self.finder.drop_marks();
                    self.effects.push(Effect::Cleared);
                    // The original draws at once here. The next frame is soon enough, but it does not count
                    // as new content, so a link is not looked up a second time.
                    self.redraw.rows = asked;
                    self.redraw_marks();
                    self.rendered(Dirty {
                        first: 0,
                        last: self.last_row(),
                    });
                }
            }
        }
    }

    fn want_mouse(&mut self, protocol: MouseProtocol) {
        if protocol.is_active() {
            self.clear_selection();
        }
        self.can_select = !protocol.is_active();
        self.reports_up &= protocol.wants_up();
        self.reports_drag &= protocol.wants_drag();
    }

    /// Moves the selection up with the lines that were dropped from the top.
    fn follow_trim(&mut self) {
        let trimmed = self.content().buffer().trimmed;
        let before = self.trimmed;
        let count = trimmed.saturating_sub(before);
        self.trimmed = trimmed;
        if count > 0 {
            // As in xterm, a mark that goes counts as new content, so a link is looked up again.
            if self
                .finder
                .had_marks_on_dropped(self.terminal.content(), before)
            {
                self.refresh_all();
            }
            self.selection
                .trim(i32::try_from(count).unwrap_or(i32::MAX));
            self.redraw_marks();
        }
    }

    const fn last_row(&self) -> i32 {
        self.content().rows() as i32 - 1
    }

    fn start(&mut self, timer: Timer, milliseconds: u32) {
        self.effects.push(Effect::Start {
            timer,
            milliseconds,
            repeats: false,
        });
    }

    // Drawing

    /// The program holds its frame back, so nothing is drawn.
    #[must_use]
    pub const fn is_held_back(&self) -> bool {
        self.content().modes().synchronized_output
    }

    fn ask_frame(&mut self) {
        if !self.redraw.is_asked {
            self.redraw.is_asked = true;
            self.effects.push(Effect::Draw);
        }
    }

    fn redraw_marks(&mut self) {
        self.redraw.is_marked = true;
        self.ask_frame();
    }

    fn redraw_style(&mut self) {
        self.redraw.is_restyled = true;
        self.ask_frame();
    }

    fn hold(&mut self, rows: Dirty) {
        join(&mut self.redraw.held, rows);
        if !self.redraw.is_waiting {
            self.redraw.is_waiting = true;
            self.start(Timer::StopWaiting, LONGEST_WAIT);
        }
    }

    fn refresh(&mut self, rows: Dirty) {
        if self.redraw.is_hidden {
            // Everything is drawn once it can be seen again.
            let last = self.last_row();
            join(&mut self.redraw.rows, Dirty { first: 0, last });
            return;
        }
        if self.is_held_back() {
            self.hold(rows);
            return;
        }
        if mem::take(&mut self.redraw.is_waiting) {
            self.effects.push(Effect::Stop(Timer::StopWaiting));
        }
        join(&mut self.redraw.rows, rows);
        if let Some(held) = self.redraw.held.take() {
            join(&mut self.redraw.rows, held);
        }
        self.ask_frame();
    }

    fn refresh_all(&mut self) {
        self.refresh(Dirty {
            first: 0,
            last: self.last_row(),
        });
    }

    /// The page tells whether any of the terminal can be seen. Nothing is drawn while it cannot.
    pub fn set_hidden(&mut self, is_hidden: bool) {
        self.redraw.is_hidden = is_hidden;
        if !is_hidden {
            if self.redraw.rows.take().is_some() {
                self.refresh_all();
            }
            self.ask_frame();
        }
    }

    /// The rows to draw now, counted from the top of the view.
    pub fn frame(&mut self) -> Option<Dirty> {
        self.redraw.is_asked = false;
        let mut drawn = None;
        if !self.redraw.is_hidden
            && let Some(rows) = self.redraw.rows.take()
        {
            let rows = Dirty {
                first: rows.first.clamp(0, self.last_row()),
                last: rows.last.min(self.last_row()),
            };
            if self.is_held_back() {
                self.hold(rows);
            } else {
                self.rendered(rows);
                drawn = Some(rows);
            }
        }
        if mem::take(&mut self.is_sync_queued) {
            self.sync(self.latest.unwrap_or(self.content().buffer().display_top));
        }
        if self.redraw.is_hidden || self.is_held_back() {
            return drawn;
        }
        let is_marked = mem::take(&mut self.redraw.is_marked);
        if is_marked {
            let top = self.content().buffer().display_top;
            self.shown_selection = self.selection().map(|mut range| {
                range.start.y -= top;
                range.end.y -= top;
                range
            });
        }
        if mem::take(&mut self.redraw.is_restyled) || is_marked {
            drawn = Some(Dirty {
                first: 0,
                last: self.last_row(),
            });
        }
        drawn
    }

    fn rendered(&mut self, rows: Dirty) {
        self.look_at_link_again(rows);
        if mem::take(&mut self.needs_sync) {
            self.sync(self.content().buffer().display_top);
        }
    }

    // Scrolling

    fn queue_sync(&mut self) {
        self.is_sync_queued = true;
        self.ask_frame();
    }

    /// Takes the content's height in.
    fn measure(&mut self, lines: usize) {
        let height = self.content().rows() as f64 * self.cell_height;
        let scroll_height = lines as f64 * self.cell_height;
        self.set_position(self.position.sized(height, scroll_height));
    }

    fn follow_reveal(&mut self, reveal: Option<Reveal>) {
        match reveal {
            Some(Reveal::Soon) => self.start(Timer::ShowBar, 0),
            Some(Reveal::Cancel) => self.effects.push(Effect::Stop(Timer::ShowBar)),
            None => {}
        }
    }

    fn reveal_bar(&mut self) {
        let reveal = self.bar.want(true);
        self.follow_reveal(reveal);
        if !self.bar.is_mouse_over && !self.bar.is_dragged() {
            self.start(Timer::HideBar, HIDE_BAR);
        }
    }

    fn hide_bar(&mut self) {
        if !self.bar.is_mouse_over && !self.bar.is_dragged() {
            let reveal = self.bar.want(false);
            self.follow_reveal(reveal);
        }
    }

    fn set_position(&mut self, position: Position) -> bool {
        if self.position == position {
            return false;
        }
        self.position = position;
        for reveal in self.bar.follow(&position) {
            self.follow_reveal(reveal);
        }
        self.reveal_bar();
        true
    }

    /// Scrolls to a height in pixels, and takes the content along.
    fn move_to(&mut self, top: f64) {
        if !self.set_position(self.position.moved(top))
            || self.is_scrolling
            || self.cell_height <= 0.0
        {
            return;
        }
        let row = round(self.position.top / self.cell_height) as i32;
        let before = self.content().buffer().display_top;
        if row == before {
            return;
        }
        self.is_scrolling = true;
        self.latest = Some(row);
        self.terminal.scroll_lines(row - before);
        self.terminal.take_dirty();
        let now = self.content().buffer().display_top;
        if now != before {
            self.queue_sync();
            self.redraw_marks();
            self.sync(now);
            self.effects.push(Effect::Scrolled);
        }
        self.refresh_all();
        self.is_scrolling = false;
    }

    /// Puts the scrollbar where the content is.
    fn sync(&mut self, top: i32) {
        if self.is_syncing {
            return;
        }
        if self.is_held_back() {
            self.needs_sync = true;
            return;
        }
        self.is_syncing = true;
        self.measure(self.content().buffer().lines.len());
        if Some(top) != self.latest {
            self.move_to(f64::from(top) * self.cell_height);
        }
        self.is_syncing = false;
    }

    /// Scrolls by a number of lines. Below 0 is towards the top.
    pub fn scroll_lines(&mut self, count: i32) {
        self.move_to(self.position.top + f64::from(count) * self.cell_height);
        self.refresh_all();
    }

    pub fn scroll_to_line(&mut self, line: i32) {
        let count = line - self.content().buffer().display_top;
        if count != 0 {
            self.scroll_lines(count);
        }
    }

    pub fn scroll_to_bottom(&mut self) {
        let buffer = self.content().buffer();
        self.scroll_lines(buffer.base - buffer.display_top);
    }

    fn follow_input(&mut self) {
        let buffer = self.content().buffer();
        if buffer.base != buffer.display_top {
            let base = buffer.base;
            self.latest = Some(base);
            self.move_to(f64::from(base) * self.cell_height);
        }
    }

    // Selection

    pub fn clear_selection(&mut self) {
        self.selection.clear();
        self.stop_selecting();
        self.redraw_marks();
        self.effects.push(Effect::SelectionChanged);
    }

    pub fn select_all(&mut self) {
        self.selection.select_all();
        self.redraw_marks();
        self.effects.push(Effect::SelectionChanged);
    }

    /// Selects `length` cells from a cell on. `line` counts from the top of the history.
    pub fn select(&mut self, column: i32, line: i32, length: i32) {
        self.selection
            .select(crate::select::Point { x: column, y: line }, length);
        self.stop_selecting();
        self.redraw_marks();
        self.tell_selection();
    }

    fn stop_selecting(&mut self) {
        if mem::take(&mut self.is_selecting) {
            self.effects.push(Effect::Stop(Timer::DragScroll));
        }
    }

    fn tell_selection(&mut self) {
        if self.selection.tell(self.terminal.content()) {
            self.effects.push(Effect::SelectionChanged);
        }
    }

    // Sending

    /// Sends what the user did. It takes the view to the bottom and drops the selection.
    fn send(&mut self, text: String) {
        self.follow_input();
        if self.selection().is_some() {
            self.clear_selection();
        }
        self.effects.push(Effect::Send(text));
    }

    /// Runs a timer that is due. `text_box` is what the hidden text box holds now.
    pub fn run(&mut self, timer: &Timer, text_box: &crate::input::compose::TextBox) {
        match timer {
            Timer::ShowBar => self.bar.show(),
            Timer::HideBar => self.hide_bar(),
            Timer::FindAgain => self.find_again(),
            Timer::ForgetLines => self.finder.lines.forget(),
            Timer::DragScroll => self.scroll_with_drag(),
            Timer::StopWaiting => {
                self.redraw.is_waiting = false;
                self.terminal.stop_waiting();
                self.refresh_all();
            }
            Timer::TextBox(later) => {
                if let Some(text) = self.composition.run(later, text_box) {
                    self.send(String::from_utf16_lossy(&text));
                }
            }
        }
    }
}
