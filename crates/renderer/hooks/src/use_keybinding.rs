//! Shortcuts. An action's keys come from the list in `shared-content`, or from what the person set.
//!
//! The root gives [`Shortcuts`] as a context once. A component then calls [`use_keybinding`].

use kangentic_ui_stores_board::screen::use_effect_each_drawing;
use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::use_hook;
use dioxus::prelude::use_context;
use kangentic_shared_content::keybindings::registry::{
    effective_combo, get_keybinding, is_mouse_combo,
};
use kangentic_ui_stores::Store;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_utils_board::keybindings::{
    ComboEvent, PointerEventKind, format_combo, matches_combo, matches_mouse_chord_press,
};
use kangentic_ui_utils_text::rebind_state::RebindCapture;

pub use crate::input::Handler;
use crate::input::{InputEvent, InputKind, InputPage, InputTarget};
use crate::reactive::{Effect, use_store};

/// What every shortcut of a window needs.
#[derive(Clone)]
pub struct Shortcuts {
    pub config: Store<ConfigState>,
    /// While the settings take in a new shortcut, none runs.
    pub rebind: Rc<RebindCapture>,
    pub page: Rc<dyn InputPage>,
    pub is_mac: bool,
}

/// The keys of an action with the person's own over the usual ones. Empty when it has none.
#[must_use]
pub fn combo_of(config: &ConfigState, action_id: &str) -> String {
    effective_combo(action_id, Some(&config.global_config.hotkey_overrides)).to_owned()
}

/// The keys of an action. With no action, none.
#[must_use]
pub fn use_effective_combo(action_id: Option<&str>) -> String {
    let action_id = action_id.map(str::to_owned);
    use_store(&use_context::<Shortcuts>().config, move |config| {
        action_id
            .as_deref()
            .map_or_else(String::new, |id| combo_of(config, id))
    })
}

/// The keys of an action as a tip or a menu shows them. Empty when it has none.
#[must_use]
pub fn use_formatted_combo(action_id: &str) -> String {
    let combo = use_effective_combo(Some(action_id));
    formatted_combo(&combo, use_context::<Shortcuts>().is_mac)
}

/// See [`use_formatted_combo`].
#[must_use]
pub fn formatted_combo(combo: &str, is_mac: bool) -> String {
    if combo.is_empty() {
        String::new()
    } else {
        format_combo(combo, is_mac)
    }
}

pub type When = Rc<dyn Fn(&dyn InputEvent) -> bool>;

/// How a shortcut listens.
#[derive(Clone)]
pub struct KeybindingOptions {
    pub enabled: bool,
    /// Hears the key before what has the focus does.
    pub capture: bool,
    pub target: InputTarget,
    pub prevent_default: bool,
    pub stop_propagation: bool,
    /// For a mouse button: counts a press while another button is already down.
    pub chorded_press: bool,
    /// Asked at each key before it is compared. A key it refuses goes on as if there were no shortcut.
    pub when: Option<When>,
}

impl Default for KeybindingOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            capture: false,
            target: InputTarget::Window,
            prevent_default: true,
            stop_propagation: true,
            chorded_press: false,
            when: None,
        }
    }
}

/// Runs `handler` when the person presses the keys of an action, as long as the component lives:
/// `useKeybinding`. The newest `handler` and `when` count.
pub fn use_keybinding(
    action_id: &'static str,
    handler: impl Fn(&dyn InputEvent) + 'static,
    options: KeybindingOptions,
) {
    let shortcuts = use_context::<Shortcuts>();
    // Draws again when the person sets other keys.
    use_store(&shortcuts.config, move |config| combo_of(config, action_id));
    let keybinding = use_hook(|| Rc::new(Keybinding::new(shortcuts, action_id)));
    use_effect_each_drawing(move || keybinding.update(Rc::new(handler), options));
}

/// One shortcut that listens, for code with no component. It ends when it is dropped.
pub struct Keybinding {
    shortcuts: Shortcuts,
    action_id: &'static str,
    newest: Rc<RefCell<Newest>>,
    listening: Effect<Bound>,
}

#[derive(Clone, Default)]
struct Newest {
    handler: Option<Handler>,
    when: Option<When>,
}

/// What makes it listen anew when it is another value.
#[derive(Clone, PartialEq)]
struct Bound {
    combo: String,
    alternative: Option<&'static str>,
    enabled: bool,
    capture: bool,
    target: InputTarget,
    prevent_default: bool,
    stop_propagation: bool,
    chorded_press: bool,
}

impl Keybinding {
    /// It listens from the first [`Self::update`] on.
    #[must_use]
    pub fn new(shortcuts: Shortcuts, action_id: &'static str) -> Self {
        Self {
            shortcuts,
            action_id,
            newest: Rc::default(),
            listening: Effect::default(),
        }
    }

    /// Takes the newest handler and options. Call it again when the person sets other keys.
    pub fn update(&self, handler: Handler, options: KeybindingOptions) {
        let newest = Newest {
            handler: Some(handler),
            when: options.when,
        };
        // What it replaces can hold what drops a shortcut, so it goes when nothing is borrowed.
        let before = self.newest.replace(newest);
        drop(before);
        let bound = Bound {
            combo: combo_of(&self.shortcuts.config.get(), self.action_id),
            alternative: get_keybinding(self.action_id)
                .and_then(|definition| definition.default_combo_alt),
            enabled: options.enabled,
            capture: options.capture,
            target: options.target,
            prevent_default: options.prevent_default,
            stop_propagation: options.stop_propagation,
            chorded_press: options.chorded_press,
        };
        self.listening.update(bound, |bound| {
            if !bound.enabled || bound.combo.is_empty() {
                return None;
            }
            let (rebind, is_mac) = (Rc::clone(&self.shortcuts.rebind), self.shortcuts.is_mac);
            let (newest, hears) = (Rc::clone(&self.newest), bound.clone());
            let run: Handler = Rc::new(move |event| {
                if !rebind.is_active() {
                    let newest = newest.borrow().clone();
                    hears.hear(event, &newest, is_mac);
                }
            });
            let listeners: Vec<_> = bound
                .kinds()
                .into_iter()
                .map(|kind| {
                    let page = &self.shortcuts.page;
                    page.listen(bound.target, kind, bound.capture, Rc::clone(&run))
                })
                .collect();
            Some(kangentic_ui_stores::Subscription::new(move || {
                drop(listeners)
            }))
        });
    }
}

impl Bound {
    fn combos(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.combo.as_str()).chain(self.alternative)
    }

    fn kinds(&self) -> Vec<InputKind> {
        let mut kinds = Vec::new();
        for combo in self.combos() {
            let kind = if is_mouse_combo(combo) {
                InputKind::PointerDown
            } else {
                InputKind::KeyDown
            };
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        if self.chorded_press && kinds.contains(&InputKind::PointerDown) {
            kinds.push(InputKind::PointerMove);
        }
        kinds
    }

    fn hear(&self, event: &dyn InputEvent, newest: &Newest, is_mac: bool) {
        let is_wanted = || newest.when.as_ref().is_none_or(|when| when(event));
        let run = || {
            if let Some(handler) = &newest.handler {
                handler(event);
            }
        };
        if let ComboEvent::Pointer(pointer) = event.input()
            && pointer.kind == PointerEventKind::Move
        {
            let is_pressed = self
                .combos()
                .any(|combo| matches_mouse_chord_press(pointer, combo, is_mac));
            if is_pressed && is_wanted() {
                run();
            }
            return;
        }
        if !is_wanted()
            || !self
                .combos()
                .any(|combo| matches_combo(event.input(), combo, is_mac))
        {
            return;
        }
        if self.prevent_default {
            event.prevent_default();
        }
        if self.stop_propagation {
            event.stop_propagation();
        }
        run();
    }
}
