use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_utils_text::look::tooltip::tip_label;

use crate::Tooltip;

/// The two buttons at the end of a form's dialog. Without `onsubmit` the second one submits the form.
#[component]
pub fn DialogFooterActions(
    oncancel: EventHandler<()>,
    #[props(into)] submit_label: String,
    #[props(default)] busy: bool,
    #[props(default)] disabled: bool,
    disabled_reason: Option<String>,
    onsubmit: Option<EventHandler<()>>,
    leading: Option<Element>,
    submit_test_id: Option<String>,
) -> Element {
    let justify = if leading.is_some() {
        "justify-between"
    } else {
        "justify-end"
    };
    let label = tip_label(disabled, disabled_reason.as_deref(), None).to_owned();
    rsx! {
        div { class: "flex items-center {justify}",
            {leading}
            div { class: "flex items-center gap-2",
                button {
                    r#type: "button",
                    onclick: move |_| oncancel.call(()),
                    class: "rounded border border-edge-input px-4 py-1.5 text-xs text-fg-muted transition-colors hover:border-fg-faint hover:text-fg-secondary",
                    {t!("Cancel")}
                }
                Tooltip {
                    label,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: if onsubmit.is_some() { "button" } else { "submit" },
                            onclick: move |_| {
                                if let Some(onsubmit) = onsubmit {
                                    onsubmit.call(());
                                }
                            },
                            disabled: disabled || busy,
                            class: "rounded bg-accent-emphasis px-4 py-1.5 text-xs text-accent-on transition-colors hover:bg-accent disabled:cursor-not-allowed disabled:opacity-50",
                            "data-testid": submit_test_id.clone(),
                            ..tip,
                            {submit_label.clone()}
                        }
                    },
                }
            }
        }
    }
}
