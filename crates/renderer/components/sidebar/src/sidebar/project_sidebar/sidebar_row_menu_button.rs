use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::stop;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::ELLIPSIS;

/// The menu button at the end of a row.
#[component]
pub fn SidebarRowMenuButton(
    /// It always shows on the selected row, and on the others for the pointer or the keyboard.
    is_selected: bool,
    /// Names the row whose menu it opens.
    label: String,
    test_id: String,
    onopen: EventHandler<MouseEvent>,
) -> Element {
    let look = if is_selected {
        "opacity-100 text-fg-muted hover:text-fg hover:bg-surface-hover"
    } else {
        "opacity-0 group-hover:opacity-100 focus-visible:opacity-100 text-fg-disabled hover:text-fg-muted hover:bg-surface-hover/60"
    };
    rsx! {
        Tooltip {
            label: t!("More options"),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onpointerdown: move |event| stop(&event),
                    onclick: move |event| {
                        stop(&event);
                        onopen.call(event);
                    },
                    class: "-ml-1 flex-shrink-0 p-1 rounded transition-[opacity,color,background-color] outline-none {look}",
                    "data-testid": test_id.clone(),
                    "aria-label": label.clone(),
                    ..tip,
                    Icon { icon: ELLIPSIS, size: 14.0 }
                }
            },
        }
    }
}
