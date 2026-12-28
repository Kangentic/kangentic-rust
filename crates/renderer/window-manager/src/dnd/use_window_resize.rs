//! Resizes a window by its edges and corners.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use dioxus::prelude::*;
use kangentic_ui_common::page::{ElementRef, WebEvent};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::use_effect_after_children;

use super::gesture_page::{BrowserGestures, Pane, Pointer, place};
use super::use_window_drag::WindowGesture;
use crate::app::use_windows_app;
use crate::context::use_window_manager;
use crate::store::geometry::{ContainerSize, PixelRect, clamp, pixels_to_fractional};
use crate::terminal::manager_resize_gate::{ManagerResizeGate, ManagerResizeGesture};

/// An edge or a corner of a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResizeDirection {
    N,
    S,
    E,
    W,
    Ne,
    Nw,
    Se,
    Sw,
}

impl ResizeDirection {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::N => "n",
            Self::S => "s",
            Self::E => "e",
            Self::W => "w",
            Self::Ne => "ne",
            Self::Nw => "nw",
            Self::Se => "se",
            Self::Sw => "sw",
        }
    }

    const fn is_north(self) -> bool {
        matches!(self, Self::N | Self::Ne | Self::Nw)
    }

    const fn is_south(self) -> bool {
        matches!(self, Self::S | Self::Se | Self::Sw)
    }

    const fn is_east(self) -> bool {
        matches!(self, Self::E | Self::Ne | Self::Se)
    }

    const fn is_west(self) -> bool {
        matches!(self, Self::W | Self::Nw | Self::Sw)
    }
}

/// The least size of a window on the board, in pixels.
pub const DEFAULT_MIN_WIDTH_PX: f64 = 650.0;
pub const DEFAULT_MIN_HEIGHT_PX: f64 = 500.0;

struct ResizeSession {
    frame: Pane,
    direction: ResizeDirection,
    start: Pointer,
    last: Cell<Pointer>,
    /// In the overlay.
    start_rect: PixelRect,
    /// In the window.
    overlay: PixelRect,
    /// There is none before the pointer moved.
    gesture: RefCell<Option<ManagerResizeGesture>>,
}

impl ResizeSession {
    /// Where the window is with the pointer where it was last. The edge across from the pointer stays where it
    /// is.
    fn rect(&self, least: ContainerSize) -> PixelRect {
        let (start, last) = (self.start_rect, self.last.get());
        let (delta_x, delta_y) = (last.x - self.start.x, last.y - self.start.y);
        let mut rect = start;
        if self.direction.is_east() {
            rect.width = start.width + delta_x;
        }
        if self.direction.is_south() {
            rect.height = start.height + delta_y;
        }
        if self.direction.is_west() {
            rect.width = start.width - delta_x;
            rect.left = start.left + delta_x;
        }
        if self.direction.is_north() {
            rect.height = start.height - delta_y;
            rect.top = start.top + delta_y;
        }
        if rect.width < least.width {
            if self.direction.is_west() {
                rect.left = start.left + (start.width - least.width);
            }
            rect.width = least.width;
        }
        if rect.height < least.height {
            if self.direction.is_north() {
                rect.top = start.top + (start.height - least.height);
            }
            rect.height = least.height;
        }
        rect
    }

    fn end_gesture(&self) {
        let gesture = self.gesture.take();
        if let Some(gesture) = gesture {
            gesture.end();
        }
    }
}

struct Inner {
    of: WindowGesture,
    gate: ManagerResizeGate,
    session: RefCell<Option<Rc<ResizeSession>>>,
}

/// The resizing of one window: `useWindowResize`, without the page's events. A clone is the same.
#[derive(Clone)]
pub struct WindowResize(Rc<Inner>);

impl WindowResize {
    #[must_use]
    pub fn new(of: WindowGesture, gate: ManagerResizeGate) -> Self {
        Self(Rc::new(Inner {
            of,
            gate,
            session: RefCell::new(None),
        }))
    }

    /// The person pressed a handle. Gives whether it begins a resize, and then the press does nothing else.
    #[must_use]
    pub fn press(
        &self,
        direction: ResizeDirection,
        pointer: Pointer,
        frame: Option<Pane>,
        overlay: Option<Pane>,
    ) -> bool {
        let (Some(frame), Some(overlay)) = (frame.filter(|_| pointer.button == 0), overlay) else {
            return false;
        };
        self.0.of.page.set_text_selectable(false);
        let (rect, overlay) = (frame.rect(), overlay.rect());
        self.0.session.replace(Some(Rc::new(ResizeSession {
            frame,
            direction,
            start: pointer,
            last: Cell::new(pointer),
            start_rect: PixelRect {
                left: rect.left - overlay.left,
                top: rect.top - overlay.top,
                ..rect
            },
            overlay,
            gesture: RefCell::new(None),
        })));
        true
    }

    pub fn moved(&self, pointer: Pointer) {
        let session = self.0.session.borrow().clone();
        let Some(session) = session.filter(|session| session.start.id == pointer.id) else {
            return;
        };
        if session.gesture.borrow().is_none() {
            session.frame.hold_pointer(pointer.id);
            let abandon = {
                let (resize, session) = (Rc::downgrade(&self.0), Rc::downgrade(&session));
                move || Inner::abandon(&resize, &session)
            };
            let gesture = self.0.gate.begin("window-resize", pointer.id, abandon);
            session.gesture.replace(Some(gesture));
        }
        session.last.set(pointer);
        place(&*session.frame, session.rect(self.0.of.min_size));
    }

    /// The pointer let go or was taken away, on the frame or on something in it. The window is resized to where the
    /// pointer moved last.
    pub fn released(&self, pointer_id: i32) {
        let session = self.0.session.take();
        self.0.of.page.set_text_selectable(true);
        let Some(session) = session else {
            return;
        };
        // Kept from the original: another pointer that lets go ends the resize, and the window keeps the look it has
        // until it is drawn at another size.
        if session.start.id != pointer_id {
            session.end_gesture();
            return;
        }
        session.frame.release_pointer(pointer_id);
        if session.gesture.borrow().is_none() {
            self.0.commit(&session);
            return;
        }
        let (resize, frame) = (Rc::clone(&self.0), Rc::clone(&session.frame));
        frame.change_layout(Box::new(move || {
            resize.commit(&session);
            session.end_gesture();
        }));
    }

    /// The window is gone. Its resize holds the terminals no longer.
    pub fn leave(&self) {
        let session = self.0.session.borrow().clone();
        if let Some(session) = session {
            session.end_gesture();
        }
    }
}

impl Inner {
    fn commit(&self, session: &ResizeSession) {
        let (least, overlay) = (self.of.min_size, session.overlay);
        let rect = session.rect(least);
        let width = clamp(rect.width, least.width, overlay.width);
        let height = clamp(rect.height, least.height, overlay.height);
        let rect = PixelRect {
            left: clamp(rect.left, 0.0, overlay.width - width),
            top: clamp(rect.top, 0.0, overlay.height - height),
            width,
            height,
        };
        let size = ContainerSize {
            width: overlay.width,
            height: overlay.height,
        };
        let place = pixels_to_fractional(rect, size);
        self.of.manager.set_geometry(&self.of.window_id, place);
    }

    /// The gate found that the pointer let go, and nobody here heard of it.
    fn abandon(resize: &Weak<Self>, session: &Weak<ResizeSession>) {
        let (Some(resize), Some(session)) = (resize.upgrade(), session.upgrade()) else {
            return;
        };
        let is_open = |open: &mut Rc<ResizeSession>| Rc::ptr_eq(open, &session);
        let open = resize.session.borrow_mut().take_if(is_open);
        if open.is_none() {
            return;
        }
        resize.of.page.set_text_selectable(true);
        session.frame.release_pointer(session.start.id);
        let frame = Rc::clone(&session.frame);
        frame.change_layout(Box::new(move || resize.commit(&session)));
    }
}

/// What a frame does with the pointer's events. A clone is the same.
#[derive(Clone)]
pub struct WindowResizeHandlers {
    resize: WindowResize,
    page: BrowserGestures,
    frame: ElementRef,
    overlay: ElementRef,
}

impl WindowResizeHandlers {
    pub fn handle_pointer_down(&self, direction: ResizeDirection, event: &PointerEvent) {
        let Some(pointer) = event.web().and_then(|event| Pointer::of(&event)) else {
            return;
        };
        let (frame, overlay) = (self.page.pane(&self.frame), self.page.pane(&self.overlay));
        if self.resize.press(direction, pointer, frame, overlay) {
            event.prevent_default();
        }
    }

    pub fn handle_pointer_move(&self, event: &PointerEvent) {
        if let Some(pointer) = event.web().and_then(|event| Pointer::of(&event)) {
            self.resize.moved(pointer);
        }
    }

    /// For `onpointerup` and `onpointercancel`.
    pub fn handle_pointer_up(&self, event: &PointerEvent) {
        if let Some(pointer) = event.web().and_then(|event| Pointer::of(&event)) {
            self.resize.released(pointer.id);
        }
    }
}

pub fn use_window_resize(
    window_id: &str,
    frame: &ElementRef,
    overlay: &ElementRef,
) -> WindowResizeHandlers {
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
        WindowResizeHandlers {
            resize: WindowResize::new(of, app.resizes.gate().clone()),
            page,
            frame: frame.clone(),
            overlay: overlay.clone(),
        }
    });
    let resize = handlers.resize.clone();
    use_effect_after_children((), move |()| Subscription::new(move || resize.leave()));
    handlers
}
