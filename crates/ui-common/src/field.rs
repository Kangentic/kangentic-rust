use dioxus::prelude::*;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::INFO;

/// The look of a text field in a dialog.
pub const FIELD_CONTROL_CLASS: &str = "w-full bg-surface-control border border-edge-input rounded py-1.5 text-sm text-fg-tertiary placeholder-fg-muted focus:outline-none focus:border-accent px-3";
/// The look of a select in a dialog.
pub const FIELD_SELECT_CLASS: &str = "w-full bg-surface-control border border-edge-input rounded py-1.5 text-sm text-fg-tertiary placeholder-fg-muted focus:outline-none focus:border-accent appearance-none pl-3 pr-10 disabled:cursor-not-allowed";
pub const CONTROL_HOVER_LIFT_CLASS: &str =
    "hover:bg-[color-mix(in_oklab,var(--color-surface-control),var(--color-fg)_5%)]";

/// A control with its label over it, and an error or a hint under it.
#[component]
pub fn Field(
    label: Element,
    children: Element,
    hint: Option<Element>,
    error: Option<String>,
    class: Option<String>,
) -> Element {
    let error = error.filter(|error| !error.is_empty());
    rsx! {
        div { class,
            label { class: "mb-1 block text-xs font-medium text-fg-muted", {label} }
            {children}
            if let Some(error) = error {
                p { class: "mt-1 text-xs text-danger", {error} }
            } else if let Some(hint) = hint {
                p {
                    class: "mt-1 flex items-center gap-1 text-xs text-fg-disabled",
                    "data-testid": "field-hint",
                    Icon { icon: INFO, size: 12.0, class: "shrink-0" }
                    span { class: "min-w-0", {hint} }
                }
            }
        }
    }
}
