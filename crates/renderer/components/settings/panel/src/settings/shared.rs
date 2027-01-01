//! What the settings panel and its tabs are made of. `SettingsPanelShell` of the same original is in
//! `settings_panel_shell.rs`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::badges::pill::{Pill, PillSize};
use kangentic_ui_common::{Tooltip, page};
use kangentic_ui_hooks::ipc_error::capitalize_first_word;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, SEARCH};
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_text::look::tooltip::tip_label;
use wasm_bindgen::JsCast as _;

use super::app_settings_panel::tab_icon;
use super::settings_tabs::SettingsTab;

/// The name of a tab over what a search found in it. A click goes there.
#[component]
pub fn SearchTabGroupHeader(
    tab: SettingsTab,
    #[props(default)] first: bool,
    onnavigate: Option<EventHandler<SettingsTab>>,
) -> Element {
    let navigate = move |_| {
        if let Some(onnavigate) = onnavigate {
            onnavigate.call(tab);
        }
    };
    rsx! {
        div { class: if first { "pb-3" } else { "pt-4 pb-3 mt-4 -mx-6 px-6 border-t border-edge" },
            Pill {
                size: PillSize::Lg,
                onclick: navigate,
                class: "bg-accent/10 hover:bg-accent/20 transition-colors",
                Icon { icon: tab_icon(tab), size: 16.0, class: "text-accent" }
                span { class: "text-sm font-semibold text-accent", {tab.label().show()} }
            }
        }
    }
}

#[component]
pub fn NoSearchResults(query: String) -> Element {
    rsx! {
        div { class: "flex flex-col items-center justify-center py-16 text-center",
            Icon { icon: SEARCH, size: 32.0, class: "text-fg-disabled mb-3" }
            p { class: "text-sm text-fg-muted", {t!("No settings found for “{query}”", query = query)} }
            p { class: "text-xs text-fg-faint mt-1", {t!("Try a different search term")} }
        }
    }
}

/// One entry of a [`Select`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectOption {
    pub value: String,
    pub label: String,
}

impl SelectOption {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

/// The app's drop-down list. What it shows is always `value`, so a pick that nobody takes is undone.
#[component]
pub fn Select(
    #[props(into)] value: String,
    options: Vec<SelectOption>,
    /// Gets the picked value.
    onchange: EventHandler<String>,
    #[props(default)] disabled: bool,
    /// All its classes, in place of the usual ones.
    #[props(into)]
    class: Option<String>,
    /// Drawn before the list, so it has to place itself.
    leading_icon: Option<Element>,
    #[props(default = 16.0)] chevron_size: f64,
    #[props(default = "right-3")] chevron_class: &'static str,
    #[props(default = "relative")] wrapper_class: &'static str,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let list = page::use_element_ref();
    let kept = list.clone();
    let shown = value.clone();
    let pick = move |event: FormEvent| {
        let picked = event.value();
        // Dioxus writes only what changes, so an owner that keeps the old value would leave the new one on screen.
        let element = list.get();
        if let Some(element) =
            element.and_then(|list| list.dyn_into::<web_sys::HtmlSelectElement>().ok())
        {
            element.set_value(&shown);
        }
        onchange.call(picked);
    };
    let class = class.unwrap_or_else(|| {
        "appearance-none bg-surface-control border border-edge-input rounded pl-3 pr-10 py-1.5 text-sm text-fg-tertiary w-full focus:outline-none focus:border-accent disabled:cursor-not-allowed".to_owned()
    });
    let options = options.into_iter().enumerate().map(|(index, option)| {
        let is_shown = option.value == value;
        rsx! {
            // Not `value` on the list itself: that is written before the entries are there.
            option {
                key: "{index}:{option.value}",
                value: option.value.clone(),
                selected: is_shown,
                {option.label}
            }
        }
    });
    rsx! {
        div { class: if disabled { "{wrapper_class} opacity-60" } else { "{wrapper_class}" },
            {leading_icon}
            select {
                onmounted: move |event| kept.keep(&event),
                onchange: pick,
                disabled,
                class,
                ..attributes,
                {options}
            }
            Icon {
                icon: CHEVRON_DOWN,
                size: chevron_size,
                class: "absolute {chevron_class} top-1/2 -translate-y-1/2 text-fg-muted pointer-events-none",
            }
        }
    }
}

#[component]
pub fn ToggleSwitch(
    checked: bool,
    onchange: EventHandler<bool>,
    #[props(default)] disabled: bool,
    #[props(into)] aria_label: Option<String>,
    #[props(into)] test_id: Option<String>,
    #[props(into)] tip: Option<String>,
    /// Shown in place of `tip` while it is disabled.
    #[props(into)]
    disabled_reason: Option<String>,
    #[props(default)] read_only: bool,
) -> Element {
    let track = if checked {
        "bg-accent"
    } else {
        "bg-edge-input"
    };
    let look = if disabled {
        "opacity-60 cursor-not-allowed"
    } else {
        ""
    };
    let toggle = move |_| {
        if !disabled {
            onchange.call(!checked);
        }
    };
    rsx! {
        Tooltip {
            label: tip_label(disabled, disabled_reason.as_deref(), tip.as_deref()),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    role: "switch",
                    aria_checked: if checked { "true" } else { "false" },
                    aria_label: aria_label.clone(),
                    aria_readonly: read_only.then_some("true"),
                    "data-testid": test_id.clone(),
                    disabled,
                    onclick: toggle,
                    class: "relative inline-flex h-5 w-9 items-center rounded-full transition-colors {track} {look}",
                    ..tip,
                    span {
                        class: if checked {
                            "inline-block h-3.5 w-3.5 rounded-full bg-white transition-transform translate-x-[18px]"
                        } else {
                            "inline-block h-3.5 w-3.5 rounded-full bg-white transition-transform translate-x-[3px]"
                        },
                    }
                }
            },
        }
    }
}

/// The look of every text field in the settings.
pub const INPUT_CLASS: &str = "bg-surface-control border border-edge-input rounded px-3 py-1.5 text-sm text-fg-tertiary w-full focus:outline-none focus:border-accent";

/// An error as another program wrote it, to read and copy.
#[component]
pub fn ReportedError(error: String, test_id: String) -> Element {
    rsx! {
        div { class: "mt-1 flex",
            span {
                class: "select-text rounded border border-edge px-2 py-px text-xs leading-[18px] text-fg-muted [overflow-wrap:anywhere]",
                "data-testid": test_id,
                {capitalize_first_word(&error)}
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingTextInputKind {
    #[default]
    Text,
    Password,
}

/// What is typed, and what was last saved.
struct Typed {
    draft: String,
    committed: String,
}

/// A text setting. It saves when the field is left, on Enter, and when it goes away, not on each key.
#[component]
pub fn SettingTextInput(
    #[props(into)] value: String,
    oncommit: EventHandler<String>,
    #[props(into)] placeholder: Option<String>,
    #[props(default)] disabled: bool,
    #[props(into)] aria_label: Option<String>,
    #[props(into)] test_id: Option<String>,
    /// Added to [`INPUT_CLASS`].
    #[props(into)]
    class: Option<String>,
    #[props(default)] kind: SettingTextInputKind,
) -> Element {
    let field = page::use_element_ref();
    let mut draft = use_signal(|| value.clone());
    let typed = use_hook(|| {
        Rc::new(RefCell::new(Typed {
            draft: value.clone(),
            committed: value.clone(),
        }))
    });
    use_effect_on(value, {
        let (typed, field) = (Rc::clone(&typed), field.clone());
        move |value: &String| {
            typed.borrow_mut().committed.clone_from(value);
            // Kept from the original: a field that has the keyboard keeps its old text even when nothing was typed,
            // so leaving it saves that text over the change from outside.
            let is_typing = field.get().is_some() && page::focused() == field.get();
            if !is_typing && *draft.peek() != *value {
                typed.borrow_mut().draft.clone_from(value);
                draft.set(value.clone());
            }
        }
    });
    let commit = {
        let typed = Rc::clone(&typed);
        move || {
            let mut kept = typed.borrow_mut();
            if kept.draft == kept.committed {
                return;
            }
            let draft = kept.draft.clone();
            kept.committed.clone_from(&draft);
            // The owner may change this field right away.
            drop(kept);
            oncommit.call(draft);
        }
    };
    // Taking a field that has the keyboard away tells nobody that it was left.
    use_drop(commit.clone());
    let class = match class.filter(|class| !class.is_empty()) {
        Some(class) => format!("{INPUT_CLASS} {class}"),
        None => INPUT_CLASS.to_owned(),
    };
    let entered = field.clone();
    rsx! {
        input {
            onmounted: move |event| field.keep(&event),
            r#type: match kind {
                SettingTextInputKind::Text => "text",
                SettingTextInputKind::Password => "password",
            },
            class,
            value: draft(),
            placeholder,
            disabled,
            aria_label,
            "data-testid": test_id,
            oninput: move |event| {
                typed.borrow_mut().draft = event.value();
                draft.set(event.value());
            },
            onblur: move |_| commit(),
            onkeydown: move |event| {
                let element = entered.get().filter(|_| event.key() == Key::Enter);
                if let Some(element) = element.and_then(|field| field.dyn_into::<web_sys::HtmlElement>().ok()) {
                    // It has no way to fail that this field could do anything about.
                    let _ = element.blur();
                }
            },
        }
    }
}
