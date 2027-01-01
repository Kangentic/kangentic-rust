use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_ui_common::dialogs::base_dialog::{BaseDialog, DialogSaveAction};
use kangentic_ui_common::page::{focus, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::INFO;
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

use kangentic_ui_dialogs::rich_text::without_tags;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileNameMode {
    New,
    Duplicate,
    Rename,
}

/// Asks for the name of a board profile. A name another profile has cannot be taken.
#[component]
pub fn ProfileNameDialog(
    mode: ProfileNameMode,
    value: String,
    /// Without that of the profile that gets a new one.
    existing_names: Vec<String>,
    /// The profile a new one starts from.
    source_name: String,
    onchange: EventHandler<String>,
    onconfirm: EventHandler<String>,
    oncancel: EventHandler<()>,
) -> Element {
    let field = use_element_ref();
    let is_rename = mode == ProfileNameMode::Rename;
    let title = match mode {
        ProfileNameMode::New => t!("New profile"),
        ProfileNameMode::Duplicate => t!("Duplicate profile"),
        ProfileNameMode::Rename => t!("Rename profile"),
    };
    let description = if is_rename {
        t!("Only the label changes. Tasks already using this profile stay on it.")
    } else {
        t!(
            "Inherits every column's settings from {sourceName}.",
            sourceName = source_name
        )
    };
    use_effect_on((), {
        let field = field.clone();
        move |()| {
            if let Some(field) = field.get() {
                focus(&field);
                if let Some(field) = field.dyn_ref::<HtmlInputElement>() {
                    field.select();
                }
            }
        }
    });

    let trimmed = js::trim(&value).to_owned();
    let lowered = trimmed.to_lowercase();
    let is_duplicate = existing_names
        .iter()
        .any(|name| js::trim(name).to_lowercase() == lowered);
    let can_confirm = !trimmed.is_empty() && !is_duplicate;
    let taken = is_duplicate.then(|| {
        without_tags(&t!(
            "A profile named \"{trimmed}\" already exists.",
            trimmed = &trimmed
        ))
    });
    let confirm = use_callback(move |()| onconfirm.call(trimmed.clone()));
    rsx! {
        BaseDialog {
            title: rsx! {
                {title}
            },
            onclose: oncancel,
            save: DialogSaveAction {
                onsave: confirm,
                disabled: !can_confirm,
            },
            div { class: "space-y-3",
                input {
                    onmounted: move |event| field.keep(&event),
                    r#type: "text",
                    value,
                    maxlength: "60",
                    oninput: move |event| onchange.call(event.value()),
                    onkeydown: move |event| {
                        if event.key() == Key::Enter && can_confirm {
                            event.prevent_default();
                            confirm.call(());
                        }
                    },
                    placeholder: t!("e.g. Simple or Complex"),
                    class: "w-full px-3 py-2 bg-surface-control border border-edge-input rounded text-sm text-fg-tertiary placeholder-fg-muted focus:outline-none focus:border-accent",
                    "data-testid": "profile-name-input",
                }
                if let Some(taken) = taken {
                    p { class: "text-sm text-warning", "data-testid": "profile-name-error", {taken} }
                }
                div { class: "flex items-center gap-2 px-3 py-2 rounded bg-surface/60 border border-edge/50",
                    Icon { icon: INFO, size: 14.0, class: "flex-shrink-0 text-fg-faint" }
                    span { class: "text-sm text-fg-muted", {description} }
                }
                div { class: "flex justify-end gap-2 pt-1",
                    button {
                        r#type: "button",
                        onclick: move |_| oncancel.call(()),
                        "data-testid": "profile-name-cancel",
                        class: "px-3 py-1.5 text-sm text-fg-muted hover:text-fg rounded hover:bg-surface-hover",
                        {t!("Cancel")}
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| confirm.call(()),
                        disabled: !can_confirm,
                        class: "px-3 py-1.5 text-sm rounded bg-accent text-accent-on disabled:opacity-40 disabled:pointer-events-none",
                        "data-testid": "profile-name-confirm",
                        if is_rename {
                            {t!("Rename")}
                        } else {
                            {t!("Create")}
                        }
                    }
                }
            }
        }
    }
}
