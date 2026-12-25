//! Names the commit whose changes show: `CommitSelectionBar.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::X;

/// `back_label` says what shows when the commit is let go.
#[component]
pub fn CommitSelectionBar(
    #[props(into)] short_hash: String,
    subject: Option<String>,
    #[props(into)] back_label: String,
    on_close: EventHandler<()>,
) -> Element {
    let subject = subject.filter(|subject| !subject.is_empty());
    let label = subject
        .as_ref()
        .map(|subject| format!("{short_hash} {subject}"))
        .unwrap_or_default();
    rsx! {
        div {
            class: "flex h-[30px] min-w-0 items-center gap-1.5 rounded border border-accent/45 bg-accent/10 pl-2 pr-1 text-xs",
            "data-testid": "commit-selection-bar",
            Tooltip {
                label,
                draw: move |tip: Vec<Attribute>| rsx! {
                    span { class: "flex min-w-0 flex-1 items-baseline gap-1.5 leading-4", ..tip,
                        span {
                            class: "flex-shrink-0 font-mono text-[11px] text-accent-fg",
                            "data-testid": "commit-selection-hash",
                            {short_hash.clone()}
                        }
                        if let Some(subject) = subject.clone() {
                            span { class: "min-w-0 truncate text-fg", "data-testid": "commit-selection-subject", {subject} }
                        }
                    }
                },
            }
            Tooltip {
                label: back_label,
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| on_close.call(()),
                        "aria-label": t!("Deselect commit"),
                        class: "inline-flex h-5 w-5 flex-shrink-0 items-center justify-center rounded text-accent-fg transition-colors hover:bg-accent/25 focus:outline-none focus-visible:ring-1 focus-visible:ring-accent",
                        "data-testid": "commit-selection-close",
                        ..tip,
                        Icon { icon: X, size: 12.0, stroke_width: 2.5 }
                    }
                },
            }
        }
    }
}
