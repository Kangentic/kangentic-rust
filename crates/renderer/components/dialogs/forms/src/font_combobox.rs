use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, CHEVRON_DOWN};

use crate::field_menu::{use_field_menu, use_menu_closing};
use crate::rich_text::without_tags;

/// An example of a value, which no language translates.
const PLACEHOLDER: &str = "Menlo, Consolas, \"Courier New\", monospace";

/// The fonts with the typed text in their name.
fn matching_fonts(fonts: &[String], filter_text: &str) -> Vec<String> {
    let query = filter_text.to_lowercase();
    let matches = |font: &&String| font.to_lowercase().contains(&query);
    fonts.iter().filter(matches).cloned().collect()
}

/// A field for a font family. What is typed is the value at once, and the fonts found on the computer are only
/// suggestions.
#[component]
pub fn FontCombobox(
    #[props(into)] value: String,
    onchange: EventHandler<String>,
    /// Empty when the computer's fonts cannot be listed. The field is a plain one then.
    fonts: Vec<String>,
    #[props(into, default = PLACEHOLDER.to_owned())] placeholder: String,
    #[props(into, default)] class: String,
    #[props(into, default = "font-combobox".to_owned())] test_id: String,
) -> Element {
    let mut is_open = use_signal(|| false);
    // `None` until something is typed. An emptied field stays empty: `value` follows a little later, because the
    // settings are saved in between.
    let mut filter_text = use_signal(|| None::<String>);
    let menu = use_field_menu("[data-font-option]");
    let has_fonts = !fonts.is_empty();
    let shows_menu = is_open() && has_fonts;
    let placement = use_popover_position(
        &menu.field,
        &menu.menu,
        shows_menu,
        PopoverOptions::UNDER_FIELD,
    );
    let close = use_callback(move |()| {
        is_open.set(false);
        filter_text.set(None);
    });
    use_menu_closing(&menu, is_open(), shows_menu, close);

    let toggle_label = if is_open() {
        t!("Close dropdown")
    } else {
        t!("Open dropdown")
    };
    let typed = filter_text();
    let shown = typed
        .clone()
        .filter(|_| is_open())
        .unwrap_or_else(|| value.clone());
    let menu_test_id = format!("{test_id}-menu");
    rsx! {
        div {
            onmounted: {
                let field = menu.field.clone();
                move |event| field.keep(&event)
            },
            class: "relative {class}",
            div { class: "flex items-center gap-0 border border-edge-input rounded bg-surface-control",
                input {
                    onmounted: {
                        let input = menu.input.clone();
                        move |event| input.keep(&event)
                    },
                    r#type: "text",
                    value: shown,
                    oninput: move |event| {
                        onchange.call(event.value());
                        filter_text.set(Some(event.value()));
                        is_open.set(true);
                    },
                    onfocusin: {
                        let menu = menu.clone();
                        move |_| {
                            if !menu.is_given_back() && has_fonts {
                                is_open.set(true);
                            }
                        }
                    },
                    onkeydown: {
                        let menu = menu.clone();
                        move |event| match event.key() {
                            Key::Escape | Key::Enter => close.call(()),
                            Key::ArrowDown if shows_menu => {
                                event.prevent_default();
                                menu.enter();
                            }
                            _ => {}
                        }
                    },
                    placeholder,
                    "data-testid": test_id.clone(),
                    class: "flex-1 bg-transparent px-3 py-1.5 text-sm text-fg placeholder-fg-faint focus:outline-none",
                }
                if has_fonts {
                    Tooltip {
                        label: toggle_label.clone(),
                        draw: {
                            let menu = menu.clone();
                            move |tip: Vec<Attribute>| {
                                let menu = menu.clone();
                                rsx! {
                                    button {
                                        r#type: "button",
                                        onclick: move |_| {
                                            if is_open() {
                                                close.call(());
                                            } else {
                                                is_open.set(true);
                                                menu.focus_input();
                                            }
                                        },
                                        class: "p-1.5 text-fg-muted hover:text-fg transition-colors flex-shrink-0 border-l border-edge-input",
                                        "aria-label": toggle_label.clone(),
                                        ..tip,
                                        Icon {
                                            icon: CHEVRON_DOWN,
                                            size: 16.0,
                                            class: if is_open() { "transition-transform rotate-180" } else { "transition-transform" },
                                        }
                                    }
                                }
                            }
                        },
                    }
                }
            }
            OverlayPopover {
                open: shows_menu,
                popover: menu.menu.clone(),
                portal: true,
                transform_origin: placement.center_origin(),
                class: "fixed z-[2147483646] bg-surface-raised border border-edge rounded shadow-lg max-h-[min(12rem,var(--popover-available-height,12rem))] overflow-y-auto py-1",
                role: "listbox",
                "data-testid": menu_test_id,
                FontComboboxMenu {
                    fonts,
                    filter_text: typed.unwrap_or_default(),
                    value,
                    test_id: test_id.clone(),
                    onselect: move |font| {
                        onchange.call(font);
                        close.call(());
                    },
                    onrowkey: {
                        let menu = menu.clone();
                        move |event| {
                            menu.row_key(&event);
                        }
                    },
                }
            }
        }
    }
}

/// The rows of a [`FontCombobox`] for a typed text.
#[component]
pub fn FontComboboxMenu(
    fonts: Vec<String>,
    filter_text: String,
    value: String,
    test_id: String,
    onselect: EventHandler<String>,
    onrowkey: EventHandler<KeyboardEvent>,
) -> Element {
    let shown = matching_fonts(&fonts, &filter_text);
    if shown.is_empty() {
        return rsx! {
            div { class: "px-3 py-2 text-xs text-fg-faint text-center",
                {without_tags(&t!("No fonts match \"{typedFilter}\"", typedFilter = filter_text))}
            }
        };
    }
    rsx! {
        for font in shown {
            FontRow {
                key: "{font}",
                is_selected: font == value,
                test_id: "{test_id}-option-{font}",
                font,
                onselect,
                onrowkey,
            }
        }
    }
}

#[component]
fn FontRow(
    font: String,
    is_selected: bool,
    test_id: String,
    onselect: EventHandler<String>,
    onrowkey: EventHandler<KeyboardEvent>,
) -> Element {
    let class = if is_selected {
        "flex w-full items-center gap-2 text-left px-3 py-1.5 text-sm hover:bg-surface-hover focus:bg-surface-hover focus:outline-none transition-colors text-fg font-medium"
    } else {
        "flex w-full items-center gap-2 text-left px-3 py-1.5 text-sm hover:bg-surface-hover focus:bg-surface-hover focus:outline-none transition-colors text-fg-muted"
    };
    rsx! {
        // The whole name of a font that the menu's width may cut short.
        Tooltip {
            label: font.clone(),
            draw: move |tip: Vec<Attribute>| {
                let picked = font.clone();
                rsx! {
                    button {
                        r#type: "button",
                        role: "option",
                        "aria-selected": "{is_selected}",
                        "data-font-option": "true",
                        "data-testid": test_id.clone(),
                        onclick: move |_| onselect.call(picked.clone()),
                        onkeydown: move |event| onrowkey.call(event),
                        class,
                        ..tip,
                        span { class: "min-w-0 flex-1 truncate", font_family: font.clone(), "{font}" }
                        if is_selected {
                            Icon { icon: CHECK, size: 14.0, class: "shrink-0 text-accent" }
                        }
                    }
                }
            },
        }
    }
}
