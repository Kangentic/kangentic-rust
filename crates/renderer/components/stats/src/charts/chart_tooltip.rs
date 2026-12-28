use dioxus::prelude::*;

#[derive(Debug, Clone, PartialEq)]
pub struct ChartTooltipRow {
    pub label: String,
    /// Already written out: "$1.23" or "4.2M".
    pub value: String,
    /// The name of the CSS property with the color of the row's line, or none for no line.
    pub color_var: Option<String>,
}

/// What the tooltip says of one bucket or part.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TipText {
    pub title: String,
    pub rows: Vec<ChartTooltipRow>,
}

/// Draws the text as the charts' tooltip.
pub(super) fn draw_tip(TipText { title, rows }: TipText) -> Element {
    rsx! {
        ChartTooltip { title, rows }
    }
}

/// The tooltip all charts share: the values come first, then their labels. It draws only what it is given.
#[component]
pub fn ChartTooltip(title: String, rows: Vec<ChartTooltipRow>) -> Element {
    if rows.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "bg-surface border border-edge rounded-md shadow-xl px-2.5 py-1.5 text-xs pointer-events-none",
            div { class: "text-fg-faint text-[11px] mb-0.5", "{title}" }
            for (index, row) in rows.into_iter().enumerate() {
                div { key: "{row.label}-{index}", class: "flex items-center gap-1.5",
                    if let Some(color) = row.color_var {
                        span {
                            class: "inline-block w-2.5 rounded-full flex-shrink-0",
                            style: "height: 2px; background-color: var({color});",
                            aria_hidden: "true",
                        }
                    }
                    span { class: "text-fg font-medium tabular-nums", "{row.value}" }
                    span { class: "text-fg-muted", "{row.label}" }
                }
            }
        }
    }
}
