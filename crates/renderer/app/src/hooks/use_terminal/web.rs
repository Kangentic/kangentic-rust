//! The terminal on the page: `kangentic-terminal-view` as a pane, the page's lists and the links see it.
//!
//! It passes on what happens and does what it is told. The one thing it works out is where to part a program's
//! output, so that the pane hears of another screen before the terminal reads on.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};

use crate::hooks::use_terminal::incoming_write_queue::OutputTerminal;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::TerminalCursorStyle;
use kangentic_terminal_view::draw::color::Color;
use kangentic_terminal_view::draw::scene::{CursorShape, FindColors};
use kangentic_terminal_view::input::Platform;
use kangentic_terminal_view::links::{Ask, Link};
use kangentic_terminal_view::model::CursorStyle;
use kangentic_terminal_view::select::Point;
use kangentic_terminal_view::view::Hit;
use kangentic_terminal_view::web::{Error, Event, Options, Terminal};
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::input::keybindings::ClickModifiers;
use kangentic_ui_utils_board::page::{Element as _, Rect, StyledElement as _};
use kangentic_ui_utils_board::terminal::terminal_capture_registry::{
    ReadableTerminal, TerminalBuffer, TerminalLine, read_viewport_lines,
};
use kangentic_ui_utils_board::terminal::terminal_grid_registry::{MountedTerminal, ScrollRegion};
use kangentic_ui_utils_text::terminal::fit_addon::{CellSize, FitMeasurements, ScrollViewport};
use kangentic_ui_utils_text::terminal::terminal_clipboard::{ClipboardTerminal, TerminalKeyEvent};
use kangentic_ui_utils_text::terminal::terminal_find::{
    FindDecorations, FindDirection, FindResults, TerminalSearch,
};
use kangentic_ui_utils_text::terminal::terminal_links::buffer_line_text::{
    self, CellPoint, CellRange, TerminalBuffer as LinkBuffer, TerminalCell,
};
use kangentic_ui_utils_text::terminal::terminal_links::link_gesture::LinkPress;
use kangentic_ui_utils_text::terminal::terminal_links::link_providers::TerminalLink;
use kangentic_ui_utils_text::terminal::terminal_links::register_terminal_links::{
    SessionLinkPaths, TerminalLinkParts, TerminalLinks, register_terminal_links,
};
use kangentic_ui_utils_text::terminal::terminal_typing::TerminalKeydown;
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAddon;
use kangentic_ui_window_manager::terminal::browser::PageElement;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    CanvasRenderingContext2d, HtmlCanvasElement, HtmlElement, HtmlInputElement, KeyboardEvent,
    MouseEvent, VisibilityState,
};

use super::TerminalPane;
use super::frame_hold::TERMINAL_FRAME_HOLD_ATTRIBUTE;
use super::mounting::{OpenTerminal, PageMenu, PaneLinks};
use super::page_terminal::{BufferPlace, PageTerminal, TerminalLook};
use super::pty_echo::TerminalGrid;
use super::screen_switches::ScreenSwitches;
use super::web_link_tip::WebLinkTip;
use crate::browser_page::{BrowserElement, computed, motion_reduced, pixels};
use crate::frame::Frame;
use crate::terminal_page::TerminalPage;

const HOST_SELECTOR: &str = "[data-terminal-host]";
/// xterm's own size before anything measured it.
const FIRST_GRID: (usize, usize) = (80, 24);
/// The page's finders, in the order the terminal asks them. The program's own links come before both.
const URLS: usize = 0;
const PATHS: usize = 1;

/// Whether the terminal did what it was told. It cannot fail once it is on a page that has a canvas.
fn note<Done>(done: Result<Done, Error>, what: &'static str) -> Option<Done> {
    done.inspect_err(|error| tracing::error!(%error, "a terminal could not {what}"))
        .ok()
}

/// Reads a color as xterm does: what it does not know itself, the page paints on a canvas of one pixel.
fn read_color(text: &str) -> Option<Color> {
    if text == "transparent" {
        return Some(Color(0));
    }
    Color::parse(text).or_else(|| painted_color(text).ok().flatten())
}

/// None for a text that is no color, or one that something shows through.
fn painted_color(text: &str) -> Result<Option<Color>, JsValue> {
    let Some(document) = page::document() else {
        return Ok(None);
    };
    let canvas: HtmlCanvasElement = document.create_element("canvas")?.unchecked_into();
    canvas.set_width(1);
    canvas.set_height(1);
    let Some(context) = canvas.get_context("2d")? else {
        return Ok(None);
    };
    let context: CanvasRenderingContext2d = context.unchecked_into();
    // The page leaves the gradient where it is when the text is no color.
    context.set_fill_style_canvas_gradient(&context.create_linear_gradient(0.0, 0.0, 1.0, 1.0));
    context.set_fill_style_str(text);
    if !js_sys::Reflect::get(&context, &"fillStyle".into())?.is_string() {
        return Ok(None);
    }
    context.fill_rect(0.0, 0.0, 1.0, 1.0);
    let painted = context.get_image_data(0.0, 0.0, 1.0, 1.0)?.data();
    Ok(match painted[..] {
        [red, green, blue, 0xFF] => Some(Color::from_rgb([red, green, blue])),
        _ => None,
    })
}

fn line_number(line: usize) -> i32 {
    i32::try_from(line).unwrap_or(i32::MAX)
}

/// A line or a column. The terminal has none below 0.
fn place(number: i32) -> usize {
    usize::try_from(number).unwrap_or_default()
}

fn cells(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

fn platform(name: &str) -> Platform {
    match name {
        "darwin" => Platform::Mac,
        "win32" => Platform::Windows,
        _ => Platform::Linux,
    }
}

const fn cursor(style: TerminalCursorStyle) -> CursorStyle {
    match style {
        TerminalCursorStyle::Bar => CursorStyle::Bar,
        TerminalCursorStyle::Block => CursorStyle::Block,
        TerminalCursorStyle::Underline => CursorStyle::Underline,
    }
}

fn wear(options: &mut Options, look: &TerminalLook) {
    options.font_family.clone_from(&look.font_family);
    options.font_size = look.font_size;
    options.line_height = look.line_height;
    options.cursor_style = cursor(look.cursor_style);
    options.scrollback = look.scrollback;
}

fn modifiers_of(event: &MouseEvent) -> ClickModifiers {
    ClickModifiers {
        ctrl_key: event.ctrl_key(),
        meta_key: event.meta_key(),
        alt_key: event.alt_key(),
        shift_key: event.shift_key(),
    }
}

fn range_of(link: &Link) -> CellRange {
    let point = |point: Point| CellPoint {
        x: cells(place(point.x)),
        y: cells(place(point.y)),
    };
    CellRange {
        start: point(link.start),
        end: point(link.end),
    }
}

fn link_of(link: &TerminalLink) -> Link {
    let point = |point: CellPoint| Point {
        x: line_number(point.x as usize),
        y: line_number(point.y as usize),
    };
    Link {
        text: link.text.clone(),
        start: point(link.range.start),
        end: point(link.range.end),
    }
}

/// The rows of a terminal, for its link finders.
struct Rows(Terminal);

impl LinkBuffer for Rows {
    fn columns(&self) -> u32 {
        cells(self.0.size().0)
    }

    fn line(&self, row: u32) -> Option<buffer_line_text::TerminalLine> {
        self.0.read(|content| {
            let line = content.buffer().line_at(i32::try_from(row).ok()?)?;
            let cell = |column| {
                let mut text = String::new();
                line.push_text(column, &mut text);
                TerminalCell {
                    text,
                    width: line.width(column),
                }
            };
            Some(buffer_line_text::TerminalLine {
                is_wrapped: line.is_wrapped,
                cells: (0..line.len()).map(cell).collect(),
            })
        })
    }
}

/// The page's links on the row the terminal asked for last, by their finder.
#[derive(Default)]
struct ShownLinks {
    row: Cell<i32>,
    links: RefCell<Vec<TerminalLink>>,
}

impl ShownLinks {
    fn of(&self, hit: &Hit) -> Option<TerminalLink> {
        let (links, range) = (self.links.borrow(), range_of(&hit.link));
        links.iter().find(|link| link.range == range).cloned()
    }
}

/// A pane's terminal while it is on the page.
pub struct WebTerminal {
    itself: Weak<Self>,
    terminal: Terminal,
    /// The element of the pane it is in.
    host: HtmlElement,
    pane: Weak<TerminalPane>,
    page: TerminalPage,
    screens: Screens,
    links: PaneLinks,
    found_links: OnceCell<TerminalLinks>,
    shown_links: [ShownLinks; 2],
    font_size: Cell<f64>,
    switches: RefCell<ScreenSwitches>,
    /// Whether a search of the find bar goes on. The terminal also tells of the end of one.
    is_searching: Cell<bool>,
    on_webgl_lost: RefCell<Option<Rc<dyn Fn()>>>,
    listeners: RefCell<Vec<Listener>>,
}

impl WebTerminal {
    /// Puts a terminal into `host`. `None` when the page cannot show one.
    #[must_use]
    pub fn open(
        host: &HtmlElement,
        open: OpenTerminal,
        frame: &Frame,
        page: &TerminalPage,
    ) -> Option<Rc<Self>> {
        let OpenTerminal {
            pane,
            look,
            links,
            session_id,
        } = open;
        let mut options = Options {
            theme: look.theme().drawn(read_color),
            cursor_blink: true,
            unfocused_cursor: CursorShape::None,
            ..Options::default()
        };
        wear(&mut options, &look);
        let screens = Screens::here();
        let finders = if session_id.as_deref().is_some_and(|id| !id.is_empty()) {
            2
        } else {
            1
        };
        // Nobody can hear of a terminal before it is there.
        let itself = Rc::new(OnceCell::<Weak<Self>>::new());
        let hears = Rc::clone(&itself);
        let handler = Box::new(move |_: &Terminal, event| {
            if let Some(terminal) = hears.get().and_then(Weak::upgrade) {
                let _screens = terminal.screens.enter();
                terminal.heard(event);
            }
        });
        let system = platform(&page.platform);
        let mounted = Terminal::mount(host, FIRST_GRID, options, system, finders, handler);
        let terminal = note(mounted, "open")?;
        let opened = Rc::new_cyclic(|itself| Self {
            itself: Weak::clone(itself),
            terminal,
            host: host.clone(),
            pane,
            page: page.clone(),
            screens,
            links,
            found_links: OnceCell::new(),
            shown_links: Default::default(),
            font_size: Cell::new(look.font_size),
            switches: RefCell::default(),
            is_searching: Cell::new(false),
            on_webgl_lost: RefCell::default(),
            listeners: RefCell::default(),
        });
        // It is the first one.
        let _ = itself.set(Rc::downgrade(&opened));
        opened.find_links(frame, session_id.as_deref());
        opened.listen(session_id);
        opened.filter_keys();
        Some(opened)
    }

    fn root(&self) -> &HtmlElement {
        self.terminal.root()
    }

    fn find_links(&self, frame: &Frame, session_id: Option<&str>) {
        let tip_view = Rc::new(WebLinkTip::new(self.terminal.clone()));
        let parts = TerminalLinkParts {
            terminal: Rc::new(Rows(self.terminal.clone())),
            gesture: Rc::clone(&self.links.gesture),
            targets: Rc::clone(&self.links.targets),
            tip_view: Some(Rc::clone(&tip_view) as _),
            tip_slot: Rc::clone(&self.page.tip_slot),
            timers: Rc::clone(&self.page.timers),
            spawn: Rc::clone(&self.page.spawn),
            toasts: Rc::new(frame.clone()),
        };
        let paths = Rc::new(frame.clone()) as Rc<dyn SessionLinkPaths>;
        let links =
            register_terminal_links(parts, session_id.map(|session_id| (session_id, paths)));
        if let Some(tip) = &links.tip {
            self.listeners.borrow_mut().extend(tip_view.follow(tip));
        }
        // It is the first one.
        let _ = self.found_links.set(links);
    }

    // ---- What the page tells.

    /// Calls `run` with the terminal, as long as it is there.
    fn weakly<Told>(&self, run: impl Fn(&Self, Told) + 'static) -> impl Fn(Told) + 'static {
        let terminal = Weak::clone(&self.itself);
        move |told| {
            if let Some(terminal) = terminal.upgrade() {
                run(&terminal, told);
            }
        }
    }

    fn listen(&self, session_id: Option<String>) {
        let Some(window) = page::window() else {
            return;
        };
        let (root, text_box) = (self.root(), self.terminal.text_box());
        let mouse = |run: fn(&Self, &MouseEvent)| {
            self.weakly(move |terminal, event: web_sys::Event| {
                if let Some(event) = event.dyn_ref::<MouseEvent>() {
                    run(terminal, event);
                }
            })
        };
        let mut listeners = vec![
            Listener::capture(root, "mousedown", mouse(Self::pressed)),
            Listener::capture(
                &window,
                "mousemove",
                mouse(|terminal, event| {
                    let gesture = &terminal.links.gesture;
                    gesture.pointer_moved(event.client_x().into(), event.client_y().into());
                }),
            ),
            Listener::capture(
                &window,
                "mouseup",
                mouse(|terminal, _| terminal.links.gesture.released()),
            ),
            Listener::capture(
                text_box,
                "keydown",
                self.weakly(|terminal, event: web_sys::Event| {
                    if let Some(event) = event.dyn_ref::<KeyboardEvent>() {
                        terminal.typed_key(event);
                    }
                }),
            ),
            // The browser would paste beside the shortcut that does.
            Listener::capture(text_box, "paste", |event| {
                event.prevent_default();
                event.stop_immediate_propagation();
            }),
            // Leaves the system's own menu, for which the terminal would get ready in its own way.
            Listener::capture(self.terminal.screen(), "contextmenu", |event| {
                page::leave_to_system_menu(&event);
            }),
        ];
        if let Some(session_id) = session_id.filter(|id| !id.is_empty()) {
            let noted = self.weakly(move |terminal, _: web_sys::Event| {
                terminal
                    .page
                    .last_focused
                    .note_terminal_focus(Some(&session_id));
            });
            listeners.push(Listener::bubble(text_box, "focus", noted));
        }
        for menu in PageMenu::ALL {
            let used = self.weakly(move |terminal, event: web_sys::Event| {
                if let Some(pane) = terminal.pane.upgrade() {
                    pane.menu_used(menu, menu_place(&event));
                }
            });
            listeners.push(Listener::bubble(&window, menu.event(), used));
        }
        self.listeners.borrow_mut().extend(listeners);
    }

    fn pressed(&self, event: &MouseEvent) {
        self.links.gesture.pressed(&LinkPress {
            button: event.button(),
            modifiers: modifiers_of(event),
            client_x: event.client_x().into(),
            client_y: event.client_y().into(),
            held_keyboard: self.has_focus(),
        });
    }

    fn typed_key(&self, event: &KeyboardEvent) {
        let key = TerminalKeydown {
            key: event.key(),
            ctrl_key: event.ctrl_key(),
            alt_key: event.alt_key(),
            meta_key: event.meta_key(),
            alt_graph: event.get_modifier_state("AltGraph"),
        };
        let now = self.page.timers.now();
        self.page.typing.note_terminal_keydown(&key, now);
    }

    fn filter_keys(&self) {
        let (pane, screens) = (Weak::clone(&self.pane), self.screens.clone());
        self.terminal.set_key_filter(move |event| {
            let Some(pane) = pane.upgrade() else {
                return true;
            };
            let _screens = screens.enter();
            let answer = pane.key_pressed(&TerminalKeyEvent {
                key: event.key(),
                is_down: event.type_() == "keydown",
                modifiers: ClickModifiers {
                    ctrl_key: event.ctrl_key(),
                    meta_key: event.meta_key(),
                    alt_key: event.alt_key(),
                    shift_key: event.shift_key(),
                },
            });
            if answer.stop_propagation {
                event.stop_propagation();
            }
            answer.to_terminal
        });
    }

    // ---- What the terminal tells.

    fn heard(&self, event: Event) {
        let Some(pane) = self.pane.upgrade() else {
            return;
        };
        match event {
            Event::Send(text) => pane.typed(&text),
            Event::Resized { .. } => pane.resized(),
            Event::Scrolled => pane.scrolled(),
            Event::ScreenChanged => pane.buffer_changed(),
            Event::Clipboard(data) => pane.copied_by_program(&data),
            Event::Found { index, count } if self.is_searching.get() => pane.found(FindResults {
                result_index: index.map_or(-1, line_number),
                result_count: cells(count),
            }),
            Event::Ask(ask) => self.find_on_row(ask),
            Event::Enter(hit, mouse) => self.entered(&hit, mouse.client_y().into()),
            Event::Leave(hit, _) => match hit.finder {
                Some(_) => self.links.gesture.note_link_leave(),
                None => self.links.program.leave(),
            },
            Event::Open(hit, mouse) => self.opened(&hit, &modifiers_of(&mouse)),
            Event::WebglLost => {
                let on_lost = self.on_webgl_lost.borrow().clone();
                if let Some(on_lost) = on_lost {
                    on_lost();
                }
            }
            Event::Fault(fault) => self.page.faults.tell("terminal_view", fault.word()),
            // The original hears none of these. Bytes that are no text are reports of the mouse in an encoding
            // that xterm gives to `onBinary`.
            Event::SendBytes(_)
            | Event::Bell
            | Event::Title(_)
            | Event::SelectionChanged
            | Event::Found { .. } => {}
        }
    }

    fn find_on_row(&self, ask: Ask) {
        let row = cells(place(ask.row()));
        let paths = self.found_links.get().filter(|_| ask.finder() == PATHS);
        let paths = paths
            .and_then(|links| links.paths.as_ref())
            .map(|paths| paths.links(row));
        if let Some(shown) = self.shown_links.get(ask.finder()) {
            shown.row.set(ask.row());
        }
        if let Some(paths) = paths {
            let answer = self.weakly(|terminal, (ask, found)| terminal.answer(&ask, found));
            self.page
                .spawn
                .spawn(Box::pin(async move { answer((ask, paths.await)) }));
            return;
        }
        let urls = self.found_links.get().filter(|_| ask.finder() == URLS);
        self.answer(&ask, urls.map(|links| links.urls.links(row)));
    }

    fn answer(&self, ask: &Ask, found: Option<Vec<TerminalLink>>) {
        let links = found
            .as_ref()
            .map(|found| found.iter().map(link_of).collect::<Vec<_>>());
        // The pointer may be on another row by now.
        if let Some(shown) = self.shown_links.get(ask.finder())
            && shown.row.get() == ask.row()
        {
            shown.links.replace(found.unwrap_or_default());
        }
        self.terminal.answer(ask, links);
    }

    fn entered(&self, hit: &Hit, client_y: f64) {
        let Some(finder) = hit.finder else {
            self.links
                .program
                .hover(client_y, &hit.link.text, range_of(&hit.link));
            return;
        };
        let link = self.shown_links.get(finder).and_then(|shown| shown.of(hit));
        let (Some(link), Some(links)) = (link, self.found_links.get()) else {
            return;
        };
        match (finder, &links.paths) {
            (PATHS, Some(paths)) => paths.hover(&link, client_y),
            _ => links.urls.hover(&link, client_y),
        }
    }

    fn opened(&self, hit: &Hit, click: &ClickModifiers) {
        let Some(finder) = hit.finder else {
            self.links.program.activate(click, &hit.link.text);
            return;
        };
        let link = self.shown_links.get(finder).and_then(|shown| shown.of(hit));
        let (Some(link), Some(links)) = (link, self.found_links.get()) else {
            return;
        };
        match (finder, &links.paths) {
            (PATHS, Some(paths)) => paths.activate(&link, click),
            _ => links.urls.activate(&link, click),
        }
    }

    // ---- What it shows.

    fn style(&self, element: &HtmlElement, name: &str, value: &str) {
        BrowserElement(element.clone().into()).set_style(name, value);
    }

    fn pane_host(&self) -> Option<web_sys::Element> {
        self.root().closest(HOST_SELECTOR).ok().flatten()
    }
}

/// Where the page's menu was opened.
fn menu_place(event: &web_sys::Event) -> Option<(f64, f64)> {
    let detail = event.dyn_ref::<web_sys::CustomEvent>()?.detail();
    let read = |name: &str| js_sys::Reflect::get(&detail, &name.into()).ok()?.as_f64();
    Some((read("x")?, read("y")?))
}

impl OutputTerminal for WebTerminal {
    fn write(&self, data: &str, done: Box<dyn FnOnce()>) {
        let screens = self.screens.clone();
        let done = move || {
            let _screens = screens.enter();
            done();
        };
        let mut parts = self.switches.borrow_mut().split(data);
        let last = parts.pop().unwrap_or_default();
        for part in parts {
            note(self.terminal.write(part, None), "take output in");
        }
        note(
            self.terminal.write(last, Some(Box::new(done))),
            "take output in",
        );
    }
}

impl ClipboardTerminal for WebTerminal {
    fn columns(&self) -> usize {
        self.terminal.size().0
    }

    fn has_selection(&self) -> bool {
        self.terminal.has_selection()
    }

    fn selection(&self) -> String {
        self.terminal.selected_text()
    }

    fn paste(&self, text: &str) {
        self.terminal.paste(text);
    }
}

impl ReadableTerminal for WebTerminal {
    fn columns(&self) -> usize {
        self.terminal.size().0
    }

    fn rows(&self) -> usize {
        self.terminal.size().1
    }

    fn buffer(&self) -> Option<TerminalBuffer> {
        self.terminal.read(|content| {
            let buffer = content.buffer();
            Some(TerminalBuffer {
                length: buffer.lines.len(),
                viewport_row: place(buffer.display_top),
                is_alternate: content.is_alternate(),
                cursor_row: place(buffer.y),
                cursor_column: place(buffer.x),
                scroll_top: Some(place(buffer.scroll_top)),
                scroll_bottom: Some(place(buffer.scroll_bottom)),
            })
        })
    }

    fn line(&self, row: usize, columns: usize) -> Option<TerminalLine> {
        self.terminal.read(|content| {
            let line = content.buffer().line_at(line_number(row))?;
            Some(TerminalLine {
                text: line.text(true, 0, Some(columns)),
                is_wrapped: line.is_wrapped,
            })
        })
    }
}

impl MountedTerminal for WebTerminal {
    type Element = BrowserElement;

    fn element(&self) -> Option<BrowserElement> {
        Some(BrowserElement(self.root().clone().into()))
    }

    fn focus(&self) {
        self.terminal.focus();
    }
}

impl PageTerminal for WebTerminal {
    fn grid(&self) -> TerminalGrid {
        let (cols, rows) = self.terminal.size();
        TerminalGrid {
            cols: cells(cols),
            rows: cells(rows),
        }
    }

    fn resize(&self, grid: TerminalGrid) {
        self.terminal.resize(grid.cols as usize, grid.rows as usize);
    }

    fn reset(&self) {
        self.terminal.reset();
    }

    fn font_size(&self) -> f64 {
        self.font_size.get()
    }

    fn set_font_size(&self, size: f64) {
        self.font_size.set(size);
        let changed = self.terminal.configure(|options| options.font_size = size);
        note(changed, "take another size of its letters");
    }

    fn set_look(&self, look: &TerminalLook) {
        self.font_size.set(look.font_size);
        let changed = self.terminal.configure(|options| wear(options, look));
        note(changed, "take another look");
        let colored = self.terminal.set_theme(look.theme().drawn(read_color));
        note(colored, "take other colors");
    }

    fn set_scrollback(&self, lines: usize) {
        let changed = self
            .terminal
            .configure(|options| options.scrollback = lines);
        note(changed, "keep another number of lines");
    }

    fn measure(&self) -> FitMeasurements {
        let root = self.root();
        // Whole pixels, as `parseInt` reads them.
        let length = |element: &web_sys::Element, name| pixels(&computed(element, name)).trunc();
        let parent = root.parent_element();
        let of_parent = |name| {
            parent
                .as_ref()
                .map_or(f64::NAN, |parent| length(parent, name))
        };
        let viewport = self.terminal.viewport();
        let size = self.terminal.cell_size();
        FitMeasurements {
            has_element: parent.is_some(),
            cell: size.map(|(width, height)| CellSize { width, height }),
            parent_width: of_parent("width"),
            parent_height: of_parent("height"),
            padding_vertical: (length(root, "padding-top"), length(root, "padding-bottom")),
            padding_horizontal: (length(root, "padding-left"), length(root, "padding-right")),
            viewport: Some(ScrollViewport {
                offset_width: viewport.offset_width().into(),
                client_width: viewport.client_width().into(),
            }),
        }
    }

    fn place(&self) -> BufferPlace {
        self.terminal.read(|content| {
            let buffer = content.buffer();
            BufferPlace {
                is_alternate: content.is_alternate(),
                base_y: place(buffer.base),
                viewport_y: place(buffer.display_top),
                cursor_y: place(buffer.y),
            }
        })
    }

    fn scroll_to_bottom(&self) {
        self.terminal.scroll_to_bottom();
    }

    fn scroll_to_line(&self, line: usize) {
        self.terminal.scroll_to_line(line_number(line));
    }

    fn viewport_lines(&self) -> Vec<String> {
        read_viewport_lines(self).unwrap_or_default()
    }

    fn scroll_region(&self) -> ScrollRegion {
        let buffer = self.buffer();
        ScrollRegion {
            top: buffer.and_then(|buffer| buffer.scroll_top),
            bottom: buffer.and_then(|buffer| buffer.scroll_bottom),
            rows: Some(self.rows()),
        }
    }

    fn focus(&self) {
        self.terminal.focus();
    }

    fn select_all(&self) {
        self.terminal.select_all();
    }

    fn clear_selection(&self) {
        self.terminal.clear_selection();
    }

    fn element(&self) -> Option<HtmlElement> {
        Some(self.root().clone())
    }

    fn has_focus(&self) -> bool {
        page::focused().is_some_and(|focused| self.root().contains(Some(&focused)))
    }

    fn is_find_field_focused(&self) -> bool {
        let field = page::focused().filter(|focused| focused.is_instance_of::<HtmlInputElement>());
        field.is_some_and(|field| {
            self.pane_host()
                .is_some_and(|host| host.contains(Some(&field)))
        })
    }

    fn is_pointer_over(&self) -> bool {
        BrowserElement(self.host.clone().into()).matches(":hover")
    }

    fn pane_rect(&self) -> Rect {
        BrowserElement(self.host.clone().into()).rect()
    }

    fn is_shown(&self) -> bool {
        let root = BrowserElement(self.root().clone().into());
        let is_page_shown = page::document()
            .is_some_and(|document| document.visibility_state() != VisibilityState::Hidden);
        is_page_shown
            && root.offset_width() > 0.0
            && root.closest("[aria-hidden=\"true\"]").is_none()
    }

    fn is_landing(&self) -> bool {
        let element = PageElement(self.root().clone().into());
        self.page.layouts.is_landing_for(Some(&element))
    }

    fn note_fit(&self) {
        let element = PageElement(self.root().clone().into());
        self.page.layouts.note_terminal_fit(Some(&element));
    }

    fn load_font(&self, font: &str) -> LocalBoxFuture<'static, ()> {
        let loading = page::document().map(|document| document.fonts().load(font));
        Box::pin(async move {
            if let Some(loading) = loading {
                // A font the page cannot load is drawn with the next one of its family list.
                let _ = JsFuture::from(loading).await;
            }
        })
    }

    fn new_search(&self) -> Box<dyn TerminalSearch> {
        Box::new(WebSearch(Weak::clone(&self.itself)))
    }

    fn warning_color(&self) -> String {
        let root = page::document().and_then(|document| document.document_element());
        root.map_or_else(String::new, |root| {
            computed(&root, "--kng-warning").trim().to_owned()
        })
    }

    fn draw_with_webgl(&self, on_lost: Box<dyn Fn()>) -> Option<Rc<dyn WebglAddon>> {
        self.on_webgl_lost.replace(Some(on_lost.into()));
        if let Err(error) = self.terminal.use_webgl(true) {
            tracing::debug!(%error, "a terminal draws without the graphics card");
            self.on_webgl_lost.take();
            return None;
        }
        Some(Rc::new(WebGraphics(Weak::clone(&self.itself))))
    }

    fn register(&self, session_id: Option<&str>) -> Registration {
        let Some(terminal) = self.itself.upgrade() else {
            return Registration::default();
        };
        let element = MountedTerminal::element(self);
        let listed = self.page.grids.register(terminal, session_id);
        let anchored = self.page.anchors.register(session_id, element);
        Registration::new(move || drop((listed, anchored)))
    }

    fn close(&self) {
        let listeners = self.listeners.take();
        drop(listeners);
        self.on_webgl_lost.take();
        if let Some(tip) = self.found_links.get().and_then(|links| links.tip.as_ref()) {
            tip.dispose();
        }
        self.terminal.close();
    }

    fn set_clipped(&self, is_clipped: bool) {
        self.style(
            self.root(),
            "overflow",
            if is_clipped { "hidden" } else { "" },
        );
    }

    fn set_screen_hidden(&self, is_hidden: bool) {
        self.style(
            self.terminal.screen(),
            "opacity",
            if is_hidden { "0" } else { "" },
        );
    }

    fn is_screen_hidden(&self) -> bool {
        let opacity = self.terminal.screen().style().get_property_value("opacity");
        opacity.is_ok_and(|opacity| opacity == "0")
    }

    fn set_screen_transform(&self, transform: &str) {
        self.style(self.terminal.screen(), "transform", transform);
    }

    fn mark_frame_hold(&self, is_held: bool) {
        let Some(host) = self.pane_host().map(BrowserElement) else {
            return;
        };
        if is_held {
            host.set_attribute(TERMINAL_FRAME_HOLD_ATTRIBUTE, "");
        } else {
            host.remove_attribute(TERMINAL_FRAME_HOLD_ATTRIBUTE);
        }
    }

    fn fade_in(&self, milliseconds: f64) {
        if !motion_reduced()
            && let Err(error) = fade_in(self.terminal.screen(), milliseconds)
        {
            tracing::error!(?error, "a terminal could not fade in");
        }
    }
}

/// `element.animate([{ opacity: 0 }, { opacity: 1 }], { duration, easing: 'ease-out' })`, which `web-sys` has
/// only as an unstable part.
fn fade_in(element: &HtmlElement, milliseconds: f64) -> Result<(), JsValue> {
    let object = |name: &str, value: JsValue| {
        let object = js_sys::Object::new();
        js_sys::Reflect::set(&object, &name.into(), &value).map(|_| object)
    };
    let (hidden, shown) = (object("opacity", 0.into())?, object("opacity", 1.into())?);
    let steps = js_sys::Array::of2(&hidden, &shown);
    let options = object("duration", milliseconds.into())?;
    js_sys::Reflect::set(&options, &"easing".into(), &"ease-out".into())?;
    let animate = js_sys::Reflect::get(element, &"animate".into())?;
    let animate: js_sys::Function = animate.dyn_into()?;
    animate.call2(element, &steps, &options).map(drop)
}

/// The search of a terminal's find bar.
struct WebSearch(Weak<WebTerminal>);

impl TerminalSearch for WebSearch {
    fn find(&self, query: &str, direction: FindDirection, decorations: &FindDecorations) {
        let Some(terminal) = self.0.upgrade() else {
            return;
        };
        let colors = || {
            Some(FindColors {
                found: read_color(&decorations.match_background)?,
                current: read_color(&decorations.active_match_background)?,
                current_edge: read_color(&decorations.active_match_border)?,
            })
        };
        let colors = colors();
        let colored = terminal
            .terminal
            .configure(|options| options.find_colors = colors);
        note(colored, "color what it found");
        terminal.is_searching.set(true);
        terminal
            .terminal
            .find(query, direction == FindDirection::Older);
    }

    fn dispose(self: Box<Self>) {
        if let Some(terminal) = self.0.upgrade() {
            terminal.is_searching.set(false);
            terminal.terminal.close_find();
        }
    }
}

/// The graphics card's part in a terminal.
struct WebGraphics(Weak<WebTerminal>);

impl WebglAddon for WebGraphics {
    fn clear_texture_atlas(&self) {
        if let Some(terminal) = self.0.upgrade() {
            note(terminal.terminal.refresh_font(), "draw its letters again");
        }
    }

    fn dispose(&self) {
        if let Some(terminal) = self.0.upgrade() {
            terminal.on_webgl_lost.take();
            note(
                terminal.terminal.use_webgl(false),
                "draw without the graphics card",
            );
        }
    }
}
