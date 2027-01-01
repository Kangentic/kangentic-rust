//! The parts of a dialog that connects a tracker.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::page;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    ARROW_LEFT, CHEVRON_RIGHT, EXTERNAL_LINK, EYE, EYE_OFF, LOADER_CIRCLE,
};
use kangentic_ui_kit::link::use_core;

use kangentic_ui_common::asking::ask_or_report;

/// One way to connect.
#[derive(Clone, PartialEq)]
pub struct ConnectChoice {
    pub id: &'static str,
    pub icon: Element,
    pub label: String,
    pub sublabel: String,
    /// The one most people want.
    pub accent: bool,
    pub test_id: &'static str,
}

#[component]
pub fn ConnectChoices(
    choices: Vec<ConnectChoice>,
    onchoose: EventHandler<&'static str>,
) -> Element {
    rsx! {
        div { class: "flex flex-col gap-2.5",
            for choice in choices {
                button {
                    key: "{choice.id}",
                    r#type: "button",
                    onclick: move |_| onchoose.call(choice.id),
                    class: "flex items-center gap-3 w-full p-3 text-left bg-surface border border-edge rounded-md hover:bg-surface-hover/40 transition-colors",
                    "data-testid": choice.test_id,
                    span {
                        class: "flex items-center justify-center w-8 h-8 shrink-0 rounded-md",
                        class: if choice.accent { "bg-accent-bg/15 text-accent-fg" } else { "bg-surface-hover/60 text-fg-muted" },
                        {choice.icon}
                    }
                    span { class: "flex flex-col gap-0.5 flex-1 min-w-0",
                        span { class: "text-sm font-semibold text-fg", {choice.label} }
                        span { class: "text-xs text-fg-muted whitespace-nowrap", {choice.sublabel} }
                    }
                    Icon { icon: CHEVRON_RIGHT, size: 14.0, class: "text-fg-faint shrink-0" }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct ConnectStep {
    pub title: Element,
    pub content: Element,
}

/// Numbered steps.
#[component]
pub fn ConnectSteps(steps: Vec<ConnectStep>) -> Element {
    rsx! {
        div { class: "flex flex-col gap-5 text-sm",
            for (index, step) in steps.into_iter().enumerate() {
                section { key: "{index}", class: "flex flex-col gap-2",
                    h4 { class: "flex items-center gap-2 text-sm font-semibold text-fg",
                        span { class: "flex items-center justify-center w-5 h-5 rounded-full bg-accent-bg/30 text-accent text-xs font-bold shrink-0",
                            {(index + 1).to_string()}
                        }
                        {step.title}
                    }
                    div { class: "ml-7 flex flex-col gap-2", {step.content} }
                }
            }
        }
    }
}

/// Opens a page of the tracker in the default browser.
#[component]
pub fn ConnectOpenLink(
    #[props(into)] href: String,
    #[props(into)] label: String,
    #[props(into)] test_id: String,
) -> Element {
    let (core, outside) = (use_core(), use_outside());
    let open = move |_| {
        let message = OpenExternal { url: href.clone() };
        ask_or_report(
            &core,
            &outside,
            message,
            "board-connect",
            "open-settings-link",
        );
    };
    rsx! {
        button {
            r#type: "button",
            onclick: open,
            class: "self-start flex items-center gap-1.5 px-3 py-1.5 text-xs font-medium bg-surface hover:bg-surface-hover border border-edge rounded transition-colors",
            "data-testid": test_id,
            Icon { icon: EXTERNAL_LINK, size: 12.0 }
            {label}
        }
    }
}

#[component]
pub fn ConnectStepText(children: Element) -> Element {
    rsx! {
        p { class: "text-xs text-fg-muted whitespace-nowrap", {children} }
    }
}

/// A labelled text field. A secret one hides its text behind a button that shows it.
#[component]
pub fn ConnectField(
    #[props(into)] id: String,
    #[props(into)] label: String,
    value: String,
    onchange: EventHandler<String>,
    #[props(into)] placeholder: String,
    #[props(default)] secret: bool,
    #[props(default)] auto_focus: bool,
    onblur: Option<EventHandler<()>>,
    onenter: Option<EventHandler<()>>,
    #[props(into)] test_id: String,
) -> Element {
    let mut shown = use_signal(|| false);
    let is_hidden = secret && !shown();
    rsx! {
        label { class: "text-xs text-fg-muted", r#for: id.clone(), {label} }
        div { class: "relative",
            input {
                onmounted: move |event| {
                    if let Some(input) = page::mounted(&event).filter(|_| auto_focus) {
                        page::focus(&input);
                    }
                },
                id,
                r#type: if is_hidden { "password" } else { "text" },
                value,
                oninput: move |event| onchange.call(event.value()),
                onfocusout: move |_| {
                    if let Some(onblur) = onblur {
                        onblur.call(());
                    }
                },
                onkeydown: move |event| {
                    if let Some(onenter) = onenter.filter(|_| event.key() == Key::Enter) {
                        onenter.call(());
                    }
                },
                placeholder,
                spellcheck: "false",
                autocomplete: "off",
                class: "w-full bg-surface/50 border border-edge/50 rounded text-sm text-fg placeholder-fg-muted px-2.5 py-1.5 outline-none focus:border-edge-input",
                class: if secret { "pr-9 font-mono" },
                "data-testid": test_id.clone(),
            }
            if secret {
                button {
                    r#type: "button",
                    onclick: move |_| shown.toggle(),
                    class: "absolute right-1.5 top-1/2 -translate-y-1/2 p-1 text-fg-faint hover:text-fg rounded",
                    "aria-label": if shown() { t!("Hide") } else { t!("Show") },
                    "data-testid": "{test_id}-toggle",
                    Icon { icon: if shown() { EYE_OFF } else { EYE }, size: 14.0 }
                }
            }
        }
    }
}

#[component]
pub fn ConnectFootnote() -> Element {
    rsx! {
        p { class: "text-[11px] text-fg-faint whitespace-nowrap", {t!("Stored encrypted in your OS keychain.")} }
    }
}

/// Shows while the browser has the page where the person says yes.
#[component]
pub fn ConnectWaiting(
    message: Element,
    onreopen: EventHandler<()>,
    #[props(into)] test_id_prefix: String,
) -> Element {
    rsx! {
        div {
            class: "flex flex-col items-center gap-2.5 py-2 text-sm",
            "data-testid": "{test_id_prefix}-waiting",
            Icon { icon: LOADER_CIRCLE, size: 24.0, class: "animate-spin text-fg-faint" }
            span { class: "text-fg", {message} }
            button {
                r#type: "button",
                onclick: move |_| onreopen.call(()),
                class: "text-xs text-accent-fg hover:underline",
                "data-testid": "{test_id_prefix}-reopen-btn",
                {t!("Open the page again")}
            }
        }
    }
}

#[component]
pub fn ConnectError(message: Option<String>, #[props(into)] test_id: String) -> Element {
    let message = message.filter(|message| !message.is_empty());
    rsx! {
        if let Some(message) = message {
            p { class: "text-xs text-danger select-text", "data-testid": test_id, {message} }
        }
    }
}

#[component]
pub fn ConnectFooter(
    onback: Option<EventHandler<()>>,
    oncancel: EventHandler<()>,
    onconnect: Option<EventHandler<()>>,
    #[props(default)] connect_disabled: bool,
    #[props(default)] submitting: bool,
    #[props(into)] test_id_prefix: String,
) -> Element {
    rsx! {
        div {
            class: "flex items-center",
            class: if onback.is_some() { "justify-between" } else { "justify-end" },
            if let Some(onback) = onback {
                button {
                    r#type: "button",
                    onclick: move |_| onback.call(()),
                    class: "flex items-center gap-1 px-3 py-1.5 text-sm text-fg-muted hover:text-fg border border-edge/50 rounded transition-colors",
                    "data-testid": "{test_id_prefix}-back-btn",
                    Icon { icon: ARROW_LEFT, size: 12.0 }
                    {t!("Back", context: "button")}
                }
            }
            div { class: "flex gap-2",
                button {
                    r#type: "button",
                    onclick: move |_| oncancel.call(()),
                    class: "px-3 py-1.5 text-sm text-fg-muted hover:text-fg border border-edge/50 rounded transition-colors",
                    "data-testid": "{test_id_prefix}-cancel-btn",
                    {t!("Cancel", context: "button")}
                }
                if let Some(onconnect) = onconnect {
                    button {
                        r#type: "button",
                        onclick: move |_| onconnect.call(()),
                        disabled: connect_disabled || submitting,
                        class: "flex items-center gap-1.5 px-3 py-1.5 text-sm font-medium bg-accent-emphasis hover:bg-accent text-accent-on rounded transition-colors disabled:opacity-50",
                        "data-testid": "{test_id_prefix}-connect-btn",
                        if submitting {
                            Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                        }
                        {t!("Connect")}
                    }
                }
            }
        }
    }
}
