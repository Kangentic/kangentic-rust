//! In place of the terminal, which another crate has: a text field that says what its pane asks of it. It is what
//! `fixtures/stand-ins/` is for the original.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_ui_common::page::{self, Timeout};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_terminal::open::{
    FileDrop, TerminalControl, TerminalHandle, TerminalOptions, TerminalRefit, UsedTerminal,
};
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_text::terminal::terminal_find::{
    FindDirection, FindResults, TerminalBufferReach, TerminalFind,
};
use serde_json::{Value, json};
use web_sys::HtmlElement;

use super::board::main_process::MainProcess;
use super::board::read;

const REPLAY_MS: i32 = 50;

/// A call and its number.
type Numbered<Call> = (usize, Rc<Call>);

/// Some calls by number, of which each can leave.
pub(super) struct Calls<Call: ?Sized> {
    all: Rc<RefCell<Vec<Numbered<Call>>>>,
    last: Cell<usize>,
}

impl<Call: ?Sized> Default for Calls<Call> {
    fn default() -> Self {
        Self {
            all: Rc::default(),
            last: Cell::new(0),
        }
    }
}

impl<Call: ?Sized + 'static> Calls<Call> {
    /// Drop what comes back to leave.
    pub(super) fn add(&self, call: Rc<Call>) -> impl FnOnce() + 'static {
        let number = self.last.get() + 1;
        self.last.set(number);
        self.all.borrow_mut().push((number, call));
        let all = Rc::downgrade(&self.all);
        move || {
            let gone = all.upgrade().map(|all| {
                let mut all = all.borrow_mut();
                let place = all.iter().position(|(known, _)| *known == number);
                place.map(|place| all.remove(place))
            });
            drop(gone);
        }
    }

    pub(super) fn now(&self) -> Vec<Rc<Call>> {
        self.all
            .borrow()
            .iter()
            .map(|(_, call)| Rc::clone(call))
            .collect()
    }
}

/// What a walk sets, and what hears of it: `TerminalPlay` of `useTerminal.ts`.
#[derive(Default)]
pub struct TerminalPlay {
    main: Rc<MainProcess>,
    state: RefCell<Value>,
    on_settle: Calls<dyn Fn()>,
    on_results: Calls<dyn Fn(FindResults)>,
    on_buffer: Calls<dyn Fn()>,
    on_resize_settled: Calls<dyn Fn()>,
}

impl TerminalPlay {
    pub fn new(main: Rc<MainProcess>, state: Value) -> Self {
        Self {
            main,
            state: RefCell::new(state),
            ..Self::default()
        }
    }

    pub fn hear(&self, what: Value) {
        self.main.tell("terminal", what);
    }

    fn is(&self, name: &str) -> bool {
        self.state.borrow()[name] == json!(true)
    }

    pub fn may_focus(&self) -> bool {
        self.state.borrow()["mayFocus"] != json!(false)
    }

    fn reach(&self) -> TerminalBufferReach {
        let reach = self.state.borrow()["reach"].clone();
        TerminalBufferReach {
            alternate: reach["alternate"] == json!(true),
            lines: reach["lines"]
                .as_u64()
                .map_or(0, |lines| lines.try_into().unwrap_or(0)),
        }
    }

    fn results(&self, query: &str) -> Option<FindResults> {
        self.state.borrow()["finds"].get(query).map(read)
    }

    /// `terminal` of a walk's `set`.
    pub fn set(&self, news: &Value) {
        for (name, value) in news.as_object().into_iter().flatten() {
            match name.as_str() {
                "settle" => self.on_settle.now().iter().for_each(|call| call()),
                "resizeSettled" => self.on_resize_settled.now().iter().for_each(|call| call()),
                "results" => {
                    let results: FindResults = read(value);
                    self.on_results.now().iter().for_each(|call| call(results));
                }
                _ => {
                    self.state.borrow_mut()[name.as_str()] = value.clone();
                    if name == "reach" {
                        self.on_buffer.now().iter().for_each(|call| call());
                    }
                }
            }
        }
    }
}

struct Played {
    play: Rc<TerminalPlay>,
    screens: Screens,
    latest: Rc<RefCell<TerminalOptions>>,
    field: Rc<RefCell<Option<HtmlElement>>>,
    is_pending: Rc<Cell<bool>>,
    suppressed: Cell<Option<bool>>,
    settles: RefCell<Option<(Subscription, Option<Timeout>)>>,
}

fn focus_field(play: &TerminalPlay, field: &RefCell<Option<HtmlElement>>) {
    play.hear(json!(["focus"]));
    if let Some(field) = &*field.borrow() {
        page::focus(field);
    }
}

fn text_field() -> Option<HtmlElement> {
    use wasm_bindgen::JsCast;
    let field = page::document()?.create_element("textarea").ok()?;
    // Fails only for a name no attribute can have.
    let _ = field.set_attribute("data-testid", "terminal-field");
    let _ = field.set_attribute("style", "width: 100%; height: 100%; display: block;");
    field.dyn_into().ok()
}

impl TerminalControl for Played {
    fn init(&self, pane: &HtmlElement) {
        let options = self.latest.borrow().clone();
        let images = options.paste_image_capability;
        self.play.hear(json!([
            "init",
            options.session_id,
            options.font_family,
            options.font_size,
            options.line_height,
            options.cursor_style,
            options.shell_name,
            options.release_escape_when_pointer_outside,
            images.and_then(|images| images.pasted_image_reference_template),
            options.link_browser.is_some(),
        ]));
        if let Some(before) = self.field.take() {
            before.remove();
        }
        let field = text_field();
        if let Some(field) = &field {
            // Fails only for a pane inside its own field.
            let _ = pane.append_child(field);
        }
        self.field.replace(field);
        self.is_pending.set(true);
        let settle: Rc<dyn Fn()> = Rc::new({
            let (is_pending, latest, screens) = (
                Rc::clone(&self.is_pending),
                Rc::clone(&self.latest),
                self.screens.clone(),
            );
            move || {
                if !is_pending.replace(false) {
                    return;
                }
                let on_settled = latest.borrow().on_scrollback_settled;
                if let Some(on_settled) = on_settled {
                    let _screens = screens.enter();
                    on_settled.call(());
                }
            }
        });
        let heard = Subscription::new(self.play.on_settle.add(Rc::clone(&settle)));
        let timer = if self.play.is("holdReplay") {
            None
        } else {
            Timeout::new(REPLAY_MS, move || settle())
        };
        drop(self.settles.replace(Some((heard, timer))));
    }

    fn fit(&self) {
        self.play.hear(json!(["fit"]));
    }

    fn flush_resize(&self) {
        self.play.hear(json!(["flush"]));
    }

    fn focus(&self) {
        focus_field(&self.play, &self.field);
    }

    fn paste(&self, text: &str) -> bool {
        self.play.hear(json!(["paste", text]));
        true
    }

    fn reload_scrollback(&self, skip_resize: bool) {
        self.play.hear(json!(["reload", skip_resize]));
    }

    fn is_scrollback_pending(&self) -> bool {
        self.is_pending.get()
    }

    fn suppress_data(&self, suppress: bool) {
        if self.suppressed.replace(Some(suppress)) != Some(suppress) {
            self.play.hear(json!(["suppress", suppress]));
        }
    }

    fn find(&self) -> Rc<dyn TerminalFind> {
        Rc::new(PlayedFind {
            play: Rc::clone(&self.play),
            field: Rc::clone(&self.field),
        })
    }
}

struct PlayedFind {
    play: Rc<TerminalPlay>,
    field: Rc<RefCell<Option<HtmlElement>>>,
}

impl TerminalFind for PlayedFind {
    fn find(&self, query: &str, direction: FindDirection) {
        self.play.hear(json!(["find", query, direction]));
        if let Some(results) = self.play.results(query) {
            self.play
                .on_results
                .now()
                .iter()
                .for_each(|call| call(results));
        }
    }

    fn clear(&self) {
        self.play.hear(json!(["clear"]));
    }

    fn focus_terminal(&self) {
        focus_field(&self.play, &self.field);
    }

    fn read_reach(&self) -> TerminalBufferReach {
        self.play.reach()
    }

    fn open_history(&self) -> LocalBoxFuture<'static, bool> {
        self.play.hear(json!(["openHistory"]));
        let answer = self
            .play
            .main
            .answer::<bool>("terminal.openHistory", json!([]));
        Box::pin(async move {
            match answer {
                Some(answer) => answer.await.unwrap_or(false),
                None => false,
            }
        })
    }

    fn close_history(&self) {
        self.play.hear(json!(["closeHistory"]));
    }

    fn on_results(&self, listener: Box<dyn Fn(FindResults)>) -> Registration {
        Registration::new(self.play.on_results.add(Rc::from(listener)))
    }

    fn on_buffer_change(&self, listener: Box<dyn Fn()>) -> Registration {
        Registration::new(self.play.on_buffer.add(Rc::from(listener)))
    }
}

/// What another terminal has to be built for when it changes.
pub(super) fn shape_of(options: &TerminalOptions) -> Value {
    json!([
        options.session_id,
        options.font_family,
        options.font_size,
        options.line_height,
        options.cursor_style,
        options.colors,
        options.shell_name,
        options.release_escape_when_pointer_outside,
    ])
}

/// Another number for each other shape.
pub(super) fn use_made_with(shape: Value) -> u64 {
    let made = use_hook(|| Rc::new(RefCell::new((shape.clone(), 0_u64))));
    let mut made = made.borrow_mut();
    if made.0 != shape {
        *made = (shape, made.1 + 1);
    }
    made.1
}

/// `useTerminal`
pub fn use_played_terminal(play: &Rc<TerminalPlay>, options: TerminalOptions) -> UsedTerminal {
    let made_with = use_made_with(shape_of(&options));
    let latest = use_hook(|| Rc::new(RefCell::new(options.clone())));
    latest.replace(options);
    let terminal = use_hook(|| {
        TerminalHandle::new(Played {
            play: Rc::clone(play),
            screens: Screens::here(),
            latest,
            field: Rc::default(),
            is_pending: Rc::default(),
            suppressed: Cell::new(None),
            settles: RefCell::default(),
        })
    });
    UsedTerminal {
        terminal,
        made_with,
    }
}

/// `useTerminalRefit`
pub fn use_played_refit(play: &Rc<TerminalPlay>, refit: &TerminalRefit) {
    let on_settled = refit.on_deferred_resize_settled;
    let screens = Screens::here();
    let how = (
        refit.enabled,
        refit.defer_container_resize,
        refit.immediate_panel_resize,
    );
    let play = Rc::clone(play);
    use_effect_on(how, move |(enabled, deferred, immediate)| {
        play.hear(json!(["refit", enabled, deferred, immediate]));
        Subscription::new(play.on_resize_settled.add(Rc::new(move || {
            if let Some(on_settled) = on_settled {
                let _screens = screens.enter();
                on_settled.call(());
            }
        })))
    });
}

/// `useTerminalFileDrop`
pub fn use_played_file_drop(
    play: &Rc<TerminalPlay>,
    session_id: &str,
    shell_name: Option<String>,
    template: Option<String>,
) -> FileDrop {
    let hears = Rc::clone(play);
    use_effect_on(
        (session_id.to_owned(), shell_name, template),
        move |(session_id, shell_name, template)| {
            hears.hear(json!(["takes files", session_id, shell_name, template]));
        },
    );
    FileDrop {
        file_drag_active: play.is("fileDrag"),
        hovering_overlay: false,
        handle_overlay_drag_enter: use_callback(|_| {}),
        handle_overlay_drag_leave: use_callback(|_| {}),
        handle_overlay_drag_over: use_callback(|_| {}),
        handle_overlay_drop: use_callback(|_| {}),
    }
}
