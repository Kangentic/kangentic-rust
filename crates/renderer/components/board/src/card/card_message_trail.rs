//! What an agent wrote last, on its card.

use dioxus::prelude::*;
use kangentic_shared_types::{
    AppConfigCardDensity, AppConfigCardPreview, AssistantMessageTrailEntry, OrUnknown,
};
use kangentic_ui_stores_board::Shared;

use crate::card::card_strip::CardDensity;

/// How many lines of text a card shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExcerptLines {
    One = 1,
    Two,
    Three,
    Four,
    Five,
}

impl ExcerptLines {
    #[must_use]
    pub const fn count(self) -> usize {
        self as usize
    }

    /// `EXCERPT_CLAMP_CLASS`
    #[must_use]
    pub const fn clamp_class(self) -> &'static str {
        match self {
            Self::One => "truncate",
            Self::Two => "line-clamp-2",
            Self::Three => "line-clamp-3",
            Self::Four => "line-clamp-4",
            Self::Five => "line-clamp-5",
        }
    }

    /// `TRAIL_HEIGHT_CLASS`
    #[must_use]
    pub const fn trail_height_class(self) -> &'static str {
        match self {
            Self::One => "h-4",
            Self::Two => "h-8",
            Self::Three => "h-12",
            Self::Four => "h-16",
            Self::Five => "h-20",
        }
    }
}

#[must_use]
pub fn excerpt_lines_for(density: &CardDensity) -> ExcerptLines {
    match density.known() {
        Some(AppConfigCardDensity::Compact) => ExcerptLines::One,
        Some(AppConfigCardDensity::Comfortable) => ExcerptLines::Five,
        _ => ExcerptLines::Three,
    }
}

pub const TRAIL_WELL_CLASS: &str =
    "rounded bg-surface-hover/50 px-2 py-1.5 font-mono text-xs leading-4";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrailMode {
    /// One line for each message.
    Lines,
    /// As much of the newest message as fits.
    Latest,
}

impl TrailMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lines => "lines",
            Self::Latest => "latest",
        }
    }
}

#[must_use]
pub fn trail_mode_for(preview: &OrUnknown<AppConfigCardPreview>) -> Option<TrailMode> {
    match preview.known()? {
        AppConfigCardPreview::AgentMessages => Some(TrailMode::Lines),
        AppConfigCardPreview::AgentLatestMessage => Some(TrailMode::Latest),
        AppConfigCardPreview::Description => None,
    }
}

#[component]
pub fn CardMessageTrail(
    entries: Shared<Vec<AssistantMessageTrailEntry>>,
    lines: ExcerptLines,
    mode: TrailMode,
    line_class: &'static str,
    /// Draws it as a small terminal.
    #[props(default)]
    terminal: bool,
    #[props(default = "task-card-trail".to_owned())] test_id: String,
) -> Element {
    let height = lines.trail_height_class();
    let inner = match mode {
        TrailMode::Latest => {
            let Some(newest) = entries.last() else {
                return VNode::empty();
            };
            let clamp = lines.clamp_class();
            rsx! {
                div { class: "overflow-hidden {height}",
                    div { class: "text-xs break-words {clamp} {line_class}", {newest.text.clone()} }
                }
            }
        }
        TrailMode::Lines => {
            let shown = &entries[entries.len().saturating_sub(lines.count())..];
            rsx! {
                div { class: "flex flex-col overflow-hidden {height}",
                    for entry in shown {
                        div { key: "{entry.uuid}", class: "text-xs truncate {line_class}", {entry.text.clone()} }
                    }
                }
            }
        }
    };
    let count = lines.count();
    rsx! {
        div {
            class: if terminal { TRAIL_WELL_CLASS },
            "data-testid": "{test_id}",
            "data-lines": "{count}",
            "data-mode": mode.as_str(),
            "data-terminal": if terminal { "true" },
            {inner}
        }
    }
}
