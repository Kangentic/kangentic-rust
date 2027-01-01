//! The search field over a conversation, and what it found: `ConversationSearchBar.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_ui_common::controls::header_action_button::{HeaderActionButton, HeaderActionSize};
use kangentic_ui_common::page::{self, ElementRef, Timeout};
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CHEVRON_UP, SEARCH};
use kangentic_ui_stores_board::screen::use_effect_on;
use serde::Serialize;

use super::display_rows::{DisplayRows, Row};
use crate::page::blur;

/// The search starts as soon as the page has done what the key asks of it, and another key before that calls it off.
/// 0.74.0 waits 120 ms for the typing to rest. Here a search of 1,200 turns takes less than a frame.
const SEARCH_AFTER_MS: i32 = 0;
const MAX_RESULTS: usize = 200;
/// What shows before and after a hit, in UTF-16 units.
const SNIPPET_RADIUS: usize = 40;

/// A piece of a turn's text with the hit in it. The places are in UTF-16 units of the piece.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snippet {
    pub snippet: String,
    pub snippet_match_start: usize,
    pub snippet_match_end: usize,
}

/// `text.slice(start, end)`. Half an emoji at a cut shows as U+FFFD, as it does in the original's page.
fn slice(text: &str, start: usize, end: usize) -> String {
    let units: Vec<u16> = text
        .encode_utf16()
        .skip(start)
        .take(end.saturating_sub(start))
        .collect();
    String::from_utf16_lossy(&units)
}

/// The text around a hit.
#[must_use]
pub fn build_snippet(text: &str, match_start: usize, match_end: usize) -> Snippet {
    let length = js::length(text);
    let start = match_start.saturating_sub(SNIPPET_RADIUS);
    let end = length.min(match_end + SNIPPET_RADIUS);
    let prefix = if start > 0 { "..." } else { "" };
    let suffix = if end < length { "..." } else { "" };
    Snippet {
        snippet: format!("{prefix}{}{suffix}", slice(text, start, end)),
        snippet_match_start: match_start - start + prefix.len(),
        snippet_match_end: match_end - start + prefix.len(),
    }
}

pub struct SearchMatch {
    pub uuid: String,
    pub snippet: Snippet,
}

/// The first hit in each row. As in the original its place is one in the text in small letters, which can have
/// another length than the text that shows.
#[must_use]
pub fn find_matches(rows: &[Row], query: &str) -> Vec<SearchMatch> {
    let needle = js::trim(query).to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let length = js::length(&needle);
    let hit = |row: &Row| {
        let lower = row.lower_search_text();
        let start = js::length(&lower[..lower.find(&needle)?]);
        Some(SearchMatch {
            uuid: row.uuid.clone(),
            snippet: build_snippet(row.search_text(), start, start + length),
        })
    };
    rows.iter().filter_map(hit).take(MAX_RESULTS).collect()
}

#[component]
pub fn ConversationSearchBar(
    rows: DisplayRows,
    /// Shows this turn.
    onnavigate: Callback<String>,
    placeholder: Option<String>,
    /// The text field, for whoever gives it the keyboard.
    input: ElementRef,
) -> Element {
    let mut query = use_signal(String::new);
    let mut searched = use_signal(String::new);
    let mut current_match = use_signal(|| None::<String>);
    use_effect_on(query(), move |typed| {
        let typed = typed.clone();
        Timeout::new(SEARCH_AFTER_MS, move || {
            searched.set(typed);
            current_match.set(None);
        })
    });
    let matches = use_memo_with((rows, searched()), |(rows, query)| {
        Rc::new(find_matches(rows, query))
    });
    let count = matches.len();
    let current =
        current_match().and_then(|uuid| matches.iter().position(|found| found.uuid == uuid));
    let go_to = {
        let matches = Rc::clone(&matches);
        use_callback(move |index: usize| {
            if let Some(found) = matches.get(index) {
                current_match.set(Some(found.uuid.clone()));
                onnavigate.call(found.uuid.clone());
            }
        })
    };
    let go_to_next = use_callback(move |()| {
        if count > 0 {
            go_to.call(current.map_or(0, |current| (current + 1) % count));
        }
    });
    let go_to_previous = use_callback(move |()| {
        if count > 0 {
            go_to.call(current.map_or(count - 1, |current| (current + count - 1) % count));
        }
    });
    let handle_key = {
        let input = input.clone();
        move |event: KeyboardEvent| match event.key() {
            Key::Escape => {
                event.prevent_default();
                page::stop(&event);
                if let Some(input) = input.get() {
                    blur(&input);
                }
            }
            Key::Enter => {
                event.prevent_default();
                if event.modifiers().shift() {
                    go_to_previous.call(());
                } else {
                    go_to_next.call(());
                }
            }
            _ => {}
        }
    };
    let position = current.map_or(0, |current| current + 1);
    let count_label = if count > 0 {
        t!("{position} of {total}", position = position, total = count)
    } else if js::trim(&searched.read()).is_empty() {
        String::new()
    } else {
        t!("No results")
    };
    rsx! {
        div {
            class: "flex flex-col border-b border-edge bg-surface-raised flex-shrink-0",
            "data-testid": "conversation-search-bar",
            div { class: "flex items-center gap-2 px-3 py-2",
                Icon { icon: SEARCH, size: 14.0, class: "flex-shrink-0 text-fg-muted" }
                input {
                    onmounted: move |event| input.keep(&event),
                    r#type: "text",
                    value: query(),
                    oninput: move |event| query.set(event.value()),
                    onkeydown: handle_key,
                    placeholder: placeholder.unwrap_or_else(|| t!("Search this conversation")),
                    class: "flex-1 min-w-0 bg-transparent text-sm text-fg placeholder:text-fg-faint focus:outline-none",
                    "data-testid": "conversation-search-input",
                }
                if !count_label.is_empty() {
                    span {
                        class: "text-[11px] text-fg-muted whitespace-nowrap",
                        "data-testid": "conversation-search-count",
                        {count_label}
                    }
                }
                HeaderActionButton {
                    icon: CHEVRON_UP,
                    onclick: move |_| go_to_previous.call(()),
                    disabled: count == 0,
                    tip: t!("Previous match"),
                    size: HeaderActionSize::Small,
                    test_id: "conversation-search-previous",
                }
                HeaderActionButton {
                    icon: CHEVRON_DOWN,
                    onclick: move |_| go_to_next.call(()),
                    disabled: count == 0,
                    tip: t!("Next match"),
                    size: HeaderActionSize::Small,
                    test_id: "conversation-search-next",
                }
            }
            if count > 0 {
                div {
                    class: "max-h-48 overflow-y-auto border-t border-edge/60",
                    "data-testid": "conversation-search-results",
                    for (index , found) in matches.iter().enumerate() {
                        button {
                            key: "{found.uuid}-{index}",
                            r#type: "button",
                            onclick: move |_| go_to.call(index),
                            "data-testid": "conversation-search-result",
                            "data-highlighted": (current == Some(index)).then_some("true"),
                            class: if current == Some(index) {
                                "block w-full truncate px-3 py-1.5 text-left text-xs transition-colors bg-accent/15 text-fg"
                            } else {
                                "block w-full truncate px-3 py-1.5 text-left text-xs transition-colors text-fg-muted hover:bg-surface-hover hover:text-fg-secondary"
                            },
                            SnippetText { snippet: found.snippet.clone() }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn SnippetText(snippet: Snippet) -> Element {
    let Snippet {
        snippet: text,
        snippet_match_start: start,
        snippet_match_end: end,
    } = snippet;
    let (before, found, after) = (
        slice(&text, 0, start),
        slice(&text, start, end),
        slice(&text, end, usize::MAX),
    );
    rsx! {
        {before}
        mark { class: "bg-amber-400/30 text-inherit rounded-sm", {found} }
        {after}
    }
}
