//! What the original's tests read of the page: its stores, and what holds its terminals still.

use std::rc::Rc;

use kangentic_ui_app::app_window::AppStores;
use kangentic_ui_kit::link::FakeCore;
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAttachments;

use crate::screen;

/// The stores that [`Root`](crate::page::root::Root) made. Call it in a component that is drawn after the root.
pub fn use_page_stores() -> AppStores {
    // It gives back the app that is there. Only a page without a root would make one with this core.
    screen::app::the_app(|| Rc::new(FakeCore::default()))
        .stores
        .clone()
}

/// What holds the page's terminals still, for the tests that ask it. Call it as [`use_page_stores`].
pub fn use_page_terminals() -> PageTerminals {
    let app = screen::app::the_app(|| Rc::new(FakeCore::default()));
    PageTerminals {
        webgl: app.terminals.webgl.clone(),
        is_resizing: Box::new(move || app.terminals.resize_gate.is_in_progress()),
    }
}

pub struct PageTerminals {
    /// Who draws with WebGL, and how many more may.
    pub webgl: WebglAttachments,
    /// Whether a window is being resized by hand right now: `isManagerResizeInProgress`.
    pub is_resizing: Box<dyn Fn() -> bool>,
}
