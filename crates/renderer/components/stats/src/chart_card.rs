use dioxus::prelude::*;
use kangentic_i18n::t;

/// The frame of a chart, with its title.
#[component]
pub fn ChartCard(
    title: String,
    subtitle: Option<String>,
    header_right: Option<Element>,
    #[props(default)] loading: bool,
    #[props(default)] empty: bool,
    /// What an empty card says, "No usage recorded yet" unless it is given.
    empty_message: Option<String>,
    #[props(default)] class: &'static str,
    #[props(default = "h-48")] body_class: &'static str,
    #[props(into)] test_id: Option<String>,
    children: Element,
) -> Element {
    let subtitle = subtitle.filter(|subtitle| !subtitle.is_empty());
    rsx! {
        div {
            class: "bg-surface-raised border border-edge rounded-lg p-4 {class}",
            "data-testid": test_id,
            div { class: "flex items-start justify-between gap-2 mb-2",
                div { class: "min-w-0",
                    div { class: "text-xs text-fg-muted font-medium", {title} }
                    if let Some(subtitle) = subtitle {
                        div { class: "text-[11px] text-fg-faint mt-0.5", {subtitle} }
                    }
                }
                if let Some(header_right) = header_right {
                    div { class: "flex-shrink-0", {header_right} }
                }
            }
            div { class: body_class,
                if loading {
                    div {
                        class: "h-full rounded bg-surface-hover animate-pulse",
                        aria_busy: "true",
                        "data-testid": "chart-card-loading",
                    }
                } else if empty {
                    div { class: "h-full flex items-center justify-center text-sm text-fg-faint",
                        {empty_message.unwrap_or_else(|| t!("No usage recorded yet"))}
                    }
                } else {
                    {children}
                }
            }
        }
    }
}
