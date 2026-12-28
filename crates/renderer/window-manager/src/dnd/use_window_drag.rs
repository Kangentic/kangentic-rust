//! Moves a window by its title bar: to a place, to an edge, into another window, or with the tiles it is in.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::{self, ElementRef, Listener, WebEvent};
use kangentic_ui_stores_board::screen::use_effect_after_children;

use super::drop_zone::{
    CandidatePane, DragPoint, DropTarget, collect_candidate_panes, resolve_dock_target,
};
use super::gesture_page::{BrowserGestures, GesturePage, LandingPreview, Pane, Pointer, translate};
use super::snap::{detect_screen_dock_edge, snap_edge_to_geometry};
use crate::app::use_windows_app;
use crate::context::use_window_manager;
use crate::store::geometry::{
    ContainerSize, PixelRect, clamp, fractional_to_pixels, min, pixels_to_fractional,
};
use crate::store::types::{FractionalRect, SnapEdge, WindowState};
use crate::store::window_store::{DockEdge, WindowManager};
use crate::tiling::resolve_layout::{LayoutOptions, resolve_tile_layout};
use crate::tiling::tree_ops::{insert_window_into_tree, tree_contains_window};

/// A press that moved less than this is a click, in pixels.
const DRAG_ACTIVATION_PX: f64 = 4.0;
/// How far the tiles may be from the edges of the layer and still fill it.
const FOOTPRINT_FILL_TOLERANCE: f64 = 0.02;
/// Where a window goes that has no earlier place.
const USUAL_PLACE: FractionalRect = FractionalRect::new(0.2, 0.15, 0.5, 0.6);

fn footprint_fills_overlay(rect: FractionalRect) -> bool {
    let far = 1.0 - FOOTPRINT_FILL_TOLERANCE;
    rect.x <= FOOTPRINT_FILL_TOLERANCE
        && rect.y <= FOOTPRINT_FILL_TOLERANCE
        && rect.x + rect.w >= far
        && rect.y + rect.h >= far
}

/// The window a gesture is on.
#[derive(Clone)]
pub struct WindowGesture {
    pub window_id: String,
    pub manager: WindowManager,
    pub min_size: ContainerSize,
    pub page: Rc<dyn GesturePage>,
}

enum Landing {
    Edge(SnapEdge),
    Window(DropTarget),
}

/// What the press has become.
enum Move {
    /// It has not moved far enough yet.
    Press,
    Window {
        candidates: Vec<CandidatePane>,
        landing: Option<Landing>,
    },
    /// All the tiled windows together, because they do not fill the layer.
    Tiles {
        frames: Vec<Pane>,
        start: FractionalRect,
    },
}

struct DragSession {
    frame: Pane,
    start: Pointer,
    last: Pointer,
    /// In the overlay.
    start_rect: PixelRect,
    /// In the window.
    overlay: PixelRect,
    moves: Move,
}

impl DragSession {
    fn overlay_size(&self) -> ContainerSize {
        ContainerSize {
            width: self.overlay.width,
            height: self.overlay.height,
        }
    }

    /// How far the pointer is from where it began.
    fn delta(&self) -> (f64, f64) {
        (self.last.x - self.start.x, self.last.y - self.start.y)
    }

    /// [`Self::delta`], as far as the tiles can go.
    fn group_delta(&self, start: FractionalRect) -> (f64, f64) {
        let (x, y) = self.delta();
        let ContainerSize { width, height } = self.overlay_size();
        (
            clamp(x, -start.x * width, (1.0 - start.w - start.x) * width),
            clamp(y, -start.y * height, (1.0 - start.h - start.y) * height),
        )
    }

    /// Where the window is now, moved to be all in the overlay.
    fn place(&self) -> FractionalRect {
        let (x, y) = self.delta();
        let start = self.start_rect;
        let rect = PixelRect {
            left: clamp(
                start.left + x,
                0.0,
                (self.overlay.width - start.width).max(0.0),
            ),
            top: clamp(
                start.top + y,
                0.0,
                (self.overlay.height - start.height).max(0.0),
            ),
            ..start
        };
        pixels_to_fractional(rect, self.overlay_size())
    }
}

/// The drag of one window: `useWindowDrag`, without the page's events.
pub struct WindowDrag {
    of: WindowGesture,
    preview: Rc<dyn LandingPreview>,
    session: RefCell<Option<DragSession>>,
}

impl WindowDrag {
    #[must_use]
    pub fn new(of: WindowGesture, preview: Rc<dyn LandingPreview>) -> Self {
        Self {
            of,
            preview,
            session: RefCell::new(None),
        }
    }

    /// The person pressed the title bar.
    pub fn press(&self, pointer: Pointer, frame: Option<Pane>, overlay: Option<Pane>) {
        let (Some(frame), Some(overlay)) = (frame.filter(|_| pointer.button == 0), overlay) else {
            return;
        };
        let (rect, overlay) = (frame.rect(), overlay.rect());
        self.session.replace(Some(DragSession {
            frame,
            start: pointer,
            last: pointer,
            start_rect: PixelRect {
                left: rect.left - overlay.left,
                top: rect.top - overlay.top,
                ..rect
            },
            overlay,
            moves: Move::Press,
        }));
    }

    pub fn moved(&self, pointer: Pointer) {
        // It is out while it works, because it changes the store, and nothing may be borrowed then.
        let drag = self
            .session
            .borrow_mut()
            .take_if(|drag| drag.start.id == pointer.id);
        if let Some(mut drag) = drag {
            drag.last = pointer;
            self.follow(&mut drag);
            self.session.replace(Some(drag));
        }
    }

    fn follow(&self, drag: &mut DragSession) {
        if matches!(drag.moves, Move::Press) {
            let (x, y) = drag.delta();
            if x.abs() < DRAG_ACTIVATION_PX && y.abs() < DRAG_ACTIVATION_PX {
                return;
            }
            self.activate(drag);
        }
        if let Move::Tiles { frames, start } = &drag.moves {
            let (x, y) = drag.group_delta(*start);
            set_transform(frames, &translate(x, y));
            return;
        }
        let (delta_x, delta_y) = drag.delta();
        drag.frame
            .set_style("transform", &translate(delta_x, delta_y));
        let point = DragPoint {
            x: drag.last.x - drag.overlay.left,
            y: drag.last.y - drag.overlay.top,
            delta_x,
            delta_y,
        };
        let size = drag.overlay_size();
        let Move::Window {
            candidates,
            landing,
        } = &mut drag.moves
        else {
            return;
        };
        if let Some(edge) = detect_screen_dock_edge(point.x, point.y, size) {
            *landing = Some(Landing::Edge(edge));
            let place = snap_edge_to_geometry(edge);
            self.preview.show(fractional_to_pixels(place, size));
            return;
        }
        let target = resolve_dock_target(point, candidates);
        match &target {
            Some(target) => self.preview.show(self.landing_rect(target, size)),
            None => self.preview.hide(),
        }
        *landing = target.map(Landing::Window);
    }

    /// The press is a drag now.
    fn activate(&self, drag: &mut DragSession) {
        let state = self.of.manager.get();
        let is_tiled = state
            .window(&self.of.window_id)
            .is_some_and(|window| window.state == WindowState::Tiled);
        if is_tiled && !footprint_fills_overlay(state.tile_tree_rect) {
            let tiled = state
                .windows
                .values()
                .filter(|window| window.state == WindowState::Tiled);
            let frame = |id: &str| self.of.page.by_test_id(&format!("window-frame-{id}"));
            drag.moves = Move::Tiles {
                frames: tiled.filter_map(|window| frame(&window.id)).collect(),
                start: state.tile_tree_rect,
            };
            drag.frame.hold_pointer(drag.start.id);
            return;
        }
        self.undock_under_pointer(drag);
        drag.frame.hold_pointer(drag.start.id);
        let state = self.of.manager.get();
        let candidates = collect_candidate_panes(
            &self.of.window_id,
            &state.windows,
            state.tile_tree.as_ref(),
            drag.overlay_size(),
            state.tile_tree_rect,
        );
        drag.moves = Move::Window {
            candidates,
            landing: None,
        };
    }

    /// Gives a window that is maximized, snapped or tiled the size it had before, under the pointer.
    fn undock_under_pointer(&self, drag: &mut DragSession) {
        let WindowGesture {
            window_id,
            manager,
            min_size,
            ..
        } = &self.of;
        let state = manager.get();
        let window = state
            .window(window_id)
            .filter(|window| window.state != WindowState::Floating);
        let Some(window) = window else {
            return;
        };
        let restore = window.restore_geometry.unwrap_or(USUAL_PLACE);
        let tree = state.tile_tree.as_ref();
        if tree.is_some_and(|tree| tree_contains_window(tree, window_id)) {
            manager.untile_window(window_id);
        }
        let (overlay, before) = (drag.overlay, drag.start_rect);
        let extent =
            |share: f64, least: f64, whole: f64| clamp(share * whole, min(least, whole), whole);
        let width = extent(restore.w, min_size.width, overlay.width);
        let height = extent(restore.h, min_size.height, overlay.height);
        let (pointer_x, pointer_y) = (drag.last.x - overlay.left, drag.last.y - overlay.top);
        let grab_x = if before.width > 0.0 {
            clamp((pointer_x - before.left) / before.width, 0.0, 1.0)
        } else {
            0.5
        };
        let grab_y = clamp(pointer_y - before.top, 0.0, height);
        let rect = PixelRect {
            left: clamp(
                pointer_x - grab_x * width,
                0.0,
                (overlay.width - width).max(0.0),
            ),
            top: clamp(pointer_y - grab_y, 0.0, (overlay.height - height).max(0.0)),
            width,
            height,
        };
        manager.set_geometry(window_id, pixels_to_fractional(rect, drag.overlay_size()));
        drag.start_rect = rect;
        drag.start = drag.last;
    }

    /// What the window would get beside the one it is over.
    fn landing_rect(&self, target: &DropTarget, overlay: ContainerSize) -> PixelRect {
        let state = self.of.manager.get();
        let tree = state
            .tile_tree
            .as_ref()
            .filter(|tree| tree_contains_window(tree, &target.target_window_id));
        let landed = tree.and_then(|tree| {
            let tree = insert_window_into_tree(
                tree,
                &target.target_window_id,
                &self.of.window_id,
                "__preview_leaf__".to_owned(),
                "__preview_split__".to_owned(),
                target.side,
            );
            let footprint = state.tile_tree_rect;
            let size = ContainerSize {
                width: footprint.w * overlay.width,
                height: footprint.h * overlay.height,
            };
            let options = LayoutOptions {
                left: footprint.x * overlay.width,
                top: footprint.y * overlay.height,
                ..LayoutOptions::default()
            };
            let layout = resolve_tile_layout(&tree, size, options);
            layout.rects.get(&self.of.window_id).copied()
        });
        landed.unwrap_or(target.preview_rect)
    }

    /// The pointer let go or was taken away, on the frame or on something in it.
    pub fn released(&self, pointer: Pointer) {
        if let Some(drag) = self.session.borrow_mut().as_mut()
            && drag.start.id == pointer.id
        {
            drag.last = pointer;
        }
        // Kept from the original: another pointer that lets go ends the drag as well.
        self.finish();
    }

    /// The app lost the focus or went out of sight, and may not hear of the release.
    pub fn interrupted(&self) {
        let is_dragging = self.session.borrow().is_some();
        if is_dragging {
            self.finish();
        }
    }

    fn finish(&self) {
        let drag = self.session.take();
        self.preview.hide();
        let Some(drag) = drag else {
            return;
        };
        drag.frame.release_pointer(drag.start.id);
        if let Move::Window {
            landing: Some(landing),
            ..
        } = &drag.moves
        {
            let land = self.land(landing, &drag);
            drag.frame.change_layout(land);
            return;
        }
        drag.frame.set_style("transform", "");
        let manager = &self.of.manager;
        match &drag.moves {
            Move::Press => {}
            Move::Window { .. } => manager.set_geometry(&self.of.window_id, drag.place()),
            Move::Tiles { frames, start } => {
                set_transform(frames, "");
                let (x, y) = drag.group_delta(*start);
                manager.set_tile_tree_rect(FractionalRect {
                    x: start.x + x / drag.overlay.width,
                    y: start.y + y / drag.overlay.height,
                    ..*start
                });
            }
        }
    }

    fn land(&self, landing: &Landing, drag: &DragSession) -> Box<dyn FnOnce()> {
        let WindowGesture {
            window_id: id,
            manager,
            min_size,
            ..
        } = self.of.clone();
        let (frame, overlay) = (Rc::clone(&drag.frame), drag.overlay_size());
        let dock = |edge| {
            let (manager, id) = (manager.clone(), id.clone());
            Box::new(move || {
                manager.dock_window(&id, edge);
                manager.enforce_min_pane_size(min_size, overlay);
            })
        };
        let act: Box<dyn FnOnce()> = match landing {
            Landing::Window(target) => {
                let (target_id, side) = (target.target_window_id.clone(), target.side);
                Box::new(move || {
                    manager.dock_into_window(&id, &target_id, side);
                    manager.enforce_min_pane_size(min_size, overlay);
                })
            }
            Landing::Edge(SnapEdge::Left) => dock(DockEdge::Left),
            Landing::Edge(SnapEdge::Right) => dock(DockEdge::Right),
            Landing::Edge(SnapEdge::Maximize) => Box::new(move || manager.maximize_window(&id)),
            Landing::Edge(SnapEdge::Bottom) => {
                Box::new(move || manager.snap_window(&id, snap_edge_to_geometry(SnapEdge::Bottom)))
            }
        };
        Box::new(move || {
            frame.set_style("transform", "");
            act();
        })
    }

    /// Escape: puts everything back. Gives whether there was a drag.
    pub fn cancel(&self) -> bool {
        let drag = self
            .session
            .borrow_mut()
            .take_if(|drag| !matches!(drag.moves, Move::Press));
        let Some(drag) = drag else {
            return false;
        };
        self.preview.hide();
        drag.frame.release_pointer(drag.start.id);
        drag.frame.set_style("transform", "");
        if let Move::Tiles { frames, .. } = &drag.moves {
            set_transform(frames, "");
        }
        true
    }
}

fn set_transform(frames: &[Pane], transform: &str) {
    for frame in frames {
        frame.set_style("transform", transform);
    }
}

/// What a frame does with the pointer's events. A clone is the same.
#[derive(Clone)]
pub struct WindowDragHandlers {
    drag: Rc<WindowDrag>,
    page: BrowserGestures,
    frame: ElementRef,
    overlay: ElementRef,
}

impl WindowDragHandlers {
    pub fn title_bar_pointer_down(&self, event: &PointerEvent) {
        if let Some(pointer) = event.web().and_then(|event| Pointer::of(&event)) {
            let (frame, overlay) = (self.page.pane(&self.frame), self.page.pane(&self.overlay));
            self.drag.press(pointer, frame, overlay);
        }
    }

    pub fn frame_pointer_move(&self, event: &PointerEvent) {
        if let Some(pointer) = event.web().and_then(|event| Pointer::of(&event)) {
            self.drag.moved(pointer);
        }
    }

    /// For `onpointerup` and `onpointercancel`.
    pub fn frame_pointer_up(&self, event: &PointerEvent) {
        if let Some(pointer) = event.web().and_then(|event| Pointer::of(&event)) {
            self.drag.released(pointer);
        }
    }
}

pub fn use_window_drag(
    window_id: &str,
    frame: &ElementRef,
    overlay: &ElementRef,
) -> WindowDragHandlers {
    let app = use_windows_app();
    let layer = use_window_manager();
    let handlers = use_hook(|| {
        let page = app.gestures();
        let of = WindowGesture {
            window_id: window_id.to_owned(),
            manager: layer.manager.clone(),
            min_size: layer.layer.min_size,
            page: Rc::new(page.clone()),
        };
        WindowDragHandlers {
            drag: Rc::new(WindowDrag::new(of, Rc::new(layer.snap.clone()))),
            page,
            frame: frame.clone(),
            overlay: overlay.clone(),
        }
    });
    let drag = Rc::clone(&handlers.drag);
    use_effect_after_children((), move |()| {
        let (window, document) = (page::window()?, page::document()?);
        let escape = {
            let drag = Rc::clone(&drag);
            // Before a dialog in the window hears it.
            Listener::capture(&window, "keydown", move |event| {
                if page::is_key(&event, "Escape") && drag.cancel() {
                    event.prevent_default();
                    event.stop_immediate_propagation();
                }
            })
        };
        let blur = {
            let drag = Rc::clone(&drag);
            Listener::bubble(&window, "blur", move |_| drag.interrupted())
        };
        let page = document.clone();
        let hidden = Listener::bubble(&document, "visibilitychange", move |_| {
            if page.hidden() {
                drag.interrupted();
            }
        });
        Some((escape, blur, hidden))
    });
    handlers
}
