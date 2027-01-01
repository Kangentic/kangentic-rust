//! A setting that is a prompt, in its card and in a dialog of its own: `PromptSettingField.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_domain::templates::TaskTemplateContext;
use kangentic_ui_common::badges::pill::{Pill, PillSize, Trans};
use kangentic_ui_common::fields::template_text_field::TemplateTextField;
use kangentic_ui_common::fields::template_variable_picker::TemplateVariablePicker;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{MAXIMIZE_2, ROTATE_CCW};
use kangentic_ui_settings_panel::settings::settings_editor_dialog::SettingsEditorDialog;

/// What is the same in the card and in the dialog.
#[derive(Clone, PartialEq)]
pub struct PromptSettingSpec {
    pub default_text: String,
    /// The dialog's title and the field's name for a screen reader.
    pub label: String,
    pub discard_message: String,
    pub icon: Element,
    pub test_id: String,
    /// The template whose variables it can hold. Without one it has no list of them.
    pub context: Option<TaskTemplateContext>,
}

const PROMPT_ROWS: u32 = 15;

#[component]
pub fn ResetToDefaultPill(onclick: EventHandler<()>, #[props(into)] test_id: String) -> Element {
    rsx! {
        Pill {
            size: PillSize::Sm,
            onclick: move |_| onclick.call(()),
            class: "flex-shrink-0 text-fg-muted bg-surface-hover/50 hover:bg-surface-hover hover:text-fg-secondary transition-colors",
            "data-testid": test_id,
            Icon { icon: ROTATE_CCW, size: 14.0 }
            {" "}
            Trans { {t!("Reset to default")} }
        }
    }
}

#[component]
fn PromptField(
    spec: PromptSettingSpec,
    value: String,
    onchange: EventHandler<String>,
    onblur: Option<EventHandler<()>>,
    onreset: EventHandler<()>,
    /// Takes the height that is left.
    #[props(default)]
    fill: bool,
    test_id: String,
) -> Element {
    let insert = use_hook(|| CopyValue::new(None::<Callback<String>>));
    let context = spec.context;
    rsx! {
        div { class: if fill { "flex min-h-0 flex-1 flex-col gap-2" } else { "flex flex-col gap-2" },
            div { class: if fill { "flex items-stretch min-h-0 flex-1" } else { "flex items-stretch" },
                div { class: if fill { "flex min-w-0 flex-1 flex-col min-h-0" } else { "flex min-w-0 flex-1 flex-col" },
                    TemplateTextField {
                        value,
                        onchange,
                        onblur,
                        context,
                        test_id: test_id.clone(),
                        rows: PROMPT_ROWS,
                        fill,
                        aria_label: spec.label,
                        insert,
                        joined_right: context.is_some(),
                    }
                }
                if let Some(context) = context {
                    TemplateVariablePicker {
                        context,
                        oninsert: move |chip| {
                            if let Some(insert) = insert() {
                                insert.call(chip);
                            }
                        },
                        test_id: "{test_id}-variable",
                    }
                }
            }
            div { class: "flex items-center justify-end gap-3",
                ResetToDefaultPill { onclick: onreset, test_id: "{test_id}-reset" }
            }
        }
    }
}

/// The field in the card. It saves when it is left, and when the tab goes away with a change in it.
///
/// Give it a new key with each stored text, because it reads `stored` only once.
#[component]
pub fn PromptSetting(
    spec: PromptSettingSpec,
    #[props(into)] stored: String,
    onsave: EventHandler<String>,
) -> Element {
    let mut draft = use_signal(|| stored.clone());
    let mut pending = use_hook(|| CopyValue::new(None::<String>));
    use_drop(move || {
        let unsaved = pending.write().take();
        if let Some(unsaved) = unsaved {
            onsave.call(unsaved);
        }
    });
    let default_text = spec.default_text.clone();
    let test_id = spec.test_id.clone();
    rsx! {
        PromptField {
            spec,
            value: draft(),
            onchange: move |next: String| {
                pending.set((next != stored).then(|| next.clone()));
                draft.set(next);
            },
            onblur: {
                let default_text = default_text.clone();
                move |()| {
                    let unsaved = pending.write().take();
                    let Some(next) = unsaved else {
                        return;
                    };
                    let is_empty = js::trim(&next).is_empty();
                    onsave.call(next);
                    if is_empty {
                        draft.set(default_text.clone());
                    }
                }
            },
            onreset: move |()| {
                pending.set(None);
                draft.set(default_text.clone());
                onsave.call(default_text.clone());
            },
            test_id,
        }
    }
}

#[component]
pub fn PromptExpandButton(#[props(into)] test_id: String, onclick: EventHandler<()>) -> Element {
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| onclick.call(()),
            "data-testid": "{test_id}-expand",
            class: "inline-flex cursor-pointer items-center gap-1.5 rounded border border-edge-input bg-surface-control px-2.5 py-1 text-xs text-fg-secondary transition-colors hover:border-accent/50 hover:text-fg",
            Icon { icon: MAXIMIZE_2, size: 13.0, "aria-hidden": "true" }
            {t!("Expand")}
        }
    }
}

#[component]
pub fn PromptEditorDialog(
    spec: PromptSettingSpec,
    #[props(into)] initial: String,
    onsave: EventHandler<String>,
    onclose: EventHandler<()>,
) -> Element {
    let mut draft = use_signal(|| initial.clone());
    let default_text = spec.default_text.clone();
    rsx! {
        SettingsEditorDialog {
            title: spec.label.clone(),
            icon: spec.icon.clone(),
            discard_message: spec.discard_message.clone(),
            dirty: draft() != initial,
            onsave: move |()| onsave.call(draft()),
            onclose,
            test_id: spec.test_id.clone(),
            PromptField {
                spec: spec.clone(),
                value: draft(),
                onchange: move |next| draft.set(next),
                onreset: move |()| draft.set(default_text.clone()),
                fill: true,
                test_id: "{spec.test_id}-dialog-field",
            }
        }
    }
}
