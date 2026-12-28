//! Connecting Linear: `LinearSetupDialog.tsx`.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::backlog_linear::{AuthStatus, SetApiKey, SignIn};
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::reported_failure_marker::rejection_message;
use kangentic_shared_domain::js;
use kangentic_shared_types::LinearSetApiKeyInput;
use kangentic_ui_backlog::asking::{Host, Show, ask, ask_or_report, go_on, use_life};
use kangentic_ui_backlog::connect::connect_parts::ConnectWaiting;
use kangentic_ui_backlog::connect::use_browser_sign_in::{
    BrowserSignInAnswer, BrowserSignInOutcome, BrowserSignInProvider, use_browser_sign_in,
};
use kangentic_ui_backlog::import_providers::ProviderSetupDialogProps;
use kangentic_ui_backlog::rich::with_bright_words;
use kangentic_ui_common::dialogs::base_dialog::{BaseDialog, DialogSaveAction};
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_common::vendor_mark::ArtifactPlatformLogo;
use kangentic_ui_kit::icon::{
    ARROW_LEFT, CHEVRON_RIGHT, EXTERNAL_LINK, EYE, EYE_OFF, KEY_ROUND, LOADER_CIRCLE,
};
use kangentic_ui_kit::link::use_core;
use kangentic_ui_kit::{Icon, IconData};
use kangentic_ui_stores_board::screen::use_effect_on;

const LINEAR_SECURITY_SETTINGS_URL: &str = "https://linear.app/settings/account/security";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    /// Whether the browser way is there is not known yet.
    Loading,
    Choice,
    /// The browser has the page to say yes on.
    Waiting,
    Key,
}

/// Why there is no connection yet.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SetupError {
    SignInUnfinished,
    KeyNotSaved,
    /// What the core says, as it is.
    Given(String),
}

impl SetupError {
    /// In the language of now.
    fn text(self) -> String {
        match self {
            Self::SignInUnfinished => t!("Linear sign-in did not finish."),
            Self::KeyNotSaved => t!("Couldn't save the key."),
            Self::Given(text) => text,
        }
    }
}

#[component]
fn BackButton(onback: EventHandler<()>) -> Element {
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| onback.call(()),
            class: "flex items-center gap-1 px-3 py-1.5 text-sm text-fg-muted hover:text-fg border border-edge/50 rounded transition-colors",
            "data-testid": "linear-setup-back-btn",
            Icon { icon: ARROW_LEFT, size: 12.0 }
            {t!("Back", context: "button")}
        }
    }
}

/// One of the two ways in.
#[component]
fn Way(
    mark: Element,
    mark_class: &'static str,
    label: String,
    detail: String,
    onclick: EventHandler<()>,
    test_id: &'static str,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| onclick.call(()),
            class: "flex items-center gap-3 w-full p-3 text-left bg-surface border border-edge rounded-md hover:bg-surface-hover/40 transition-colors",
            "data-testid": test_id,
            span { class: mark_class, {mark} }
            span { class: "flex-1 min-w-0 flex flex-col gap-0.5",
                span { class: "text-sm font-semibold text-fg", {label} }
                span { class: "text-xs text-fg-muted truncate", {detail} }
            }
            Icon { icon: CHEVRON_RIGHT, size: 14.0, class: "text-fg-faint shrink-0" }
        }
    }
}

/// The number and the name of a step with the key.
#[component]
fn Step(number: &'static str, label: String, children: Element) -> Element {
    rsx! {
        section { class: "flex flex-col gap-2",
            h4 { class: "flex items-center gap-2 text-sm font-semibold text-fg",
                span { class: "flex items-center justify-center w-5 h-5 rounded-full bg-accent-bg/30 text-accent text-xs font-bold shrink-0",
                    {number}
                }
                {label}
            }
            {children}
        }
    }
}

#[component]
fn ErrorLine(message: Option<String>) -> Element {
    rsx! {
        if let Some(message) = message.filter(|message| !message.is_empty()) {
            p { class: "text-xs text-danger", "data-testid": "linear-setup-error", {message} }
        }
    }
}

/// Signs in to Linear in the browser, or takes a personal key. A build that cannot sign in shows the key at once.
///
/// The original has no line for `prefill` and `notice`.
#[component]
pub fn LinearSetupDialog(props: ProviderSetupDialogProps) -> Element {
    let ProviderSetupDialogProps {
        onclose,
        onsaved,
        initial_error,
        ..
    } = props;
    let (core, outside) = (use_core(), use_outside());
    let life = use_life();
    let host = use_hook(try_consume_context::<Host>);
    let mut view = use_signal(|| View::Loading);
    let sign_in_available = use_signal(|| false);
    let mut api_key = use_signal(String::new);
    let mut shows_key = use_signal(|| false);
    let submitting = use_signal(|| false);
    let mut error = use_signal(|| initial_error.map(SetupError::Given));
    let key_input = use_element_ref();
    let browser = use_browser_sign_in(BrowserSignInProvider::Linear);

    use_effect_on((), {
        let (core, outside) = (core.clone(), outside.clone());
        move |()| {
            drop(go_on(async move {
                match ask(&core, AuthStatus {}).await {
                    Ok(status) => {
                        sign_in_available.show(status.sign_in_available);
                        view.show(if status.sign_in_available {
                            View::Choice
                        } else {
                            View::Key
                        });
                    }
                    Err(error) => {
                        outside.report_renderer_failure("linear", "auth-status", &error);
                        view.show(View::Key);
                    }
                }
            }));
        }
    });
    use_effect_on(view(), {
        let key_input = key_input.clone();
        move |view| {
            if let Some(input) = key_input.get().filter(|_| *view == View::Key) {
                page::focus(&input);
            }
        }
    });

    // The dialog may be gone when the answer comes. The original then still tells who opened it. No callback, because
    // one goes with the dialog.
    let saved = move || {
        if !life.is_over() || host.as_ref().is_some_and(|Host(host)| !host.is_over()) {
            onsaved.call(());
        }
    };
    let close = use_callback({
        let browser = browser.clone();
        move |()| {
            browser.cancel();
            onclose.call(());
        }
    });
    let sign_in = use_callback({
        let (browser, core, saved) = (browser.clone(), core.clone(), saved.clone());
        move |()| {
            error.set(None);
            view.set(View::Waiting);
            let (core, saved) = (core.clone(), saved.clone());
            let outcome = browser
                .run(async move { ask(&core, SignIn {}).await.map(BrowserSignInAnswer::from) });
            drop(go_on(async move {
                match outcome.await {
                    BrowserSignInOutcome::Saved => saved(),
                    BrowserSignInOutcome::Stale => {}
                    BrowserSignInOutcome::Cancelled => view.show(View::Choice),
                    BrowserSignInOutcome::Failed(reason) => {
                        view.show(View::Choice);
                        error.show(Some(
                            reason.map_or(SetupError::SignInUnfinished, SetupError::Given),
                        ));
                    }
                }
            }));
        }
    });
    let save_key = use_callback({
        let (core, outside) = (core.clone(), outside.clone());
        move |()| {
            let key = js::trim(&api_key.peek()).to_owned();
            if key.is_empty() || *submitting.peek() {
                return;
            }
            submitting.show(true);
            error.set(None);
            let (core, outside, saved) = (core.clone(), outside.clone(), saved.clone());
            drop(go_on(async move {
                let input = LinearSetApiKeyInput {
                    api_key: key.into(),
                };
                match ask(&core, SetApiKey { input }).await {
                    Ok(result) if result.ok => saved(),
                    Ok(result) => {
                        error.show(Some(
                            result
                                .error
                                .map_or(SetupError::KeyNotSaved, SetupError::Given),
                        ));
                    }
                    Err(thrown) => {
                        outside.report_renderer_failure("linear", "set-api-key", &thrown);
                        error.show(Some(if thrown.name.is_some() {
                            SetupError::Given(rejection_message(&thrown).to_owned())
                        } else {
                            SetupError::KeyNotSaved
                        }));
                    }
                }
                submitting.show(false);
            }));
        }
    });

    let go_to = use_callback(move |next: View| {
        error.set(None);
        view.set(next);
    });
    let stop_waiting = {
        let browser = browser.clone();
        move |()| {
            browser.cancel();
            view.set(View::Choice);
        }
    };
    let open_settings = move |_: MouseEvent| {
        let url = LINEAR_SECURITY_SETTINGS_URL.to_owned();
        ask_or_report(
            &core,
            &outside,
            OpenExternal { url },
            "linear",
            "open-settings",
        );
    };

    let can_save = !js::trim(&api_key.read()).is_empty() && !submitting();
    let cancel_button = rsx! {
        button {
            r#type: "button",
            onclick: move |_| close.call(()),
            class: "px-3 py-1.5 text-sm text-fg-muted hover:text-fg border border-edge/50 rounded transition-colors",
            "data-testid": "linear-setup-cancel-btn",
            {t!("Cancel", context: "button")}
        }
    };
    let footer = match view() {
        View::Key => rsx! {
            div { class: "flex items-center justify-between gap-2",
                div {
                    if sign_in_available() {
                        BackButton { onback: move |()| go_to.call(View::Choice) }
                    }
                }
                div { class: "flex gap-2",
                    {cancel_button}
                    button {
                        r#type: "button",
                        onclick: move |_| save_key.call(()),
                        disabled: !can_save,
                        class: "flex items-center gap-1.5 px-3 py-1.5 text-sm font-medium bg-accent-emphasis hover:bg-accent text-accent-on rounded transition-colors disabled:opacity-50",
                        "data-testid": "linear-setup-save-btn",
                        if submitting() {
                            Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                        }
                        {t!("Connect")}
                    }
                }
            }
        },
        View::Waiting => rsx! {
            div { class: "flex items-center justify-between gap-2",
                BackButton { onback: stop_waiting }
                {cancel_button}
            }
        },
        View::Loading | View::Choice => rsx! {
            div { class: "flex justify-end", {cancel_button} }
        },
    };
    let eye: IconData = if shows_key() { EYE_OFF } else { EYE };
    let is_key = view() == View::Key;
    rsx! {
        BaseDialog {
            onclose: close,
            title: rsx! {
                {t!("Connect Linear")}
            },
            icon: rsx! {
                span { class: "text-accent flex", ArtifactPlatformLogo { platform_id: "linear".to_owned(), size: 18.0 } }
            },
            test_id: "linear-setup-dialog",
            class: if is_key { "w-[480px]" } else { "w-[400px]" },
            save: is_key.then_some(DialogSaveAction { onsave: save_key, disabled: !can_save }),
            footer,
            match view() {
                View::Loading => rsx! {
                    div { class: "flex justify-center py-6", "data-testid": "linear-setup-loading",
                        Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin text-fg-faint" }
                    }
                },
                View::Choice => rsx! {
                    div { class: "flex flex-col gap-2.5",
                        ErrorLine { message: error().map(SetupError::text) }
                        Way {
                            mark: rsx! {
                                ArtifactPlatformLogo { platform_id: "linear".to_owned(), size: 16.0 }
                            },
                            mark_class: "flex items-center justify-center w-8 h-8 shrink-0 rounded-md bg-accent-bg/20 text-accent-fg",
                            label: t!("Sign in with Linear"),
                            detail: t!("Approve Kangentic in your browser"),
                            onclick: sign_in,
                            test_id: "linear-setup-sign-in-btn",
                        }
                        Way {
                            mark: rsx! {
                                Icon { icon: KEY_ROUND, size: 16.0 }
                            },
                            mark_class: "flex items-center justify-center w-8 h-8 shrink-0 rounded-md bg-surface-hover/60 text-fg-muted",
                            label: t!("Use a personal API key"),
                            detail: t!("Paste a key from Linear's settings"),
                            onclick: move |()| go_to.call(View::Key),
                            test_id: "linear-setup-api-key-btn",
                        }
                    }
                },
                View::Waiting => rsx! {
                    ConnectWaiting {
                        message: rsx! {
                            {t!("Waiting for Linear in your browser")}
                        },
                        onreopen: move |()| browser.reopen(),
                        test_id_prefix: "linear-setup",
                    }
                },
                View::Key => rsx! {
                    div { class: "flex flex-col gap-5 text-sm",
                        Step { number: "1", label: t!("Open Linear's security settings"),
                            div { class: "ml-7",
                                button {
                                    r#type: "button",
                                    onclick: open_settings,
                                    class: "flex items-center gap-1.5 px-3 py-1.5 text-xs font-medium bg-surface hover:bg-surface-hover border border-edge rounded transition-colors",
                                    "data-testid": "linear-setup-open-settings-btn",
                                    Icon { icon: EXTERNAL_LINK, size: 12.0 }
                                    {t!("Open linear.app/settings/account/security")}
                                }
                            }
                        }
                        Step { number: "2", label: t!("Create a personal API key"),
                            p { class: "ml-7 text-xs text-fg-muted",
                                {with_bright_words(&t!("Name it \"Kangentic\", give it <0>Read</0> access, and copy it."))}
                            }
                        }
                        Step { number: "3", label: t!("Paste it here"),
                            div { class: "ml-7 flex flex-col gap-2",
                                label { class: "text-xs text-fg-muted", r#for: "linear-setup-api-key",
                                    {t!("Personal API key")}
                                }
                                div { class: "relative",
                                    input {
                                        onmounted: move |event| key_input.keep(&event),
                                        id: "linear-setup-api-key",
                                        r#type: if shows_key() { "text" } else { "password" },
                                        value: api_key(),
                                        oninput: move |event| {
                                            api_key.set(event.value());
                                            error.set(None);
                                        },
                                        onkeydown: move |event| {
                                            if event.key() == Key::Enter {
                                                save_key.call(());
                                            }
                                        },
                                        placeholder: t!("Paste your key"),
                                        autocomplete: "off",
                                        spellcheck: "false",
                                        class: "w-full bg-surface/50 border border-edge/50 rounded text-sm text-fg placeholder-fg-muted px-2.5 py-1.5 pr-9 outline-none focus:border-edge-input font-mono",
                                        "data-testid": "linear-setup-key-input",
                                    }
                                    button {
                                        r#type: "button",
                                        onclick: move |_| shows_key.toggle(),
                                        class: "absolute right-1.5 top-1/2 -translate-y-1/2 p-1 text-fg-faint hover:text-fg rounded",
                                        "aria-label": if shows_key() { t!("Hide key") } else { t!("Show key") },
                                        "data-testid": "linear-setup-toggle-key-btn",
                                        Icon { icon: eye, size: 14.0 }
                                    }
                                }
                                p { class: "text-[11px] text-fg-faint",
                                    {t!("Stored encrypted in your OS keychain.")}
                                }
                                ErrorLine { message: error().map(SetupError::text) }
                            }
                        }
                    }
                },
            }
        }
    }
}
