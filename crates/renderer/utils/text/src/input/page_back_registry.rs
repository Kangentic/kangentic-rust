//! What the mouse's back and forward buttons do: a Browser pane goes first, then a page with a way back.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use kangentic_ui_utils_board::browser::browser_navigation_registry::BrowserNavigationTarget;

use crate::input::push_to_talk_buttons::NavigationMouseButton;
use crate::registration::Registration;

/// Goes one step back in a page. False when there is none.
pub type GoBack = Rc<dyn Fn() -> bool>;

/// The pages on the screen that have a way back.
#[derive(Default)]
pub struct PageBacks {
    last: Cell<u64>,
    pages: Rc<RefCell<BTreeMap<u64, GoBack>>>,
}

page_wide!(PageBacks);

impl PageBacks {
    pub fn register(&self, go_back: GoBack) -> Registration {
        let key = self.last.get() + 1;
        self.last.set(key);
        self.pages.borrow_mut().insert(key, go_back);
        let pages = Rc::clone(&self.pages);
        Registration::new(move || {
            let left = pages.borrow_mut().remove(&key);
            drop(left);
        })
    }

    /// The page that came last.
    #[must_use]
    pub fn resolve(&self) -> Option<GoBack> {
        self.pages.borrow().values().next_back().cloned()
    }

    /// Follows a press of a mouse button. `pane` is the Browser pane it is for. False when nothing took it.
    pub fn navigate_from_mouse(
        &self,
        pane: Option<&dyn BrowserNavigationTarget>,
        button: NavigationMouseButton,
    ) -> bool {
        match (button, pane) {
            (NavigationMouseButton::Forward, Some(pane)) if pane.can_go_forward() => {
                pane.go_forward()
            }
            (NavigationMouseButton::Forward, _) => return false,
            (NavigationMouseButton::Back, Some(pane)) if pane.can_go_back() => pane.go_back(),
            (NavigationMouseButton::Back, _) => {
                return self.resolve().is_some_and(|go_back| go_back());
            }
        }
        true
    }
}
