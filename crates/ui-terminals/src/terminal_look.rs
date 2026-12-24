//! What every pane with a terminal reads from the settings and hands to its terminal.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{Number, OrUnknown, TerminalColorOverrides, TerminalCursorStyle};
use kangentic_ui_common::page::{ElementRef, use_element_ref};
use kangentic_ui_hooks::reactive::use_store;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::open::MayTakeArrivalFocus;
use crate::terminals_page::use_terminals_page;

/// `config.terminal`, as far as it is about the look.
#[derive(Clone, PartialEq)]
pub(crate) struct TerminalLook {
    pub font_family: String,
    pub font_size: Number,
    pub line_height: Option<Number>,
    pub cursor_style: OrUnknown<TerminalCursorStyle>,
    pub colors: TerminalColorOverrides,
}

pub(crate) fn use_terminal_look() -> TerminalLook {
    use_store(use_terminals_page().configs.store(), |state| {
        let terminal = &state.config.terminal;
        TerminalLook {
            font_family: terminal.font_family.clone(),
            font_size: terminal.font_size,
            line_height: terminal.line_height,
            cursor_style: terminal.cursor_style.clone(),
            colors: terminal.colors.clone(),
        }
    })
}

/// `mayTakeArrivalFocus` for the terminal of this session.
pub(crate) fn use_may_focus_on_arrival(session_id: &str) -> MayTakeArrivalFocus {
    let (page, session_id) = (use_terminals_page(), session_id.to_owned());
    Rc::new(move |site, element| {
        page.terminals()
            .may_take_arrival_focus(&session_id, site, element)
    })
}

/// The element a terminal is built in: `terminalRef`. What is drawn from it is drawn again once it is in the page.
#[derive(Clone, PartialEq)]
pub(crate) struct PaneElement {
    pub element: ElementRef,
    mounted: Signal<bool>,
}

pub(crate) fn use_pane_element() -> PaneElement {
    PaneElement {
        element: use_element_ref(),
        mounted: use_signal(|| false),
    }
}

impl PaneElement {
    /// For `onmounted`.
    pub fn keep(&self, event: &MountedEvent) {
        self.element.keep(event);
        let mut mounted = self.mounted;
        mounted.set(true);
    }

    /// The element while it is in the page. Read it where the pane is drawn.
    pub fn shown(&self) -> Option<HtmlElement> {
        let is_mounted = (self.mounted)();
        self.now().filter(|_| is_mounted)
    }

    /// The same for code that runs later.
    pub fn now(&self) -> Option<HtmlElement> {
        self.element.get().and_then(|element| element.dyn_into().ok())
    }
}
