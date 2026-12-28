//! What the screens share for markdown, terminal links, terminal fonts, tooltips and layout: 72 files of
//! `src/renderer/utils/` and `src/renderer/addons/` in the original, one module each under the same name.
//!
//! The exceptions: `icon-catalog` is in [`icon_registry`], `terminal-font-apply` and `terminal-font-size` are in
//! [`terminal_font`], `mono-font-family` is in [`text_measure`], and `native-terminal-defaults` is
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
//!   [`KeyboardIntent`](intent_keyboard_sensor::KeyboardIntent) or [`TabFocus`](tab_focus::TabFocus). An element is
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

pub mod fit_addon;
pub mod icon_registry;
pub mod idle_toast;
pub mod incoming_write_queue;
pub mod intent_keyboard_sensor;
pub mod link_open;
pub mod markdown_editing;
pub mod markdown_repo_link;
pub mod minute_clock;
pub mod motion_reduced;
pub mod next_project;
pub mod number;
pub mod on_idle;
pub mod open;
pub mod open_task_from_notification;
pub mod page;
pub mod page_back_registry;
pub mod pane_focus;
pub mod panel_sessions;
pub mod parked_terminals;
pub mod pill_provenance;
pub mod pop_out_link_browser;
pub mod progress_color;
pub mod project_folder_toast;
pub mod project_probe;
pub mod push_to_talk_buttons;
pub mod rate_limit_window;
pub mod readable_text;
pub mod rebind_state;
pub mod registration;
pub mod run_order_slide;
pub mod scroll_latency_probe;
pub mod send_to_backlog_confirm;
pub mod session_toggle;
pub mod shared_resize_observer;
pub mod shell_display_name;
pub mod slugify;
pub mod spinner_wait;
pub mod swimlane_icons;
pub mod tab_focus;
pub mod task_automations;
pub mod task_link_browser;
pub mod template_vars;
pub mod terminal_clipboard;
pub mod terminal_file_place;
pub mod terminal_find;
pub mod terminal_find_registry;
pub mod terminal_font;
pub mod terminal_force_collapse;
pub mod terminal_init_queue;
pub mod terminal_layout_transition;
pub mod terminal_link_handler;
pub mod terminal_links;
pub mod terminal_mount_registry;
pub mod terminal_query_replies;
pub mod terminal_repaint_wait;
pub mod terminal_typing;
pub mod terminal_visibility;
pub mod terminal_webgl;
pub mod text_measure;
pub mod tooltip;
pub mod window_closing;
pub mod workflow_refusal;
pub mod worktree_placement;
pub mod write_batcher;

use kangentic_markdown::js;
pub use kangentic_markdown::{
    markdown_alert_kinds, markdown_document_pipeline, markdown_paste_html, strip_markdown,
};
