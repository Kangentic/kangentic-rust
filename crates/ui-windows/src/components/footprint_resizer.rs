use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use dioxus::prelude::*;
use kangentic_ui_common::page::{ElementRef, WebEvent, stop, use_element_ref};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::use_effect_after_children;

use crate::app::use_windows_app;
use crate::context::use_window_manager;
use crate::dnd::gesture_page::{GesturePage, LayoutPanes, Pane, Pointer, length, place};
use crate::store::geometry::{ContainerSize, PixelRect, clamp, max, min};
use crate::store::types::{FractionalRect, TileTree};
use crate::store::window_store::WindowManager;
use crate::terminal::manager_resize_gate::{ManagerResizeGate, ManagerResizeGesture};
use crate::tiling::resolve_layout::{LayoutOptions, TileLayout, resolve_tile_layout};

/// The least part of the layer that the tiles take.
const MIN_FOOTPRINT: f64 = 0.15;

/// An outer edge of the tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FootprintEdge {
    Left,
    Right,
    Top,
    Bottom,
}

impl FootprintEdge {
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }

    const fn is_vertical_bar(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    /// The size along the way this edge moves.
    fn extent(self, size: ContainerSize) -> f64 {
        if self.is_vertical_bar() {
            size.width
        } else {
            size.height
        }
    }
}

/// An edge, and the tiles it is on.
#[derive(Debug, Clone, PartialEq)]
pub struct FootprintPlace {
    pub edge: FootprintEdge,
    pub tile_tree: TileTree,
    /// The part of the layer that the tiles take.
    pub tile_tree_rect: FractionalRect,
    pub container: ContainerSize,
    pub gap_px: f64,
    pub seam_px: f64,
}

impl FootprintPlace {
    /// Where the tiles are for a part of the layer.
    fn footprint(&self, part: FractionalRect) -> PixelRect {
        PixelRect {
            left: part.x * self.container.width,
            top: part.y * self.container.height,
            width: part.w * self.container.width,
            height: part.h * self.container.height,
        }
    }

    fn layout(&self, footprint: PixelRect) -> TileLayout {
        let size = ContainerSize {
            width: footprint.width,
            height: footprint.height,
        };
        let options = LayoutOptions {
            gap_px: self.gap_px,
            seam_px: self.seam_px,
            left: footprint.left,
            top: footprint.top,
            min_pane: None,
        };
        resolve_tile_layout(&self.tile_tree, size, options)
    }

    /// The strip over the edge that the person can take. It stays in the layer.
    #[must_use]
    pub fn strip(&self, part: FractionalRect) -> PixelRect {
        let tiles = self.footprint(part);
        let half = self.seam_px / 2.0;
        let held = |place: f64, whole: f64| min(max(0.0, place), max(0.0, whole - self.seam_px));
        let across = |left: f64| PixelRect {
            left: held(left - half, self.container.width),
            width: self.seam_px,
            ..tiles
        };
        let along = |top: f64| PixelRect {
            top: held(top - half, self.container.height),
            height: self.seam_px,
            ..tiles
        };
        match self.edge {
            FootprintEdge::Left => across(tiles.left),
            FootprintEdge::Right => across(tiles.left + tiles.width),
            FootprintEdge::Top => along(tiles.top),
            FootprintEdge::Bottom => along(tiles.top + tiles.height),
        }
    }

    /// The least part that leaves every pane its least size.
    fn min_footprint(&self, layout: &TileLayout, min_size: ContainerSize) -> f64 {
        let footprint = self.footprint(self.tile_tree_rect);
        let whole = self.edge.extent(ContainerSize {
            width: footprint.width,
            height: footprint.height,
        });
        let container = self.edge.extent(self.container);
        let smallest = layout.rects.values().fold(1.0, |smallest, rect| {
            let pane = self.edge.extent(ContainerSize {
                width: rect.width,
                height: rect.height,
            });
            if whole > 0.0 {
                min(smallest, pane / whole)
            } else {
                smallest
            }
        });
        if smallest > 0.0 && container > 0.0 {
            let least = self.edge.extent(min_size) / smallest / container;
            min(1.0, max(MIN_FOOTPRINT, least))
        } else {
            MIN_FOOTPRINT
        }
    }

    /// The part with this edge at the pointer.
    fn dragged_to(&self, x: f64, y: f64, least: f64) -> FractionalRect {
        let part = self.tile_tree_rect;
        let (right, bottom) = (part.x + part.w, part.y + part.h);
        let (x, y) = (x / self.container.width, y / self.container.height);
        match self.edge {
            FootprintEdge::Left => {
                let left = clamp(x, 0.0, right - least);
                FractionalRect::new(left, part.y, right - left, part.h)
            }
            FootprintEdge::Right => {
                let right = clamp(x, part.x + least, 1.0);
                FractionalRect::new(part.x, part.y, right - part.x, part.h)
            }
            FootprintEdge::Top => {
                let top = clamp(y, 0.0, bottom - least);
                FractionalRect::new(part.x, top, part.w, bottom - top)
            }
            FootprintEdge::Bottom => {
                let bottom = clamp(y, part.y + least, 1.0);
                FractionalRect::new(part.x, part.y, part.w, bottom - part.y)
            }
        }
    }
}

struct FootprintSession {
    pointer_id: i32,
    /// The left and the top of the overlay in the window.
    overlay_at: (f64, f64),
    overlay: Pane,
    resizer: Pane,
    panes: LayoutPanes,
    footprint: Cell<FractionalRect>,
    min_footprint: f64,
    gesture: RefCell<Option<ManagerResizeGesture>>,
}

impl FootprintSession {
    fn end_gesture(&self) {
        let gesture = self.gesture.take();
        if let Some(gesture) = gesture {
            gesture.end();
        }
    }
}

struct Inner {
    manager: WindowManager,
    min_size: ContainerSize,
    page: Rc<dyn GesturePage>,
    gate: ManagerResizeGate,
    on_dragging: Box<dyn Fn(bool)>,
    session: RefCell<Option<Rc<FootprintSession>>>,
}

/// The drag of one outer edge. A clone is the same.
#[derive(Clone)]
pub struct FootprintDrag(Rc<Inner>);

impl FootprintDrag {
    /// `on_dragging` hears when a drag begins and when it ends.
    #[must_use]
    pub fn new(
        manager: WindowManager,
        min_size: ContainerSize,
        page: Rc<dyn GesturePage>,
        gate: ManagerResizeGate,
        on_dragging: impl Fn(bool) + 'static,
    ) -> Self {
        Self(Rc::new(Inner {
            manager,
            min_size,
            page,
            gate,
            on_dragging: Box::new(on_dragging),
            session: RefCell::new(None),
        }))
    }

    /// The person pressed the edge. Gives whether it begins a drag, and then nothing around it hears the press.
    #[must_use]
    pub fn press(&self, at: &FootprintPlace, pointer: Pointer, resizer: Pane, overlay: Option<Pane>) -> bool {
        let is_free = pointer.button == 0 && self.0.session.borrow().is_none();
        let Some(overlay) = overlay.filter(|_| is_free) else {
            return false;
        };
        let overlay_rect = overlay.rect();
        let layout = at.layout(at.footprint(at.tile_tree_rect));
        let panes = LayoutPanes::find(&*self.0.page, &layout);
        resizer.hold_pointer(pointer.id);
        let session = Rc::new(FootprintSession {
            pointer_id: pointer.id,
            overlay_at: (overlay_rect.left, overlay_rect.top),
            overlay,
            resizer,
            panes,
            footprint: Cell::new(at.tile_tree_rect),
            min_footprint: at.min_footprint(&layout, self.0.min_size),
            gesture: RefCell::new(None),
        });
        let abandon = {
            let (drag, session) = (Rc::downgrade(&self.0), Rc::downgrade(&session));
            move || Inner::finish(&drag, &session)
        };
        let gesture = self.0.gate.begin("footprint-edge", pointer.id, abandon);
        session.gesture.replace(Some(gesture));
        self.0.session.replace(Some(session));
        (self.0.on_dragging)(true);
        true
    }

    pub fn moved(&self, at: &FootprintPlace, pointer: Pointer) {
        let session = self.0.session.borrow().clone();
        let Some(session) = session.filter(|session| session.pointer_id == pointer.id) else {
            return;
        };
        let (left, top) = session.overlay_at;
        let next = at.dragged_to(pointer.x - left, pointer.y - top, session.min_footprint);
        session.footprint.set(next);
        session.panes.place(&at.layout(at.footprint(next)));
        place(&*session.resizer, at.strip(next));
    }

    /// The pointer let go or was taken away.
    pub fn released(&self, pointer_id: i32) {
        let session = self.0.session.borrow().clone();
        if let Some(session) = session.filter(|session| session.pointer_id == pointer_id) {
            session.resizer.release_pointer(pointer_id);
            Inner::finish(&Rc::downgrade(&self.0), &Rc::downgrade(&session));
        }
    }

    /// The edge is gone. Its drag holds the terminals no longer.
    pub fn leave(&self) {
        let session = self.0.session.take();
        if let Some(session) = session {
            session.end_gesture();
        }
    }
}

impl Inner {
    fn finish(drag: &Weak<Self>, session: &Weak<FootprintSession>) {
        let (Some(drag), Some(session)) = (drag.upgrade(), session.upgrade()) else {
            return;
        };
        let is_open = |open: &mut Rc<FootprintSession>| Rc::ptr_eq(open, &session);
        let open = drag.session.borrow_mut().take_if(is_open);
        if open.is_none() {
            return;
        }
        (drag.on_dragging)(false);
        let overlay = Rc::clone(&session.overlay);
        overlay.change_layout(Box::new(move || {
            drag.manager.set_tile_tree_rect(session.footprint.get());
            session.end_gesture();
        }));
    }
}

/// An outer edge of the tiled windows, to drag. All of them grow and shrink together.
#[component]
pub fn FootprintResizer(at: FootprintPlace, overlay: ElementRef) -> Element {
    let app = use_windows_app();
    let layer = use_window_manager();
    let dragging = use_signal(|| false);
    let element = use_element_ref();
    let page = use_hook(|| app.gestures());
    let drag = use_hook(|| {
        FootprintDrag::new(
            layer.manager.clone(),
            layer.layer.min_size,
            Rc::new(page.clone()),
            app.resizes.gate().clone(),
            move |is_dragging| {
                let mut dragging = dragging;
                dragging.set(is_dragging);
            },
        )
    });
    let leaves = drag.clone();
    use_effect_after_children((), move |()| Subscription::new(move || leaves.leave()));
    let strip = at.strip(at.tile_tree_rect);
    let edge = at.edge.as_str();
    let (class, line) = if at.edge.is_vertical_bar() {
        (
            "group pointer-events-auto absolute z-[2000000000] cursor-col-resize",
            "absolute transition-colors inset-y-0 left-1/2 -translate-x-1/2 w-0.5",
        )
    } else {
        (
            "group pointer-events-auto absolute z-[2000000000] cursor-row-resize",
            "absolute transition-colors inset-x-0 top-1/2 -translate-y-1/2 h-0.5",
        )
    };
    let tone = if dragging() {
        "bg-accent"
    } else {
        "bg-transparent group-hover:bg-accent"
    };
    let pointer = |event: &PointerEvent| event.web().and_then(|event| Pointer::of(&event));
    let press = {
        let (drag, element, at) = (drag.clone(), element.clone(), at.clone());
        move |event: PointerEvent| {
            let (Some(pointer), Some(resizer)) = (pointer(&event), page.pane(&element)) else {
                return;
            };
            if drag.press(&at, pointer, resizer, page.pane(&overlay)) {
                stop(&event);
            }
        }
    };
    let moves = {
        let drag = drag.clone();
        move |event: PointerEvent| {
            if let Some(pointer) = pointer(&event) {
                drag.moved(&at, pointer);
            }
        }
    };
    let release = use_callback(move |event: PointerEvent| {
        if let Some(pointer) = pointer(&event) {
            drag.released(pointer.id);
        }
    });
    rsx! {
        div {
            onmounted: move |event| element.keep(&event),
            onpointerdown: press,
            onpointermove: moves,
            onpointerup: move |event| release.call(event),
            onpointercancel: move |event| release.call(event),
            class,
            left: length(strip.left),
            top: length(strip.top),
            width: length(strip.width),
            height: length(strip.height),
            "data-testid": "footprint-resizer-{edge}",
            div { class: "{line} {tone}" }
        }
    }
}
