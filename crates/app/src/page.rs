//! The page's own program around the screens: its root, its log, and its line to the core until the board is there.

#[cfg(target_family = "wasm")]
pub mod first_board;
pub mod first_link;
#[cfg(feature = "spec-page")]
pub mod for_specs;
// The screens call into it. Only the app starts the page's lines and reports, so the rest stands idle in a page without a window.
#[cfg(target_family = "wasm")]
#[cfg_attr(
    feature = "element-panes",
    allow(
        dead_code,
        reason = "this page is not the app, and hears its own errors itself"
    )
)]
pub mod log;
pub mod nothing_to_see;
#[cfg(target_family = "wasm")]
pub mod root;
