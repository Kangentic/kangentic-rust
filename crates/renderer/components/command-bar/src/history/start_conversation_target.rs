//! What an empty panel shows: one large button that starts a conversation.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;
use web_sys::{FocusOptions, HtmlElement};

/// It takes the keyboard, so Enter starts one.
#[component]
pub fn StartConversationTarget(
    onstart: EventHandler<()>,
    /// A terminal may be asked for next: this shows, or the pointer is on it again.
    onapproach: EventHandler<()>,
    /// What puts it into the area of the terminals.
    #[props(default)]
    placed: Vec<Attribute>,
) -> Element {
    let button = use_element_ref();
    use_effect_on((), {
        let button = button.clone();
        move |()| {
            onapproach.call(());
            let button = button
                .get()
                .and_then(|button| button.dyn_into::<HtmlElement>().ok());
            if let Some(button) = button {
                let options = FocusOptions::new();
                options.set_prevent_scroll(true);
                // Fails only for an element that is not in a page.
                let _ = button.focus_with_options(&options);
            }
        }
    });
    rsx! {
        div {
            class: "absolute inset-0 flex p-4",
            ..placed,
            button {
                onmounted: move |event| button.keep(&event),
                r#type: "button",
                onclick: move |_| onstart.call(()),
                onmouseenter: move |_| onapproach.call(()),
                // The Enter that stopped the last terminal may still be held down.
                onkeydown: move |event| {
                    if event.is_auto_repeating() {
                        event.prevent_default();
                    }
                },
                class: "flex min-w-0 flex-1 cursor-pointer flex-col items-center justify-center gap-3 rounded-xl border border-dashed border-accent/40 bg-[color-mix(in_srgb,var(--color-accent)_5%,var(--color-surface))] transition-colors hover:bg-[color-mix(in_srgb,var(--color-accent)_10%,var(--color-surface))]",
                "data-testid": "command-terminal-start-new",
                ActivityMark {
                    mark: ActivityMarkName::TerminalIdle,
                    size: 40.0,
                    class: "text-accent-fg",
                }
                span { class: "text-lg font-semibold text-fg", {t!("New conversation")} }
                span { class: "whitespace-nowrap text-sm text-fg-muted",
                    {t!("Click here or press Enter to start")}
                }
            }
        }
    }
}
