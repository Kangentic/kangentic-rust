use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_common::{Tooltip, page};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, CHEVRON_DOWN, X};

pub use crate::field_menu::PlaceholderVariant;
use crate::field_menu::{use_field_menu, use_menu_closing};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComboboxOption {
    pub value: String,
    pub label: String,
    /// A muted second part behind the label in the menu, such as a language's code. The field leaves it out, and
    /// the typed text finds it.
    pub detail: Option<String>,
}

impl ComboboxOption {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            detail: None,
        }
    }

    fn detail(&self) -> Option<&str> {
        self.detail.as_deref().filter(|detail| !detail.is_empty())
    }
}

/// The options with the typed text in their label, their value or their detail.
fn matching_options(options: &[ComboboxOption], filter_text: &str) -> Vec<ComboboxOption> {
    let query = filter_text.to_lowercase();
    let matches = |option: &&ComboboxOption| {
        [&option.label, &option.value]
            .into_iter()
            .chain(&option.detail)
            .any(|text| text.to_lowercase().contains(&query))
    };
    options.iter().filter(matches).cloned().collect()
}

/// A dropdown for a closed set of options, with a field to search them. The typed text only filters: a value is
/// picked with a click or a key in the menu. A field without a value shows what it inherits.
#[component]
pub fn Combobox(
    /// Empty for nothing selected.
    #[props(into)]
    value: String,
    onchange: EventHandler<String>,
    options: Vec<ComboboxOption>,
    placeholder: Option<String>,
    #[props(into, default)] class: String,
    #[props(into, default = "combobox".to_owned())] test_id: String,
    /// Called each time the menu opens.
    onopen: Option<EventHandler<()>>,
    /// Whether a value can be taken away again.
    #[props(default = true)]
    allow_clear: bool,
    #[props(default)] disabled: bool,
    #[props(default)] placeholder_variant: PlaceholderVariant,
    /// At the field's left edge.
    leading_icon: Option<Element>,
) -> Element {
    let clear_label = t!("Clear");
    let mut is_open = use_signal(|| false);
    let mut filter_text = use_signal(String::new);
    let menu = use_field_menu("[data-combobox-option]");
    let has_options = !options.is_empty();
    let shows_menu = is_open() && has_options;
    let placement = use_popover_position(
        &menu.field,
        &menu.menu,
        shows_menu,
        PopoverOptions::UNDER_FIELD,
    );
    let close = use_callback(move |()| {
        is_open.set(false);
        filter_text.set(String::new());
    });
    use_menu_closing(&menu, is_open(), shows_menu, close);
    let open = use_callback(move |()| {
        is_open.set(true);
        if let Some(onopen) = onopen {
            onopen.call(());
        }
    });

    let toggle_label = if is_open() {
        t!("Close dropdown")
    } else {
        t!("Open dropdown")
    };
    let selected = options.iter().find(|option| option.value == value);
    let shown = if is_open() {
        filter_text()
    } else {
        selected.map_or_else(|| value.clone(), |option| option.label.clone())
    };
    let faded = if disabled { " opacity-60" } else { "" };
    let padding = if leading_icon.is_some() {
        "min-w-0 pl-2 pr-3"
    } else {
        "px-3"
    };
    let placeholder_class = placeholder_variant.class();
    let menu_test_id = format!("{test_id}-menu");
    let toggle_test_id = format!("{test_id}-toggle");
    rsx! {
        div {
            onmounted: {
                let field = menu.field.clone();
                move |event| field.keep(&event)
            },
            class: "relative {class}{faded}",
            div { class: "flex items-center gap-0 border border-edge-input rounded bg-surface-control",
                if let Some(leading_icon) = leading_icon {
                    span {
                        class: "flex shrink-0 items-center pl-2.5 text-fg-muted pointer-events-none",
                        "aria-hidden": "true",
                        {leading_icon}
                    }
                }
                input {
                    onmounted: {
                        let input = menu.input.clone();
                        move |event| input.keep(&event)
                    },
                    r#type: "text",
                    value: shown,
                    oninput: move |event| {
                        filter_text.set(event.value());
                        is_open.set(true);
                    },
                    onfocusin: {
                        let menu = menu.clone();
                        move |_| {
                            if !menu.is_given_back() && !disabled && has_options {
                                open.call(());
                            }
                        }
                    },
                    onkeydown: {
                        let menu = menu.clone();
                        move |event| match event.key() {
                            // Typed text is no value, so Enter only puts back what was selected.
                            Key::Escape | Key::Enter => close.call(()),
                            Key::ArrowDown if shows_menu => {
                                event.prevent_default();
                                menu.enter();
                            }
                            _ => {}
                        }
                    },
                    placeholder: placeholder.unwrap_or_else(|| t!("Default", context: "placeholder")),
                    "data-testid": test_id.clone(),
                    disabled,
                    class: "flex-1 bg-transparent {padding} py-1.5 text-sm text-fg-tertiary focus:outline-none disabled:cursor-not-allowed {placeholder_class}",
                }
                if allow_clear && !value.is_empty() && !disabled {
                    Tooltip {
                        label: clear_label.clone(),
                        draw: {
                            let menu = menu.clone();
                            move |tip: Vec<Attribute>| {
                                let menu = menu.clone();
                                rsx! {
                                    button {
                                        r#type: "button",
                                        onclick: move |event| {
                                            page::stop(&event);
                                            onchange.call(String::new());
                                            filter_text.set(String::new());
                                            menu.focus_input();
                                        },
                                        class: "p-1 text-fg-faint hover:text-fg-muted transition-colors flex-shrink-0",
                                        "aria-label": clear_label.clone(),
                                        ..tip,
                                        Icon { icon: X, size: 16.0 }
                                    }
                                }
                            }
                        },
                    }
                }
                if has_options {
                    // Shut while disabled. A screen around the field says in its own tip why it is off.
                    Tooltip {
                        label: toggle_label.clone(),
                        enabled: !disabled,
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
                                                open.call(());
                                                menu.focus_input();
                                            }
                                        },
                                        disabled,
                                        class: "p-1.5 text-fg-muted hover:text-fg transition-colors flex-shrink-0 border-l border-edge-input disabled:cursor-not-allowed",
                                        "aria-label": toggle_label.clone(),
                                        "data-testid": toggle_test_id.clone(),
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
                ComboboxMenu {
                    options,
                    filter_text: filter_text(),
                    value,
                    test_id: test_id.clone(),
                    onselect: move |picked| {
                        onchange.call(picked);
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

/// The rows of a [`Combobox`] for a typed text.
#[component]
pub fn ComboboxMenu(
    options: Vec<ComboboxOption>,
    filter_text: String,
    value: String,
    test_id: String,
    onselect: EventHandler<String>,
    onrowkey: EventHandler<KeyboardEvent>,
) -> Element {
    let shown = matching_options(&options, &filter_text);
    if shown.is_empty() {
        return rsx! {
            div { class: "px-3 py-2 text-xs text-fg-faint text-center", {t!("No matches")} }
        };
    }
    rsx! {
        for option in shown {
            ComboboxRow {
                key: "{option.value}",
                is_selected: option.value == value,
                test_id: (!test_id.is_empty()).then(|| format!("{test_id}-option-{}", option.value)),
                option,
                onselect,
                onrowkey,
            }
        }
    }
}

#[component]
fn ComboboxRow(
    option: ComboboxOption,
    is_selected: bool,
    test_id: Option<String>,
    onselect: EventHandler<String>,
    onrowkey: EventHandler<KeyboardEvent>,
) -> Element {
    // The whole label of a row that the menu's width may cut short.
    let whole = match option.detail() {
        Some(detail) => format!("{} {detail}", option.label),
        None => option.label.clone(),
    };
    let class = if is_selected {
        "flex w-full items-center gap-2 text-left px-3 py-1.5 text-sm hover:bg-surface-hover focus:bg-surface-hover focus:outline-none transition-colors text-fg font-medium"
    } else {
        "flex w-full items-center gap-2 text-left px-3 py-1.5 text-sm hover:bg-surface-hover focus:bg-surface-hover focus:outline-none transition-colors text-fg-muted"
    };
    rsx! {
        Tooltip {
            label: whole,
            draw: move |tip: Vec<Attribute>| {
                let picked = option.value.clone();
                rsx! {
                    button {
                        r#type: "button",
                        role: "option",
                        "aria-selected": "{is_selected}",
                        "data-combobox-option": "true",
                        "data-testid": test_id.clone(),
                        onclick: move |_| onselect.call(picked.clone()),
                        onkeydown: move |event| onrowkey.call(event),
                        class,
                        ..tip,
                        span { class: "min-w-0 flex-1 truncate",
                            "{option.label}"
                            if let Some(detail) = option.detail() {
                                span { class: "font-normal text-fg-faint", " " "{detail}" }
                            }
                        }
                        if is_selected {
                            Icon { icon: CHECK, size: 14.0, class: "shrink-0 text-accent" }
                        }
                    }
                }
            },
        }
    }
}
