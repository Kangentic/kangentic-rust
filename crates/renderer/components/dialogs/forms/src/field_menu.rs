//! What the fields with a menu under them share: the keyboard's way through the menu, and what closes it.
//!
//! The menu stands at the end of the page, so nothing around the field cuts it off, and it is outside the field
//! for a press and for the keyboard.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::{self, ElementRef, use_element_ref, use_escape, use_outside_press};
use web_sys::wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement};

/// How the text of an empty field reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaceholderVariant {
    /// In full weight: it names what will run.
    #[default]
    Resolved,
    /// Faint: nothing is set anywhere.
    Muted,
}

impl PlaceholderVariant {
    pub(crate) const fn class(self) -> &'static str {
        match self {
            Self::Resolved => "placeholder-fg",
            Self::Muted => "placeholder-fg-faint",
        }
    }
}

#[derive(Clone)]
pub(crate) struct FieldMenu {
    /// The input with its buttons.
    pub field: ElementRef,
    pub input: ElementRef,
    pub menu: ElementRef,
    /// While the input gets the keyboard back from a menu that closes.
    is_given_back: Rc<Cell<bool>>,
    /// What the arrow keys go through.
    rows: &'static str,
}

/// `rows` selects what the arrow keys go through.
pub(crate) fn use_field_menu(rows: &'static str) -> FieldMenu {
    let (field, input, menu) = (use_element_ref(), use_element_ref(), use_element_ref());
    FieldMenu {
        field,
        input,
        menu,
        is_given_back: use_hook(Rc::default),
        rows,
    }
}

impl FieldMenu {
    /// Whether the input got the keyboard back from the menu, which must not open it again.
    pub fn is_given_back(&self) -> bool {
        self.is_given_back.get()
    }

    pub fn focus_input(&self) {
        if let Some(input) = self.input.get() {
            page::focus(&input);
        }
    }

    fn rows(&self) -> Vec<WebElement> {
        let menu = self.menu.get();
        menu.map_or_else(Vec::new, |menu| page::all_in(&menu, self.rows))
    }

    /// From the input into the menu. The input lets go of the keyboard even when the menu has no row.
    pub fn enter(&self) {
        if let Some(input) = self.input.get()
            && let Some(input) = input.dyn_ref::<HtmlElement>()
        {
            // Fails only for an element that is not in a page.
            let _ = input.blur();
        }
        if let Some(row) = self.rows().first() {
            page::focus(row);
        }
    }

    /// To the row after `row`, or to the one before it. Before the first one is the input.
    pub fn step_from(&self, row: &WebElement, is_down: bool) {
        let rows = self.rows();
        let place = rows.iter().position(|other| other == row);
        let next = match (place, is_down) {
            (Some(place), true) => rows.get(place + 1),
            (Some(place), false) => place.checked_sub(1).and_then(|before| rows.get(before)),
            // The original's index is -1 for a row that is gone.
            (None, true) => rows.first(),
            (None, false) => None,
        };
        match next {
            Some(next) => page::focus(next),
            None if !is_down => self.focus_input(),
            None => {}
        }
    }

    /// The up and the down key on a row. True when it was one of them.
    pub fn row_key(&self, event: &KeyboardEvent) -> bool {
        let is_down = match event.key() {
            Key::ArrowDown => true,
            Key::ArrowUp => false,
            _ => return false,
        };
        event.prevent_default();
        // A row has nothing in it that takes the keyboard, so the row has it now.
        if let Some(row) = page::focused() {
            self.step_from(&row, is_down);
        }
        true
    }
}

/// Closes the menu for a press outside the field and the menu, and for Escape while the menu shows. Nothing under
/// the menu hears that Escape: a dialog would close with it.
pub(crate) fn use_menu_closing(
    menu: &FieldMenu,
    is_open: bool,
    shows_menu: bool,
    close: Callback<()>,
) {
    use_outside_press(is_open, [&menu.field, &menu.menu], move || close.call(()));
    let menu = menu.clone();
    use_escape(shows_menu, move |event| {
        event.stop_propagation();
        let focused = page::focused();
        if menu.menu.contains(focused.as_deref()) {
            menu.is_given_back.set(true);
            menu.focus_input();
            menu.is_given_back.set(false);
        }
        close.call(());
    });
}
