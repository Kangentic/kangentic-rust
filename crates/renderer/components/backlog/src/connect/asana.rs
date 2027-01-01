//! Connecting Asana.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::AsanaSetPatInput;
use kangentic_ui_common::dialogs::base_dialog::{BaseDialog, DialogSaveAction};
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_common::page;
use kangentic_ui_hooks::ipc_error::rejection_message;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{EXTERNAL_LINK, EYE, EYE_OFF, LOADER_CIRCLE, SQUARE_KANBAN};
use kangentic_ui_kit::link::use_core;

use crate::import::import_providers::ProviderSetupDialogProps;
use crate::messages::SetAsanaPat;
use crate::rich::with_bright_words;
use kangentic_ui_common::asking::{Host, Show, ask, go_on, use_life};

const ASANA_APPS_URL: &str = "https://app.asana.com/0/my-apps";

fn number_badge(number: &str) -> Element {
    rsx! {
        span { class: "flex items-center justify-center w-5 h-5 rounded-full bg-accent-bg/30 text-accent text-xs font-bold shrink-0",
            {number}
        }
    }
}

/// Takes a personal access token for Asana. The original has no line for `prefill` and `notice`.
#[component]
pub fn AsanaSetupDialog(props: ProviderSetupDialogProps) -> Element {
    let ProviderSetupDialogProps {
        onclose,
        onsaved,
        initial_error,
        ..
    } = props;
    let core = use_core();
    let life = use_life();
    let host = use_hook(try_consume_context::<Host>);
    let mut token = use_signal(String::new);
    let mut show_token = use_signal(|| false);
    let submitting = use_signal(|| false);
    let mut error = use_signal(|| initial_error);
    let open_developer_console = {
        let core = core.clone();
        move |_| {
            let core = core.clone();
            drop(go_on(async move {
                let url = ASANA_APPS_URL.to_owned();
                if let Err(error) = ask(&core, OpenExternal { url }).await {
                    tracing::warn!(
                        error = error.message,
                        "[AsanaSetupDialog] openExternal failed"
                    );
                }
            }));
        }
    };
    let save = use_callback(move |()| {
        let trimmed = js::trim(&token.peek()).to_owned();
        if trimmed.is_empty() {
            error.set(Some(t!("Paste your Personal Access Token to continue.")));
            return;
        }
        submitting.show(true);
        error.set(None);
        let (core, life, host) = (core.clone(), life.clone(), host.clone());
        drop(go_on(async move {
            let input = AsanaSetPatInput {
                token: trimmed.into(),
            };
            match ask(&core, SetAsanaPat { input }).await {
                // The original also tells it when the dialog was cancelled in the meantime.
                Ok(result) if result.ok => {
                    if !life.is_over() || host.is_some_and(|Host(host)| !host.is_over()) {
                        onsaved.call(());
                    }
                }
                Ok(result) => {
                    let message = result
                        .error
                        .unwrap_or_else(|| t!("Could not save the token."));
                    error.show(Some(message));
                }
                Err(thrown) => error.show(Some(if thrown.name.is_some() {
                    rejection_message(&thrown).to_owned()
                } else {
                    t!("Could not save the token.")
                })),
            }
            submitting.show(false);
        }));
    });
    let is_disabled = submitting() || js::trim(&token.read()).is_empty();
    rsx! {
        BaseDialog {
            onclose,
            title: rsx! { {t!("Connect Asana")} },
            icon: rsx! {
                Icon { icon: SQUARE_KANBAN, size: 18.0, class: "text-accent" }
            },
            test_id: "asana-setup-dialog",
            class: "w-[480px]",
            save: DialogSaveAction { onsave: save, disabled: is_disabled },
            footer: rsx! {
                div { class: "flex justify-end gap-2",
                    button {
                        r#type: "button",
                        onclick: move |_| onclose.call(()),
                        class: "px-3 py-1.5 text-sm text-fg-muted hover:text-fg border border-edge/50 rounded transition-colors",
                        {t!("Cancel")}
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| save.call(()),
                        disabled: is_disabled,
                        class: "flex items-center gap-1.5 px-3 py-1.5 text-sm font-medium bg-accent-emphasis hover:bg-accent text-accent-on rounded transition-colors disabled:opacity-50",
                        "data-testid": "asana-setup-save-btn",
                        if submitting() {
                            Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                        }
                        {t!("Connect")}
                    }
                }
            },
            div { class: "flex flex-col gap-5 text-sm",
                p { class: "text-fg-muted",
                    {t!("Kangentic connects to Asana with a Personal Access Token. The whole setup takes about 30 seconds.")}
                }
                section { class: "flex flex-col gap-2",
                    h4 { class: "flex items-center gap-2 text-sm font-semibold text-fg",
                        {number_badge("1")}
                        {t!("Open Asana developer settings")}
                    }
                    div { class: "ml-7",
                        button {
                            r#type: "button",
                            onclick: open_developer_console,
                            class: "flex items-center gap-1.5 px-3 py-1.5 text-xs font-medium bg-surface hover:bg-surface-hover border border-edge rounded transition-colors",
                            "data-testid": "asana-setup-open-console-btn",
                            Icon { icon: EXTERNAL_LINK, size: 12.0 }
                            {t!("Open app.asana.com/0/my-apps")}
                        }
                    }
                }
                section { class: "flex flex-col gap-2",
                    h4 { class: "flex items-center gap-2 text-sm font-semibold text-fg",
                        {number_badge("2")}
                        {t!("Create a Personal Access Token")}
                    }
                    p { class: "ml-7 text-xs text-fg-muted",
                        {with_bright_words(&t!("Open the <0>Personal access tokens</0> tab and click <1>Create new token</1>. Name it \"Kangentic\", accept the API terms, then copy the token Asana shows you (it is only displayed once)."))}
                    }
                }
                section { class: "flex flex-col gap-2",
                    h4 { class: "flex items-center gap-2 text-sm font-semibold text-fg",
                        {number_badge("3")}
                        {t!("Paste it here")}
                    }
                    div { class: "ml-7 flex flex-col gap-2",
                        label { class: "text-xs text-fg-muted", r#for: "asana-setup-pat", {t!("Personal Access Token")} }
                        div { class: "relative",
                            input {
                                onmounted: move |event| {
                                    if let Some(input) = page::mounted(&event) {
                                        page::focus(&input);
                                    }
                                },
                                id: "asana-setup-pat",
                                r#type: if show_token() { "text" } else { "password" },
                                value: token(),
                                oninput: move |event| {
                                    token.set(event.value());
                                    error.set(None);
                                },
                                onkeydown: move |event| {
                                    if event.key() == Key::Enter {
                                        save.call(());
                                    }
                                },
                                placeholder: t!("Paste your token"),
                                class: "w-full bg-surface/50 border border-edge/50 rounded text-sm text-fg placeholder-fg-muted px-2.5 py-1.5 pr-9 outline-none focus:border-edge-input font-mono",
                                "data-testid": "asana-setup-pat-input",
                            }
                            button {
                                r#type: "button",
                                onclick: move |_| show_token.toggle(),
                                class: "absolute right-1.5 top-1/2 -translate-y-1/2 p-1 text-fg-faint hover:text-fg rounded",
                                "aria-label": if show_token() { t!("Hide token") } else { t!("Show token") },
                                "data-testid": "asana-setup-toggle-token-btn",
                                Icon { icon: if show_token() { EYE_OFF } else { EYE }, size: 14.0 }
                            }
                        }
                        p { class: "text-[11px] text-fg-faint",
                            {t!("Your token is stored locally and encrypted with your operating system's keychain. Kangentic never sends it anywhere except Asana.")}
                        }
                        if let Some(error) = error().filter(|error| !error.is_empty()) {
                            p { class: "text-xs text-danger", "data-testid": "asana-setup-error", {error} }
                        }
                    }
                }
            }
        }
    }
}
