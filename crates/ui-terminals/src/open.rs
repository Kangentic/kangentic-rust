//! What the terminals and the monitor take from crates that are not ported yet. `open` in `Cargo.toml` lists the
//! originals, and the task that joins the screens gives the real ones.

use dioxus::prelude::*;
use kangentic_shared_types::Swimlane;
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_stores_board::Rows;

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

/// The components and hooks of other crates. One that reads a store reads its signal, so the component that calls
/// it is drawn again when the store changes. One named `use_` is a hook.
pub trait TerminalsOthers {
    /// `useValuePulse`: gives the element a short highlight when `value` changes. With another `reset_key` the
    /// value belongs to something else, and nothing is highlighted. `None` is a value nobody reported yet, which
    /// is not the same as an empty one.
    fn use_value_pulse(&self, value: Option<String>, reset_key: &str) -> ElementRef;

    /// `useTaskDetailHost`: what the window around a task gives everything in it.
    fn use_task_detail_host(&self) -> TaskDetailHostFields;
}
