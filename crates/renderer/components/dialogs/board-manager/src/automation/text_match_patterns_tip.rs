use dioxus::prelude::*;
use kangentic_i18n::{Piece, pieces, t};
use kangentic_shared_content::automations::final_line_match::TEXT_MATCH_EXAMPLES;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::overlays::tooltip::TooltipHeader;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CASE_SENSITIVE, INFO, LIST};

/// The whole tip in one text, for a screen reader.
fn plain_text() -> String {
    let examples: Vec<String> = TEXT_MATCH_EXAMPLES
        .iter()
        .map(|example| {
            let patterns = example.patterns.join(&t!(", then "));
            t!(
                "{patterns}: {rule}.",
                patterns = patterns,
                rule = example.rule.show()
            )
        })
        .collect();
    [
        t!("Read once each time the agent ends its turn, from its final message."),
        t!("*: any text. Use it anywhere. Without one, a pattern must match the whole line."),
        t!("! at the very start: not. The row runs only when the last line does not match."),
        t!("Any case. Punctuation is ignored too."),
        t!("One pattern per line. Runs on any plain line, never on a ! line."),
        t!("Examples: {examples}", examples = examples.join(" ")),
    ]
    .join(" ")
}

/// The mark in a Text match field, whose tip has the rules of a pattern and examples of some.
#[component]
pub fn TextMatchPatternsTip() -> Element {
    rsx! {
        Tooltip {
            label: t!("Patterns. {plain}", plain = plain_text()),
            header: TooltipHeader {
                icon: Some(rsx! {
                    Icon { icon: INFO }
                }),
                title: t!("Patterns"),
            },
            content: rsx! {
                PatternsTipBody {}
            },
            test_id: "edit-automation-patterns-tip",
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    "aria-label": t!("Patterns"),
                    "data-testid": "edit-automation-patterns-info",
                    class: "inline-flex flex-shrink-0 cursor-help rounded text-fg-faint hover:text-fg-tertiary focus:outline-none focus-visible:ring-1 focus-visible:ring-accent",
                    ..tip,
                    Icon { icon: INFO, size: 13.0 }
                }
            },
        }
    }
}

const KEY_CLASS: &str = "flex h-5 min-w-5 items-center justify-center justify-self-start rounded border border-edge-input bg-surface-control px-1 font-mono text-[13px] font-bold text-fg";
const CHIP_CLASS: &str = "justify-self-start whitespace-pre rounded border border-edge-input bg-surface-control px-1.5 font-mono text-xs text-fg-secondary";
const SECTION_LABEL_CLASS: &str =
    "text-[11px] font-semibold uppercase tracking-wide text-tooltip-rich-muted";

#[component]
fn PatternsTipBody() -> Element {
    rsx! {
        div { class: "flex flex-col gap-3 whitespace-nowrap text-xs",
            p {
                "data-testid": "edit-automation-patterns-lead",
                class: "text-fg-tertiary",
                {t!("Read once each time the agent ends its turn, from its final message.")}
            }
            section {
                class: "flex flex-col gap-1.5",
                "data-testid": "edit-automation-patterns-rules",
                span { class: SECTION_LABEL_CLASS, {t!("Rules")} }
                div { class: "grid grid-cols-[max-content_max-content] items-center gap-x-3 gap-y-1.5",
                    span { class: KEY_CLASS, "*" }
                    Rule { text: t!("<0>Any text.</0> Use it anywhere. Without one, a pattern must match the whole line.") }
                    span { class: KEY_CLASS, "!" }
                    Rule { text: t!("<0>Not.</0> At the very start, the row runs only when the last line does not match.") }
                    span { class: KEY_CLASS,
                        Icon { icon: CASE_SENSITIVE, size: 14.0 }
                    }
                    Rule { text: t!("<0>Any case.</0> Punctuation is ignored too, so \"READY for review.\" matches.") }
                    span { class: KEY_CLASS,
                        Icon { icon: LIST, size: 14.0 }
                    }
                    Rule { text: t!("<0>One per line.</0> Runs on any plain line, never on a ! line.") }
                }
            }
            section {
                class: "flex flex-col gap-1.5",
                "data-testid": "edit-automation-patterns-examples",
                span { class: SECTION_LABEL_CLASS, {t!("Examples")} }
                div { class: "grid grid-cols-[max-content_max-content] items-center gap-x-3 gap-y-2",
                    for example in TEXT_MATCH_EXAMPLES {
                        span { class: "flex items-center gap-1 justify-self-start",
                            for pattern in example.patterns {
                                code { class: CHIP_CLASS, {*pattern} }
                            }
                        }
                        span { class: "text-fg-tertiary", {example.rule.show()} }
                    }
                }
            }
        }
    }
}

/// What a key does. Its first words stand out.
#[component]
fn Rule(text: String) -> Element {
    let drawn = pieces(&text).into_iter().map(|piece| match piece {
        Piece::Text(text) => rsx! {
            {text}
        },
        Piece::Element { inside, .. } => rsx! {
            b { class: "font-semibold text-fg-secondary",
                for piece in inside {
                    if let Piece::Text(text) = piece {
                        {text}
                    }
                }
            }
        },
    });
    rsx! {
        span { class: "text-fg-tertiary", {drawn} }
    }
}
