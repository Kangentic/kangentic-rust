//! The width of the sidebar, and whether it is open.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{AppConfig, ConfigPatch, Number};
use kangentic_ui_hooks::input::panel_drag::{
    PanelCursor, PanelDrag, press_point, start_panel_drag,
};
use kangentic_ui_hooks::reactive::{Live, use_effect_with, use_live};
use kangentic_ui_utils_board::input::folding_edge_drag::{
    FoldingEdgeDrag, resolve_folding_edge_drag,
};
use kangentic_window_api::messages::config;
use serde_json::{Value, json};

use crate::frame::{Frame, use_frame};

const MIN_WIDTH: f64 = 200.0;
const MAX_WIDTH: f64 = 400.0;
/// How far the pointer has to go before a press is a drag.
const DRAG_ACTIVATION_DISTANCE: f64 = 5.0;

/// The sidebar's edge. A clone is the same one.
#[derive(Clone)]
pub struct SidebarEdge(Rc<EdgeParts>);

struct EdgeParts {
    frame: Frame,
    open: Live<bool>,
    width: Live<f64>,
    is_resizing: Live<bool>,
    /// The width to open with again.
    latest_width: Cell<f64>,
    was_closed_by_drag: Cell<bool>,
    /// The width of the settings that was taken over last.
    saved_width: Cell<f64>,
}

impl SidebarEdge {
    #[must_use]
    pub fn new(frame: Frame, is_open: bool, saved_width: f64) -> Self {
        let edge = EdgeParts {
            frame,
            open: Live::default(),
            width: Live::default(),
            is_resizing: Live::default(),
            latest_width: Cell::new(saved_width),
            was_closed_by_drag: Cell::new(false),
            saved_width: Cell::new(saved_width),
        };
        edge.open.set(|open| open.0 = is_open);
        edge.width.set(|width| width.0 = saved_width);
        Self(Rc::new(edge))
    }

    /// Follows the width of the settings, when that is another one than the last time. A drag saves its width past
    /// the store, so the store's older one must not count again.
    pub fn follow_saved(&self, saved_width: f64) {
        #[expect(
            clippy::float_cmp,
            reason = "the original compares the numbers themselves"
        )]
        let is_known = self.0.saved_width.replace(saved_width) == saved_width;
        if !is_known && (MIN_WIDTH..=MAX_WIDTH).contains(&saved_width) {
            self.set_width(saved_width);
        }
    }

    fn set_width(&self, width: f64) {
        self.0.width.set(|now| now.0 = width);
        self.0.latest_width.set(width);
    }

    fn set_open(&self, is_open: bool) {
        self.0.open.set(|open| open.0 = is_open);
    }

    fn save(&self, patch: Value) {
        if let Value::Object(patch) = patch {
            let config = ConfigPatch(patch);
            self.0.frame.ask_unhandled(config::Set { config });
        }
    }

    pub fn toggle(&self) {
        let opens = !self.0.open.get().0;
        if opens {
            let latest = if self.0.was_closed_by_drag.replace(false) {
                MAX_WIDTH
            } else {
                self.0.latest_width.get()
            };
            self.set_width(if latest >= MIN_WIDTH {
                latest
            } else {
                MAX_WIDTH
            });
        }
        self.set_open(opens);
        self.save(json!({ "sidebarVisible": opens }));
    }

    /// Begins to drag from a press at `start_x`. A closed sidebar opens from nothing.
    #[must_use]
    pub fn begin(&self, start_x: f64) -> PanelDrag {
        let was_closed = !self.0.open.get().0;
        let start_width = if was_closed {
            0.0
        } else {
            self.0.latest_width.get()
        };
        let is_dragging = Rc::new(Cell::new(false));
        let is_folded = Rc::new(Cell::new(was_closed));
        let (moves, drags, folds) = (self.clone(), Rc::clone(&is_dragging), Rc::clone(&is_folded));
        let released = self.clone();
        PanelDrag {
            // Only once the press is a drag.
            cursor: None,
            on_move: Box::new(move |at| {
                let moved = at.x - start_x;
                if !drags.get() {
                    if moved.abs() < DRAG_ACTIVATION_DISTANCE {
                        return;
                    }
                    drags.set(true);
                    moves.0.is_resizing.set(|resizing| resizing.0 = true);
                    moves.0.frame.page.set_body_cursor(PanelCursor::Column);
                }
                moves.drag_to(start_width + moved, &folds);
            }),
            on_release: Box::new(move || {
                if is_dragging.get() {
                    released.end_drag(is_folded.get());
                }
            }),
        }
    }

    fn drag_to(&self, raw: f64, is_folded: &Cell<bool>) {
        let step = resolve_folding_edge_drag(FoldingEdgeDrag {
            raw,
            min_width: MIN_WIDTH,
            max_width: MAX_WIDTH,
        });
        if step.collapsed {
            if !is_folded.replace(true) {
                self.set_open(false);
            }
            return;
        }
        self.set_width(step.width);
        if is_folded.replace(false) || !self.0.open.get().0 {
            self.set_open(true);
        }
    }

    fn end_drag(&self, is_folded: bool) {
        self.0.is_resizing.set(|resizing| resizing.0 = false);
        self.set_open(!is_folded);
        if is_folded {
            self.0.was_closed_by_drag.set(true);
            self.save(json!({ "sidebarVisible": false }));
        } else {
            let width = Number::new(self.0.latest_width.get());
            self.save(json!({ "sidebar": { "width": width }, "sidebarVisible": true }));
        }
        self.0.frame.resize_terminals_on_next_frame();
    }
}

/// What `useSidebarResize` gives.
#[derive(Clone)]
pub struct SidebarResize {
    pub open: bool,
    pub width: f64,
    pub is_resizing: bool,
    /// Whether a change may move by now. The first drawing must not.
    pub ready: bool,
    pub toggle: Callback<()>,
    /// For a press on the edge.
    pub onresizestart: Callback<MouseEvent>,
    /// What the press drags.
    pub edge: SidebarEdge,
}

#[must_use]
pub fn use_sidebar_resize(config: &AppConfig) -> SidebarResize {
    let frame = use_frame();
    let saved_width = config.sidebar.width.get();
    let edge = use_hook(|| SidebarEdge::new(frame.clone(), config.sidebar_visible, saved_width));
    edge.follow_saved(saved_width);
    let ready = use_hook(Live::<bool>::default);
    let begins = ready.clone();
    use_effect_with((), move |()| {
        Some(frame.next_frame(move || {
            begins.set(|ready| ready.0 = true);
        }))
    });
    let (toggles, drags) = (edge.clone(), edge.clone());
    SidebarResize {
        open: use_live(&edge.0.open),
        width: use_live(&edge.0.width),
        is_resizing: use_live(&edge.0.is_resizing),
        ready: use_live(&ready),
        toggle: use_callback(move |()| toggles.toggle()),
        onresizestart: use_callback(move |press: MouseEvent| {
            start_panel_drag(&press, drags.begin(press_point(&press).x));
        }),
        edge,
    }
}
