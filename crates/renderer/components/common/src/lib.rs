//! The components every screen is built from.
//!
//! A component has its original's name and stands in a module named after the original's file. These have no
//! original, and a screen crate uses them too:
//!
//! - [`portal`] draws at the end of the page: `createPortal`.
//! - [`page`] has listeners, timers and element handles that end with their component.
//! - [`outside`] is what the components need from the stores. The app hands it over once.
//!
//! From React to Dioxus:
//!
//! | In the original | Here |
//! | --- | --- |
//! | `<Tooltip label="..."><button /></Tooltip>` | `Tooltip { label, draw: move \|tip: Vec<Attribute>\| rsx! { button { ..tip } } }` |
//! | `createPortal(<div />, document.body)` | `Portal { draw: move \|portal: Vec<Attribute>\| rsx! { div { ..portal } } }` |
//! | `useRef<HTMLElement>(null)` | [`page::use_element_ref`], with `onmounted: move \|event\| button.keep(&event)` |
//! | `event.stopPropagation()` | [`page::stop`]`(&event)`, because Dioxus' own does not reach `document` |
//! | `onFocus`, `onBlur` | `onfocusin`, `onfocusout`. `onfocus` does not bubble here |
//! | `onChange` of a text field | `oninput` |
//! | `useLayoutEffect` that measures at the start | `onmounted`, or `onplaced` of a portal |

pub mod activity_mark;
pub mod app_chrome;
pub mod asking;
pub mod backlog;
pub mod brand_mark;
pub mod button_group;
pub mod centered_spinner;
pub mod choice_card;
pub mod chunk_load_error;
pub mod column_picker;
pub mod context_menu_placement;
pub mod count_badge;
pub mod data_table;
pub mod description_editor;
pub mod description_mention_menu;
pub mod dialogs;
pub mod disclosure_section;
pub mod error_boundary;
pub mod external_link_button;
pub mod field;
pub mod field_focus_requests;
pub mod filter_popover;
pub mod glyph_picker;
pub mod header_action_button;
pub mod host_address;
pub mod host_address_input;
pub mod i18n;
pub mod icon_badge;
pub mod icon_slot;
pub mod isolated_badge;
pub mod issue_links;
pub mod kebab_menu;
pub mod label_input;
pub mod launch_overlay;
pub mod link_list_menu;
pub mod link_pill_classes;
pub mod list_keys;
pub mod markdown_editing;
pub mod markdown_renderer;
pub mod marks;
pub mod messages;
pub mod multi_select_dropdown;
pub mod name_from_prompt_button;
pub mod number_stepper;
pub mod optional_tag;
pub mod outside;
pub mod overlay_entry;
pub mod overlay_phase;
pub mod overlay_popover;
pub mod page;
pub mod panel_error_boundary;
pub mod pieces;
pub mod pill;
pub mod popover_position;
pub mod portal;
pub mod pr_link;
pub mod projects_picker;
mod qr_code;
pub mod qr_image;
pub mod root_restart_failure;
pub mod segmented_control;
pub mod setting_text;
pub mod stack_chevron;
pub mod suggestion_menu;
pub mod swimlane_icons;
pub mod tab_focus;
pub mod tabs;
pub mod template_text_field;
pub mod template_variable_picker;
pub mod toggle_card;
pub mod toolbar_search_filter;
pub mod tooltip;
pub mod vendor_mark;
pub mod virtual_rows;

pub use kangentic_markdown::markdown_nodes;
pub use kangentic_page::faults;
pub use pill::Pill;
pub use portal::{Draw, Portal};
pub use tooltip::Tooltip;
