//! Four linked cards, drawn where there is no workflow yet.

use dioxus::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MiniCardState {
    Done,
    Running,
    Waiting,
}

impl MiniCardState {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Running => "running",
            Self::Waiting => "waiting",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MiniCard {
    x: i32,
    y: i32,
    state: MiniCardState,
    tone: &'static str,
}

const MINI_CARDS: [MiniCard; 4] = [
    MiniCard {
        x: 0,
        y: 38,
        state: MiniCardState::Done,
        tone: "var(--color-active)",
    },
    MiniCard {
        x: 140,
        y: 2,
        state: MiniCardState::Running,
        tone: "var(--color-chart-1)",
    },
    MiniCard {
        x: 140,
        y: 74,
        state: MiniCardState::Running,
        tone: "var(--color-chart-3)",
    },
    MiniCard {
        x: 280,
        y: 38,
        state: MiniCardState::Waiting,
        tone: "var(--color-fg-faint)",
    },
];

/// Each path, and whether what it comes from is done.
const MINI_LINKS: [(&str, bool); 4] = [
    ("M 104 62 C 122 62, 122 26, 140 26", true),
    ("M 104 62 C 122 62, 122 98, 140 98", true),
    ("M 244 26 C 262 26, 262 58, 280 58", false),
    ("M 244 98 C 262 98, 262 66, 280 66", false),
];

#[component]
fn MiniCardShape(card: MiniCard) -> Element {
    let MiniCard { x, y, state, tone } = card;
    let is_done = state == MiniCardState::Done;
    rsx! {
        g { transform: "translate({x} {y})", "data-illustration-card": state.as_str(),
            // The edge stands half a pixel in, so a line of one pixel is sharp.
            rect {
                x: "0.5",
                y: "0.5",
                width: "103",
                height: "47",
                rx: "6",
                fill: "var(--color-surface-raised)",
                stroke: if is_done { "var(--color-active)" } else { "var(--color-edge)" },
                stroke_opacity: if is_done { "0.8" } else { "1" },
                "data-illustration-frame": "",
            }
            line { x1: "1", x2: "103", y1: "16", y2: "16", stroke: "var(--color-edge)", stroke_width: "0.5" }
            circle { cx: "12", cy: "8", r: "3.5", fill: tone }
            rect { x: "22", y: "6", width: "34", height: "4", rx: "2", fill: "var(--color-fg-disabled)" }
            rect { x: "74", y: "6", width: "20", height: "4", rx: "2", fill: tone, opacity: "0.7" }
            rect { x: "10", y: "24", width: "70", height: "5", rx: "2.5", fill: "var(--color-fg-faint)", opacity: "0.55" }
            rect { x: "10", y: "35", width: "48", height: "4", rx: "2", fill: "var(--color-fg-disabled)", opacity: "0.6" }
        }
    }
}

#[component]
pub fn NoWorkflowsIllustration() -> Element {
    rsx! {
        svg {
            width: "388",
            height: "124",
            view_box: "0 0 388 124",
            class: "shrink-0",
            "aria-hidden": "true",
            "data-testid": "workflows-empty-illustration",
            for (path , is_satisfied) in MINI_LINKS {
                path {
                    key: "{path}",
                    d: path,
                    fill: "none",
                    stroke: if is_satisfied { "var(--color-active)" } else { "var(--color-fg-faint)" },
                    stroke_opacity: if is_satisfied { "0.45" } else { "0.7" },
                    stroke_width: "1.5",
                    stroke_linecap: "round",
                    "data-illustration-link": if is_satisfied { "satisfied" } else { "pending" },
                }
            }
            for card in MINI_CARDS {
                MiniCardShape { key: "{card.x}:{card.y}", card }
            }
        }
    }
}
