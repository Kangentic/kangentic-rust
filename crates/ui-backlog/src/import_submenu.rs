//! The head and the foot of a list inside the import menu.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::ARROW_LEFT;

#[component]
pub fn ImportSubmenuHeader(
    icon: Option<Element>,
    #[props(into)] heading: String,
    trailing: Option<Element>,
) -> Element {
    rsx! {
        div {
            class: "flex items-center gap-2 px-3 pt-2.5 pb-1.5",
            "data-testid": "import-submenu-header",
            if let Some(icon) = icon {
                span { class: "w-5 flex justify-center text-fg-muted shrink-0", {icon} }
            }
            span { class: "text-xs font-medium text-fg truncate", {heading} }
            if let Some(trailing) = trailing {
                span { class: "ml-auto flex shrink-0", {trailing} }
            }
        }
    }
}

#[component]
pub fn ImportSubmenuBack(onback: EventHandler<()>) -> Element {
    rsx! {
        div { class: "border-t border-edge",
            button {
                r#type: "button",
                onclick: move |_| onback.call(()),
                class: "flex items-center gap-1.5 w-full px-3 py-2 text-sm text-fg-muted hover:text-fg hover:bg-surface-hover/40 transition-colors",
                "data-testid": "import-submenu-back-btn",
                Icon { icon: ARROW_LEFT, size: 14.0 }
                {t!("Back", context: "button")}
            }
        }
    }
}
