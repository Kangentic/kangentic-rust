//! A terminal in a page.
//!
//! The elements and their class names are xterm's, because the app's styles, its size measuring and its
//! tests look for them. Follows `CoreBrowserTerminal.ts`, `WebglRenderer.ts` and `CharSizeService.ts`.
//! Copyright (c) 2014, 2016, 2018 The xterm.js authors. MIT License.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::{
    Document, Element, FocusOptions, HtmlCanvasElement, HtmlElement, HtmlTextAreaElement,
    IntersectionObserver, KeyboardEvent, ResizeObserver, Window,
};

use super::Error;
use super::elements::{Elements, pixels, set_style};
use super::flat::{self, FlatCanvas};
use super::gl::GlCanvas;
use super::listen::Listener;
use super::pen::CanvasPen;
use super::timers::timers_of;
use super::turn::{self, Waiting};
use crate::draw::atlas::Atlas;
use crate::draw::blink::{self, Blink, Step};
use crate::draw::color::{Colors, Theme};
use crate::draw::glyph::Style;
use crate::draw::scene::{CursorShape, FindColors, Scene};
use crate::draw::size::CellSize;
use crate::input::Platform;
use crate::links::{Ask, Link};
use crate::model::{self, Content, CursorStyle};
use crate::scroll::Scrollbar;
use crate::view::{Effect, Hit, Timer, View};

/// xterm's own limit on output that waits, in UTF-16 units.
const MOST_WAITING: usize = 50_000_000;
/// How much is taken in before the clock is looked at.
const PIECE: usize = 16 * 1024;
/// How long the graphics card gets to come back.
pub(super) const RESTORE_WAIT: i32 = 3000;

/// How thick letters are, as CSS writes it: `normal`, `bold`, `600`.
pub type Weight = String;

/// How a terminal looks and works. Any of it can change later through [`Terminal::configure`].
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub font_family: String,
    /// In CSS pixels.
    pub font_size: f64,
    pub weight: Weight,
    pub bold_weight: Weight,
    pub line_height: f64,
    pub letter_spacing: f64,
    pub theme: Theme,
    pub cursor_style: CursorStyle,
    pub cursor_blink: bool,
    /// The cursor while the keyboard is elsewhere.
    pub unfocused_cursor: CursorShape,
    /// Lines of history.
    pub scrollback: usize,
    pub find_colors: Option<FindColors>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            font_family: "monospace".to_owned(),
            font_size: 15.0,
            weight: "normal".to_owned(),
            bold_weight: "bold".to_owned(),
            line_height: 1.0,
            letter_spacing: 0.0,
            theme: Theme::default(),
            cursor_style: CursorStyle::Block,
            cursor_blink: false,
            unfocused_cursor: CursorShape::Outline,
            scrollback: 1000,
            find_colors: None,
        }
    }
}

/// What a terminal tells its owner.
#[derive(Clone, Debug)]
pub enum Event {
    /// Text for the program in the terminal.
    Send(String),
    /// Bytes for the program that need not be text.
    SendBytes(Vec<u8>),
    Bell,
    Title(String),
    /// What followed `OSC 52 ;`. Never answer a question for what the clipboard holds.
    Clipboard(String),
    Resized {
        columns: usize,
        rows: usize,
    },
    ScreenChanged,
    /// The view moved over the content, or the content under it.
    Scrolled,
    SelectionChanged,
    Found {
        index: Option<usize>,
        count: usize,
    },
    /// Which links are on a line. Answer with [`Terminal::answer`], now or later.
    Ask(Ask),
    /// The mouse came onto a link.
    Enter(Hit, web_sys::MouseEvent),
    Leave(Hit, web_sys::MouseEvent),
    Open(Hit, web_sys::MouseEvent),
    /// The graphics card's memory was taken away and did not come back. The terminal draws on without it.
    WebglLost,
    /// Something went wrong that should not happen. The same one can come at every frame.
    Fault(Fault),
}

/// What can go wrong in a terminal without its owner calling it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The browser threw when the glyphs were sent to the graphics card, so letters are missing.
    GlyphsRefused,
    /// The 2D canvas was not drawn.
    FrameNotDrawn,
    /// The graphics card was lost, and there is no 2D canvas to go on with.
    NoCanvasLeft,
    /// A new color, size or pixel ratio was not taken in.
    NotRestyled,
}

impl Fault {
    /// A fixed word for a report.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::GlyphsRefused => "glyphs_refused",
            Self::FrameNotDrawn => "frame_not_drawn",
            Self::NoCanvasLeft => "no_canvas_left",
            Self::NotRestyled => "not_restyled",
        }
    }
}

/// Takes a terminal's events. It may call the terminal again.
pub type Handler = Box<dyn Fn(&Terminal, Event)>;

type KeyFilter = Box<dyn Fn(&KeyboardEvent) -> bool>;
type SharedAtlas = Rc<RefCell<Atlas<CanvasPen>>>;

thread_local! {
    /// Terminals that look the same share their glyphs.
    static ATLASES: RefCell<Vec<Weak<RefCell<Atlas<CanvasPen>>>>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn atlas_for(document: &Document, style: Style) -> Result<SharedAtlas, Error> {
    let found = ATLASES.with_borrow_mut(|atlases| {
        atlases.retain(|atlas| atlas.strong_count() > 0);
        atlases
            .iter()
            .filter_map(Weak::upgrade)
            .find(|atlas| *atlas.borrow().style() == style)
    });
    if let Some(found) = found {
        return Ok(found);
    }
    let atlas = Rc::new(RefCell::new(Atlas::new(CanvasPen::new(document)?, style)));
    ATLASES.with_borrow_mut(|atlases| atlases.push(Rc::downgrade(&atlas)));
    Ok(atlas)
}

pub(super) enum Surface {
    Gl(GlCanvas),
    Flat(FlatCanvas),
}

impl Surface {
    pub(super) const fn canvas(&self) -> &HtmlCanvasElement {
        match self {
            Self::Gl(surface) => surface.canvas(),
            Self::Flat(surface) => surface.canvas(),
        }
    }

    pub(super) fn forget(&mut self) {
        match self {
            Self::Gl(surface) => surface.forget(),
            Self::Flat(surface) => surface.forget(),
        }
    }

    pub(super) fn remove(self) {
        self.canvas().remove();
        if let Self::Gl(surface) = self {
            surface.close();
        }
    }
}

pub(super) struct Painter {
    pub surface: Surface,
    pub scene: Scene,
    pub atlas: SharedAtlas,
    pub colors: Colors,
    pub size: CellSize,
    /// The CSS pixels a character of the font takes, as last measured.
    pub character: (f64, f64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Clock {
    View(Timer),
    Blink,
    Idle,
    /// Input methods do not say when they are done, so the text is placed once more.
    Compose,
    /// Until the text box goes to the cursor.
    Rest,
    Restore,
}

pub(super) struct Running {
    clock: Clock,
    id: f64,
    repeats: bool,
    _run: Closure<dyn FnMut()>,
}

struct Output {
    text: String,
    /// How much of it was taken in.
    start: usize,
    done: Option<Box<dyn FnOnce()>>,
}

/// What the elements show now, so they are only touched when it changes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Shown {
    pub bar: Scrollbar,
    pub is_mouse_read: bool,
    pub is_box_cursor: bool,
}

/// What the observers hold on to.
pub(super) struct Watch {
    pub seen: IntersectionObserver,
    pub sized: ResizeObserver,
    pub _on_seen: Closure<dyn FnMut(js_sys::Array)>,
    pub _on_sized: Closure<dyn FnMut(js_sys::Array)>,
}

pub(super) struct Inner {
    /// For what the browser calls later.
    pub itself: Weak<Self>,
    pub document: Document,
    pub elements: Elements,
    pub view: RefCell<View>,
    pub options: RefCell<Options>,
    pub painter: RefCell<Painter>,
    pub blink: RefCell<Blink>,
    /// Whether the program and the settings want a blinking cursor, as last asked.
    wants_blink: Cell<bool>,
    does_blink: Cell<bool>,
    handler: Handler,
    pub allows_key: RefCell<Option<KeyFilter>>,
    waiting: RefCell<VecDeque<Output>>,
    /// How long the waiting output is, in UTF-16 units.
    waiting_length: Cell<usize>,
    /// The terminal has its place in the page's queue.
    is_queued: Cell<bool>,
    /// The next output is likely the echo of a key, so it is taken in at once.
    did_send: Cell<bool>,
    is_writing: Cell<bool>,
    pub mouse: RefCell<Option<web_sys::MouseEvent>>,
    pub clocks: RefCell<Vec<Running>>,
    /// The frame the browser was asked for.
    pub asked_frame: Cell<Option<f64>>,
    pub draws_cursor: Cell<bool>,
    pub glides: Cell<bool>,
    pub moves_text_box: Cell<bool>,
    /// A right click has put it under the mouse, above all else, for the browser's own menu.
    pub is_text_box_at_mouse: Cell<bool>,
    /// Where the cursor was when [`Clock::Rest`] started, while that runs.
    pub rests_at: Cell<Option<(i32, i32)>>,
    pub on_frame: OnceCell<Closure<dyn FnMut()>>,
    pub listeners: RefCell<Vec<Listener>>,
    /// While a mouse button is held, also outside the terminal.
    pub drag_listeners: RefCell<Vec<Listener>>,
    pub gl_listeners: RefCell<Vec<Listener>>,
    pub ratio_listeners: RefCell<Vec<Listener>>,
    pub watch: RefCell<Option<Watch>>,
    pub shown: Cell<Shown>,
    /// Nothing of the terminal can be seen.
    pub is_hidden: Cell<bool>,
    pub shows_drag: Cell<bool>,
    /// The mouse buttons that were held when the scrollbar was pressed.
    pub bar_buttons: Cell<u16>,
    pub is_closed: Cell<bool>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.close();
    }
}

/// A terminal on a page. It is a handle: a clone is the same terminal. It stays until [`Terminal::close`],
/// or until the last handle is gone.
#[derive(Clone)]
pub struct Terminal(pub(super) Rc<Inner>);

/// The CSS pixels a character of a font takes, or none when the browser cannot tell.
pub(super) fn measure(document: &Document, options: &Options) -> Option<(f64, f64)> {
    let canvas = flat::new_canvas(document, 1, 1).ok()?;
    let context = flat::context(&canvas).ok()?;
    context.set_font(&format!("{}px {}", options.font_size, options.font_family));
    let measured = context.measure_text("W").ok()?;
    let height = measured.font_bounding_box_ascent() + measured.font_bounding_box_descent();
    (measured.width() > 0.0 && height > 0.0).then_some((measured.width(), height))
}

fn is_web_address(text: &str) -> bool {
    web_sys::Url::new(text).is_ok_and(|url| matches!(url.protocol().as_str(), "http:" | "https:"))
}

impl Terminal {
    /// Puts a terminal into `parent`. It draws on a 2D canvas until [`Terminal::use_webgl`].
    ///
    /// `finders` is how many link finders answer an [`Event::Ask`].
    pub fn mount(
        parent: &Element,
        (columns, rows): (usize, usize),
        options: Options,
        platform: Platform,
        finders: usize,
        handler: Handler,
    ) -> Result<Self, Error> {
        let document = parent.owner_document().ok_or(Error::Missing("document"))?;
        let elements = Elements::new(&document)?;
        let colors = Colors::from(&options.theme);
        elements.set_colors(&colors);
        parent.append_child(&elements.root)?;

        let model = model::Terminal::new(
            columns,
            rows,
            model::Options {
                scrollback: options.scrollback,
                cursor_style: options.cursor_style,
                cursor_blink: options.cursor_blink,
            },
        );
        let surface = Surface::Flat(FlatCanvas::new(&document)?);
        elements.screen.append_child(surface.canvas())?;
        let ratio = window_of(&document)?.device_pixel_ratio();
        let character = measure(&document, &options).unwrap_or_default();
        let size = size_of_cell(&options, character, ratio);
        let atlas = atlas_for(&document, style(&options, size, &colors))?;
        let view = View::new(model, platform, finders, is_web_address);
        let terminal = Self(Rc::new_cyclic(|itself| Inner {
            itself: itself.clone(),
            document,
            elements,
            view: RefCell::new(view),
            options: RefCell::new(options),
            painter: RefCell::new(Painter {
                surface,
                scene: Scene::default(),
                atlas,
                colors,
                size,
                character,
            }),
            blink: RefCell::default(),
            wants_blink: Cell::new(false),
            does_blink: Cell::new(false),
            handler,
            allows_key: RefCell::default(),
            waiting: RefCell::default(),
            waiting_length: Cell::new(0),
            is_queued: Cell::new(false),
            did_send: Cell::new(false),
            is_writing: Cell::new(false),
            mouse: RefCell::default(),
            clocks: RefCell::default(),
            asked_frame: Cell::new(None),
            draws_cursor: Cell::new(false),
            glides: Cell::new(false),
            moves_text_box: Cell::new(true),
            is_text_box_at_mouse: Cell::new(false),
            rests_at: Cell::new(None),
            on_frame: OnceCell::new(),
            listeners: RefCell::default(),
            drag_listeners: RefCell::default(),
            shown: Cell::default(),
            gl_listeners: RefCell::default(),
            ratio_listeners: RefCell::default(),
            watch: RefCell::default(),
            is_hidden: Cell::new(false),
            shows_drag: Cell::new(false),
            bar_buttons: Cell::new(0),
            is_closed: Cell::new(false),
        }));
        let inner = &terminal.0;
        let weak = Rc::downgrade(inner);
        let on_frame = Closure::<dyn FnMut()>::new(move || {
            if let Some(inner) = weak.upgrade() {
                inner.frame();
            }
        });
        inner.on_frame.set(on_frame).ok();
        inner.show_size();
        inner.listen(platform)?;
        inner.follow_ratio()?;
        inner.watch()?;
        inner.follow_effects();
        inner.renew_blink();
        Ok(terminal)
    }

    /// Takes output of the program in. `done` runs once all of it was. Fails when 50 MB wait already.
    pub fn write(
        &self,
        text: impl Into<String>,
        done: Option<Box<dyn FnOnce()>>,
    ) -> Result<(), Error> {
        let inner = &self.0;
        let text = text.into();
        if inner.is_closed.get() {
            return Ok(());
        }
        if inner.waiting_length.get() > MOST_WAITING {
            return Err(Error::Behind);
        }
        inner
            .waiting_length
            .set(inner.waiting_length.get() + length_of(&text));
        inner.waiting.borrow_mut().push_back(Output {
            text,
            start: 0,
            done,
        });
        if inner.is_queued.replace(true) {
            return Ok(());
        }
        let is_echo = inner.did_send.take();
        if is_echo && !inner.take_piece() {
            return Ok(());
        }
        let waiting: Weak<Inner> = Rc::downgrade(inner);
        turn::wait(waiting).inspect_err(|_| inner.is_queued.set(false))
    }

    /// Empties the terminal and puts it back to the start.
    pub fn reset(&self) {
        self.0.act(View::reset);
        self.0.moves_text_box.set(true);
    }

    /// Output that still waits is taken in first, at the size it was written for.
    pub fn resize(&self, columns: usize, rows: usize) {
        let inner = &self.0;
        let before = inner.cells();
        if before != (columns, rows) && !inner.is_writing.get() {
            while inner.take_next() {}
        }
        inner.act(|view| view.resize(columns, rows));
        let (columns, rows) = inner.cells();
        if before != (columns, rows) {
            inner.show_size();
            inner.moves_text_box.set(true);
            inner.tell(Event::Resized { columns, rows });
        }
    }

    /// Changes how the terminal looks or works. `change` must not call the terminal.
    pub fn configure(&self, change: impl FnOnce(&mut Options)) -> Result<(), Error> {
        let inner = &self.0;
        let (old, new) = {
            let mut options = inner.options.borrow_mut();
            let old = options.clone();
            change(&mut options);
            (old, options.clone())
        };
        if old.scrollback != new.scrollback {
            inner.act(|view| view.set_scrollback(new.scrollback));
        }
        if (old.cursor_style, old.cursor_blink) != (new.cursor_style, new.cursor_blink) {
            inner.act(|view| view.set_cursor(new.cursor_style, new.cursor_blink));
        }
        if old.theme != new.theme {
            inner.show_theme();
        }
        if (&old.font_family, old.font_size) != (&new.font_family, new.font_size) {
            inner.measure();
        }
        if old != new {
            inner.renew_blink();
        }
        inner.restyle()
    }

    /// Takes a theme in, and drops the colors a program set. As when xterm gets a new theme object, that
    /// also happens when the theme equals the last one.
    pub fn set_theme(&self, theme: Theme) -> Result<(), Error> {
        self.0.options.borrow_mut().theme = theme;
        self.0.show_theme();
        self.0.renew_blink();
        self.0.restyle()
    }

    /// Measures the font again and draws every glyph again. Call it when a font has loaded.
    pub fn refresh_font(&self) -> Result<(), Error> {
        self.0.measure();
        self.0.painter.borrow().atlas.borrow_mut().clear();
        self.0.restyle()
    }

    /// Draws with the graphics card, or on a 2D canvas again.
    pub fn use_webgl(&self, is_wanted: bool) -> Result<(), Error> {
        self.0.use_webgl(is_wanted)
    }

    #[must_use]
    pub fn is_webgl(&self) -> bool {
        matches!(self.0.painter.borrow().surface, Surface::Gl(_))
    }

    /// The columns and rows.
    #[must_use]
    pub fn size(&self) -> (usize, usize) {
        self.0.cells()
    }

    /// The width and height of a cell in CSS pixels, or none before the font could be measured.
    #[must_use]
    pub fn cell_size(&self) -> Option<(f64, f64)> {
        let size = self.0.painter.borrow().size;
        size.is_known().then(|| size.cell_on_page())
    }

    /// Reads the content. `read` must not call a function of the terminal that changes something.
    pub fn read<R>(&self, read: impl FnOnce(&Content) -> R) -> R {
        read(self.0.view.borrow().content())
    }

    pub fn focus(&self) {
        self.0.focus();
    }

    pub fn blur(&self) {
        // It can only fail on an element that is not in a page, which has no focus.
        self.0.elements.text_box.blur().ok();
    }

    #[must_use]
    pub fn is_focused(&self) -> bool {
        self.0.view.borrow().is_focused()
    }

    /// Puts text in as if someone pasted it.
    pub fn paste(&self, text: &str) {
        self.0.act(|view| view.paste(text));
    }

    /// Asked for every key before the terminal takes it. The terminal leaves a key alone when the answer
    /// is false. `allows` may call the terminal, but not set another filter.
    pub fn set_key_filter(&self, allows: impl Fn(&KeyboardEvent) -> bool + 'static) {
        *self.0.allows_key.borrow_mut() = Some(Box::new(allows));
    }

    #[must_use]
    pub fn selected_text(&self) -> String {
        self.0.view.borrow().selected_text()
    }

    #[must_use]
    pub fn has_selection(&self) -> bool {
        self.0.view.borrow().selection().is_some()
    }

    pub fn select_all(&self) {
        self.0.act(View::select_all);
    }

    /// Selects `length` cells from a cell on. `line` counts from the top of the history.
    pub fn select(&self, column: i32, line: i32, length: i32) {
        self.0.act(|view| view.select(column, line, length));
    }

    pub fn clear_selection(&self) {
        self.0.act(View::clear_selection);
    }

    /// Scrolls by a number of lines. Below 0 is towards the top.
    pub fn scroll_lines(&self, count: i32) {
        self.0.act(|view| view.scroll_lines(count));
    }

    pub fn scroll_to_line(&self, line: i32) {
        self.0.act(|view| view.scroll_to_line(line));
    }

    pub fn scroll_to_bottom(&self) {
        self.0.act(View::scroll_to_bottom);
    }

    /// Finds the next match, or with `is_older` the one before, and selects it.
    pub fn find(&self, term: &str, is_older: bool) {
        self.0.act(|view| view.find(term, is_older));
    }

    pub fn close_find(&self) {
        self.0.act(View::close_find);
    }

    /// Answers an [`Event::Ask`]. None when there are no links.
    pub fn answer(&self, ask: &Ask, links: Option<Vec<Link>>) {
        self.0.act(|view| view.answer(ask, links));
    }

    /// The element that holds the terminal: `.xterm`.
    #[must_use]
    pub fn root(&self) -> &HtmlElement {
        &self.0.elements.root
    }

    /// The element that is as large as the cells: `.xterm-screen`.
    #[must_use]
    pub fn screen(&self) -> &HtmlElement {
        &self.0.elements.screen
    }

    /// The element whose scrollbar keeps room free: `.xterm-viewport`.
    #[must_use]
    pub fn viewport(&self) -> &HtmlElement {
        &self.0.elements.viewport
    }

    /// The hidden box that has the keyboard.
    #[must_use]
    pub fn text_box(&self) -> &HtmlTextAreaElement {
        &self.0.elements.text_box
    }

    /// Takes the terminal off the page. Output that still waits is dropped, and its `done` never runs.
    pub fn close(&self) {
        self.0.close();
    }
}

pub(super) fn window_of(document: &Document) -> Result<Window, Error> {
    document.default_view().ok_or(Error::Missing("window"))
}

pub(super) fn size_of_cell(options: &Options, character: (f64, f64), ratio: f64) -> CellSize {
    CellSize::new(
        character.0,
        character.1,
        ratio,
        options.line_height,
        options.letter_spacing,
    )
}

pub(super) fn style(options: &Options, cell: CellSize, colors: &Colors) -> Style {
    Style {
        family: options.font_family.clone(),
        size: options.font_size,
        weight: options.weight.clone(),
        bold_weight: options.bold_weight.clone(),
        cell,
        colors: colors.clone(),
    }
}

fn length_of(text: &str) -> usize {
    text.encode_utf16().count()
}

impl Waiting for Inner {
    fn take_piece(&self) -> bool {
        self.take_next();
        let has_more = !self.waiting.borrow().is_empty();
        self.is_queued.set(has_more);
        has_more
    }
}

impl Inner {
    /// Takes the next piece of the waiting output in. False when there is none.
    fn take_next(&self) -> bool {
        let mut waiting = self.waiting.borrow_mut();
        let Some(mut output) = waiting.pop_front() else {
            return false;
        };
        let end = output
            .text
            .floor_char_boundary(output.start + PIECE)
            .max(output.start);
        // The rest goes back before anything runs that could write again.
        let piece = if output.start == 0 && end == output.text.len() {
            std::mem::take(&mut output.text)
        } else {
            output.text[output.start..end].to_owned()
        };
        output.start = end;
        let done = if end < output.text.len() {
            waiting.push_front(output);
            None
        } else {
            output.done
        };
        drop(waiting);
        self.waiting_length
            .set(self.waiting_length.get().saturating_sub(length_of(&piece)));
        self.take_in(&piece);
        if let Some(done) = done
            && !self.is_closed.get()
        {
            done();
        }
        true
    }

    /// Drops the output that still waits.
    pub(super) fn drop_waiting(&self) {
        let _dropped = self.waiting.take();
        self.waiting_length.set(0);
    }

    pub(super) fn cells(&self) -> (usize, usize) {
        let view = self.view.borrow();
        (view.content().columns(), view.content().rows())
    }

    pub(super) fn tell(&self, event: Event) {
        if let Some(inner) = self.itself.upgrade() {
            (self.handler)(&Terminal(inner), event);
        }
    }

    pub(super) fn cursor(&self) -> (i32, i32) {
        let view = self.view.borrow();
        let buffer = view.content().buffer();
        (buffer.x, buffer.y)
    }

    fn take_in(&self, text: &str) {
        let before = self.cursor();
        self.is_writing.set(true);
        self.view.borrow_mut().write(text);
        self.follow_effects();
        self.is_writing.set(false);
        if self.cursor() != before {
            self.moves_text_box.set(true);
            self.restart_blink();
        }
    }

    /// Runs `act` on the view, then does what the view asks for.
    pub(super) fn act<R>(&self, act: impl FnOnce(&mut View) -> R) -> R {
        let result = act(&mut self.view.borrow_mut());
        self.follow_effects();
        result
    }

    /// The effects of an event that an effect causes are done before the ones after it.
    pub(super) fn follow_effects(&self) {
        let effects = self.view.borrow_mut().take_effects();
        for effect in effects {
            self.follow(effect);
        }
        self.show_state();
    }

    fn follow(&self, effect: Effect) {
        match effect {
            Effect::Send(text) => {
                self.did_send.set(!self.is_writing.get());
                self.tell(Event::Send(text));
            }
            Effect::SendBytes(bytes) => {
                self.did_send.set(true);
                self.tell(Event::SendBytes(bytes));
            }
            Effect::Bell => self.tell(Event::Bell),
            Effect::Title(title) => self.tell(Event::Title(title)),
            Effect::Clipboard(data) => self.tell(Event::Clipboard(data)),
            Effect::Colors(requests) => self.change_colors(&requests),
            Effect::Cleared => self.renew_blink(),
            Effect::ScreenChanged => self.tell(Event::ScreenChanged),
            Effect::Scrolled => self.tell(Event::Scrolled),
            Effect::SelectionChanged => self.tell(Event::SelectionChanged),
            Effect::Found { index, count } => self.tell(Event::Found { index, count }),
            Effect::Ask(ask) => self.tell(Event::Ask(ask)),
            Effect::Enter(hit) => {
                self.show_link(true);
                self.tell_link(hit, Event::Enter);
            }
            Effect::Leave(hit) => {
                self.show_link(false);
                self.tell_link(hit, Event::Leave);
            }
            Effect::Open(hit) => self.tell_link(hit, Event::Open),
            Effect::SetText(text) => self.elements.text_box.set_value(&text),
            Effect::SelectText => self.elements.text_box.select(),
            Effect::Focus => self.focus(),
            Effect::PlaceTextBox { left, top } => {
                set_style(
                    &self.elements.text_box,
                    &[
                        ("width", "20px"),
                        ("height", "20px"),
                        ("left", &pixels(left)),
                        ("top", &pixels(top)),
                        ("z-index", "1000"),
                    ],
                );
                self.moves_text_box.set(false);
                self.is_text_box_at_mouse.set(true);
            }
            Effect::Start {
                timer,
                milliseconds,
                repeats,
            } => self.start(Clock::View(timer), milliseconds as i32, repeats),
            Effect::Stop(timer) => self.stop(&Clock::View(timer)),
            Effect::Draw => self.ask_frame(),
            Effect::Glide => {
                self.glides.set(true);
                self.ask_frame();
            }
        }
    }

    fn tell_link(&self, hit: Hit, event: fn(Hit, web_sys::MouseEvent) -> Event) {
        let mouse = self.mouse.borrow().clone();
        if let Some(mouse) = mouse {
            self.tell(event(hit, mouse));
        }
    }

    /// The view asks for the frame that draws the line under the link.
    fn show_link(&self, is_on: bool) {
        let classes = self.elements.screen.class_list();
        // Only a bad class name makes it fail.
        classes
            .toggle_with_force("xterm-cursor-pointer", is_on)
            .ok();
    }

    fn show_theme(&self) {
        let colors = Colors::from(&self.options.borrow().theme);
        self.elements.set_colors(&colors);
        self.painter.borrow_mut().colors = colors;
    }

    pub(super) fn focus(&self) {
        let options = FocusOptions::new();
        options.set_prevent_scroll(true);
        // It can only fail on an element that is not in a page.
        self.elements.text_box.focus_with_options(&options).ok();
    }

    // Timers

    pub(super) fn start(&self, clock: Clock, milliseconds: i32, repeats: bool) {
        if self.is_closed.get() {
            return;
        }
        if !matches!(clock, Clock::View(Timer::TextBox(_))) {
            self.stop(&clock);
        }
        let Ok(window) = window_of(&self.document) else {
            return;
        };
        let weak = self.itself.clone();
        let id = Rc::new(Cell::new(0.0));
        let own_id = Rc::clone(&id);
        let run = Closure::<dyn FnMut()>::new(move || {
            if let Some(inner) = weak.upgrade() {
                inner.run(own_id.get());
            }
        });
        let function = run.as_ref().unchecked_ref();
        let started = if repeats {
            timers_of(&window).set_interval(function, milliseconds)
        } else {
            timers_of(&window).set_timeout(function, milliseconds)
        };
        if let Ok(started) = started {
            id.set(started);
            self.clocks.borrow_mut().push(Running {
                clock,
                id: started,
                repeats,
                _run: run,
            });
        }
    }

    pub(super) fn stop(&self, clock: &Clock) {
        let mut clocks = self.clocks.borrow_mut();
        if let Some(index) = clocks.iter().position(|running| running.clock == *clock) {
            let running = clocks.swap_remove(index);
            if let Ok(window) = window_of(&self.document) {
                timers_of(&window).clear_timeout(running.id);
            }
        }
    }

    pub(super) fn stop_all(&self) {
        let clocks = self.clocks.take();
        if let Ok(window) = window_of(&self.document) {
            for running in &clocks {
                timers_of(&window).clear_timeout(running.id);
            }
        }
    }

    fn run(&self, id: f64) {
        let mut clocks = self.clocks.borrow_mut();
        let Some(index) = clocks.iter().position(|running| running.id == id) else {
            return;
        };
        let clock = clocks[index].clock.clone();
        // It is kept until the end, because it is running now.
        let _ended = (!clocks[index].repeats).then(|| clocks.swap_remove(index));
        drop(clocks);
        match clock {
            Clock::View(timer) => {
                let text = self.elements.text();
                self.act(|view| view.run(&timer, &text));
            }
            Clock::Blink => {
                let step = self.blink.borrow_mut().step(turn::now());
                self.follow_step(step);
            }
            Clock::Idle => {
                self.blink.borrow_mut().stop();
                self.stop(&Clock::Blink);
                self.draw_cursor();
            }
            Clock::Compose => self.place_composition(),
            Clock::Rest => self.end_rest(),
            Clock::Restore => self.lose_webgl(),
        }
    }

    // The blinking cursor

    fn follow_step(&self, step: Step) {
        if let Some(wait) = step.wait {
            self.start(Clock::Blink, wait as i32, false);
        }
        if step.counts_idle {
            self.start(Clock::Idle, blink::IDLE as i32, false);
        }
        if step.draws {
            self.draw_cursor();
        }
    }

    pub(super) fn draw_cursor(&self) {
        self.draws_cursor.set(true);
        self.ask_frame();
    }

    pub(super) fn restart_blink(&self) {
        if self.does_blink.get() {
            let step = self.blink.borrow_mut().restart(turn::now());
            self.follow_step(step);
        }
    }

    /// Asks again whether the cursor should blink, and starts the blinking over.
    ///
    /// xterm asks only when it starts to draw, an option changes or the screen is cleared. A program that
    /// changes the blinking is not heard before that.
    pub(super) fn renew_blink(&self) {
        let wants_blink = self.view.borrow().content().cursor().1;
        self.wants_blink.set(wants_blink);
        if wants_blink {
            self.does_blink.set(false);
        }
        self.follow_blink();
    }

    /// Starts or ends the blinking when the keyboard moved.
    pub(super) fn follow_blink(&self) {
        let does_blink = self.wants_blink.get() && self.view.borrow().is_focused();
        if self.does_blink.replace(does_blink) == does_blink {
            return;
        }
        if does_blink {
            let step = self.blink.borrow_mut().start();
            self.follow_step(step);
        } else {
            self.blink.borrow_mut().pause();
            self.stop(&Clock::Blink);
            self.stop(&Clock::Idle);
            self.draw_cursor();
        }
    }
}
