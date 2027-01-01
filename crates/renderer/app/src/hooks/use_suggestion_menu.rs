//! The list under a text field: which item is highlighted, and what the keys of the field do to it.

use dioxus::prelude::*;
use kangentic_ui_common::outside::{SuggestionMenuOptions, SuggestionMenuState};
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_common::page::{self, use_element_ref};

/// `Outside::use_suggestion_menu` of the app. The field keeps the keyboard, so it hands its keys over.
#[must_use]
pub fn use_suggestion_menu(options: SuggestionMenuOptions) -> SuggestionMenuState {
    let SuggestionMenuOptions {
        anchor,
        item_count,
        open,
        onchoose,
        ondismiss,
        onreopen,
    } = options;
    let mut highlight = use_signal(|| None::<usize>);
    let popover = use_element_ref();
    let placement = use_popover_position(&anchor, &popover, open, PopoverOptions::UNDER_FIELD);
    let set_highlight = use_callback(move |next| highlight.set(next));
    let handle_menu_key = use_callback(move |event: KeyboardEvent| {
        let current = *highlight.peek();
        match event.key() {
            Key::Escape if open => {
                page::stop(&event);
                ondismiss.call(());
                highlight.set(None);
                true
            }
            Key::ArrowDown if item_count > 0 => {
                event.prevent_default();
                onreopen.call(());
                let next = current.map_or(0, |current| current + 1);
                highlight.set(Some(next.min(item_count - 1)));
                true
            }
            Key::ArrowUp if item_count > 0 => {
                event.prevent_default();
                highlight.set(Some(current.map_or(0, |current| current.saturating_sub(1))));
                true
            }
            Key::Enter if open => {
                let Some(chosen) = current.filter(|current| *current < item_count) else {
                    return false;
                };
                event.prevent_default();
                onchoose.call(chosen);
                highlight.set(None);
                true
            }
            _ => false,
        }
    });
    SuggestionMenuState {
        highlight: highlight(),
        set_highlight,
        popover,
        placement,
        handle_menu_key,
    }
}
