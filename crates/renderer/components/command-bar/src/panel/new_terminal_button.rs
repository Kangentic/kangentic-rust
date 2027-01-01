//! The button that adds a terminal.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::SQUARE_PLUS;
use kangentic_ui_utils_text::look::tooltip::tip_label;

const COMPACT_CLASS: &str = "inline-flex h-7 w-7 items-center justify-center rounded-md border border-accent/30 bg-accent/15 text-accent-fg transition-colors hover:bg-accent/25 disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:bg-accent/15";
const WIDE_CLASS: &str = "flex h-[38px] w-full items-center justify-center gap-2 rounded-lg border border-accent/30 bg-accent/15 px-3 text-[13px] font-medium text-accent-fg transition-colors hover:bg-accent/25 disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:bg-accent/15";

#[component]
pub fn NewTerminalButton(
    onnewterminal: EventHandler<()>,
    /// The pointer or the keyboard is on it, so a terminal may be asked for next.
    onapproach: EventHandler<()>,
    /// Why no terminal can be added. `None` when one can.
    disabled_reason: Option<String>,
    /// The button of the folded rail, which has no room for its name.
    #[props(default)]
    compact: bool,
) -> Element {
    let disabled = disabled_reason.is_some();
    let name = compact.then(|| t!("Add terminal"));
    let tip = tip_label(disabled, disabled_reason.as_deref(), name.as_deref()).to_owned();
    rsx! {
        Tooltip {
            label: tip,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| onnewterminal.call(()),
                    // The tooltip hears `pointerenter` and `focusin`.
                    onmouseenter: move |_| if !disabled { onapproach.call(()) },
                    onfocus: move |_| if !disabled { onapproach.call(()) },
                    disabled,
                    class: if compact { COMPACT_CLASS } else { WIDE_CLASS },
                    "aria-label": name.clone(),
                    "data-testid": "command-terminal-new",
                    ..tip,
                    Icon { icon: SQUARE_PLUS, size: 16.0, stroke_width: 2.25 }
                    if !compact {
                        span { class: "[text-box:trim-both_cap_alphabetic]", {t!("Add terminal")} }
                    }
                }
            },
        }
    }
}
