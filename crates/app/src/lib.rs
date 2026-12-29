//! The root of the screens, for the one other page that draws it: `crates/port-tools/spec-page`, where the original's tests
//! run. It is empty in every build of the app, because the feature is off there.
#![cfg(all(target_family = "wasm", feature = "spec-page"))]

mod dev;
mod first_board;
mod first_link;
mod menu_click;
mod messages;
// The screens call into it. Only the app starts the page's lines and reports, so the rest stands idle here.
#[allow(
    dead_code,
    reason = "this page is not the app, and hears its own errors itself"
)]
mod page_log;
#[allow(dead_code, reason = "only the core takes a window's kind out again")]
mod page_logged;
// Not `expect`: on a module it is never met for dead code, although the lint reports the items without it.
#[allow(
    dead_code,
    reason = "the original's tests give the page its panes, so nothing asks a core for one"
)]
mod pane_messages;
mod root;
mod screen;
mod start_list;
mod window_arguments;

use std::rc::Rc;

use kangentic_ui_app::app_window::AppStores;
use kangentic_ui_kit::link::FakeCore;
use kangentic_ui_utils_text::terminal_webgl::WebglAttachments;

pub use root::{Root, launch};
pub use window_arguments::{COMPUTER_ARGUMENT_PREFIX, WINDOW_ARGUMENTS};

/// The stores that [`Root`] made. Call it in a component that is drawn after the root.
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
