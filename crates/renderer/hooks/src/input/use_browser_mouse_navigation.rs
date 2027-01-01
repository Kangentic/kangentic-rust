//! The back and forward buttons of a mouse, for the Browser pane or the page under them.

use std::rc::Rc;

use dioxus::core::use_hook;
use kangentic_shared_types::{
    GuestMouseButtonEvent, GuestMouseButtonEventButton, GuestMouseButtonEventPhase,
};
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::{Store, Subscription};
use kangentic_ui_utils_board::browser::browser_navigation_registry::BrowserNavigationTargets;
use kangentic_ui_utils_board::input::keybindings::ComboEvent;
use kangentic_ui_utils_text::input::page_back_registry::PageBacks;
use kangentic_ui_utils_text::input::push_to_talk_buttons::{
    NavigationMouseButton, push_to_talk_combo, push_to_talk_mouse_buttons,
};
use kangentic_ui_utils_text::input::rebind_state::RebindCapture;

use crate::input::{InputEvent, InputKind, InputPage, InputTarget};

/// What hears the buttons, and what they move.
#[derive(Clone)]
pub struct MouseNavigation {
    pub config: Store<ConfigState>,
    pub rebind: Rc<RebindCapture>,
    pub panes: Rc<BrowserNavigationTargets>,
    pub pages: Rc<PageBacks>,
    pub page: Rc<dyn InputPage>,
}

/// Hears `browser.onGuestMouseButton` until what comes back is dropped.
pub type GuestButtons = Box<dyn FnOnce(Rc<dyn Fn(&GuestMouseButtonEvent)>) -> Subscription>;

/// Listens as long as the component lives.
pub fn use_browser_mouse_navigation(
    navigation: impl FnOnce() -> MouseNavigation,
    guest_buttons: impl FnOnce() -> GuestButtons,
) {
    use_hook(|| Rc::new(navigation().start(guest_buttons())));
}

impl MouseNavigation {
    /// Listens until all that comes back is dropped.
    #[must_use = "dropping it ends the listening"]
    pub fn start(self, guest_buttons: GuestButtons) -> [Subscription; 2] {
        let navigation = Rc::new(self);
        let page = Rc::clone(&navigation.page);
        let guest = Rc::clone(&navigation);
        [
            page.listen(
                InputTarget::Window,
                InputKind::PointerDown,
                true,
                Rc::new(move |event| navigation.on_pointer_down(event)),
            ),
            guest_buttons(Rc::new(move |event| guest.on_guest_button(event))),
        ]
    }

    /// Whether the button is the one held to talk, which then does nothing else.
    fn is_push_to_talk(&self, button: NavigationMouseButton) -> bool {
        let config = self.config.get();
        let dictation = config.global_config.dictation.as_ref();
        let is_enabled = dictation
            .and_then(|dictation| dictation.enabled)
            .unwrap_or(false);
        let combo = push_to_talk_combo(Some(&config.global_config.hotkey_overrides));
        push_to_talk_mouse_buttons(is_enabled, combo).contains(&button)
    }

    fn on_pointer_down(&self, event: &dyn InputEvent) {
        if self.rebind.is_active() {
            return;
        }
        let ComboEvent::Pointer(pointer) = event.input() else {
            return;
        };
        let button = match pointer.button {
            3 => NavigationMouseButton::Back,
            4 => NavigationMouseButton::Forward,
            _ => return,
        };
        if self.is_push_to_talk(button)
            || !self
                .pages
                .navigate_from_mouse(self.panes.resolve().as_deref(), button)
        {
            return;
        }
        event.prevent_default();
        event.stop_propagation();
    }

    /// A button over the page of a Browser pane, which this page never hears.
    fn on_guest_button(&self, event: &GuestMouseButtonEvent) {
        let button = match event.button {
            GuestMouseButtonEventButton::Back => NavigationMouseButton::Back,
            GuestMouseButtonEventButton::Forward => NavigationMouseButton::Forward,
        };
        if event.phase != GuestMouseButtonEventPhase::Up || self.is_push_to_talk(button) {
            return;
        }
        let pane = event
            .web_contents_id
            .as_i64()
            .and_then(|id| self.panes.resolve_for_guest(id));
        self.pages.navigate_from_mouse(pane.as_deref(), button);
    }
}
