//! A dialog that fills the window beside the app rail, and the button that makes it so.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{MAXIMIZE_2, MINIMIZE_2};

use crate::Tooltip;

/// What a [`BaseDialog`](super::base_dialog::BaseDialog) takes for its size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaximizedDialogLayout {
    pub dialog_class: String,
    pub backdrop_position_class: &'static str,
    pub backdrop_class: &'static str,
    pub content_radius_class: &'static str,
}

#[must_use]
pub fn maximized_dialog_layout(is_maximized: bool, windowed_class: &str) -> MaximizedDialogLayout {
    if is_maximized {
        MaximizedDialogLayout {
            dialog_class: "w-full h-full dialog-maximize-anim".to_owned(),
            // `BESIDE_RAIL_CLASS` and the title and status bars.
            backdrop_position_class: "left-16 right-0 top-10 bottom-9",
            backdrop_class: "",
            content_radius_class: "rounded-none",
        }
    } else {
        MaximizedDialogLayout {
            dialog_class: format!("{windowed_class} dialog-maximize-anim"),
            backdrop_position_class: "inset-0",
            backdrop_class: "p-6",
            content_radius_class: "rounded-lg",
        }
    }
}

#[component]
pub fn MaximizeToggleButton(
    is_maximized: bool,
    ontoggle: EventHandler<()>,
    #[props(into, default = "dialog-maximize".to_owned())] test_id: String,
) -> Element {
    let label = if is_maximized {
        t!("Restore dialog")
    } else {
        t!("Maximize dialog")
    };
    rsx! {
        Tooltip {
            label: label.clone(),
            keys: "panel.maximize",
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| ontoggle.call(()),
                    "data-testid": test_id.clone(),
                    "aria-label": label.clone(),
                    class: "p-1.5 text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover rounded transition-colors flex-shrink-0",
                    ..tip,
                    if is_maximized {
                        Icon { icon: MINIMIZE_2, size: 16.0 }
                    } else {
                        Icon { icon: MAXIMIZE_2, size: 16.0 }
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::app_chrome::BESIDE_RAIL_CLASS;

    #[test]
    fn a_maximized_dialog_starts_beside_the_rail() {
        let layout = maximized_dialog_layout(true, "w-[400px]");
        let expected = format!("{BESIDE_RAIL_CLASS} right-0 top-10 bottom-9");
        assert_eq!(layout.backdrop_position_class, expected);
        let layout = maximized_dialog_layout(false, "w-[400px]");
        assert_eq!(layout.dialog_class, "w-[400px] dialog-maximize-anim");
    }
}
