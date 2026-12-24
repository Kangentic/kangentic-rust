//! What the terminals and the monitor take from crates that are not ported yet. `open` in `Cargo.toml` lists the
//! originals, and the task that joins the screens gives the real ones.

use std::cell::Cell;
use std::ops::Deref;
use std::ptr;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{
    Number, OrUnknown, PastedImageCapability, Swimlane, TerminalColorOverrides, TerminalCursorStyle,
};
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_helpers_board::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_helpers_text::terminal_find::TerminalFind;
use kangentic_ui_helpers_text::terminal_links::link_targets::TerminalLinkBrowser;
use kangentic_ui_stores_board::Rows;
use web_sys::HtmlElement;

/// What the bar of a queued task reads of the host its window is in: fields of `TaskDetailHostValue`.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskDetailHostFields {
    pub project_id: String,
    pub default_agent: Option<String>,
    pub swimlanes: Rows<Swimlane>,
}

/// What `useTerminalFileDrop` gives the overlay of a terminal.
#[derive(Clone, PartialEq)]
pub struct FileDrop {
    /// Files are dragged over the window.
    pub file_drag_active: bool,
    pub hovering_overlay: bool,
    pub handle_overlay_drag_enter: Callback<DragEvent>,
    pub handle_overlay_drag_leave: Callback<()>,
    pub handle_overlay_drag_over: Callback<DragEvent>,
    pub handle_overlay_drop: Callback<DragEvent>,
}

/// The terminal of one pane, as far as the pane drives it: what `useTerminal` gives back.
///
/// It is there from the first drawing on, and shows nothing before [`init`](Self::init). The rest does nothing
/// until then, as in the original.
pub trait TerminalControl {
    /// `initTerminal`: builds the terminal in this element. It is called again when the terminal has to be another
    /// one, see [`UsedTerminal::made_with`].
    fn init(&self, pane: &HtmlElement);
    fn fit(&self);
    /// Sends a new size to the session at once, and not after the usual wait.
    fn flush_resize(&self);
    fn focus(&self);
    /// Whether the terminal took the text.
    fn paste(&self, text: &str) -> bool;
    /// Shows again what the session printed. `skip_resize` leaves the session's size alone.
    fn reload_scrollback(&self, skip_resize: bool);
    /// `scrollbackPending`: what the session printed before is still on its way.
    fn is_scrollback_pending(&self) -> bool;
    /// `suppressDataRef`: whether what the session prints is thrown away, because its agent has not started.
    fn suppress_data(&self, suppress: bool);
    fn find(&self) -> Rc<dyn TerminalFind>;
}

/// A [`TerminalControl`] to hand around. A clone is the same terminal.
#[derive(Clone)]
pub struct TerminalHandle(Rc<dyn TerminalControl>);

impl TerminalHandle {
    pub fn new(terminal: impl TerminalControl + 'static) -> Self {
        Self(Rc::new(terminal))
    }
}

impl PartialEq for TerminalHandle {
    fn eq(&self, other: &Self) -> bool {
        ptr::addr_eq(Rc::as_ptr(&self.0), Rc::as_ptr(&other.0))
    }
}

impl Deref for TerminalHandle {
    type Target = dyn TerminalControl;

    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}

/// Whether a terminal that arrives may take the keyboard: `mayTakeArrivalFocus` for one session.
pub type MayTakeArrivalFocus = Rc<dyn Fn(ArrivalFocusSite, Option<&HtmlElement>) -> bool>;

/// What a pane asks of its terminal: `UseTerminalOptions`.
#[derive(Clone)]
pub struct TerminalOptions {
    pub session_id: String,
    pub font_family: String,
    pub font_size: Number,
    pub line_height: Option<Number>,
    pub cursor_style: OrUnknown<TerminalCursorStyle>,
    pub colors: TerminalColorOverrides,
    pub shell_name: Option<String>,
    /// Escape goes to the page, not to the agent, while the pointer is outside the terminal.
    pub release_escape_when_pointer_outside: bool,
    pub paste_image_capability: Option<PastedImageCapability>,
    pub on_scrollback_settled: Option<Callback<()>>,
    pub may_take_arrival_focus: MayTakeArrivalFocus,
    pub link_browser: Option<Rc<dyn TerminalLinkBrowser>>,
}

/// What `useTerminal` gives a pane.
pub struct UsedTerminal {
    /// The same one for as long as the component lives.
    pub terminal: TerminalHandle,
    /// Another number when the terminal has to be built anew: `initTerminal` is another function then. That is so
    /// for another session, font, cursor, color, shell or Escape rule.
    pub made_with: u64,
}

/// `TerminalRefitOptions`
#[derive(Clone)]
pub struct TerminalRefit {
    pub pane: Option<HtmlElement>,
    pub is_initialized: Rc<Cell<bool>>,
    pub terminal: TerminalHandle,
    pub enabled: bool,
    pub defer_container_resize: bool,
    pub immediate_panel_resize: bool,
    pub on_deferred_resize_settled: Option<Callback<()>>,
}

/// The `Select` of the settings, with what the terminals give it.
#[derive(Clone, PartialEq)]
pub struct SelectField {
    pub test_id: &'static str,
    pub value: String,
    pub onchange: Callback<String>,
    pub class: &'static str,
    pub wrapper_class: &'static str,
    pub chevron_size: f64,
    pub chevron_class: &'static str,
    /// The value and the text of each.
    pub options: Vec<(String, String)>,
}

/// The components and hooks of other crates. One that reads a store reads its signal, so the component that calls
/// it is drawn again when the store changes. One named `use_` is a hook.
pub trait TerminalsOthers {
    /// `useValuePulse`: gives the element a short highlight when `value` changes. With another `reset_key` the
    /// value belongs to something else, and nothing is highlighted. `None` is a value nobody reported yet, which
    /// is not the same as an empty one.
    fn use_value_pulse(&self, value: Option<String>, reset_key: &str) -> ElementRef;

    /// `useTaskDetailHost`: what the window around a task gives everything in it.
    fn use_task_detail_host(&self) -> TaskDetailHostFields;

    /// `useTerminal`
    fn use_terminal(&self, options: TerminalOptions) -> UsedTerminal;

    /// `useTerminalRefit`: fits the terminal again when its pane changes size.
    fn use_terminal_refit(&self, refit: TerminalRefit);

    /// `useTerminalFileDrop`
    fn use_terminal_file_drop(
        &self,
        session_id: &str,
        terminal: &TerminalHandle,
        shell_name: Option<String>,
        paste_image_capability: Option<PastedImageCapability>,
    ) -> FileDrop;

    fn select(&self, field: SelectField) -> Element;

    /// `mayTakeArrivalFocus`. The rules are `ArrivalFocus` of `ui-helpers-board`. A window has one for all its
    /// terminals, and only the app knows which windows are open and in front.
    fn may_take_arrival_focus(
        &self,
        session_id: &str,
        site: ArrivalFocusSite,
        element: Option<&HtmlElement>,
    ) -> bool;
}
