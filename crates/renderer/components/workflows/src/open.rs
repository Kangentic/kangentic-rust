//! What these screens take from originals that other tasks port. `open` in `Cargo.toml` lists them, and the task that
//! joins the screens gives the real ones.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{
    AgentDetectionInfo, Number, OrUnknown, Session, TerminalColorOverrides, TerminalCursorStyle,
};
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_utils_text::terminal::terminal_find::TerminalFind;
use kangentic_ui_window_manager::TaskDetailRenderInput;
use web_sys::HtmlElement;

/// Whether a terminal that just came may take the keyboard.
pub type MayFocus = Rc<dyn Fn(ArrivalFocusSite, Option<&HtmlElement>) -> bool>;

/// What `useTerminal` takes.
#[derive(Clone)]
pub struct TerminalOptions {
    pub session_id: String,
    /// The element the terminal is built in.
    pub pane: ElementRef,
    pub font_family: String,
    pub font_size: Number,
    pub line_height: Option<Number>,
    pub cursor_style: OrUnknown<TerminalCursorStyle>,
    pub colors: TerminalColorOverrides,
    pub shell_name: Option<String>,
    /// The agent in it, which says how a picture is pasted.
    pub paste_image: Option<AgentDetectionInfo>,
    pub may_take_arrival_focus: MayFocus,
}

/// What `useTerminal` gives.
#[derive(Clone)]
pub struct TerminalHandle {
    /// Builds the terminal. It is another function when the terminal has to be built anew, for another font say.
    pub init: Rc<dyn Fn()>,
    pub fit: Rc<dyn Fn()>,
    pub flush_resize: Rc<dyn Fn()>,
    pub focus: Rc<dyn Fn()>,
    pub paste: Rc<dyn Fn(&str) -> bool>,
    pub find: Rc<dyn TerminalFind>,
}

/// What `useTerminalRefit` takes.
#[derive(Clone)]
pub struct TerminalRefit {
    pub pane: ElementRef,
    pub is_initialized: Rc<Cell<bool>>,
    pub fit: Rc<dyn Fn()>,
    pub flush_resize: Rc<dyn Fn()>,
    pub immediate_panel_resize: bool,
}

/// What `useTerminalFileDrop` takes.
#[derive(Clone)]
pub struct TerminalFileDrop {
    pub session_id: String,
    pub focus: Rc<dyn Fn()>,
    pub paste: Rc<dyn Fn(&str) -> bool>,
    pub shell_name: Option<String>,
    pub paste_image: Option<AgentDetectionInfo>,
}

/// The components, hooks and functions of other crates.
pub trait WorkflowsOthers {
    /// `selectAgentSession`: the session of the agent that plans this workflow.
    fn agent_session(
        &self,
        sessions: &[Shared<Session>],
        workflow_id: &str,
    ) -> Option<Shared<Session>>;
    /// `useWorkflowAgentWorking`
    fn use_workflow_agent_working(&self, workflow_id: Option<&str>) -> bool;

    /// `useTerminal`
    fn use_terminal(&self, options: TerminalOptions) -> TerminalHandle;
    /// `useTerminalRefit`
    fn use_terminal_refit(&self, refit: TerminalRefit);
    /// `mayTakeArrivalFocus`, with the page and the windows it looks at.
    fn may_take_arrival_focus(
        &self,
        session_id: &str,
        site: ArrivalFocusSite,
        pane: Option<&HtmlElement>,
    ) -> bool;
    /// `FileDropOverlay` with what `useTerminalFileDrop` gives.
    fn file_drop_overlay(&self, file_drop: TerminalFileDrop) -> Element;
    /// `TerminalFindBar`
    fn terminal_find_bar(
        &self,
        find: Rc<dyn TerminalFind>,
        session_id: &str,
        pane: &ElementRef,
    ) -> Element;

    /// `MonitorDetailContent`: a task's window that belongs to no board.
    fn monitor_detail_content(&self, input: TaskDetailRenderInput) -> Element;
}
