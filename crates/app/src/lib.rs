//! The root of the screens, for the pages that draw it with no window of the app around them: `crates/port-tools/spec-page`,
//! where the original's tests run, and `crates/port-tools/demo-page`. It is empty in every build of the app, because the
//! feature is off there.
#![cfg(all(target_family = "wasm", feature = "element-panes"))]

#[cfg(feature = "spec-page")]
mod for_specs;
mod menu_click;
mod page;
mod screen;

#[cfg(feature = "spec-page")]
pub use for_specs::{PageTerminals, use_page_stores, use_page_terminals};
pub use page::root::{Root, launch};
pub use window_arguments::{COMPUTER_ARGUMENT_PREFIX, WINDOW_ARGUMENTS};

use kangentic_app_link::{dev, messages, page_logged, pane_messages, start_list, window_arguments};
