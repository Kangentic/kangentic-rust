//! Connecting Jira.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::Shared;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    JiraConnectErrorCode, JiraConnectInput, JiraConnectMethod, JiraConnectResult, JiraDeployment,
    JiraDetectSiteResult, JiraSignInInput,
};
use kangentic_ui_common::dialogs::base_dialog::{BaseDialog, DialogSaveAction};
use kangentic_ui_common::marks::vendor_mark::ArtifactPlatformLogo;
use kangentic_ui_common::outside::{Outside, use_outside};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{KEY_ROUND, LOADER_CIRCLE, LOCK};
use kangentic_ui_kit::link::{Core, use_core};
use kangentic_ui_stores_board::Running;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};

use crate::connect::connect_parts::{
    ConnectChoice, ConnectChoices, ConnectError, ConnectField, ConnectFooter, ConnectFootnote,
    ConnectOpenLink, ConnectStep, ConnectStepText, ConnectSteps, ConnectWaiting,
};
use crate::connect::server_connect::readable_server as readable_site;
use crate::connect::use_browser_sign_in::{
    BrowserSignIn, BrowserSignInOutcome, BrowserSignInProvider, use_browser_sign_in,
};
use crate::import::import_providers::ProviderSetupDialogProps;
use crate::messages::{AskJiraAuthStatus, ConnectJira, DetectJiraSite, SignInToJira};
use crate::rich::with_bright_words;
use kangentic_ui_common::asking::{Show, ask, go_on, use_life};

const ATLASSIAN_API_TOKENS_URL: &str =
    "https://id.atlassian.com/manage-profile/security/api-tokens";
const DATA_CENTER_TOKENS_PATH: &str = "/secure/ViewProfile.jspa?selectedTab=com.atlassian.pats.pats-plugin:jira-user-personal-access-tokens";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenMethod {
    ApiToken,
    Pat,
    Password,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Detecting,
    Choices,
    Steps,
    Waiting,
}

#[derive(Debug, Clone, PartialEq)]
struct Failure {
    code: JiraConnectErrorCode,
    site: Option<String>,
    detail: Option<String>,
}

/// The state of the dialog. Clones are the same one.
#[derive(Clone)]
struct JiraConnect {
    has_initial_site: bool,
    /// How the sign-in that stopped working was made.
    remembered_method: Option<String>,
    reopen_reason: Signal<Option<String>>,
    site: Signal<String>,
    site_base: Signal<Option<String>>,
    deployment: Signal<Option<JiraDeployment>>,
    phase: Signal<Phase>,
    method: Signal<TokenMethod>,
    email: Signal<String>,
    username: Signal<String>,
    secret: Signal<String>,
    submitting: Signal<bool>,
    failure: Signal<Option<Failure>>,
    sign_in_error: Signal<Option<String>>,
    sign_in_available: Signal<bool>,
    detected_site: Rc<RefCell<Option<String>>>,
    asked_sign_in_available: Rc<RefCell<Option<Shared<Running<bool>>>>>,
    browser_sign_in: BrowserSignIn,
    core: Core,
    outside: Rc<dyn Outside>,
    life: Life,
    onclose: EventHandler<()>,
    onsaved: EventHandler<()>,
}

fn use_jira_connect(props: &ProviderSetupDialogProps) -> JiraConnect {
    let (core, outside, life) = (use_core(), use_outside(), use_life());
    let prefill = props.prefill.as_ref();
    let filled = |text: Option<&String>| text.cloned().unwrap_or_default();
    let initial_site = readable_site(&filled(prefill.and_then(|prefill| prefill.site.as_ref())));
    let has_initial_site = !initial_site.is_empty();
    let first_phase = if has_initial_site {
        Phase::Detecting
    } else {
        Phase::Steps
    };
    let connect = JiraConnect {
        has_initial_site,
        remembered_method: prefill.and_then(|prefill| prefill.method.clone()),
        reopen_reason: use_signal(|| props.initial_error.clone()),
        site: use_signal(|| initial_site.clone()),
        site_base: use_signal(|| None),
        deployment: use_signal(|| None),
        phase: use_signal(|| first_phase),
        method: use_signal(|| TokenMethod::ApiToken),
        email: use_signal(|| filled(prefill.and_then(|prefill| prefill.email.as_ref()))),
        username: use_signal(|| filled(prefill.and_then(|prefill| prefill.username.as_ref()))),
        secret: use_signal(String::new),
        submitting: use_signal(|| false),
        failure: use_signal(|| None),
        sign_in_error: use_signal(|| None),
        sign_in_available: use_signal(|| false),
        detected_site: use_hook(Rc::default),
        asked_sign_in_available: use_hook(Rc::default),
        browser_sign_in: use_browser_sign_in(BrowserSignInProvider::Jira),
        core,
        outside,
        life,
        onclose: props.onclose,
        onsaved: props.onsaved,
    };
    use_effect_on((), {
        let connect = connect.clone();
        move |()| {
            if connect.has_initial_site {
                connect.detect(&initial_site, true);
            }
        }
    });
    connect
}

impl JiraConnect {
    fn report(&self, operation: &'static str, error: &CaughtError) {
        self.outside
            .report_renderer_failure("jira-connect", operation, error);
    }

    /// Whether signing in with the browser is offered. It is asked once.
    fn ask_sign_in_available(&self) -> Shared<Running<bool>> {
        let mut asked = self.asked_sign_in_available.borrow_mut();
        let start = || {
            let connect = self.clone();
            let status = go_on(async move {
                match ask(&connect.core, AskJiraAuthStatus { target: None }).await {
                    Ok(status) => status.sign_in_available,
                    Err(error) => {
                        connect.report("auth-status", &error);
                        false
                    }
                }
            });
            status.shared()
        };
        asked.get_or_insert_with(start).clone()
    }

    /// Asks what the site is. `opened_on_site` is for the one the dialog opened with.
    fn detect(&self, site_text: &str, opened_on_site: bool) {
        let typed = js::trim(site_text).to_owned();
        if typed.is_empty() || self.detected_site.borrow().as_ref() == Some(&typed) {
            return;
        }
        *self.detected_site.borrow_mut() = Some(typed.clone());
        let sign_in_available = self.ask_sign_in_available();
        let connect = self.clone();
        drop(go_on(async move {
            let site_or_url = typed.clone();
            let is_newest = || connect.detected_site.borrow().as_ref() == Some(&typed);
            match ask(&connect.core, DetectJiraSite { site_or_url }).await {
                Ok(detected) => {
                    let can_sign_in = sign_in_available.await;
                    if is_newest() {
                        connect.apply_detection(detected, opened_on_site, can_sign_in);
                    }
                }
                Err(error) => {
                    connect.report("detect-site", &error);
                    if !is_newest() {
                        return;
                    }
                    *connect.detected_site.borrow_mut() = None;
                    connect.failure.show(Some(Failure {
                        code: JiraConnectErrorCode::Invalid,
                        site: None,
                        detail: None,
                    }));
                    connect.phase.show(Phase::Steps);
                }
            }
        }));
    }

    fn apply_detection(
        &self,
        detected: JiraDetectSiteResult,
        opened_on_site: bool,
        can_sign_in: bool,
    ) {
        self.site_base.show(Some(detected.site.clone()));
        self.deployment.show(Some(detected.deployment));
        self.sign_in_available.show(can_sign_in);
        let remembered = self.remembered_method.as_deref();
        if detected.deployment == JiraDeployment::Cloud {
            if can_sign_in && remembered == Some("oauth") && opened_on_site {
                // The original opens the browser even when the dialog was closed in the meantime.
                self.sign_in(detected.site);
            } else if can_sign_in && opened_on_site && remembered != Some("api-token") {
                self.phase.show(Phase::Choices);
            } else {
                self.method.show(TokenMethod::ApiToken);
                self.phase.show(Phase::Steps);
            }
            return;
        }
        let remembered = match remembered {
            Some("pat") => Some(TokenMethod::Pat),
            Some("password") => Some(TokenMethod::Password),
            _ => None,
        };
        if let Some(method) = remembered {
            self.method.show(method);
            self.phase.show(Phase::Steps);
        } else if opened_on_site {
            self.phase.show(Phase::Choices);
        } else if !self.life.is_over() && *self.method.peek() == TokenMethod::ApiToken {
            self.method.show(TokenMethod::Pat);
        }
    }

    fn sign_in(&self, site: String) {
        self.failure.show(None);
        self.reopen_reason.show(None);
        self.sign_in_error.show(None);
        self.phase.show(Phase::Waiting);
        let connect = self.clone();
        let core = self.core.clone();
        let input = JiraSignInInput { site };
        let outcome = self
            .browser_sign_in
            .run(async move { Ok(ask(&core, SignInToJira { input }).await?.into()) });
        drop(go_on(async move {
            let error = match outcome.await {
                BrowserSignInOutcome::Saved => return connect.onsaved.call(()),
                BrowserSignInOutcome::Stale => return,
                BrowserSignInOutcome::Cancelled => None,
                BrowserSignInOutcome::Failed(error) => {
                    Some(error.unwrap_or_else(|| t!("Atlassian sign-in did not finish.")))
                }
            };
            connect.phase.show(Phase::Choices);
            if error.is_some() {
                connect.sign_in_error.show(error);
            }
        }));
    }

    fn close(&self) {
        self.browser_sign_in.cancel();
        self.onclose.call(());
    }

    fn can_connect(&self) -> bool {
        let is_filled = |text: &Signal<String>| !js::trim(&text.read()).is_empty();
        let method = *self.method.read();
        is_filled(&self.site)
            && is_filled(&self.secret)
            && (method != TokenMethod::ApiToken || is_filled(&self.email))
            && (method != TokenMethod::Password || is_filled(&self.username))
    }

    fn connect(&self) {
        if !self.can_connect() || *self.submitting.peek() {
            return;
        }
        self.submitting.show(true);
        self.failure.show(None);
        self.reopen_reason.show(None);
        let site = self.site.peek().clone();
        let method = *self.method.peek();
        let only_for = |wanted: TokenMethod, text: &Signal<String>| {
            (method == wanted).then(|| text.peek().clone())
        };
        let input = JiraConnectInput {
            site: site.clone(),
            method: match method {
                TokenMethod::ApiToken => JiraConnectMethod::ApiToken,
                TokenMethod::Pat => JiraConnectMethod::Pat,
                TokenMethod::Password => JiraConnectMethod::Password,
            },
            email: only_for(TokenMethod::ApiToken, &self.email),
            username: only_for(TokenMethod::Password, &self.username),
            secret: self.secret.peek().clone().into(),
        };
        let connect = self.clone();
        drop(go_on(async move {
            let answer = ask(&connect.core, ConnectJira { input }).await;
            if let Err(error) = &answer {
                connect.report("connect", error);
            }
            if connect.life.is_over() {
                return;
            }
            match answer {
                Ok(JiraConnectResult::Ok { .. }) => connect.onsaved.call(()),
                Ok(JiraConnectResult::Failed {
                    code, site, detail, ..
                }) => connect.failure.show(Some(Failure { code, site, detail })),
                Err(_) => connect.failure.show(Some(Failure {
                    code: JiraConnectErrorCode::Unreachable,
                    site: Some(readable_site(&site)),
                    detail: None,
                })),
            }
            connect.submitting.show(false);
        }));
    }

    fn error_line(&self) -> Option<String> {
        let failure = self.failure.read();
        let Some(failure) = &*failure else {
            return self.reopen_reason.read().clone();
        };
        let shown_site = failure
            .site
            .clone()
            .unwrap_or_else(|| readable_site(&self.site.read()));
        Some(match failure.code {
            JiraConnectErrorCode::Rejected => match *self.method.read() {
                TokenMethod::ApiToken => t!("Jira rejected this email and token."),
                TokenMethod::Password => t!("Jira rejected this username and password."),
                TokenMethod::Pat => t!("Jira rejected this token."),
            },
            JiraConnectErrorCode::Unreachable => {
                match failure.detail.as_ref().filter(|detail| !detail.is_empty()) {
                    Some(detail) => {
                        t!(
                            "Couldn't reach {shownSite}: {detail}.",
                            shownSite = shown_site,
                            detail = detail
                        )
                    }
                    None => t!("Couldn't reach {shownSite}.", shownSite = shown_site),
                }
            }
            JiraConnectErrorCode::Captcha => t!("Jira wants a CAPTCHA before password sign-in."),
            JiraConnectErrorCode::PasswordOff => t!("This site turned off password sign-in."),
            JiraConnectErrorCode::Invalid => t!("Check the site address."),
        })
    }

    fn is_cloud_with_sign_in(&self) -> bool {
        *self.deployment.read() == Some(JiraDeployment::Cloud) && *self.sign_in_available.read()
    }

    fn type_in(&self, field: Signal<String>) -> EventHandler<String> {
        let failure = self.failure;
        EventHandler::new(move |text| {
            field.show(text);
            failure.show(None);
        })
    }

    fn site_field(&self, auto_focus: bool) -> Element {
        let connect = self.clone();
        rsx! {
            ConnectField {
                id: "jira-connect-site",
                label: t!("Site"),
                value: self.site.read().clone(),
                onchange: self.type_in(self.site),
                onblur: move |()| {
                    let site = connect.site.peek().clone();
                    connect.detect(&site, false);
                },
                placeholder: "your-site.atlassian.net",
                auto_focus,
                test_id: "jira-connect-site-input",
            }
        }
    }

    /// The numbered steps for a token. An API token and a personal access token share one tree, as they do in
    /// React, so a site that turns out to be the other kind leaves the keyboard where it is.
    fn steps(&self) -> Vec<ConnectStep> {
        let is_api_token = *self.method.read() == TokenMethod::ApiToken;
        let site = self.site.read().clone();
        let (open_title, href, open_label, open_test_id) = if is_api_token {
            (
                t!("Open your Atlassian API tokens"),
                ATLASSIAN_API_TOKENS_URL.to_owned(),
                t!("Open id.atlassian.com"),
                "jira-connect-open-tokens-btn",
            )
        } else {
            let shown_site = readable_site(&site);
            let base = self.site_base.read().clone();
            let base = base.unwrap_or_else(|| format!("https://{shown_site}"));
            (
                t!("Open your Jira profile"),
                format!("{base}{DATA_CENTER_TOKENS_PATH}"),
                t!("Open {shownSite}", shownSite = shown_site),
                "jira-connect-open-profile-btn",
            )
        };
        let (create_title, create_text) = if is_api_token {
            (
                t!("Create an API token"),
                t!("Click <0>Create API token</0>, name it \"Kangentic\", and copy it."),
            )
        } else {
            (
                t!("Create a personal access token"),
                t!("Open <0>Personal Access Tokens</0>, click <1>Create token</1>, and copy it."),
            )
        };
        let has_email = !self.email.read().is_empty();
        let enter = {
            let connect = self.clone();
            EventHandler::new(move |()| connect.connect())
        };
        let secret_label = if is_api_token {
            t!("API token")
        } else {
            t!("Personal access token")
        };
        let second = if is_api_token {
            SecondField {
                id: "jira-connect-email",
                label: t!("Email"),
                value: self.email.read().clone(),
                onchange: self.type_in(self.email),
                onenter: None,
                placeholder: "you@example.com".to_owned(),
                secret: false,
                auto_focus: self.has_initial_site && !has_email,
                test_id: "jira-connect-email-input",
            }
        } else {
            SecondField {
                id: "jira-connect-secret",
                label: secret_label.clone(),
                value: self.secret.read().clone(),
                onchange: self.type_in(self.secret),
                onenter: Some(enter),
                placeholder: t!("Paste your token"),
                secret: true,
                auto_focus: self.has_initial_site,
                test_id: "jira-connect-secret-input",
            }
        };
        vec![
            ConnectStep {
                title: rsx! { {open_title} },
                content: rsx! {
                    ConnectOpenLink { href, label: open_label, test_id: open_test_id }
                },
            },
            ConnectStep {
                title: rsx! { {create_title} },
                content: rsx! {
                    ConnectStepText { {with_bright_words(&create_text)} }
                },
            },
            ConnectStep {
                title: rsx! { {t!("Paste it here")} },
                content: rsx! {
                    {self.site_field(!self.has_initial_site)}
                    ConnectField {
                        id: second.id,
                        label: second.label,
                        value: second.value,
                        onchange: second.onchange,
                        onenter: second.onenter,
                        placeholder: second.placeholder,
                        secret: second.secret,
                        auto_focus: second.auto_focus,
                        test_id: second.test_id,
                    }
                    if is_api_token {
                        ConnectField {
                            id: "jira-connect-secret",
                            label: secret_label,
                            value: self.secret.read().clone(),
                            onchange: self.type_in(self.secret),
                            onenter: enter,
                            placeholder: t!("Paste your token"),
                            secret: true,
                            auto_focus: self.has_initial_site && has_email,
                            test_id: "jira-connect-secret-input",
                        }
                    }
                    ConnectFootnote {}
                    ConnectError { message: self.error_line(), test_id: "jira-connect-error" }
                },
            },
        ]
    }

    fn password_fields(&self) -> Element {
        let connect = self.clone();
        // The original asks for the focus in more than one of these, and the last one on the page gets it. Here
        // the first would, so only one asks.
        let on_secret = self.has_initial_site;
        let on_username = !on_secret && self.username.read().is_empty();
        rsx! {
            div { class: "flex flex-col gap-2 text-sm",
                {self.site_field(!on_secret && !on_username)}
                ConnectField {
                    id: "jira-connect-username",
                    label: t!("Username"),
                    value: self.username.read().clone(),
                    onchange: self.type_in(self.username),
                    placeholder: t!("Your Jira username"),
                    auto_focus: on_username,
                    test_id: "jira-connect-username-input",
                }
                ConnectField {
                    id: "jira-connect-secret",
                    label: t!("Password"),
                    value: self.secret.read().clone(),
                    onchange: self.type_in(self.secret),
                    onenter: move |()| connect.connect(),
                    placeholder: t!("Your Jira password"),
                    secret: true,
                    auto_focus: on_secret,
                    test_id: "jira-connect-secret-input",
                }
                ConnectFootnote {}
                ConnectError { message: self.error_line(), test_id: "jira-connect-error" }
            }
        }
    }

    /// The two ways in to Jira Cloud.
    fn cloud_choices(&self) -> Element {
        let connect = self.clone();
        let choose = move |choice: &'static str| {
            if choice == "oauth" {
                let base = connect.site_base.peek().clone();
                let site = base.unwrap_or_else(|| connect.site.peek().clone());
                connect.sign_in(site);
                return;
            }
            connect.method.show(TokenMethod::ApiToken);
            connect.phase.show(Phase::Steps);
            connect.failure.show(None);
            connect.sign_in_error.show(None);
            connect.reopen_reason.show(None);
        };
        let choices = vec![
            ConnectChoice {
                id: "oauth",
                icon: rsx! {
                    ArtifactPlatformLogo { platform_id: Some("jira".to_owned()), size: 16.0 }
                },
                label: t!("Sign in with Atlassian"),
                sublabel: t!("Approve Kangentic in your browser"),
                accent: true,
                test_id: "jira-connect-choice-sign-in",
            },
            ConnectChoice {
                id: "api-token",
                icon: rsx! {
                    Icon { icon: KEY_ROUND, size: 16.0 }
                },
                label: t!("Use an API token"),
                sublabel: t!("Paste a token from your Atlassian account"),
                accent: false,
                test_id: "jira-connect-choice-api-token",
            },
        ];
        let sign_in_error = self.sign_in_error.read().clone();
        let message = sign_in_error.or_else(|| self.reopen_reason.read().clone());
        rsx! {
            div { class: "flex flex-col gap-2.5",
                ConnectChoices { choices, onchoose: choose }
                ConnectError { message, test_id: "jira-connect-error" }
            }
        }
    }

    /// The two ways in to a Jira Data Center.
    fn data_center_choices(&self) -> Element {
        let connect = self.clone();
        let choose = move |choice: &'static str| {
            connect.method.show(if choice == "password" {
                TokenMethod::Password
            } else {
                TokenMethod::Pat
            });
            connect.phase.show(Phase::Steps);
            connect.failure.show(None);
        };
        let choices = vec![
            ConnectChoice {
                id: "pat",
                icon: rsx! {
                    Icon { icon: KEY_ROUND, size: 16.0 }
                },
                label: t!("Use a personal access token"),
                sublabel: t!("Create one in your Jira profile"),
                accent: true,
                test_id: "jira-connect-choice-pat",
            },
            ConnectChoice {
                id: "password",
                icon: rsx! {
                    Icon { icon: LOCK, size: 16.0 }
                },
                label: t!("Use your password"),
                sublabel: t!("Your Jira username and password"),
                accent: false,
                test_id: "jira-connect-choice-password",
            },
        ];
        rsx! {
            ConnectChoices { choices, onchoose: choose }
        }
    }

    /// Back to the two ways in, from the steps or from waiting for the browser.
    fn back(&self) {
        if *self.phase.peek() == Phase::Waiting {
            self.browser_sign_in.cancel();
            self.phase.show(Phase::Choices);
            return;
        }
        self.phase.show(Phase::Choices);
        self.failure.show(None);
        self.secret.show(String::new());
        self.reopen_reason.show(None);
    }
}

/// The field under the site: the email of an API token, or a personal access token.
struct SecondField {
    id: &'static str,
    label: String,
    value: String,
    onchange: EventHandler<String>,
    onenter: Option<EventHandler<()>>,
    placeholder: String,
    secret: bool,
    auto_focus: bool,
    test_id: &'static str,
}

/// Signs in to Jira Cloud in the browser, or takes a token or a password. The original has no line for `notice`.
#[component]
pub fn JiraConnectDialog(props: ProviderSetupDialogProps) -> Element {
    let connect = use_jira_connect(&props);
    let connect_now = use_callback({
        let connect = connect.clone();
        move |()| connect.connect()
    });
    let back = use_callback({
        let connect = connect.clone();
        move |()| connect.back()
    });
    let close = use_callback({
        let connect = connect.clone();
        move |()| connect.close()
    });
    let phase = *connect.phase.read();
    let body = match phase {
        Phase::Detecting => rsx! {
            div { class: "flex justify-center py-6", "data-testid": "jira-connect-detecting",
                Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin text-fg-faint" }
            }
        },
        Phase::Waiting => {
            let browser_sign_in = connect.browser_sign_in.clone();
            rsx! {
                ConnectWaiting {
                    message: rsx! { {t!("Waiting for Atlassian in your browser")} },
                    onreopen: move |()| browser_sign_in.reopen(),
                    test_id_prefix: "jira-connect",
                }
            }
        }
        Phase::Choices if connect.is_cloud_with_sign_in() => connect.cloud_choices(),
        Phase::Choices => connect.data_center_choices(),
        Phase::Steps if *connect.method.read() == TokenMethod::Password => {
            connect.password_fields()
        }
        Phase::Steps => rsx! {
            ConnectSteps { steps: connect.steps() }
        },
    };
    let is_steps = phase == Phase::Steps;
    let is_data_center = *connect.deployment.read() == Some(JiraDeployment::Datacenter);
    let has_choices = is_data_center || connect.is_cloud_with_sign_in();
    let has_back = phase == Phase::Waiting || is_steps && has_choices;
    let (can_connect, submitting) = (connect.can_connect(), *connect.submitting.read());
    rsx! {
        BaseDialog {
            onclose: close,
            title: rsx! { {t!("Connect Jira")} },
            icon: rsx! {
                span { class: "flex text-accent",
                    ArtifactPlatformLogo { platform_id: Some("jira".to_owned()), size: 18.0 }
                }
            },
            test_id: "jira-connect-dialog",
            class: "w-[480px]",
            save: is_steps
                .then_some(DialogSaveAction {
                    onsave: connect_now,
                    disabled: !can_connect || submitting,
                }),
            footer: rsx! {
                ConnectFooter {
                    onback: has_back.then_some(back),
                    oncancel: close,
                    onconnect: is_steps.then_some(connect_now),
                    connect_disabled: !can_connect,
                    submitting,
                    test_id_prefix: "jira-connect",
                }
            },
            {body}
        }
    }
}
