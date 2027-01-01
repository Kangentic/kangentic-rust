//! The divider between the two parts of a task's window.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_hooks::input::panel_drag::{PanelCursor, PanelDrag, start_panel_drag};
use kangentic_ui_hooks::reactive::{Live, use_live, use_store};
use kangentic_ui_hooks::tasks::task_split_ratio::{
    DEFAULT_SPLIT_RATIO, displayed_split_ratio, split_ratio_from_pointer,
};

use crate::frame::{Frame, use_frame};

/// The drag of one divider. A clone is the same one.
#[derive(Clone)]
pub struct SplitDrag {
    frame: Frame,
    /// What the drag shows until it ends. Then the store has it.
    live_ratio: Live<f64>,
    is_resizing: Live<bool>,
}

fn stored_ratio(frame: &Frame, task_id: &str) -> f64 {
    let state = frame.sessions.get();
    state
        .divider_ratio
        .get(task_id)
        .map_or(DEFAULT_SPLIT_RATIO, |ratio| ratio.get())
}

impl SplitDrag {
    #[must_use]
    pub fn new(frame: Frame) -> Self {
        Self {
            frame,
            live_ratio: Live::default(),
            is_resizing: Live::default(),
        }
    }

    /// Begins to drag. `container` gives the left edge and the width of what the divider parts.
    pub fn begin(&self, task_id: &str, container: impl Fn() -> (f64, f64) + 'static) -> PanelDrag {
        let start = stored_ratio(&self.frame, task_id);
        self.is_resizing.set(|resizing| resizing.0 = true);
        self.live_ratio.set(|ratio| ratio.0 = start);
        let latest = Rc::new(Cell::new(start));
        let (moves, moved) = (self.live_ratio.clone(), Rc::clone(&latest));
        let (frame, is_resizing, task_id) = (
            self.frame.clone(),
            self.is_resizing.clone(),
            task_id.to_owned(),
        );
        PanelDrag {
            cursor: Some(PanelCursor::Column),
            on_move: Box::new(move |at| {
                let (left, width) = container();
                if let Some(next) = split_ratio_from_pointer(at.x, left, width) {
                    moves.set(|ratio| ratio.0 = next);
                    moved.set(next);
                }
            }),
            on_release: Box::new(move || {
                is_resizing.set(|resizing| resizing.0 = false);
                frame.host.set_divider_ratio(&task_id, latest.get());
                frame.resize_terminals_on_next_frame();
            }),
        }
    }
}

/// What `useTaskSplitResize` gives.
#[derive(Clone)]
pub struct TaskSplitResize {
    /// The left part's share of the width.
    pub ratio: f64,
    pub is_resizing: bool,
    /// For a press on the divider.
    pub onresizestart: Callback<MouseEvent>,
    /// What the press begins.
    pub drag: SplitDrag,
}

/// `container` is the element with both parts in it.
#[must_use]
pub fn use_task_split_resize(task_id: &str, container: &ElementRef) -> TaskSplitResize {
    let frame = use_frame();
    let id = task_id.to_owned();
    let stored = use_store(&frame.sessions, move |state| {
        let ratio = state.divider_ratio.get(&id);
        ratio.map_or(DEFAULT_SPLIT_RATIO, |ratio| ratio.get())
    });
    let drag = use_hook(|| SplitDrag::new(frame));
    let (live, is_resizing) = (use_live(&drag.live_ratio), use_live(&drag.is_resizing));
    let (id, container, presses) = (task_id.to_owned(), container.clone(), drag.clone());
    let onresizestart = use_callback(move |press: MouseEvent| {
        let Some(container) = container.get() else {
            return;
        };
        let measure = move || {
            let rect = container.get_bounding_client_rect();
            (rect.left(), rect.width())
        };
        start_panel_drag(&press, presses.begin(&id, measure));
    });
    TaskSplitResize {
        ratio: displayed_split_ratio(is_resizing, live, stored),
        is_resizing,
        onresizestart,
        drag,
    }
}
