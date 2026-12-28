use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use dioxus::prelude::*;
use kangentic_ui_common::page::{ElementRef, WebEvent, stop, use_element_ref};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::use_effect_after_children;

use crate::app::use_windows_app;
use crate::context::use_window_manager;
use crate::dnd::gesture_page::{GesturePage, LayoutPanes, Pane, Pointer, change_layout, length};
use crate::store::geometry::{ContainerSize, max, min};
use crate::store::types::{SplitDirection, TileTree};
use crate::store::window_store::WindowManager;
use crate::terminal::manager_resize_gate::{ManagerResizeGate, ManagerResizeGesture};
use crate::tiling::resolve_layout::{LayoutOptions, TileLayout, TileSeam, resolve_tile_layout};
use crate::tiling::tree_ops::{clamp_tile_ratio, seam_pair_ratio, set_seam_ratio};

/// A seam, and the tiles it is in.
#[derive(Debug, Clone, PartialEq)]
pub struct SeamPlace {
    pub seam: TileSeam,
    pub tile_tree: TileTree,
    pub tree_size: ContainerSize,
    /// How the layer lays the tiles out.
    pub options: LayoutOptions,
}

impl SeamPlace {
    fn is_horizontal(&self) -> bool {
        self.seam.direction == SplitDirection::Horizontal
    }

    /// The size of the two panes together along the split, and the least size of one.
    fn extents(&self, min_size: ContainerSize) -> (f64, f64) {
        if self.is_horizontal() {
            (self.seam.bounds.width, min_size.width)
        } else {
            (self.seam.bounds.height, min_size.height)
        }
    }

    /// Whether the two panes have room to give each other.
    #[must_use]
    pub fn is_movable(&self, min_size: ContainerSize) -> bool {
        let (extent, least) = self.extents(min_size);
        extent - 2.0 * least > 1.0
    }

    fn layout(&self, tree: &TileTree) -> TileLayout {
        resolve_tile_layout(tree, self.tree_size, self.options)
    }
}

struct SeamSession {
    pointer_id: i32,
    /// The left and the top of the overlay in the window.
    overlay_at: (f64, f64),
    overlay: Pane,
    splitter: Pane,
    panes: LayoutPanes,
    split_id: String,
    index: usize,
    /// There is none before the pointer moved.
    ratio: Cell<Option<f64>>,
    gesture: RefCell<Option<ManagerResizeGesture>>,
}

impl SeamSession {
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
    session: RefCell<Option<Rc<SeamSession>>>,
}

/// The drag of one seam. A clone is the same.
#[derive(Clone)]
pub struct SeamDrag(Rc<Inner>);

impl SeamDrag {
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

    /// The person pressed the seam. Gives whether it begins a drag, and then nothing around it hears the press.
    #[must_use]
    pub fn press(
        &self,
        at: &SeamPlace,
        pointer: Pointer,
        splitter: Pane,
        overlay: Option<Pane>,
    ) -> bool {
        let is_free = pointer.button == 0 && self.0.session.borrow().is_none();
        let is_free = is_free && at.is_movable(self.0.min_size);
        let Some(overlay) = overlay.filter(|_| is_free) else {
            return false;
        };
        let overlay_rect = overlay.rect();
        let panes = LayoutPanes::find(&*self.0.page, &at.layout(&at.tile_tree));
        splitter.hold_pointer(pointer.id);
        let session = Rc::new(SeamSession {
            pointer_id: pointer.id,
            overlay_at: (overlay_rect.left, overlay_rect.top),
            overlay,
            splitter,
            panes,
            split_id: at.seam.split_id.clone(),
            index: at.seam.index,
            ratio: Cell::new(None),
            gesture: RefCell::new(None),
        });
        let abandon = {
            let (drag, session) = (Rc::downgrade(&self.0), Rc::downgrade(&session));
            move || Inner::finish(&drag, &session)
        };
        let gesture = self.0.gate.begin("tile-seam", pointer.id, abandon);
        session.gesture.replace(Some(gesture));
        self.0.session.replace(Some(session));
        (self.0.on_dragging)(true);
        true
    }

    pub fn moved(&self, at: &SeamPlace, pointer: Pointer) {
        let session = self.0.session.borrow().clone();
        let Some(session) = session.filter(|session| session.pointer_id == pointer.id) else {
            return;
        };
        let bounds = at.seam.bounds;
        let (overlay_left, overlay_top) = session.overlay_at;
        let raw = if at.is_horizontal() {
            (pointer.x - overlay_left - bounds.left) / bounds.width
        } else {
            (pointer.y - overlay_top - bounds.top) / bounds.height
        };
        let (extent, least) = at.extents(self.0.min_size);
        let least = min(0.5, least / extent);
        let ratio = clamp_tile_ratio(min(max(raw, least), 1.0 - least));
        session.ratio.set(Some(ratio));
        let proposed = set_seam_ratio(&at.tile_tree, &at.seam.split_id, at.seam.index, ratio);
        session.panes.place(&at.layout(&proposed));
    }

    /// The pointer let go or was taken away.
    pub fn released(&self, pointer_id: i32) {
        let session = self.0.session.borrow().clone();
        if let Some(session) = session.filter(|session| session.pointer_id == pointer_id) {
            session.splitter.release_pointer(pointer_id);
            Inner::finish(&Rc::downgrade(&self.0), &Rc::downgrade(&session));
        }
    }

    /// Makes the two panes equal, for a double click. Gives whether they can move, and then nothing around it hears
    /// the click.
    #[must_use]
    pub fn make_equal(&self, at: &SeamPlace, overlay: Option<&Pane>) -> bool {
        if !at.is_movable(self.0.min_size) {
            return false;
        }
        let (split_id, index) = (at.seam.split_id.clone(), at.seam.index);
        let current = seam_pair_ratio(&at.tile_tree, &split_id, index);
        if current.is_some_and(|current| (current - 0.5).abs() >= 0.001) {
            let manager = self.0.manager.clone();
            change_layout(overlay, move || {
                manager.set_seam_ratio(&split_id, index, 0.5)
            });
        }
        true
    }

    /// The seam is gone. Its drag holds the terminals no longer.
    pub fn leave(&self) {
        let session = self.0.session.take();
        if let Some(session) = session {
            session.end_gesture();
        }
    }
}

impl Inner {
    fn finish(drag: &Weak<Self>, session: &Weak<SeamSession>) {
        let (Some(drag), Some(session)) = (drag.upgrade(), session.upgrade()) else {
            return;
        };
        let is_open = |open: &mut Rc<SeamSession>| Rc::ptr_eq(open, &session);
        let open = drag.session.borrow_mut().take_if(is_open);
        if open.is_none() {
            return;
        }
        (drag.on_dragging)(false);
        let Some(ratio) = session.ratio.get() else {
            session.end_gesture();
            return;
        };
        let overlay = Rc::clone(&session.overlay);
        overlay.change_layout(Box::new(move || {
            drag.manager
                .set_seam_ratio(&session.split_id, session.index, ratio);
            session.end_gesture();
        }));
    }
}

/// The line between two tiled windows, to drag. A double click makes the two equal.
#[component]
pub fn TileSplitter(at: SeamPlace, overlay: ElementRef) -> Element {
    let app = use_windows_app();
    let layer = use_window_manager();
    let min_size = layer.layer.min_size;
    let dragging = use_signal(|| false);
    let element = use_element_ref();
    let page = use_hook(|| app.gestures());
    let drag = use_hook(|| {
        SeamDrag::new(
            layer.manager.clone(),
            min_size,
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
    let is_horizontal = at.is_horizontal();
    let is_movable = at.is_movable(min_size);
    let rect = at.seam.rect;
    let key = at.seam.key();
    let class = match (is_movable, is_horizontal) {
        (false, _) => "group pointer-events-auto absolute z-[2000000000] ",
        (true, true) => "group pointer-events-auto absolute z-[2000000000] cursor-col-resize",
        (true, false) => "group pointer-events-auto absolute z-[2000000000] cursor-row-resize",
    };
    let line = if is_horizontal {
        "absolute transition-colors inset-y-0 left-1/2 -translate-x-1/2 w-0.5"
    } else {
        "absolute transition-colors inset-x-0 top-1/2 -translate-y-1/2 h-0.5"
    };
    let tone = if dragging() {
        "bg-accent"
    } else if is_movable {
        "bg-transparent group-hover:bg-accent"
    } else {
        "bg-transparent"
    };
    let pointer = |event: &PointerEvent| event.web().and_then(|event| Pointer::of(&event));
    let press = {
        let (drag, page, element, overlay, at) = (
            drag.clone(),
            page.clone(),
            element.clone(),
            overlay.clone(),
            at.clone(),
        );
        move |event: PointerEvent| {
            let (Some(pointer), Some(splitter)) = (pointer(&event), page.pane(&element)) else {
                return;
            };
            if drag.press(&at, pointer, splitter, page.pane(&overlay)) {
                stop(&event);
            }
        }
    };
    let moves = {
        let (drag, at) = (drag.clone(), at.clone());
        move |event: PointerEvent| {
            if let Some(pointer) = pointer(&event) {
                drag.moved(&at, pointer);
            }
        }
    };
    let release = use_callback({
        let drag = drag.clone();
        move |event: PointerEvent| {
            if let Some(pointer) = pointer(&event) {
                drag.released(pointer.id);
            }
        }
    });
    rsx! {
        div {
            onmounted: move |event| element.keep(&event),
            onpointerdown: press,
            onpointermove: moves,
            onpointerup: move |event| release.call(event),
            onpointercancel: move |event| release.call(event),
            ondoubleclick: move |event| {
                if drag.make_equal(&at, page.pane(&overlay).as_ref()) {
                    stop(&event);
                }
            },
            class,
            left: length(rect.left),
            top: length(rect.top),
            width: length(rect.width),
            height: length(rect.height),
            "data-testid": "tile-splitter-{key}",
            "data-movable": if is_movable { "true" } else { "false" },
            div { class: "{line} {tone}" }
        }
    }
}
