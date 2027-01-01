//! Connecting Trello.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    TrelloConnectInput, TrelloConnectKind, TrelloConnectResultField, TrelloOpenApprovalInput,
};
use kangentic_ui_common::dialogs::base_dialog::{BaseDialog, DialogSaveAction};
use kangentic_ui_common::fields::field::FIELD_CONTROL_CLASS;
use kangentic_ui_common::marks::vendor_mark::ArtifactPlatformLogo;
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_common::outside::{Outside, use_outside};
use kangentic_ui_common::page;
use kangentic_ui_hooks::ipc_error::rejection_message;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    ARROW_LEFT, CHEVRON_RIGHT, EXTERNAL_LINK, EYE, EYE_OFF, KEY_ROUND, LOADER_CIRCLE,
};
use kangentic_ui_kit::link::{Core, use_core};
use kangentic_ui_stores_board::screen::{Life, use_effect_on};

use crate::connect::connect_parts::ConnectWaiting;
use crate::connect::use_browser_sign_in::{
    BrowserSignIn, BrowserSignInOutcome, BrowserSignInProvider, use_browser_sign_in,
};
use crate::import::import_providers::ProviderSetupDialogProps;
use crate::messages::{AskTrelloAuthStatus, ConnectTrello, OpenTrelloApproval, SignInToTrello};
use kangentic_ui_common::asking::{Show, ask, ask_or_report, go_on, use_life};

const TRELLO_APP_ADMIN_URL: &str = "https://trello.com/apps/admin";

const CHOICE_CLASS: &str = "flex items-center gap-3 w-full p-3 text-left bg-surface border border-edge rounded-md hover:bg-surface-hover/40 transition-colors";
const LINK_BUTTON_CLASS: &str = "self-start flex items-center gap-1.5 px-3 py-1.5 text-xs font-medium bg-surface hover:bg-surface-hover border border-edge rounded transition-colors disabled:opacity-50";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Loading,
    Choice,
    Waiting,
    OwnKey,
}

/// The state of the dialog. Clones are the same one.
#[derive(Clone)]
struct TrelloSetup {
    view: Signal<View>,
    sign_in_available: Signal<bool>,
    api_key: Signal<String>,
    token: Signal<String>,
    show_token: Signal<bool>,
    submitting: Signal<bool>,
    error: Signal<Option<String>>,
    error_field: Signal<TrelloConnectResultField>,
    browser_sign_in: BrowserSignIn,
    core: Core,
    outside: Rc<dyn Outside>,
    life: Life,
    onclose: EventHandler<()>,
    onsaved: EventHandler<()>,
}

fn use_trello_setup(props: &ProviderSetupDialogProps) -> TrelloSetup {
    let (core, outside, life) = (use_core(), use_outside(), use_life());
    let setup = TrelloSetup {
        view: use_signal(|| View::Loading),
        sign_in_available: use_signal(|| false),
        api_key: use_signal(String::new),
        token: use_signal(String::new),
        show_token: use_signal(|| false),
        submitting: use_signal(|| false),
        error: use_signal(|| props.initial_error.clone()),
        error_field: use_signal(|| TrelloConnectResultField::Token),
        browser_sign_in: use_browser_sign_in(BrowserSignInProvider::Trello),
        core,
        outside,
        life,
        onclose: props.onclose,
        onsaved: props.onsaved,
    };
    use_effect_on((), {
        let setup = setup.clone();
        move |()| setup.load()
    });
    setup
}

impl TrelloSetup {
    fn report(&self, operation: &'static str, error: &CaughtError) {
        self.outside
            .report_renderer_failure("trello", operation, error);
    }

    /// Asks whether signing in with the browser is offered.
    fn load(&self) {
        let setup = self.clone();
        drop(go_on(async move {
            let view = match ask(&setup.core, AskTrelloAuthStatus {}).await {
                Ok(status) => {
                    setup.sign_in_available.show(status.sign_in_available);
                    if status.sign_in_available {
                        View::Choice
                    } else {
                        View::OwnKey
                    }
                }
                Err(error) => {
                    setup.report("auth-status", &error);
                    View::OwnKey
                }
            };
            setup.view.show(view);
        }));
    }

    fn can_connect(&self) -> bool {
        let is_filled = |text: &Signal<String>| !js::trim(&text.read()).is_empty();
        is_filled(&self.token) && is_filled(&self.api_key) && !*self.submitting.read()
    }

    fn show_view(&self, view: View) {
        self.error.show(None);
        self.view.show(view);
    }

    fn close(&self) {
        self.browser_sign_in.cancel();
        self.onclose.call(());
    }

    fn sign_in(&self) {
        self.show_view(View::Waiting);
        let setup = self.clone();
        let core = self.core.clone();
        let outcome = self
            .browser_sign_in
            .run(async move { Ok(ask(&core, SignInToTrello {}).await?.into()) });
        drop(go_on(async move {
            let error = match outcome.await {
                BrowserSignInOutcome::Saved => return setup.onsaved.call(()),
                BrowserSignInOutcome::Stale => return,
                BrowserSignInOutcome::Cancelled => None,
                BrowserSignInOutcome::Failed(error) => {
                    Some(error.unwrap_or_else(|| t!("Trello sign-in did not finish.")))
                }
            };
            setup.view.show(View::Choice);
            if error.is_some() {
                setup.error.show(error);
            }
        }));
    }

    fn fail(&self, field: TrelloConnectResultField, message: String) {
        self.error_field.show(field);
        self.error.show(Some(message));
    }

    fn connect(&self) {
        if !self.can_connect() {
            return;
        }
        self.submitting.show(true);
        self.error.show(None);
        let trimmed = |text: &Signal<String>| js::trim(&text.peek()).to_owned();
        let input = TrelloConnectInput {
            kind: TrelloConnectKind::OwnKey,
            api_key: Some(trimmed(&self.api_key).into()),
            token: trimmed(&self.token).into(),
        };
        let setup = self.clone();
        drop(go_on(async move {
            match ask(&setup.core, ConnectTrello { input }).await {
                Ok(result) if result.ok => {
                    if !setup.life.is_over() {
                        setup.onsaved.call(());
                    }
                }
                Ok(result) => {
                    let field = result.field.unwrap_or(TrelloConnectResultField::Token);
                    let message = result
                        .error
                        .unwrap_or_else(|| t!("Couldn't save the token."));
                    setup.fail(field, message);
                }
                Err(error) => {
                    setup.report("connect", &error);
                    let message = if error.name.is_some() {
                        rejection_message(&error).to_owned()
                    } else {
                        t!("Couldn't save the token.")
                    };
                    setup.fail(TrelloConnectResultField::Token, message);
                }
            }
            setup.submitting.show(false);
        }));
    }

    fn open_approval(&self) {
        let input = TrelloOpenApprovalInput {
            kind: TrelloConnectKind::OwnKey,
            api_key: Some(js::trim(&self.api_key.peek()).to_owned().into()),
        };
        let setup = self.clone();
        drop(go_on(async move {
            if let Err(error) = ask(&setup.core, OpenTrelloApproval { input }).await {
                setup.report("open-approval", &error);
                let message = rejection_message(&error).to_owned();
                setup.fail(TrelloConnectResultField::ApiKey, message);
            }
        }));
    }

    fn open_app_admin(&self) {
        let url = TRELLO_APP_ADMIN_URL.to_owned();
        let message = OpenExternal { url };
        ask_or_report(
            &self.core,
            &self.outside,
            message,
            "trello",
            "open-app-admin",
        );
    }

    /// The line under a field, when it is the one that is wrong.
    fn field_error(&self, field: TrelloConnectResultField) -> Element {
        let error = self.error.read().clone();
        let error = error.filter(|error| !error.is_empty() && *self.error_field.read() == field);
        let test_id = match field {
            TrelloConnectResultField::ApiKey => "trello-setup-key-error",
            TrelloConnectResultField::Token => "trello-setup-token-error",
        };
        rsx! {
            if let Some(error) = error {
                p { class: "text-xs text-danger", "data-testid": test_id, {error} }
            }
        }
    }

    fn footer(&self, view: View) -> Element {
        let cancel_button = {
            let setup = self.clone();
            rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| setup.close(),
                    class: "px-3 py-1.5 text-sm text-fg-muted hover:text-fg border border-edge/50 rounded transition-colors",
                    "data-testid": "trello-setup-cancel-btn",
                    {t!("Cancel", context: "button")}
                }
            }
        };
        let setup = self.clone();
        match view {
            View::Waiting => rsx! {
                div { class: "flex items-center justify-between gap-2",
                    BackButton {
                        onback: move |()| {
                            setup.browser_sign_in.cancel();
                            setup.show_view(View::Choice);
                        },
                    }
                    {cancel_button}
                }
            },
            View::OwnKey => {
                let has_back = *self.sign_in_available.read();
                let connect = self.clone();
                rsx! {
                    div { class: "flex items-center justify-between gap-2",
                        div {
                            if has_back {
                                BackButton { onback: move |()| setup.show_view(View::Choice) }
                            }
                        }
                        div { class: "flex gap-2",
                            {cancel_button}
                            button {
                                r#type: "button",
                                onclick: move |_| connect.connect(),
                                disabled: !self.can_connect(),
                                class: "flex items-center gap-1.5 px-3 py-1.5 text-sm font-medium bg-accent-emphasis hover:bg-accent text-accent-on rounded transition-colors disabled:opacity-50",
                                "data-testid": "trello-setup-save-btn",
                                if *self.submitting.read() {
                                    Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                                }
                                {t!("Connect")}
                            }
                        }
                    }
                }
            }
            View::Loading | View::Choice => rsx! {
                div { class: "flex justify-end", {cancel_button} }
            },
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
            "data-testid": "trello-setup-back-btn",
            Icon { icon: ARROW_LEFT, size: 12.0 }
            {t!("Back", context: "button")}
        }
    }
}

#[component]
fn StepBadge(step: u32) -> Element {
    rsx! {
        span { class: "flex items-center justify-center w-5 h-5 rounded-full bg-accent-bg/30 text-accent text-xs font-bold shrink-0",
            {step.to_string()}
        }
    }
}

/// Signs in to Trello in the browser, or takes a key and a token. The original has no line for `prefill` and
/// `notice`.
#[component]
pub fn TrelloSetupDialog(props: ProviderSetupDialogProps) -> Element {
    let setup = use_trello_setup(&props);
    let view = *setup.view.read();
    let connect_now = use_callback({
        let setup = setup.clone();
        move |()| setup.connect()
    });
    let close = use_callback({
        let setup = setup.clone();
        move |()| setup.close()
    });
    let body = match view {
        View::Loading => rsx! {
            div { class: "flex justify-center py-6", "data-testid": "trello-setup-loading",
                Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin text-fg-faint" }
            }
        },
        View::Choice => choices(&setup),
        View::Waiting => {
            let browser_sign_in = setup.browser_sign_in.clone();
            rsx! {
                ConnectWaiting {
                    message: rsx! { {t!("Waiting for Trello in your browser")} },
                    onreopen: move |()| browser_sign_in.reopen(),
                    test_id_prefix: "trello-setup",
                }
            }
        }
        View::OwnKey => own_key_steps(&setup),
    };
    let is_own_key = view == View::OwnKey;
    rsx! {
        BaseDialog {
            onclose: close,
            title: rsx! { {t!("Connect Trello")} },
            icon: rsx! {
                span { class: "text-accent flex",
                    ArtifactPlatformLogo { platform_id: Some("trello".to_owned()), size: 16.0 }
                }
            },
            test_id: "trello-setup-dialog",
            class: if is_own_key { "w-[480px]" } else { "w-[400px]" },
            save: is_own_key
                .then_some(DialogSaveAction {
                    onsave: connect_now,
                    disabled: !setup.can_connect(),
                }),
            footer: setup.footer(view),
            {body}
        }
    }
}

fn choices(setup: &TrelloSetup) -> Element {
    let error = setup.error.read().clone().filter(|error| !error.is_empty());
    let (sign_in, own_key) = (setup.clone(), setup.clone());
    rsx! {
        div { class: "flex flex-col gap-2.5",
            if let Some(error) = error {
                p { class: "text-xs text-danger", "data-testid": "trello-setup-error", {error} }
            }
            button {
                r#type: "button",
                onclick: move |_| sign_in.sign_in(),
                class: CHOICE_CLASS,
                "data-testid": "trello-setup-sign-in-btn",
                span { class: "flex items-center justify-center w-8 h-8 shrink-0 rounded-md bg-accent-bg/20 text-accent-fg",
                    ArtifactPlatformLogo { platform_id: Some("trello".to_owned()), size: 15.0 }
                }
                span { class: "flex-1 min-w-0 flex flex-col gap-0.5",
                    span { class: "text-sm font-semibold text-fg", {t!("Sign in with Trello")} }
                    span { class: "text-xs text-fg-muted truncate", {t!("Approve Kangentic in your browser")} }
                }
                Icon { icon: CHEVRON_RIGHT, size: 14.0, class: "text-fg-faint shrink-0" }
            }
            button {
                r#type: "button",
                onclick: move |_| own_key.show_view(View::OwnKey),
                class: CHOICE_CLASS,
                "data-testid": "trello-setup-own-key-btn",
                span { class: "flex items-center justify-center w-8 h-8 shrink-0 rounded-md bg-surface-hover/60 text-fg-muted",
                    Icon { icon: KEY_ROUND, size: 16.0 }
                }
                span { class: "flex-1 min-w-0 flex flex-col gap-0.5",
                    span { class: "text-sm font-semibold text-fg", {t!("Use your own API key")} }
                    span { class: "text-xs text-fg-muted truncate", {t!("A key from a Trello app you make")} }
                }
                Icon { icon: CHEVRON_RIGHT, size: 14.0, class: "text-fg-faint shrink-0" }
            }
        }
    }
}

/// The key and the token of somebody's own Trello app.
fn own_key_steps(setup: &TrelloSetup) -> Element {
    let mut show_token = setup.show_token;
    let is_shown = show_token();
    let has_key = !js::trim(&setup.api_key.read()).is_empty();
    let type_in = |field: Signal<String>| {
        let error = setup.error;
        move |event: FormEvent| {
            field.show(event.value());
            error.show(None);
        }
    };
    let (admin, approval, connect) = (setup.clone(), setup.clone(), setup.clone());
    rsx! {
        div { class: "flex flex-col gap-5 text-sm",
            section { class: "flex flex-col gap-2",
                h4 { class: "flex items-center gap-2 text-sm font-semibold text-fg",
                    StepBadge { step: 1 }
                    {t!("Make a Trello app and generate a key")}
                }
                div { class: "ml-7 flex flex-col gap-2",
                    button {
                        r#type: "button",
                        onclick: move |_| admin.open_app_admin(),
                        class: LINK_BUTTON_CLASS,
                        "data-testid": "trello-setup-open-app-admin-btn",
                        Icon { icon: EXTERNAL_LINK, size: 12.0 }
                        {t!("Open trello.com/apps/admin")}
                    }
                    p { class: "text-xs text-fg-muted",
                        {t!("Make an app, then use Generate a new API Key on its Trello Auth tab.")}
                    }
                }
            }
            section { class: "flex flex-col gap-2",
                h4 { class: "flex items-center gap-2 text-sm font-semibold text-fg",
                    StepBadge { step: 2 }
                    {t!("Paste the API key")}
                }
                div { class: "ml-7 flex flex-col gap-2",
                    label { class: "text-xs text-fg-muted", r#for: "trello-setup-api-key", {t!("API key")} }
                    input {
                        onmounted: move |event| {
                            if let Some(input) = page::mounted(&event) {
                                page::focus(&input);
                            }
                        },
                        id: "trello-setup-api-key",
                        r#type: "text",
                        value: setup.api_key.read().clone(),
                        oninput: type_in(setup.api_key),
                        placeholder: t!("Paste your key"),
                        autocomplete: "off",
                        spellcheck: "false",
                        class: "{FIELD_CONTROL_CLASS}",
                        class: "font-mono",
                        "data-testid": "trello-setup-key-input",
                    }
                    {setup.field_error(TrelloConnectResultField::ApiKey)}
                }
            }
            section { class: "flex flex-col gap-2",
                h4 { class: "flex items-center gap-2 text-sm font-semibold text-fg",
                    StepBadge { step: 3 }
                    {t!("Approve it and paste the token")}
                }
                div { class: "ml-7 flex flex-col gap-2",
                    button {
                        r#type: "button",
                        onclick: move |_| approval.open_approval(),
                        disabled: !has_key,
                        class: LINK_BUTTON_CLASS,
                        "data-testid": "trello-setup-open-approval-btn",
                        Icon { icon: EXTERNAL_LINK, size: 12.0 }
                        {t!("Open Trello's approval page")}
                    }
                    label { class: "text-xs text-fg-muted", r#for: "trello-setup-token", {t!("Token")} }
                    div { class: "relative",
                        input {
                            id: "trello-setup-token",
                            r#type: if is_shown { "text" } else { "password" },
                            value: setup.token.read().clone(),
                            oninput: type_in(setup.token),
                            onkeydown: move |event| {
                                if event.key() == Key::Enter {
                                    connect.connect();
                                }
                            },
                            placeholder: t!("Paste the token Trello shows"),
                            autocomplete: "off",
                            spellcheck: "false",
                            class: "{FIELD_CONTROL_CLASS}",
                            class: "font-mono pr-9",
                            "data-testid": "trello-setup-token-input",
                        }
                        button {
                            r#type: "button",
                            onclick: move |_| show_token.toggle(),
                            class: "absolute right-1.5 top-1/2 -translate-y-1/2 p-1 text-fg-faint hover:text-fg rounded",
                            "aria-label": if is_shown { t!("Hide token") } else { t!("Show token") },
                            "data-testid": "trello-setup-toggle-token-btn",
                            Icon { icon: if is_shown { EYE_OFF } else { EYE }, size: 14.0 }
                        }
                    }
                    p { class: "text-[11px] text-fg-faint", {t!("Stored encrypted in your OS keychain.")} }
                    {setup.field_error(TrelloConnectResultField::Token)}
                }
            }
        }
    }
}
