//! The components every screen is built from.
//!
//! A component has its original's name and stands in a module named after the original's file. These have no
//! original, and a screen crate uses them too:
//!
//! - [`overlays::portal`] draws at the end of the page: `createPortal`.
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

pub mod asking;
pub mod backdrop_press;
pub mod backlog;
pub mod badges;
pub mod choice_card;
pub mod column_picker;
pub mod controls;
pub mod dialogs;
pub mod failures;
pub mod fields;
pub mod host_address;
pub mod host_address_input;
pub mod i18n;
pub mod issue_links;
pub mod layout;
pub mod list_keys;
pub mod marks;
pub mod messages;
pub mod outside;
pub mod overlays;
pub mod page;
pub mod pickers;
pub mod qr_image;
pub mod tab_focus;
pub mod text;
pub mod toggle_card;
pub mod window_wide;

pub use badges::pill::Pill;
pub use kangentic_markdown::markdown_nodes;
pub use kangentic_page::faults;
pub use overlays::portal::{Draw, Portal};
pub use overlays::tooltip::Tooltip;
