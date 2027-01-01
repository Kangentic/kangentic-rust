//! The Browser pane of a task: `src/renderer/components/browser/` in the original.

pub mod agent_input_focus_guard;
pub mod annotations;
pub mod app;
pub mod browser_badge_kind;
pub mod browser_crashed_state;
pub mod browser_empty_state;
pub mod browser_pane;
pub mod browser_url_resolution;
pub mod capture_composite;
pub mod close_browser;
pub mod guest_capture;
pub mod inspect_script;
pub mod latest_only_runner;
pub mod page_cover;
mod page_parts;
pub mod page_place;
mod page_watch;
pub mod pane;
pub mod pane_keyboard;
mod pane_view;
pub mod use_browser_url;
pub mod use_drawing_overlay;
pub mod webview_element;
pub mod webview_types;
