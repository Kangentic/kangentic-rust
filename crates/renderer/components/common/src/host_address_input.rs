use dioxus::prelude::*;
use kangentic_shared_types::SshConfigHost;

use crate::host_address::{describe_config_host, matching_config_hosts};
use crate::outside::{SuggestionMenuOptions, use_outside};
use crate::page::{self, use_element_ref};
use crate::pickers::suggestion_menu::{SuggestionMenu, SuggestionOption};

/// The address of a computer to reach over SSH, with the hosts of the SSH config as suggestions.
#[component]
pub fn HostAddressInput(
    value: String,
    onchange: EventHandler<String>,
    onenter: Option<EventHandler<()>>,
    /// Every other key the menu has no use for.
    onkeydown: Option<EventHandler<KeyboardEvent>>,
    suggestions: Vec<SshConfigHost>,
    placeholder: Option<String>,
    #[props(into)] test_id: String,
    #[props(default)] auto_focus: bool,
    #[props(default)] read_only: bool,
) -> Element {
    let outside = use_outside();
    let mut focused = use_signal(|| false);
    let mut menu_closed = use_signal(|| false);
    let matches = matching_config_hosts(&suggestions, &value);
    let open = !read_only && focused() && !menu_closed() && !matches.is_empty();
    let wrap = use_element_ref();
    let aliases: Vec<String> = matches.iter().map(|host| host.alias.clone()).collect();
    let menu = outside.use_suggestion_menu(SuggestionMenuOptions {
        anchor: wrap.clone(),
        item_count: matches.len(),
        open,
        onchoose: use_callback(move |index: usize| {
            if let Some(alias) = aliases.get(index) {
                onchange.call(alias.clone());
            }
        }),
        ondismiss: use_callback(move |()| menu_closed.set(true)),
        onreopen: use_callback(move |()| menu_closed.set(false)),
    });
    let (highlight, set_highlight, handle_menu_key) =
        (menu.highlight, menu.set_highlight, menu.handle_menu_key);
    rsx! {
        div { onmounted: move |event| wrap.keep(&event),
            input {
                onmounted: move |event| {
                    if let Some(input) = page::mounted(&event).filter(|_| auto_focus) {
                        page::focus(&input);
                    }
                },
                r#type: "text",
                class: "{outside.input_class()} font-mono",
                value: value.clone(),
                placeholder,
                // As React writes it. Dioxus writes "true" for `readonly`, and it matches that name by its case.
                "readOnly": read_only.then_some(""),
                spellcheck: "false",
                autocapitalize: "off",
                role: "combobox",
                "aria-expanded": "{open}",
                "aria-autocomplete": "list",
                "data-testid": test_id.clone(),
                onfocusin: move |_| focused.set(true),
                onfocusout: move |_| focused.set(false),
                oninput: move |event| {
                    onchange.call(event.value());
                    set_highlight.call(None);
                    menu_closed.set(false);
                },
                onkeydown: move |event: KeyboardEvent| {
                    if handle_menu_key.call(event.clone()) {
                        return;
                    }
                    if event.key() == Key::Enter {
                        if let Some(onenter) = onenter {
                            onenter.call(());
                        }
                    } else if let Some(onkeydown) = onkeydown {
                        onkeydown.call(event);
                    }
                },
            }
            SuggestionMenu { menu, open, test_id: "{test_id}-suggestions",
                for (index , host) in matches.into_iter().enumerate() {
                    {
                        let alias = host.alias.clone();
                        rsx! {
                            SuggestionOption {
                                selected: highlight == Some(index),
                                onchoose: move |()| {
                                    onchange.call(alias.clone());
                                    set_highlight.call(None);
                                },
                                test_id: "{test_id}-suggestion",
                                span { class: "min-w-0 truncate", {host.alias.clone()} }
                                span { class: "min-w-0 truncate text-xs text-fg-faint", {describe_config_host(&host)} }
                            }
                        }
                    }
                }
            }
        }
    }
}
