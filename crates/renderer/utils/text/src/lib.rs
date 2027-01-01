//! What the screens share for markdown, terminal links, terminal fonts, tooltips and layout: 72 files of
//! `src/renderer/utils/` and `src/renderer/addons/` in the original, one module each under the same name.
//!
//! The exceptions: `icon-catalog` is in [`look::icon_registry`], `terminal-font-apply` and `terminal-font-size` are in
//! [`terminal::terminal_font`], `mono-font-family` is in [`look::text_measure`], and `native-terminal-defaults` is
//! `native_terminal_defaults` in `shared-domain`.
//! `hmr-resync-scheduler` only serves hot reload, so it is not ported. Nor is `shouldForceCollapseTerminal`, which
//! only the original's tests call, or a function that resets a module between tests: a test makes a new value here.
//!
//! What reads Markdown is in `kangentic-markdown`, and handed on from here.
//!
//! - **No screen library.** A React hook's logic is here as plain functions and types. The screen that uses it
//!   connects it: it calls `subscribe`, reads the state, and drops the [`Registration`](registration::Registration)
//!   when it leaves.
//! - **The page comes in as traits.** [`page`] has the timers and frames. The document's listeners are the
//!   screen's: it hands each event to the type that wants it, such as
//!   [`KeyboardIntent`](input::intent_keyboard_sensor::KeyboardIntent). An element is
//!   whatever type the screen has for one.
//! - **The stores use this crate, so it never uses them.** Their answers come in as traits, values or closures,
//!   beside the function that takes them. [`open`] has what several functions share.
//! - **State a whole window shares** was a variable of its module, and is a type here. The window has one of each:
//!   it makes it when it starts, or takes `page()` of a type that needs nothing to start with. A type keeps its
//!   state behind `&self`, and holds no borrow while it calls out.
//! - **No files, threads, processes or clock.** This crate builds for `wasm32-unknown-unknown`.
//!
//! `KeyboardIntent` and `TabFocus` have to get every `keydown`, `focusin` and `pointerdown` in the capture phase, before
//! anyone else sees it. A `Registration` that is not kept leaves at once.

/// Gives a state type the one instance the whole page shares. A test makes its own with `default()`.
macro_rules! page_wide {
    ($state:ty) => {
        impl $state {
            /// The one the page shares.
            #[must_use]
            pub fn page() -> ::std::rc::Rc<Self> {
                thread_local! {
                    static PAGE: ::std::rc::Rc<$state> = ::std::rc::Rc::default();
                }
                PAGE.with(::std::rc::Rc::clone)
            }
        }
    };
}

pub mod input;
pub mod links;
pub mod look;
pub mod minute_clock;
pub mod on_idle;
pub mod open;
pub mod page;
pub mod projects;
pub mod rate_limit_window;
pub mod registration;
pub mod shared_resize_observer;
pub mod tasks;
pub mod terminal;
pub mod terminal_query_replies;
pub mod window_closing;

use kangentic_markdown::js;
pub use kangentic_markdown::{
    markdown_alert_kinds, markdown_document_pipeline, markdown_paste_html, strip_markdown,
};
