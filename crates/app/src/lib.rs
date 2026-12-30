//! The root of the screens, for the pages that draw it with no window of the app around them: `crates/port-tools/spec-page`,
//! where the original's tests run, and `crates/port-tools/demo-page`. It is empty in every build of the app, because the
//! feature is off there.
#![cfg(all(target_family = "wasm", feature = "element-panes"))]

mod first_board;
mod first_link;
mod menu_click;
mod nothing_to_see;
// The screens call into it. Only the app starts the page's lines and reports, so the rest stands idle here.
#[allow(
    dead_code,
    reason = "this page is not the app, and hears its own errors itself"
)]
mod page_log;
mod root;
mod screen;

#[cfg(feature = "spec-page")]
mod for_specs;

#[cfg(feature = "spec-page")]
pub use for_specs::{PageTerminals, use_page_stores, use_page_terminals};
pub use root::{Root, launch};
pub use window_arguments::{COMPUTER_ARGUMENT_PREFIX, WINDOW_ARGUMENTS};

use kangentic_app_link::{dev, messages, page_logged, pane_messages, start_list, window_arguments};
