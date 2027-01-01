//! Keys and buttons as the whole page hears them.

pub mod cycle_targets;
pub mod panel_drag;
pub mod use_browser_mouse_navigation;
pub mod use_command_bar;
pub mod use_cycle_shortcuts;
pub mod use_keybinding;

use std::rc::Rc;

use kangentic_shared_content::keybindings::combo_match::ComboKeyState;
use kangentic_ui_stores::Subscription;
use kangentic_ui_utils_board::input::keybindings::{ComboEvent, PointerEventKind, PointerInput};
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::Closure;

/// Where a listener sits. The window hears an event before the document when it asks to be first, and after
/// it otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum InputTarget {
    #[default]
    Window,
    Document,
}

/// What is listened to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    KeyDown,
    KeyUp,
    PointerDown,
    PointerMove,
    PointerUp,
    PointerCancel,
    /// What the page sends after `PointerDown`, for what it hit to act on.
    MouseDown,
    MouseMove,
    MouseUp,
}

impl InputKind {
    /// The event's name in the page.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::KeyDown => "keydown",
            Self::KeyUp => "keyup",
            Self::PointerDown => "pointerdown",
            Self::PointerMove => "pointermove",
            Self::PointerUp => "pointerup",
            Self::PointerCancel => "pointercancel",
            Self::MouseDown => "mousedown",
            Self::MouseMove => "mousemove",
            Self::MouseUp => "mouseup",
        }
    }
}

/// A key or a button, while the page tells who listens.
pub trait InputEvent {
    fn input(&self) -> ComboEvent<'_>;
    /// Whether the key is held and repeats. False for a button.
    fn is_repeat(&self) -> bool;
    /// When the page made the event, in milliseconds. Only the time between two of them means something.
    fn time_stamp(&self) -> f64;
    fn prevent_default(&self);
    fn stop_propagation(&self);
    /// The event of the page, for what it hit. `None` in a test.
    fn page_event(&self) -> Option<&web_sys::Event>;
}

/// What runs for each of them.
pub type Handler = Rc<dyn Fn(&dyn InputEvent)>;

/// The page that hears them.
pub trait InputPage {
    /// Calls `run` for each event until what comes back is dropped, which `run` can do itself. With `first`, it
    /// runs on the way down to what was hit (`capture`).
    fn listen(
        &self,
        target: InputTarget,
        kind: InputKind,
        first: bool,
        run: Handler,
    ) -> Subscription;
}

/// The real page.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserInput;

enum Input {
    Key(ComboKeyState, bool),
    Pointer(PointerInput),
}

struct BrowserEvent {
    event: web_sys::Event,
    input: Input,
}

impl BrowserEvent {
    fn new(event: web_sys::Event, kind: InputKind) -> Option<Self> {
        let pointer = |kind: PointerEventKind| {
            let event = event.dyn_ref::<web_sys::PointerEvent>()?;
            Some(Input::Pointer(PointerInput {
                kind,
                button: event.button().into(),
                buttons: event.buttons().into(),
                is_mouse: event.pointer_type() == "mouse",
            }))
        };
        let mouse = |kind: PointerEventKind| {
            let event = event.dyn_ref::<web_sys::MouseEvent>()?;
            Some(Input::Pointer(PointerInput {
                kind,
                button: event.button().into(),
                buttons: event.buttons().into(),
                is_mouse: true,
            }))
        };
        let input = match kind {
            InputKind::KeyDown | InputKind::KeyUp => {
                let event = event.dyn_ref::<web_sys::KeyboardEvent>()?;
                let state = ComboKeyState {
                    key: event.key(),
                    code: event.code(),
                    ctrl_key: event.ctrl_key(),
                    meta_key: event.meta_key(),
                    alt_key: event.alt_key(),
                    shift_key: event.shift_key(),
                };
                Input::Key(state, event.repeat())
            }
            InputKind::PointerDown => pointer(PointerEventKind::Down)?,
            InputKind::PointerMove => pointer(PointerEventKind::Move)?,
            InputKind::PointerUp => pointer(PointerEventKind::Up)?,
            InputKind::PointerCancel => pointer(PointerEventKind::Cancel)?,
            InputKind::MouseDown => mouse(PointerEventKind::Down)?,
            InputKind::MouseMove => mouse(PointerEventKind::Move)?,
            InputKind::MouseUp => mouse(PointerEventKind::Up)?,
        };
        Some(Self { event, input })
    }
}

impl InputEvent for BrowserEvent {
    fn input(&self) -> ComboEvent<'_> {
        match &self.input {
            Input::Key(state, _) => ComboEvent::Key(state),
            Input::Pointer(pointer) => ComboEvent::Pointer(pointer),
        }
    }

    fn is_repeat(&self) -> bool {
        matches!(self.input, Input::Key(_, true))
    }

    fn time_stamp(&self) -> f64 {
        self.event.time_stamp()
    }

    fn prevent_default(&self) {
        self.event.prevent_default();
    }

    fn stop_propagation(&self) {
        self.event.stop_propagation();
    }

    fn page_event(&self) -> Option<&web_sys::Event> {
        Some(&self.event)
    }
}

impl InputPage for BrowserInput {
    fn listen(
        &self,
        target: InputTarget,
        kind: InputKind,
        first: bool,
        run: Handler,
    ) -> Subscription {
        let window = web_sys::window();
        let target: Option<web_sys::EventTarget> = match target {
            InputTarget::Window => window.map(Into::into),
            InputTarget::Document => window.and_then(|window| window.document()).map(Into::into),
        };
        let Some(target) = target else {
            return Subscription::new(|| ());
        };
        let handler = Closure::<dyn Fn(web_sys::Event)>::new(move |event| {
            if let Some(event) = BrowserEvent::new(event, kind) {
                run(&event);
            }
        });
        let options = web_sys::AddEventListenerOptions::new();
        options.set_capture(first);
        options.set_passive(false);
        // Fails only for a handler that is not a function.
        let _ = target.add_event_listener_with_callback_and_add_event_listener_options(
            kind.name(),
            handler.as_ref().unchecked_ref(),
            &options,
        );
        Subscription::new(move || {
            let _ = target.remove_event_listener_with_callback_and_bool(
                kind.name(),
                handler.as_ref().unchecked_ref(),
                first,
            );
        })
    }
}
