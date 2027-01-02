//! A pane's terminal from its first size to its last byte. `fixtures/record/terminal-pane.ts` says what each step
//! does, and its `FakeTerminal` is the one here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, TerminalCursorStyle};
use kangentic_ui_app::hooks::use_terminal::incoming_write_queue::OutputTerminal;
use kangentic_ui_app::hooks::use_terminal::page_terminal::{
    BufferPlace, PageTerminal, TerminalLook,
};
use kangentic_ui_app::hooks::use_terminal::pty_echo::TerminalGrid;
use kangentic_ui_app::hooks::use_terminal::{
    OpenTerminal, PageMenu, PaneLinks, ReloadOptions, TERMINAL_FRAME_HOLD_ATTRIBUTE,
    TerminalOptions, TerminalPane,
};
use kangentic_ui_app::terminal_page::{
    EarlierOutput, SavedPlaces, Scrollback, SessionLine, TerminalPage, TerminalPageParts,
};
use kangentic_ui_hooks::input::use_keybinding::{Keybinding, Shortcuts};
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::page::{Clock, Rect};
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_board::terminal::focused_terminals::FocusedTerminals;
use kangentic_ui_utils_board::terminal::terminal_anchor_registry::TerminalAnchors;
use kangentic_ui_utils_board::terminal::terminal_capture_registry::{
    ReadableTerminal, TerminalBuffer, TerminalLine, read_viewport_lines,
};
use kangentic_ui_utils_board::terminal::terminal_grid_registry::{
    ScrollRegion, TerminalGrids, TerminalTrace,
};
use kangentic_ui_utils_text::page::{Frames, Timers};
use kangentic_ui_utils_text::terminal::fit_addon::{CellSize, FitMeasurements, ScrollViewport};
use kangentic_ui_utils_text::terminal::parked_terminals::ParkedTerminals;
use kangentic_ui_utils_text::terminal::scroll_latency_probe::ScrollLatencyProbe;
use kangentic_ui_utils_text::terminal::terminal_clipboard::{
    Clipboard, ClipboardTerminal, UserInterrupts,
};
use kangentic_ui_utils_text::terminal::terminal_find::{
    FindDecorations, FindDirection, FindResults, TerminalFind, TerminalSearch,
};
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_utils_text::terminal::terminal_links::buffer_line_text::{CellPoint, CellRange};
use kangentic_ui_utils_text::terminal::terminal_links::link_gesture::LinkPress;
use kangentic_ui_utils_text::terminal::terminal_links::link_targets::TerminalLinkBrowser;
use kangentic_ui_utils_text::terminal::terminal_mount_registry::MountedTerminals;
use kangentic_ui_utils_text::terminal::terminal_webgl::{WebglAddon, WebglAttachments};
use kangentic_ui_window_manager::terminal::manager_resize_gate::{
    GateEvent, GatePage, GatePointer, ManagerResizeGate,
};
use serde_json::{Value, json};

use crate::fakes::FakeApp;
use crate::play::{FakeWindow, play, read};
use crate::terminal::FakePane;
use crate::{check, with_unhandled};

/// The page around the terminal.
struct Around {
    width: Cell<f64>,
    height: Cell<f64>,
    is_page_visible: Cell<bool>,
    is_hidden: Cell<bool>,
    is_hovered: Cell<bool>,
    is_measurable: Cell<bool>,
    has_webgl: Cell<bool>,
    /// `terminal` or `find`, or nothing the pane knows.
    active: RefCell<Option<String>>,
}

impl Default for Around {
    fn default() -> Self {
        Self {
            width: Cell::new(816.0),
            height: Cell::new(616.0),
            is_page_visible: Cell::new(true),
            is_hidden: Cell::new(false),
            is_hovered: Cell::new(true),
            is_measurable: Cell::new(true),
            has_webgl: Cell::new(true),
            active: RefCell::default(),
        }
    }
}

impl Around {
    fn lay(&self, fields: &Value) {
        for (name, value) in fields.as_object().unwrap() {
            let field = match name.as_str() {
                "isHidden" => &self.is_hidden,
                "isHovered" => &self.is_hovered,
                "isMeasurable" => &self.is_measurable,
                "hasWebgl" => &self.has_webgl,
                other => unreachable!("no field {other}"),
            };
            field.set(value == true);
        }
    }

    fn is_active(&self, what: &str) -> bool {
        self.active.borrow().as_deref() == Some(what)
    }
}

/// A terminal that writes down what it is told.
struct FakeTerminal {
    itself: std::rc::Weak<Self>,
    window: Rc<FakeWindow>,
    around: Rc<Around>,
    layouts: Rc<TerminalLayouts<FakePane>>,
    pane: std::rc::Weak<TerminalPane>,
    links: PaneLinks,
    grid: Cell<TerminalGrid>,
    font_size: Cell<f64>,
    line_height: Cell<f64>,
    place: Cell<BufferPlace>,
    text: RefCell<Vec<String>>,
    selection: RefCell<String>,
    is_gone: Cell<bool>,
    is_webgl: Rc<Cell<bool>>,
    /// What every WebGL renderer it had does when it loses the graphics card.
    losses: RefCell<Vec<Rc<dyn Fn()>>>,
    /// `terminal overflow`, `screen opacity` and the like.
    styles: RefCell<std::collections::BTreeMap<(&'static str, &'static str), String>>,
}

/// The first line of a buffer that was just switched to.
const fn top_of(is_alternate: bool) -> BufferPlace {
    BufferPlace {
        is_alternate,
        base_y: 0,
        viewport_y: 0,
        cursor_y: 0,
    }
}

fn look_line(look: &TerminalLook) -> Value {
    let cursor = match look.cursor_style {
        TerminalCursorStyle::Bar => "bar",
        TerminalCursorStyle::Underline => "underline",
        TerminalCursorStyle::Block => "block",
    };
    json!({
        "fontFamily": look.font_family,
        "fontSize": Number::new(look.font_size),
        "lineHeight": Number::new(look.line_height),
        "cursorStyle": cursor,
        "scrollback": look.scrollback,
        "theme": look.theme(),
    })
}

impl FakeTerminal {
    fn open(
        window: &Rc<FakeWindow>,
        around: &Rc<Around>,
        layouts: &Rc<TerminalLayouts<FakePane>>,
        open: OpenTerminal,
    ) -> Rc<Self> {
        window.note(json!(["new", look_line(&open.look)]));
        Rc::new_cyclic(|itself| Self {
            itself: itself.clone(),
            window: Rc::clone(window),
            around: Rc::clone(around),
            layouts: Rc::clone(layouts),
            pane: open.pane,
            links: open.links,
            grid: Cell::new(TerminalGrid { cols: 80, rows: 24 }),
            font_size: Cell::new(open.look.font_size),
            line_height: Cell::new(open.look.line_height),
            place: Cell::new(top_of(false)),
            text: RefCell::default(),
            selection: RefCell::default(),
            is_gone: Cell::default(),
            is_webgl: Rc::default(),
            losses: RefCell::default(),
            styles: RefCell::default(),
        })
    }

    fn note(&self, line: Value) {
        self.window.note(line);
    }

    fn style(&self, of: &'static str, property: &'static str) -> String {
        let styles = self.styles.borrow();
        styles.get(&(of, property)).cloned().unwrap_or_default()
    }

    fn set_style(&self, of: &'static str, property: &'static str, value: &str) {
        if self.style(of, property) != value {
            self.note(json!(["style", of, property, value]));
        }
        self.styles
            .borrow_mut()
            .insert((of, property), value.to_owned());
    }

    fn show(&self, is_alternate: bool) {
        if self.place.get().is_alternate != is_alternate {
            self.begin(is_alternate);
        }
    }

    fn begin(&self, is_alternate: bool) {
        self.place.set(top_of(is_alternate));
        if let Some(pane) = self.pane.upgrade() {
            pane.buffer_changed();
        }
    }

    fn tell_scroll(&self) {
        if let Some(pane) = self.pane.upgrade() {
            pane.scrolled();
        }
    }

    fn scroll_to(&self, line: usize) {
        let before = self.place.get();
        let place = BufferPlace {
            viewport_y: line.min(before.base_y),
            ..before
        };
        self.place.set(place);
        if place != before {
            self.tell_scroll();
        }
    }
}

impl OutputTerminal for FakeTerminal {
    fn write(&self, text: &str, done: Box<dyn FnOnce()>) {
        let length = js::length(text);
        let shown = if length > 60 {
            json!(length)
        } else {
            json!(text)
        };
        self.note(json!(["write", shown]));
        let terminal = self.itself.upgrade().unwrap();
        let enters = text.contains("\x1b[?1049h");
        let leaves = text.contains("\x1b[?1049l");
        let parsed = move || {
            if terminal.is_gone.get() {
                return;
            }
            if enters {
                terminal.show(true);
            }
            if leaves {
                terminal.show(false);
            }
            done();
        };
        self.window.set_timeout(1.0, Box::new(parsed));
    }
}

impl ClipboardTerminal for FakeTerminal {
    fn columns(&self) -> usize {
        self.grid.get().cols as usize
    }
    fn has_selection(&self) -> bool {
        !self.selection.borrow().is_empty()
    }
    fn selection(&self) -> String {
        self.selection.borrow().clone()
    }
    fn paste(&self, text: &str) {
        self.note(json!(["paste", text]));
    }
}

impl ReadableTerminal for FakeTerminal {
    fn columns(&self) -> usize {
        self.grid.get().cols as usize
    }
    fn rows(&self) -> usize {
        self.grid.get().rows as usize
    }
    fn buffer(&self) -> Option<TerminalBuffer> {
        let place = self.place.get();
        Some(TerminalBuffer {
            length: self.text.borrow().len(),
            viewport_row: place.viewport_y,
            is_alternate: place.is_alternate,
            cursor_row: place.cursor_y,
            cursor_column: 0,
            scroll_top: None,
            scroll_bottom: None,
        })
    }
    fn line(&self, row: usize, _columns: usize) -> Option<TerminalLine> {
        self.text.borrow().get(row).map(|text| TerminalLine {
            text: text.clone(),
            is_wrapped: false,
        })
    }
}

struct FakeWebgl {
    terminal: std::rc::Weak<FakeTerminal>,
    is_disposed: Cell<bool>,
}

impl WebglAddon for FakeWebgl {
    fn clear_texture_atlas(&self) {
        self.terminal
            .upgrade()
            .unwrap()
            .note(json!(["forgets glyphs"]));
    }
    fn dispose(&self) {
        let terminal = self.terminal.upgrade().unwrap();
        if !self.is_disposed.replace(true) {
            terminal.is_webgl.set(false);
            if !terminal.is_gone.get() {
                terminal.note(json!(["webgl", false]));
            }
        }
    }
}

struct FakeSearch(std::rc::Weak<FakeTerminal>);

impl TerminalSearch for FakeSearch {
    fn find(&self, query: &str, direction: FindDirection, decorations: &FindDecorations) {
        let direction = match direction {
            FindDirection::Older => "older",
            FindDirection::Newer => "newer",
        };
        let options = json!({ "decorations": decorations });
        self.0
            .upgrade()
            .unwrap()
            .note(json!(["finds", direction, query, options]));
    }
    fn dispose(self: Box<Self>) {
        let terminal = self.0.upgrade().unwrap();
        if !terminal.is_gone.get() {
            terminal.note(json!(["search ends"]));
        }
    }
}

impl PageTerminal for FakeTerminal {
    fn grid(&self) -> TerminalGrid {
        self.grid.get()
    }
    fn resize(&self, grid: TerminalGrid) {
        if self.grid.replace(grid) != grid {
            self.note(json!(["size", grid.cols, grid.rows]));
            if let Some(pane) = self.pane.upgrade() {
                pane.resized();
            }
        }
    }
    fn reset(&self) {
        self.note(json!(["reset"]));
        self.begin(false);
    }
    fn font_size(&self) -> f64 {
        self.font_size.get()
    }
    fn set_font_size(&self, size: f64) {
        self.font_size.set(size);
        self.note(json!(["fontSize", Number::new(size)]));
    }
    fn set_look(&self, look: &TerminalLook) {
        self.font_size.set(look.font_size);
        self.line_height.set(look.line_height);
        self.note(json!(["look", look_line(look)]));
    }
    fn set_scrollback(&self, lines: usize) {
        self.note(json!(["scrollback", lines]));
    }
    fn measure(&self) -> FitMeasurements {
        let size = self.font_size.get();
        let width = if self.is_webgl.get() {
            js::round(size * 0.6)
        } else {
            js::round(size * 0.6 * 4.0) / 4.0
        };
        let cell = CellSize {
            width,
            height: js::round(size * 1.2 * self.line_height.get()),
        };
        FitMeasurements {
            has_element: true,
            cell: self.around.is_measurable.get().then_some(cell),
            parent_width: self.around.width.get(),
            parent_height: self.around.height.get(),
            padding_vertical: (8.0, 8.0),
            padding_horizontal: (8.0, 8.0),
            viewport: Some(ScrollViewport {
                offset_width: 100.0,
                client_width: 92.0,
            }),
        }
    }
    fn place(&self) -> BufferPlace {
        self.place.get()
    }
    fn scroll_to_bottom(&self) {
        self.note(json!(["bottom"]));
        self.scroll_to(self.place.get().base_y);
    }
    fn scroll_to_line(&self, line: usize) {
        self.note(json!(["line", line]));
        self.scroll_to(line);
    }
    fn viewport_lines(&self) -> Vec<String> {
        read_viewport_lines(self).unwrap()
    }
    fn scroll_region(&self) -> ScrollRegion {
        unreachable!("only the trace reads it")
    }
    fn focus(&self) {
        self.note(json!(["focus"]));
    }
    fn select_all(&self) {
        self.note(json!(["selects all"]));
    }
    fn clear_selection(&self) {
        self.note(json!(["selects nothing"]));
    }
    fn element(&self) -> Option<web_sys::HtmlElement> {
        None
    }
    fn has_focus(&self) -> bool {
        self.around.is_active("terminal")
    }
    fn is_find_field_focused(&self) -> bool {
        self.around.is_active("find")
    }
    fn is_pointer_over(&self) -> bool {
        self.around.is_hovered.get()
    }
    fn pane_rect(&self) -> Rect {
        Rect::new(
            100.0,
            50.0,
            self.around.width.get(),
            self.around.height.get(),
        )
    }
    fn is_shown(&self) -> bool {
        self.around.is_page_visible.get()
            && self.around.width.get() > 0.0
            && !self.around.is_hidden.get()
    }
    fn is_landing(&self) -> bool {
        self.layouts.is_landing_for(Some(&FakePane::new(false)))
    }
    fn note_fit(&self) {
        self.layouts.note_terminal_fit(Some(&FakePane::new(false)));
    }
    fn load_font(&self, font: &str) -> LocalBoxFuture<'static, ()> {
        let loaded = self.window.call::<Value>("test.loadFont", &[json!(font)]);
        Box::pin(loaded.map(drop))
    }
    fn new_search(&self) -> Box<dyn TerminalSearch> {
        self.note(json!(["search", { "highlightLimit": 1000 }]));
        Box::new(FakeSearch(self.itself.clone()))
    }
    fn warning_color(&self) -> String {
        " #d9b83f".to_owned()
    }
    fn draw_with_webgl(&self, on_lost: Box<dyn Fn()>) -> Option<Rc<dyn WebglAddon>> {
        if !self.around.has_webgl.get() {
            return None;
        }
        self.is_webgl.set(true);
        self.note(json!(["webgl", true]));
        self.losses.borrow_mut().push(on_lost.into());
        Some(Rc::new(FakeWebgl {
            terminal: self.itself.clone(),
            is_disposed: Cell::new(false),
        }))
    }
    fn register(&self, _session_id: Option<&str>) -> Registration {
        Registration::default()
    }
    fn close(&self) {
        self.is_gone.set(true);
        self.note(json!(["gone"]));
    }

    fn set_clipped(&self, is_clipped: bool) {
        self.set_style(
            "terminal",
            "overflow",
            if is_clipped { "hidden" } else { "" },
        );
    }
    fn set_screen_hidden(&self, is_hidden: bool) {
        self.set_style("screen", "opacity", if is_hidden { "0" } else { "" });
    }
    fn is_screen_hidden(&self) -> bool {
        self.style("screen", "opacity") == "0"
    }
    fn set_screen_transform(&self, transform: &str) {
        self.set_style("screen", "transform", transform);
    }
    fn mark_frame_hold(&self, is_held: bool) {
        self.note(json!(["host", TERMINAL_FRAME_HOLD_ATTRIBUTE, is_held]));
    }
    fn fade_in(&self, milliseconds: f64) {
        let frames = json!([{ "opacity": 0 }, { "opacity": 1 }]);
        let how = json!({ "duration": Number::new(milliseconds), "easing": "ease-out" });
        self.note(json!(["fades", frames, how]));
    }
}

/// What the terminals of the window share, with the window for the rest of the app.
/// With a text it keeps that twice for the session, and gives only the end of it until it is asked for the whole. The whole
/// comes with the step `answer history`.
struct FakePage(Rc<FakeWindow>, Option<String>);

/// The text of a [`FakePage`] whose whole has to be answered.
const ANSWERED_LATER: &str = "late;";

impl SessionLine for FakePage {
    fn write(&self, session_id: &str, data: &str) {
        drop(
            self.0
                .call::<Value>("sessions.write", &[json!(session_id), json!(data)]),
        );
    }
    fn ack(&self, session_id: &str, length: usize) {
        drop(
            self.0
                .call::<Value>("sessions.ackData", &[json!(session_id), json!(length)]),
        );
    }
    fn on_data(&self, hear: Box<dyn Fn(&str, &str)>) -> Subscription {
        let hear = move |push: &Value| hear(push[0].as_str().unwrap(), push[1].as_str().unwrap());
        self.0.follow("sessions.onData", Rc::new(hear))
    }
    fn get_scrollback(&self, session_id: &str, is_whole: bool) -> Scrollback {
        if let Some(kept) = &self.1 {
            self.0.note(json!(["asks", { "whole": is_whole }]));
            let output = EarlierOutput {
                text: if is_whole {
                    kept.repeat(2)
                } else {
                    kept.clone()
                },
                is_cut: !is_whole,
            };
            if is_whole && kept == ANSWERED_LATER {
                let answer = self.0.call::<Value>("history", &[]);
                return Box::pin(answer.map(|answer| answer.map(|_| output)));
            }
            return Box::pin(ready(Ok(output)));
        }
        let answer = self
            .0
            .call::<Option<String>>("sessions.getScrollback", &[json!(session_id)]);
        // The line has an empty text where the original has nothing.
        Box::pin(answer.map(|answer| answer.map(|text| text.unwrap_or_default().into())))
    }
}

impl Clipboard for FakePage {
    fn write_text(&self, text: &str) {
        drop(self.0.call::<Value>("clipboard.writeText", &[json!(text)]));
    }
    fn read_text(&self) -> LocalBoxFuture<'static, Option<String>> {
        Box::pin(self.0.call("test.readText", &[]).map(Result::ok))
    }
    fn read_image(&self) -> LocalBoxFuture<'static, Option<String>> {
        let image = self.0.call::<Option<String>>("clipboard.readImage", &[]);
        Box::pin(image.map(|image| image.ok().flatten()))
    }
}

impl UserInterrupts for FakePage {
    fn note_user_interrupt(&self, session_id: &str) {
        self.0.note(json!(["interrupts", session_id]));
    }
    fn notify_user_interrupt(&self, session_id: &str) {
        drop(
            self.0
                .call::<Value>("sessions.notifyUserInterrupt", &[json!(session_id)]),
        );
    }
}

impl GatePage for FakePage {
    fn listen(&self, _event: GateEvent, _run: Box<dyn Fn(Option<GatePointer>)>) -> Subscription {
        Subscription::new(|| ())
    }
    fn resize_terminals(&self) {
        unreachable!("no window is dragged here")
    }
}

impl TerminalLinkBrowser for FakePage {
    fn open(&self, url: &str) {
        self.0.note(json!(["browser", url]));
    }
}

fn terminal_page(window: &Rc<FakeWindow>, kept: Option<&str>) -> TerminalPage {
    let fake = Rc::new(FakePage(Rc::clone(window), kept.map(str::to_owned)));
    let (timers, frames) = (
        Rc::clone(window) as Rc<dyn Timers>,
        Rc::clone(window) as Rc<dyn Frames>,
    );
    let trace = Rc::new(TerminalTrace::new(
        false,
        Rc::clone(window) as Rc<dyn Clock>,
    ));
    let failures = Rc::new(RendererFailures::new(String::new));
    let notes = Rc::clone(window);
    failures.set_sink(Some(Rc::new(move |failure| {
        let tags = failure.tags;
        notes.note(json!(["failure", tags.area, tags.op, failure.contexts]));
    })));
    let mounts = Rc::clone(window);
    TerminalPage::new(TerminalPageParts {
        platform: "win32".to_owned(),
        is_dev: false,
        line: Rc::clone(&fake) as _,
        clipboard: Rc::clone(&fake) as _,
        interrupts: Rc::clone(&fake) as _,
        probe: ScrollLatencyProbe::new(false, Rc::clone(&timers), Rc::clone(&frames)),
        spawn: Rc::clone(window) as _,
        microtasks: Rc::clone(window) as _,
        webgl: WebglAttachments::new(Rc::clone(&timers), Rc::clone(&trace), Rc::clone(&failures)),
        failures,
        faults: kangentic_ui_common::faults::Faults::default(),
        parked: Rc::new(ParkedTerminals::new(Rc::clone(&trace))),
        focused: Rc::new(FocusedTerminals::new(Rc::clone(&trace))),
        mounted: MountedTerminals::new(Rc::clone(window) as _, move |sessions| {
            drop(mounts.call::<Value>("sessions.setMounted", &[json!(sessions)]));
        }),
        captures: Rc::default(),
        grids: Rc::new(TerminalGrids::new(Rc::clone(&trace))),
        anchors: TerminalAnchors::default(),
        tip_slot: Rc::default(),
        last_focused: Rc::default(),
        typing: Rc::default(),
        saved_places: SavedPlaces::default(),
        transient_terminals: Cell::default(),
        layouts: TerminalLayouts::new(
            Rc::clone(&timers),
            frames,
            Rc::clone(&trace),
            Box::new(|| false),
        ),
        resize_gate: ManagerResizeGate::new(
            fake,
            Rc::clone(&timers),
            Rc::clone(window) as _,
            Rc::clone(&trace),
        ),
        trace,
        timers,
        path_for_file: Box::new(|_| unreachable!("nothing is dropped here")),
    })
}

fn options(window: &Rc<FakeWindow>, props: &Value) -> TerminalOptions {
    let (settles, asks) = (Rc::clone(window), Rc::clone(window));
    let may_take = props["may"].as_bool();
    TerminalOptions {
        session_id: match props.get("session") {
            Some(session) => read(session),
            None => Some("s1".to_owned()),
        },
        font_family: read(&props["family"]),
        font_size: props["size"].as_f64(),
        line_height: props["line"].as_f64(),
        cursor_style: read(&props["cursor"]),
        colors: read(&props["colors"]),
        shell_name: read(&props["shell"]),
        release_escape_when_pointer_outside: props["releases"] == true,
        paste_image_capability: read(&props["capability"]),
        on_scrollback_settled: (props["settles"] == true)
            .then(|| Rc::new(move || settles.note(json!(["settled"]))) as Rc<dyn Fn()>),
        may_take_arrival_focus: may_take.map(|may_take| {
            Rc::new(move |site, _element: Option<&web_sys::HtmlElement>| {
                // There is no element outside a browser. The original's pane gives one here.
                asks.note(json!(["may focus", site, true]));
                may_take
            }) as Rc<dyn Fn(_, Option<&web_sys::HtmlElement>) -> bool>
        }),
        link_browser: (props["browser"] == true)
            .then(|| Rc::new(FakePage(Rc::clone(window), None)) as Rc<dyn TerminalLinkBrowser>),
    }
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

fn line_number(value: Option<&Value>) -> usize {
    usize::try_from(value.map_or(0, |value| value.as_u64().unwrap())).unwrap()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

/// The fields of a key or a button that a step leaves out are not held.
fn modifiers(fields: &Value) -> kangentic_ui_utils_board::input::keybindings::ClickModifiers {
    kangentic_ui_utils_board::input::keybindings::ClickModifiers {
        ctrl_key: fields["ctrlKey"] == true,
        meta_key: fields["metaKey"] == true,
        alt_key: fields["altKey"] == true,
        shift_key: fields["shiftKey"] == true,
    }
}

fn plays(fixture: &str) {
    check(fixture, |case| {
        let (first, steps): (Value, Vec<Vec<Value>>) = (case.argument(0), case.argument(1));
        let lines = played(&first, &steps, None);
        lines
            .into_iter()
            .map(|step| step.into_iter().map(with_lines_of_0_74_0).collect())
            .collect::<Vec<Vec<_>>>()
    });
}

/// How many lines a terminal keeps, here and in 0.74.0. The terminal host keeps four times the output, so this is the one
/// wanted difference.
const LINES_KEPT: usize = 20_000;
const LINES_KEPT_BY_0_74_0: usize = 5_000;

fn with_lines_of_0_74_0(mut line: Value) -> Value {
    let lines = match line[0].as_str().unwrap_or_default() {
        "scrollback" => Some(&mut line[1]),
        "new" | "look" => line[1].get_mut("scrollback"),
        _ => None,
    };
    if let Some(lines) = lines.filter(|lines| **lines == LINES_KEPT) {
        *lines = LINES_KEPT_BY_0_74_0.into();
    }
    line
}

#[test]
fn a_terminal_keeps_as_many_lines_as_the_kept_output_has() {
    let steps = [vec![json!("mount")], vec![json!("init")]];
    let lines = played(&json!({}), &steps, None).concat();
    let new = lines.iter().find(|line| line[0] == "new").unwrap();
    assert_eq!(new[1]["scrollback"], LINES_KEPT);
}

/// What each step writes down. `kept` is for [`FakePage`].
fn played(first: &Value, steps: &[Vec<Value>], kept: Option<&str>) -> Vec<Vec<Value>> {
    let app = FakeApp::new();
    let window = &app.window;
    let frame = app.frame();
    frame.configs.set(|state| {
        let mut config = (*state.global_config).clone();
        let keys = ("terminal.reset".to_owned(), "Mod+Shift+K".to_owned());
        config.hotkey_overrides.extend([keys]);
        state.global_config = Shared::new(config);
    });
    let shortcuts = Shortcuts {
        config: frame.configs.clone(),
        rebind: Rc::default(),
        page: Rc::clone(window) as _,
        is_mac: false,
    };
    let page = terminal_page(window, kept);
    let around = Rc::<Around>::default();
    let trace = Rc::new(TerminalTrace::new(
        false,
        Rc::clone(window) as Rc<dyn Clock>,
    ));
    let layouts = TerminalLayouts::<FakePane>::new(
        Rc::clone(window) as _,
        Rc::clone(window) as _,
        trace,
        Box::new(|| false),
    );
    // The pane, and the key that resets it.
    let mounted = RefCell::new(None::<(Rc<TerminalPane>, Option<Keybinding>)>);
    let terminal = RefCell::new(None::<Rc<FakeTerminal>>);
    let listeners = RefCell::new(Vec::<Registration>::new());
    let given = || mounted.borrow().as_ref().unwrap().0.clone();
    let shown = || terminal.borrow().clone().unwrap();
    let draw = |props: &Value| {
        let pane = given();
        pane.update(options(window, props));
        let (handler, options) = pane.reset_shortcut();
        if let Some((_, Some(key))) = &*mounted.borrow() {
            key.update(handler, options);
        }
    };
    let lines = play(window, steps, |step, values| match step {
        "mount" => {
            let pane = TerminalPane::new(frame.clone(), page.clone());
            let key = Keybinding::new(shortcuts.clone(), "terminal.reset");
            mounted.replace(Some((pane, Some(key))));
            draw(first);
        }
        "init" => given().init(|open| {
            let new = FakeTerminal::open(window, &around, &layouts, open);
            terminal.replace(Some(Rc::clone(&new)));
            Some(new)
        }),
        "props" => {
            let mut props = first.clone();
            let new = values[0].as_object().unwrap().clone();
            props.as_object_mut().unwrap().extend(new);
            draw(&props);
        }
        "unmount" => {
            let key = mounted.borrow_mut().as_mut().unwrap().1.take();
            given().unmount();
            drop(key);
        }
        "fit" => given().fit(),
        "flush" => given().flush_resize(),
        "reload" => {
            let is = |name: &str| values.first().is_some_and(|options| options[name] == true);
            let mut options = ReloadOptions::default();
            options.skip_resize = is("skipResize");
            options.skip_focus = is("skipFocus");
            given().reload_scrollback(options);
        }
        "focuses" => given().focus(),
        "pastes" => {
            let took = given().paste(text(&values[0]));
            window.note(json!(["took", took]));
        }
        "suppress" => given().set_suppressed(values[0] == true),
        "state" => {
            let pane = given();
            let size = pane
                .dimensions()
                .map(|size| json!({ "cols": size.cols, "rows": size.rows }));
            window.note(json!([
                "state",
                pane.is_scrollback_pending(),
                size,
                pane.read_reach()
            ]));
        }
        "capture" => {
            let capture = page.captures.capture(Some("s1")).map(
                    |capture| json!({ "visibleLines": capture.visible_lines, "atBottom": capture.at_bottom }),
                );
            window.note(json!(["capture", capture]));
        }
        "find" => {
            let direction = match text(&values[1]) {
                "older" => FindDirection::Older,
                _ => FindDirection::Newer,
            };
            given().find(text(&values[0]), direction);
        }
        "clears" => given().clear(),
        "opens" => {
            let (opened, notes) = (given().open_history(), Rc::clone(window));
            let noted = opened.map(move |is| notes.note(json!(["opened", is])));
            kangentic_ui_utils_board::page::Spawn::spawn(&**window, Box::pin(noted));
        }
        "closes" => given().close_history(),
        "returns" => given().focus_terminal(),
        "listens" => {
            let (results, changes) = (Rc::clone(window), Rc::clone(window));
            let pane = given();
            listeners.replace(vec![
                    pane.on_results(Box::new(move |found| {
                        let found =
                            json!({ "resultIndex": found.result_index, "resultCount": found.result_count });
                        results.note(json!(["results", found]));
                    })),
                    pane.on_buffer_change(Box::new(move || changes.note(json!(["changed"])))),
                ]);
        }
        "leaves" => drop(listeners.take()),
        "results" => given().found(FindResults {
            result_index: read(&values[0]),
            result_count: read(&values[1]),
        }),
        "data" => window.push("sessions.onData", &json!(values)),
        "resized" => app.push("sessions.onPtyResized", values),
        "parked" => page.parked.sync(values.iter().map(read).collect()),
        "watched" => page.focused.sync(&values.iter().map(read).collect()),
        "landing" => layouts.run_layout_change(Some(&FakePane::new(true)), || ()),
        "page" => {
            let menu = PageMenu::ALL
                .into_iter()
                .find(|menu| menu.event() == text(&values[0]))
                .unwrap();
            let place = values.get(1).map(|x| (number(x), number(&values[2])));
            given().menu_used(menu, place);
        }
        "box" => {
            around.width.set(number(&values[0]));
            around.height.set(number(&values[1]));
        }
        "around" => around.lay(&values[0]),
        "outOfSight" => app.is_out_of_sight.set(values[0] == true),
        "visible" => around.is_page_visible.set(values[0] == "visible"),
        "active" => drop(around.active.replace(read(&values[0]))),
        "scroll" => {
            let terminal = shown();
            terminal.place.set(BufferPlace {
                is_alternate: terminal.place.get().is_alternate,
                base_y: line_number(Some(&values[0])),
                viewport_y: line_number(Some(&values[1])),
                cursor_y: line_number(values.get(2)),
            });
            terminal.tell_scroll();
        }
        "type" => given().typed(text(&values[0])),
        "selection" => drop(shown().selection.replace(text(&values[0]).to_owned())),
        "key" => {
            let answer = given().key_pressed(
                &kangentic_ui_utils_text::terminal::terminal_clipboard::TerminalKeyEvent {
                    key: text(&values[0]["key"]).to_owned(),
                    is_down: true,
                    modifiers: modifiers(&values[0]),
                },
            );
            if answer.stop_propagation {
                window.note(json!(["stopped"]));
            }
            window.note(json!(["takes", answer.to_terminal]));
        }
        "windowKey" => app.key(&values[0]),
        "hover" => {
            let program = shown().links.program.clone();
            match values[0].as_str() {
                Some(url) => program.hover(
                    0.0,
                    url,
                    CellRange {
                        start: CellPoint { x: 1, y: 1 },
                        end: CellPoint { x: 4, y: 1 },
                    },
                ),
                None => program.leave(),
            }
        }
        "press" => {
            let terminal = shown();
            terminal.links.gesture.pressed(&LinkPress {
                button: 0,
                modifiers: modifiers(&values[0]),
                client_x: 0.0,
                client_y: 0.0,
                held_keyboard: PageTerminal::has_focus(&*terminal),
            });
        }
        "move" => shown()
            .links
            .gesture
            .pointer_moved(number(&values[0]), number(&values[1])),
        "release" => {
            let links = shown().links.clone();
            links.gesture.released();
            let fields = values.get(1).cloned().unwrap_or_default();
            links
                .program
                .activate(&modifiers(&fields), text(&values[0]));
        }
        "loses" => {
            let losses = shown().losses.borrow().clone();
            losses.iter().for_each(|lost| lost());
        }
        other => unreachable!("no step {other}"),
    });
    with_unhandled(lines)
}

/// A session whose output is longer than what a terminal opens with.
fn with_a_long_output(steps: &[Value]) -> Vec<Value> {
    with_output(steps, "end;")
}

fn with_output(steps: &[Value], kept: &str) -> Vec<Value> {
    let open = json!([["mount"], ["init"], ["answer", "sessions.resize", { "colsChanged": false }], ["wait", 100]]);
    told(&[open.as_array().unwrap(), steps].concat(), kept)
}

/// What a pane asks for and does to its terminal in all of these steps.
fn told(steps: &[Value], kept: &str) -> Vec<Value> {
    let steps: Vec<Vec<Value>> = steps.iter().map(read).collect();
    let told = [
        "asks", "write", "reset", "line", "bottom", "finds", "changed",
    ];
    let lines = played(&json!({}), &steps, Some(kept));
    let lines = lines
        .into_iter()
        .flatten()
        .filter(|line| told.contains(&text(&line[0])));
    // The colors of a search are not the subject here.
    lines
        .map(|mut line| {
            line.as_array_mut().unwrap().truncate(3);
            line
        })
        .collect()
}

/// What a pane writes that takes all of the output in behind its picture.
const ALL_OF_IT: &str = "\x1bc\x1b[?2026hend;end;\x1b[?2026l";

fn opened() -> Vec<Value> {
    vec![
        json!(["asks", { "whole": false }]),
        json!(["write", "end;"]),
        json!(["bottom"]),
    ]
}

#[test]
fn a_long_output_comes_whole_once_the_user_scrolls_up_to_it() {
    let up = with_a_long_output(&[
        json!(["scroll", 4000, 2000]),
        json!(["scroll", 4000, 150]),
        json!(["wait", 100]),
        // There is no more, so nothing is asked again.
        json!(["scroll", 9000, 10]),
        json!(["wait", 100]),
    ]);
    let whole = [
        json!(["asks", { "whole": true }]),
        json!(["write", ALL_OF_IT]),
        json!(["line", 150]),
    ];
    assert_eq!(up, [opened(), whole.to_vec()].concat());
}

#[test]
fn what_is_marked_stays_marked_while_the_user_scrolls_up() {
    let marked = with_a_long_output(&[
        json!(["selection", "a word"]),
        json!(["scroll", 4000, 100]),
        json!(["wait", 100]),
    ]);
    assert_eq!(marked, opened());
}

#[test]
fn a_terminal_with_another_size_keeps_the_lines_it_has() {
    let resized = with_a_long_output(&[
        json!(["scroll", 4000, 4000]),
        json!(["box", 600, 400]),
        json!(["fit"]),
        json!(["scroll", 4000, 100]),
        json!(["wait", 10]),
    ]);
    assert!(
        !resized.contains(&json!(["asks", { "whole": true }])),
        "{resized:?}"
    );
}

/// What a pane does from when it asks for all of the output, which the steps answer.
fn from_the_question(steps: &[Value]) -> Vec<Value> {
    let mut lines = with_output(steps, ANSWERED_LATER);
    let asked = json!(["asks", { "whole": true }]);
    let at = lines.iter().position(|line| *line == asked).unwrap();
    lines.split_off(at + 1)
}

const ALL_OF_THE_LATE: &str = "\x1bc\x1b[?2026hlate;late;\x1b[?2026l";

fn answer_history() -> Value {
    json!(["answer", "history", null])
}

/// Another window or a phone gave the program its size, so the process with the terminals has only its parsed screen.
#[test]
fn a_program_with_another_size_leaves_the_terminal_its_lines() {
    let asks = |lines: &[Value]| lines.contains(&json!(["asks", { "whole": true }]));
    let answer = json!(["answer", "sessions.resize", { "colsChanged": false }]);
    let opening = [
        json!(["mount"]),
        json!(["init"]),
        answer,
        json!(["wait", 100]),
    ];
    let steps: Vec<_> = opening
        .iter()
        .chain([&json!(["state"])])
        .map(read)
        .collect();
    let state = played(&json!({}), &steps, Some("end;"))
        .concat()
        .pop()
        .unwrap();
    let own = state[2]["cols"].as_u64().unwrap();
    let resized = |cols: u64| json!(["resized", "s1", cols, state[2]["rows"], "mobile"]);
    let up = [json!(["scroll", 4000, 100]), json!(["wait", 10])];
    let after = |cols: u64| with_a_long_output(&[&[resized(cols)], &up[..]].concat());
    assert!(asks(&after(own)), "it is the terminal's own size");
    assert!(!asks(&after(own - 1)));

    // The size comes while the first output is under way.
    let steps = [&opening[..2], &[resized(own - 1)], &opening[2..], &up[..]].concat();
    assert!(!asks(&told(&steps, "end;")));
}

#[test]
fn output_goes_on_while_the_rest_is_under_way_and_waits_only_while_it_is_written() {
    let lines = from_the_question(&[
        json!(["scroll", 4000, 100]),
        json!(["data", "s1", "before"]),
        json!(["wait", 10]),
        // Two lines more, and the view stays at its own.
        json!(["scroll", 4002, 100]),
        answer_history(),
        json!(["data", "s1", "after"]),
        json!(["wait", 100]),
    ]);
    let expected = [
        json!(["write", "before"]),
        json!(["write", ALL_OF_THE_LATE]),
        json!(["line", 100]),
        json!(["write", "after"]),
    ];
    assert_eq!(lines, expected);
}

#[test]
fn a_rest_that_does_not_come_leaves_the_terminal_as_it_is() {
    let lines = from_the_question(&[
        json!(["scroll", 4000, 4000]),
        json!(["listens"]),
        json!(["find", "word", "older"]),
        json!(["data", "s1", "more"]),
        json!(["fail", "history", "gone"]),
        json!(["wait", 100]),
        json!(["data", "s1", "later"]),
        json!(["wait", 100]),
    ]);
    // One search for one press of Enter.
    assert_eq!(
        lines,
        [
            json!(["finds", "older", "word"]),
            json!(["write", "more"]),
            json!(["write", "later"]),
        ]
    );
}

#[test]
fn a_rest_that_hangs_is_asked_for_once_more_and_then_searched() {
    let lines = from_the_question(&[
        json!(["scroll", 4000, 4000]),
        json!(["find", "word", "older"]),
        json!(["wait", 5001]),
        // The first answer comes after all, and is of no use any more.
        answer_history(),
        answer_history(),
        json!(["wait", 100]),
    ]);
    let finds = json!(["finds", "older", "word"]);
    assert_eq!(
        lines,
        [
            finds.clone(),
            json!(["asks", { "whole": true }]),
            json!(["write", ALL_OF_THE_LATE]),
            json!(["bottom"]),
            finds,
        ]
    );
}

#[test]
fn a_search_that_was_cleared_does_not_run_again_when_the_rest_comes() {
    let lines = from_the_question(&[
        json!(["find", "word", "older"]),
        json!(["clears"]),
        answer_history(),
        json!(["wait", 100]),
    ]);
    assert_eq!(
        lines,
        [
            json!(["finds", "older", "word"]),
            json!(["write", ALL_OF_THE_LATE]),
            json!(["bottom"]),
        ]
    );
}

/// The kept output would be written over the screen of a program that has one of its own, and over the conversation
/// that its agent shows once it has left that screen.
#[test]
fn a_full_screen_program_and_a_whole_conversation_are_not_written_over() {
    let asks = json!(["asks", { "whole": true }]);
    let searched = [
        json!(["scroll", 4000, 100]),
        json!(["listens"]),
        json!(["find", "word", "older"]),
        json!(["wait", 100]),
    ];
    let takes_the_screen = [json!(["data", "s1", "\u{1b}[?1049h"]), json!(["wait", 1])];
    let gives_it_back = [json!(["data", "s1", "\u{1b}[?1049l"]), json!(["wait", 1])];

    let own_screen = with_a_long_output(&[&takes_the_screen[..], &searched].concat());
    assert!(!own_screen.contains(&asks), "{own_screen:?}");

    let conversation = [
        json!(["opens"]),
        json!(["answer", "sessions.openHistoryView", "opened"]),
    ];
    let steps = [
        &takes_the_screen[..],
        &conversation,
        &gives_it_back,
        &searched,
    ]
    .concat();
    let shown = with_a_long_output(&steps);
    assert!(!shown.contains(&asks), "{shown:?}");

    // Without a conversation the program's own output is there again, and the rest of it is asked for.
    let steps = [&takes_the_screen[..], &gives_it_back, &searched].concat();
    let back = with_a_long_output(&steps);
    assert!(back.contains(&asks), "{back:?}");
}

/// What a terminal says of its place while it is written is of no use.
#[test]
fn a_place_is_kept_when_the_terminal_goes_while_all_of_it_is_written() {
    let steps = [
        json!(["scroll", 4000, 100]),
        answer_history(),
        json!(["scroll", 7, 7]),
        json!(["unmount"]),
        json!(["mount"]),
        json!(["init"]),
        json!(["scroll", 5000, 5000]),
        json!(["answer", "sessions.resize", { "colsChanged": false }]),
        json!(["wait", 100]),
    ];
    let lines = from_the_question(&steps);
    assert_eq!(lines.last(), Some(&json!(["line", 1100])), "{lines:?}");
}

/// The size is another one by then, so the lines are counted from the end as before.
#[test]
fn a_place_in_a_part_of_the_output_is_counted_from_the_end_after_another_size_too() {
    let lines = with_a_long_output(&[
        json!(["box", 600, 400]),
        json!(["fit"]),
        json!(["scroll", 4000, 3000]),
        json!(["unmount"]),
        json!(["mount"]),
        json!(["init"]),
        json!(["scroll", 5000, 5000]),
        json!(["answer", "sessions.resize", { "colsChanged": false }]),
        json!(["wait", 100]),
    ]);
    assert_eq!(lines.last(), Some(&json!(["line", 4000])), "{lines:?}");
    assert!(!lines.contains(&json!(["asks", { "whole": true }])));
}

/// The bar opens over what the user has marked, and nothing is searched yet.
#[test]
fn a_find_bar_that_opens_leaves_what_is_marked() {
    let marked = with_a_long_output(&[
        json!(["selection", "a word"]),
        json!(["listens"]),
        json!(["wait", 100]),
    ]);
    assert_eq!(marked, opened());
}

#[test]
fn a_terminal_that_is_written_anew_below_a_find_bar_gets_all_again() {
    let lines = with_a_long_output(&[
        json!(["listens"]),
        json!(["wait", 100]),
        json!(["reload", { "skipResize": true }]),
        json!(["wait", 100]),
    ]);
    let asked: Vec<_> = lines.iter().filter(|line| line[0] == "asks").collect();
    let wholes: Vec<_> = asked.iter().map(|line| line[1]["whole"] == true).collect();
    assert_eq!(wholes, [false, true, false, true]);
}

#[test]
fn a_search_looks_through_all_of_a_long_output() {
    let found = with_a_long_output(&[
        json!(["scroll", 4000, 4000]),
        json!(["listens"]),
        json!(["find", "word", "older"]),
        json!(["wait", 100]),
        json!(["find", "word", "older"]),
    ]);
    let finds = json!(["finds", "older", "word"]);
    let whole = [
        json!(["asks", { "whole": true }]),
        json!(["write", ALL_OF_IT]),
        finds.clone(),
        json!(["bottom"]),
        finds.clone(),
        json!(["changed"]),
        finds,
    ];
    assert_eq!(found, [opened(), whole.to_vec()].concat());
}

#[test]
fn a_place_far_up_is_found_again_in_all_of_the_output() {
    let again = [
        json!(["unmount"]),
        json!(["mount"]),
        json!(["init"]),
        json!(["answer", "sessions.resize", { "colsChanged": false }]),
        json!(["wait", 100]),
    ];
    let mut steps = vec![
        json!(["scroll", 4000, 100]),
        json!(["wait", 100]),
        json!(["scroll", 9000, 30]),
    ];
    // The size that the graphics card brought is asked for too.
    steps.push(json!(["answer", "sessions.resize", { "colsChanged": false }]));
    steps.extend(again.clone());
    let far_up = with_a_long_output(&steps);
    let back = [
        json!(["asks", { "whole": true }]),
        json!(["write", "end;end;"]),
        json!(["line", 30]),
    ];
    assert!(far_up.ends_with(&back), "{far_up:?}");

    // A place in the end of it is counted from the end.
    let steps = [vec![json!(["scroll", 4000, 3000])], again.to_vec()].concat();
    let near = with_a_long_output(&steps);
    assert_eq!(
        near[3..],
        [
            json!(["asks", { "whole": false }]),
            json!(["write", "end;"]),
            json!(["line", 0])
        ]
    );
}

#[test]
fn the_first_screen_is_written() {
    plays("terminal-mount");
}

#[test]
fn a_screen_that_does_not_come_is_given_up() {
    plays("terminal-watchdog");
}

#[test]
fn a_terminal_has_its_size() {
    plays("terminal-size");
}

#[test]
fn a_frame_is_held_while_the_layout_moves() {
    plays("terminal-frame-hold");
}

#[test]
fn a_program_takes_other_sizes() {
    plays("terminal-echo");
}

#[test]
fn a_screen_is_written_again() {
    plays("terminal-reload");
}

#[test]
fn a_terminal_takes_another_look() {
    plays("terminal-look");
}

#[test]
fn a_terminal_hears_the_user() {
    plays("terminal-input");
}

#[test]
fn a_terminal_is_searched() {
    plays("terminal-history");
}
