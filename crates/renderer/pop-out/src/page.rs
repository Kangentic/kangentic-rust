//! The page of a window, outside its components: its title, its address, its keys and how it was opened.

use std::cell::RefCell;

use kangentic_shared_types::PopOutAdoption;
use kangentic_window_api::window_start::WindowStart;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;
use web_sys::KeyboardEvent;

use kangentic_ui_stores_board::Subscription;

pub trait PopOutPage {
    /// What this window was opened with, or became since.
    fn window_start(&self) -> WindowStart;
    /// An open took this window, which was built ahead of it. See [`WindowStart::adopt`].
    fn adopt(&self, adoption: &PopOutAdoption);
    /// `location.hash`, with its `#`.
    fn address_hash(&self) -> String;
    fn set_title(&self, title: &str);
    /// Calls `listener` for each key pressed anywhere, after whatever has the focus had it.
    fn on_key_down(&self, listener: HearKey) -> Subscription;
    /// Calls `listener` when this window is about to close.
    fn on_before_unload(&self, listener: Box<dyn Fn()>) -> Subscription;
    /// Whether any `[data-window-layer-root]` holds an element, which is a window over this one's surface.
    fn has_window_in_a_layer(&self) -> bool;
}

/// Hears a key.
pub type HearKey = Box<dyn Fn(&dyn KeyPress)>;

/// A key that was pressed.
pub trait KeyPress {
    /// `KeyboardEvent.key`
    fn key(&self) -> String;
    /// `KeyboardEvent.repeat`: it is held down, and was heard before.
    fn is_repeat(&self) -> bool;
    /// `escapeOwnedElsewhere`
    fn is_escape_owned_elsewhere(&self) -> bool;
}

/// The page in a browser.
pub struct BrowserPage {
    start: RefCell<WindowStart>,
    is_escape_owned_elsewhere: fn(&KeyboardEvent) -> bool,
}

impl BrowserPage {
    /// `is_escape_owned_elsewhere` asks the function of that name in `ui-utils-board` about the page.
    #[must_use]
    pub fn new(start: WindowStart, is_escape_owned_elsewhere: fn(&KeyboardEvent) -> bool) -> Self {
        Self {
            start: RefCell::new(start),
            is_escape_owned_elsewhere,
        }
    }
}

struct BrowserKeyPress<'a> {
    event: &'a KeyboardEvent,
    is_escape_owned_elsewhere: fn(&KeyboardEvent) -> bool,
}

impl KeyPress for BrowserKeyPress<'_> {
    fn key(&self) -> String {
        self.event.key()
    }

    fn is_repeat(&self) -> bool {
        self.event.repeat()
    }

    fn is_escape_owned_elsewhere(&self) -> bool {
        (self.is_escape_owned_elsewhere)(self.event)
    }
}

fn listen(name: &'static str, listener: impl Fn(web_sys::Event) + 'static) -> Subscription {
    let listener = Closure::<dyn Fn(web_sys::Event)>::new(listener);
    let Some(window) = web_sys::window() else {
        return Subscription::new(|| {});
    };
    // Neither call can fail: the name is a known event, and the options are the usual ones.
    let _ = window.add_event_listener_with_callback(name, listener.as_ref().unchecked_ref());
    Subscription::new(move || {
        let _ = window.remove_event_listener_with_callback(name, listener.as_ref().unchecked_ref());
    })
}

fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

impl PopOutPage for BrowserPage {
    fn window_start(&self) -> WindowStart {
        self.start.borrow().clone()
    }

    fn adopt(&self, adoption: &PopOutAdoption) {
        self.start.borrow_mut().adopt(adoption);
    }

    fn address_hash(&self) -> String {
        let hash = web_sys::window().map(|window| window.location().hash());
        hash.and_then(Result::ok).unwrap_or_default()
    }

    fn set_title(&self, title: &str) {
        if let Some(document) = document() {
            document.set_title(title);
        }
    }

    fn on_key_down(&self, listener: HearKey) -> Subscription {
        let is_escape_owned_elsewhere = self.is_escape_owned_elsewhere;
        listen("keydown", move |event| {
            if let Some(event) = event.dyn_ref::<KeyboardEvent>() {
                listener(&BrowserKeyPress {
                    event,
                    is_escape_owned_elsewhere,
                });
            }
        })
    }

    fn on_before_unload(&self, listener: Box<dyn Fn()>) -> Subscription {
        listen("beforeunload", move |_| listener())
    }

    fn has_window_in_a_layer(&self) -> bool {
        document()
            .and_then(|document| document.query_selector("[data-window-layer-root] > *").ok())
            .flatten()
            .is_some()
    }
}
