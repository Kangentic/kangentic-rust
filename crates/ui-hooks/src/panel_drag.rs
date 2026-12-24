//! The drag that sizes a panel: the sidebar, the terminal panel, the divider of a task's window.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::{InteractionLocation as _, MouseEvent};
use kangentic_ui_kit::drag::Point;
use kangentic_ui_stores::Subscription;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::Closure;

/// The page around the panel.
pub trait PanelDragPage {
    /// Sets a style of the body. An empty value takes it away.
    fn set_body_style(&self, name: &str, value: &str);
    /// Calls `run` with where the pointer is, for each move anywhere in the page, until what comes back is
    /// dropped.
    fn on_mouse_move(&self, run: Box<dyn Fn(Point)>) -> Subscription;
    /// Calls `run` when a button is let go anywhere in the page. `run` can drop what comes back.
    fn on_mouse_up(&self, run: Box<dyn Fn()>) -> Subscription;
}

/// What the pointer looks like during the drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelCursor {
    Column,
    Row,
}

impl PanelCursor {
    #[must_use]
    pub const fn css(self) -> &'static str {
        match self {
            Self::Column => "col-resize",
            Self::Row => "row-resize",
        }
    }
}

/// What a panel does with the drag.
pub struct PanelDrag {
    /// `None` when the panel sets it by itself later. It goes at the end either way.
    pub cursor: Option<PanelCursor>,
    pub on_move: Box<dyn Fn(Point)>,
    /// Runs once, when nothing is listened to any more.
    pub on_release: Box<dyn FnOnce()>,
}

/// Follows the pointer from a press on a panel's edge until the button is let go: `startPanelDrag`.
pub fn start_panel_drag(press: &MouseEvent, drag: PanelDrag) {
    press.prevent_default();
    let page: Rc<dyn PanelDragPage> = Rc::new(BrowserPanelDrag);
    follow_panel_drag(&page, drag);
}

/// Where a press was, for the panel's own sums.
#[must_use]
pub fn press_point(press: &MouseEvent) -> Point {
    let at = press.client_coordinates();
    Point::new(at.x, at.y)
}

/// The drag itself, once the press is taken.
pub fn follow_panel_drag(page: &Rc<dyn PanelDragPage>, drag: PanelDrag) {
    page.set_body_style("user-select", "none");
    if let Some(cursor) = drag.cursor {
        page.set_body_style("cursor", cursor.css());
    }
    let listening: Rc<RefCell<Vec<Subscription>>> = Rc::default();
    let moves = page.on_mouse_move(drag.on_move);
    let on_release = RefCell::new(Some(drag.on_release));
    let (ends, body) = (Rc::clone(&listening), Rc::clone(page));
    let release = page.on_mouse_up(Box::new(move || {
        let Some(on_release) = on_release.take() else {
            return;
        };
        body.set_body_style("cursor", "");
        body.set_body_style("user-select", "");
        let ended = ends.take();
        drop(ended);
        on_release();
    }));
    listening.replace(vec![moves, release]);
}

/// The real page.
struct BrowserPanelDrag;

fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

fn listen(name: &'static str, run: impl Fn(web_sys::Event) + 'static) -> Subscription {
    let Some(document) = document() else {
        return Subscription::new(|| ());
    };
    let handler = Closure::<dyn Fn(web_sys::Event)>::new(run);
    // Fails only for a handler that is not a function.
    let _ = document.add_event_listener_with_callback(name, handler.as_ref().unchecked_ref());
    Subscription::new(move || {
        let _ = document.remove_event_listener_with_callback(name, handler.as_ref().unchecked_ref());
    })
}

impl PanelDragPage for BrowserPanelDrag {
    fn set_body_style(&self, name: &str, value: &str) {
        if let Some(body) = document().and_then(|document| document.body()) {
            // The names and values here are ones every page knows.
            let _ = body.style().set_property(name, value);
        }
    }

    fn on_mouse_move(&self, run: Box<dyn Fn(Point)>) -> Subscription {
        listen("mousemove", move |event| {
            if let Some(event) = event.dyn_ref::<web_sys::MouseEvent>() {
                run(Point::new(event.client_x().into(), event.client_y().into()));
            }
        })
    }

    fn on_mouse_up(&self, run: Box<dyn Fn()>) -> Subscription {
        listen("mouseup", move |_| run())
    }
}
