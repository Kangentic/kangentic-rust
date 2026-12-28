use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::TRIANGLE_EXCLAMATION_POINT;
use wasm_bindgen::JsCast;
use web_sys::HtmlButtonElement;

use super::base_dialog::BaseDialog;
use crate::page;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConfirmVariant {
    Danger,
    Warning,
    #[default]
    Default,
}

impl ConfirmVariant {
    const fn button_class(self) -> &'static str {
        match self {
            Self::Danger => "bg-red-600 hover:bg-red-500 text-white",
            Self::Warning => "bg-yellow-600 hover:bg-yellow-500 text-white",
            Self::Default => "bg-accent-emphasis hover:bg-accent text-accent-on",
        }
    }

    const fn icon_class(self) -> &'static str {
        match self {
            Self::Danger => "text-red-400",
            Self::Warning => "text-yellow-400",
            Self::Default => "text-accent-fg",
        }
    }
}

/// What a [`ConfirmDialog`] asks. A text gets a paragraph around it, and anything else is drawn as it is.
#[derive(Clone, PartialEq)]
pub enum ConfirmMessage {
    Text(String),
    Drawn(Element),
}

impl From<String> for ConfirmMessage {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<&str> for ConfirmMessage {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<Element> for ConfirmMessage {
    fn from(drawn: Element) -> Self {
        Self::Drawn(drawn)
    }
}

/// A third button, between Cancel and Confirm.
#[derive(Debug, Clone, PartialEq)]
pub struct SecondaryAction {
    pub label: String,
    pub onclick: Callback<()>,
    pub test_id: Option<String>,
}

/// A yes or no question. Enter answers yes, unless the answer destroys something.
#[component]
pub fn ConfirmDialog(
    #[props(into)] title: String,
    #[props(into)] message: ConfirmMessage,
    confirm_label: Option<String>,
    cancel_label: Option<String>,
    #[props(default)] variant: ConfirmVariant,
    #[props(default)] show_dont_ask_again: bool,
    dont_ask_again_label: Option<String>,
    test_id: Option<String>,
    icon: Option<Element>,
    confirm_icon: Option<Element>,
    secondary_action: Option<SecondaryAction>,
    /// Gives the keyboard to the Confirm button and not to the first one.
    #[props(default)]
    focus_confirm: bool,
    /// Hears whether "Don't ask again" was ticked.
    onconfirm: EventHandler<bool>,
    oncancel: EventHandler<()>,
) -> Element {
    let confirm_text = confirm_label.unwrap_or_else(|| t!("Confirm"));
    let cancel_text = cancel_label.unwrap_or_else(|| t!("Cancel"));
    let dont_ask_again_text = dont_ask_again_label.unwrap_or_else(|| t!("Don't ask again"));
    let mut is_dont_ask_again = use_signal(|| false);
    let has_secondary_action = secondary_action.is_some();
    page::use_document_capture(variant != ConfirmVariant::Danger, "keydown", move |event| {
        if !page::is_key(&event, "Enter") {
            return;
        }
        let target = event.target();
        // With three buttons, Enter is for the one that has the keyboard.
        if has_secondary_action
            && target.is_some_and(|target| target.has_type::<HtmlButtonElement>())
        {
            return;
        }
        event.prevent_default();
        event.stop_immediate_propagation();
        onconfirm.call(is_dont_ask_again());
    });
    let part = |part: &str| test_id.as_ref().map(|test_id| format!("{test_id}-{part}"));
    let (cancel_test_id, confirm_test_id) = (part("cancel"), part("confirm"));
    let layout = if confirm_icon.is_some() {
        "inline-flex items-center gap-1.5"
    } else {
        ""
    };
    let look = variant.button_class();
    let takes_focus = has_secondary_action || focus_confirm;
    let icon = icon.unwrap_or_else(|| {
        rsx! {
            Icon { icon: TRIANGLE_EXCLAMATION_POINT, size: 16.0, class: variant.icon_class() }
        }
    });
    rsx! {
        BaseDialog {
            onclose: move |()| oncancel.call(()),
            title: rsx! { {title} },
            icon,
            z_index: "z-[60]",
            test_id,
            trap_focus: true,
            footer: rsx! {
                div { class: "flex items-center",
                    if show_dont_ask_again {
                        label { class: "inline-flex items-center gap-2 cursor-pointer",
                            input {
                                r#type: "checkbox",
                                checked: is_dont_ask_again(),
                                onchange: move |event| is_dont_ask_again.set(event.checked()),
                                class: "accent-accent rounded border-edge-input bg-surface",
                            }
                            span { class: "text-xs text-fg-muted", {dont_ask_again_text} }
                        }
                    }
                    div { class: "flex justify-end gap-3 ml-auto",
                        button {
                            onclick: move |_| oncancel.call(()),
                            "data-testid": cancel_test_id,
                            class: "px-4 py-1.5 text-xs text-fg-muted hover:text-fg-secondary border border-edge-input hover:border-fg-faint rounded transition-colors",
                            {cancel_text}
                        }
                        if let Some(action) = secondary_action {
                            button {
                                onclick: move |_| action.onclick.call(()),
                                class: "px-4 py-1.5 text-xs text-fg-muted hover:text-fg-secondary border border-edge-input hover:border-fg-faint rounded transition-colors",
                                "data-testid": action.test_id.clone(),
                                {action.label.clone()}
                            }
                        }
                        button {
                            onclick: move |_| onconfirm.call(is_dont_ask_again()),
                            "data-initial-focus": if takes_focus { "true" },
                            "data-testid": confirm_test_id,
                            class: "px-4 py-1.5 text-xs rounded transition-colors {layout} {look}",
                            {confirm_icon}
                            {confirm_text}
                        }
                    }
                }
            },
            div { class: "text-sm text-fg-muted space-y-2",
                match message {
                    ConfirmMessage::Text(text) => rsx! { p { {text} } },
                    ConfirmMessage::Drawn(drawn) => drawn,
                }
            }
        }
    }
}
