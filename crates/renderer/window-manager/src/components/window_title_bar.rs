use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::dialogs::dialog_maximize::MaximizeToggleButton;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::X;

use crate::context::use_window_manager;

/// The title bar of a window whose content brings none of its own.
#[component]
pub fn WindowTitleBar(
    title: String,
    window_id: String,
    is_maximized: bool,
    onpress: EventHandler<PointerEvent>,
    onclose: EventHandler<()>,
) -> Element {
    let manager = use_window_manager().manager;
    let test_id = format!("window-maximize-{window_id}");
    let toggle = use_callback(move |()| manager.toggle_maximize_window(&window_id));
    let label = t!("Close window");
    rsx! {
        div { class: "flex items-center gap-1 px-3 py-2 border-b border-edge flex-shrink-0 select-none",
            div {
                class: "flex-1 min-w-0 cursor-grab active:cursor-grabbing",
                onpointerdown: move |event| onpress.call(event),
                ondoubleclick: move |_| toggle.call(()),
                span { class: "text-sm font-semibold text-fg truncate", {title} }
            }
            div { class: "relative z-30 flex items-center gap-1",
                MaximizeToggleButton { is_maximized, ontoggle: move |()| toggle.call(()), test_id }
                Tooltip {
                    label: label.clone(),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onclose.call(()),
                            "aria-label": label.clone(),
                            class: "p-1.5 text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover rounded transition-colors flex-shrink-0",
                            ..tip,
                            Icon { icon: X, size: 16.0 }
                        }
                    },
                }
            }
        }
    }
}
