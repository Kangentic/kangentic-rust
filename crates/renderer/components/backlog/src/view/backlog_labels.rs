use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::pill::{
    Pill, PillElement, PillJustify, PillSize, label_pill_look,
};
use kangentic_ui_hooks::reactive::use_memo_with;

use super::column_widths::{LABELS_CONTENT_PX, layout_labels};
use crate::view::page_text::PageText;

/// A row's labels in one line. Those that do not fit are behind a "+N".
///
/// It counts from the texts and not from what is drawn, so it is right for a row that is not in view yet.
#[component]
pub fn BacklogLabels(
    labels: Vec<String>,
    label_colors: Rc<IndexMap<String, String>>,
    /// The font of the page's body.
    font_family: String,
    text: PageText,
) -> Element {
    let of = (labels.clone(), label_colors.clone(), font_family);
    let layout = use_memo_with(of, |(labels, label_colors, font_family)| {
        layout_labels(
            labels,
            label_colors,
            &*text.0,
            font_family,
            LABELS_CONTENT_PX,
        )
    });
    let (shown, hidden) = labels.split_at(layout.shown_count.min(labels.len()));
    let hidden_count = hidden.len();
    let hidden = hidden.join(", ");
    let names = shown;
    let shown = names.iter().enumerate().map(|(index, label)| {
        // A task can have a label twice, and drawing two pills of one key again ends the page in a panic.
        let before = names
            .iter()
            .take(index)
            .filter(|name| *name == label)
            .count();
        let look = label_pill_look(label_colors.get(label).map(String::as_str));
        let label = label.clone();
        if index > 0 || !layout.first_truncates {
            return rsx! {
                Pill {
                    key: "{before}:{label}",
                    element: PillElement::Span,
                    size: PillSize::Sm,
                    class: "shrink-0 {look.class}",
                    style: look.style,
                    {label}
                }
            };
        }
        rsx! {
            Tooltip {
                key: "{before}:{label}",
                label: label.clone(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    Pill {
                        element: PillElement::Span,
                        size: PillSize::Sm,
                        justify: PillJustify::Start,
                        class: "min-w-0 shrink {look.class}",
                        style: look.style.clone(),
                        attributes: tip,
                        span { class: "truncate min-w-0", {label.clone()} }
                    }
                },
            }
        }
    });
    rsx! {
        div {
            class: "flex flex-nowrap items-center gap-1 min-w-0 overflow-hidden",
            "data-testid": "backlog-labels",
            {shown}
            if hidden_count > 0 {
                Tooltip {
                    label: hidden,
                    draw: move |tip: Vec<Attribute>| {
                        let look = label_pill_look(None);
                        rsx! {
                            Pill {
                                element: PillElement::Span,
                                size: PillSize::Sm,
                                class: "shrink-0 {look.class} focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent",
                                role: "img",
                                tabindex: "0",
                                "aria-label": t!("{hiddenCount, plural, one {# more label} other {# more labels}}", hiddenCount = hidden_count),
                                "data-testid": "backlog-labels-more",
                                attributes: tip,
                                {format!("+{hidden_count}")}
                            }
                        }
                    },
                }
            }
        }
    }
}
