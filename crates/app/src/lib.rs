//! The root of the screens, for the pages that draw it with no window of the app around them: `crates/port-tools/spec-page`,
//! where the original's tests run, and `crates/port-tools/demo-page`. It is empty in every build of the app, because the
//! feature is off there.
#![cfg(all(target_family = "wasm", feature = "element-panes"))]

mod dev;
mod first_board;
mod first_link;
mod menu_click;
mod messages;
mod nothing_to_see;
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
    reason = "the panes are elements of the page, so nothing asks a core for one"
)]
mod pane_messages;
mod root;
mod screen;
mod start_list;
mod window_arguments;

#[cfg(feature = "spec-page")]
mod for_specs;

#[cfg(feature = "spec-page")]
pub use for_specs::{PageTerminals, use_page_stores, use_page_terminals};
pub use root::{Root, launch};
pub use window_arguments::{COMPUTER_ARGUMENT_PREFIX, WINDOW_ARGUMENTS};
