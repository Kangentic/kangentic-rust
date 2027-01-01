use dioxus::prelude::*;

use crate::Tooltip;
use crate::list_keys::use_value_keys;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonGroupOption<Value> {
    pub value: Value,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonGroupSize {
    Sm,
    #[default]
    Md,
}

/// A few choices side by side, of which one is pressed.
#[component]
pub fn ButtonGroup<Value: Clone + PartialEq + 'static>(
    options: Vec<ButtonGroupOption<Value>>,
    value: Value,
    onchange: EventHandler<Value>,
    #[props(default)] size: ButtonGroupSize,
    icon: Option<Element>,
    /// What the icon says in its tooltip. It names the group too, unless there is an `aria_label`.
    label: Option<String>,
    aria_label: Option<String>,
) -> Element {
    let padding = match size {
        ButtonGroupSize::Sm => "px-2 py-1 text-xs",
        ButtonGroupSize::Md => "px-3 py-1.5 text-sm",
    };
    let name = aria_label.or_else(|| label.clone());
    let keys = use_value_keys(options.iter().map(|option| &option.value));
    rsx! {
        div {
            class: "flex items-center gap-0.5 bg-surface/50 rounded-lg p-0.5 border border-edge/30",
            role: "group",
            "aria-label": name,
            if let Some(icon) = icon {
                Tooltip {
                    label: label.unwrap_or_default(),
                    describe: false,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span {
                            class: "pl-2 flex items-center text-fg-muted flex-shrink-0",
                            "aria-hidden": "true",
                            ..tip,
                            {icon.clone()}
                        }
                    },
                }
                span { class: "mx-2 h-4 w-px bg-edge flex-shrink-0", "aria-hidden": "true" }
            }
            {
                options.into_iter().zip(keys).map(|(option, key)| {
                    let is_pressed = value == option.value;
                    let look = if is_pressed {
                        "bg-surface-raised text-fg shadow-sm"
                    } else {
                        "text-fg-muted hover:text-fg hover:bg-surface-hover/40"
                    };
                    rsx! {
                        button {
                            key: "{key}",
                            r#type: "button",
                            onclick: move |_| onchange.call(option.value.clone()),
                            "aria-pressed": "{is_pressed}",
                            class: "{padding} font-medium rounded-md transition-colors {look}",
                            {option.label.clone()}
                        }
                    }
                })
            }
        }
    }
}
