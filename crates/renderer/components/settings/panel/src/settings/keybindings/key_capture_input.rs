use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::{Message, msg, t};
use kangentic_shared_content::keybindings::registry::normalize_combo;
use kangentic_shared_types::KeybindingsProbeGlobalResultValue;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::page::{self, ElementRef, Listener, Timeout};
use kangentic_ui_common::window_wide;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_ui_utils_board::input::keybindings::{
    ComboKeyState, combo_from_event, format_combo, held_mouse_tokens,
};
use kangentic_ui_utils_text::input::rebind_state::RebindCapture;
use wasm_bindgen::JsCast as _;

use super::key_combo::KeyCombo;
use crate::app::use_stats_accounts_app;

/// How long it waits for a key before it says that there may be none.
const NO_KEY_HINT_DELAY_MS: i32 = 4000;

/// The size of the Rebind button, also where a row has none.
pub const REBIND_BUTTON_BOX_CLASS: &str = "min-w-16 px-2 py-1 text-xs whitespace-nowrap border";

/// Why the system keeps this combo, if it does.
fn reserved_combo_message(combo: &str, is_mac: bool) -> Option<Message> {
    match (normalize_combo(combo).as_str(), is_mac) {
        ("Mod+Q", true) => Some(msg!("Cmd+Q quits the app and is reserved by macOS.")),
        ("Mod+W", true) => Some(msg!("Cmd+W is reserved by macOS for closing windows.")),
        ("Alt+F4", false) => Some(msg!("Alt+F4 closes the window and is reserved by your OS.")),
        _ => None,
    }
}

/// Saves a new combo. It may run when the field that asked for it is gone.
pub type SaveCombo = Box<dyn FnOnce()>;

/// Why a combo was not taken.
#[derive(Clone, PartialEq)]
enum Refused {
    Reserved(Message),
    InUse(String),
}

/// What it holds while it waits for a shortcut.
#[derive(Clone)]
struct Capture {
    is_on: Signal<bool>,
    /// The same for an answer that comes when the field is gone, and its signals with it.
    still_on: Rc<Cell<bool>>,
    life: Life,
    refused: Signal<Option<Refused>>,
    is_checking: Signal<bool>,
    shows_no_key_hint: Signal<bool>,
}

impl Capture {
    fn start(&mut self) {
        self.is_on.set(true);
        self.still_on.set(true);
        self.refused.set(None);
    }

    fn stop(&mut self) {
        self.still_on.set(false);
        if self.life.is_over() {
            return;
        }
        self.is_on.set(false);
        self.refused.set(None);
        self.is_checking.set(false);
        self.shows_no_key_hint.set(false);
    }

    fn heard_something(&mut self) {
        self.shows_no_key_hint.set(false);
        self.refused.set(None);
    }
}

/// Listens to the page's pointer, and keeps every other shortcut quiet. Dropping it ends both.
struct Listening {
    rebind: Rc<RebindCapture>,
    _pointer: Option<[Listener; 2]>,
    _no_key: Option<Timeout>,
}

impl Listening {
    fn start(capture: &Capture, field: &ElementRef, commit: Callback<String, SaveCombo>) -> Self {
        if let Some(field) = field.get() {
            page::focus(&field);
        }
        let rebind = window_wide::rebind_capture();
        rebind.set_active(true);
        let mut hint = capture.shows_no_key_hint;
        Self {
            rebind,
            _pointer: page::document()
                .map(|document| pointer_listeners(&document, capture, field, commit)),
            _no_key: Timeout::new(NO_KEY_HINT_DELAY_MS, move || hint.set(true)),
        }
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.rebind.set_active(false);
    }
}

/// A mouse shortcut is every button that was down before the last one went up.
fn pointer_listeners(
    document: &web_sys::Document,
    capture: &Capture,
    field: &ElementRef,
    commit: Callback<String, SaveCombo>,
) -> [Listener; 2] {
    let held_chord = Rc::new(Cell::new(Vec::<&'static str>::new()));
    let down = {
        let (held_chord, field, mut capture) =
            (Rc::clone(&held_chord), field.clone(), capture.clone());
        move |event: web_sys::Event| {
            let buttons = event
                .dyn_ref::<web_sys::PointerEvent>()
                .map_or(0, |event| u32::from(event.buttons()));
            let mut held = held_mouse_tokens(buttons).peekable();
            if held.peek().is_none() {
                if field.get().is_some() && !field.contains(page::target_node(&event).as_ref()) {
                    capture.stop();
                }
                return;
            }
            event.prevent_default();
            event.stop_propagation();
            capture.heard_something();
            let mut chord = held_chord.take();
            for token in held {
                if !chord.contains(&token) {
                    chord.push(token);
                }
            }
            held_chord.set(chord);
        }
    };
    let mut capture = capture.clone();
    let up = move |event: web_sys::Event| {
        let chord = held_chord.take();
        if chord.is_empty() {
            return;
        }
        event.prevent_default();
        event.stop_propagation();
        if capture.still_on.get() {
            capture.stop();
            commit.call(normalize_combo(&chord.join("+")))();
        }
    };
    [
        Listener::capture(document, "pointerdown", down),
        Listener::capture(document, "pointerup", up),
    ]
}

/// A shortcut with a button that waits for a new one.
#[component]
pub fn KeyCaptureInput(
    #[props(into)] combo: String,
    /// Gives what saves the combo. It is asked as soon as the key is pressed.
    oncommit: Callback<String, SaveCombo>,
) -> Element {
    let app = use_stats_accounts_app();
    let is_mac = use_outside().is_mac();
    let (life, _ends) = use_hook(|| {
        let life = Life::default();
        (life.clone(), Rc::new(life.end_on_drop()))
    });
    let mut capture = Capture {
        is_on: use_signal(|| false),
        still_on: use_hook(Rc::default),
        life,
        refused: use_signal(|| None),
        is_checking: use_signal(|| false),
        shows_no_key_hint: use_signal(|| false),
    };
    let field = page::use_element_ref();
    // The one that was drawn last.
    let commit = use_callback(move |combo| oncommit.call(combo));
    let is_capturing = (capture.is_on)();
    use_effect_on(is_capturing, {
        let (field, capture) = (field.clone(), capture.clone());
        move |is_capturing: &bool| is_capturing.then(|| Listening::start(&capture, &field, commit))
    });
    if !is_capturing {
        return rsx! {
            div { class: "flex items-center gap-2",
                KeyCombo { combo }
                button {
                    r#type: "button",
                    onclick: move |_| capture.start(),
                    "data-testid": "key-capture-input",
                    class: "{REBIND_BUTTON_BOX_CLASS} rounded text-center text-fg-muted hover:text-fg-secondary hover:bg-surface-hover border-edge-input transition-colors",
                    {t!("Rebind")}
                }
            }
        };
    }
    let (refused, is_checking) = (capture.refused, capture.is_checking);
    let shows_no_key_hint = capture.shows_no_key_hint;
    let key_pressed = move |event: KeyboardEvent| {
        event.prevent_default();
        page::stop(&event);
        if event.key() == Key::Escape {
            capture.stop();
            return;
        }
        let held = event.modifiers();
        let state = ComboKeyState {
            key: event.key().to_string(),
            code: event.code().to_string(),
            ctrl_key: held.ctrl(),
            meta_key: held.meta(),
            alt_key: held.alt(),
            shift_key: held.shift(),
        };
        let Some(captured) = combo_from_event(&state, is_mac) else {
            return;
        };
        capture.shows_no_key_hint.set(false);
        if let Some(reserved) = reserved_combo_message(&captured, is_mac) {
            capture.refused.set(Some(Refused::Reserved(reserved)));
            return;
        }
        capture.refused.set(None);
        capture.is_checking.set(true);
        let probe = app.window.probe_global(std::slice::from_ref(&captured));
        let save = commit.call(captured.clone());
        let mut capture = capture.clone();
        // An answer that comes after the panel closed still saves.
        app.window.spawn(Box::pin(async move {
            // Without an answer the combo is taken as free.
            let status = probe
                .await
                .ok()
                .and_then(|found| found.get(&captured).cloned());
            let is_taken = status == Some(KeybindingsProbeGlobalResultValue::Taken);
            if !capture.life.is_over() {
                capture.is_checking.set(false);
                if is_taken {
                    capture.refused.set(Some(Refused::InUse(captured)));
                }
            }
            if !is_taken && capture.still_on.get() {
                capture.stop();
                save();
            }
        }));
    };
    let refused = refused();
    let tone = if refused.is_some() {
        "text-red-400"
    } else {
        "text-fg-faint"
    };
    let hint = match refused {
        Some(Refused::Reserved(message)) => message.show(),
        Some(Refused::InUse(combo)) => t!(
            "{comboName} is already in use by your OS or another app. Pick another.",
            comboName = format_combo(&combo, is_mac)
        ),
        None if shows_no_key_hint() => {
            t!("No key detected. It may be reserved by your OS or another app.")
        }
        None => t!(
            "Press a hotkey, or hold one or more mouse buttons (middle / side) together, then release. Esc to cancel."
        ),
    };
    rsx! {
        div { class: "flex flex-col items-end gap-1 max-w-[260px]",
            button {
                onmounted: move |event| field.keep(&event),
                r#type: "button",
                onkeydown: key_pressed,
                "data-testid": "key-capture-box",
                aria_label: t!("Press the new hotkey or mouse button. Escape to cancel."),
                class: "px-2.5 py-1 rounded border border-accent bg-surface text-xs text-fg-secondary ring-1 ring-accent focus:outline-none whitespace-nowrap",
                if is_checking() {
                    {t!("Checking...")}
                } else {
                    {t!("Press a hotkey")}
                }
            }
            span { class: "text-[11px] text-right {tone}", aria_live: "polite", {hint} }
        }
    }
}
