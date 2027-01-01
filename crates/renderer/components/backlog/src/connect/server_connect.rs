//! What the dialogs that connect a GitLab and a Bitbucket server do alike. The two originals say it twice.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BitbucketConnectErrorCode, BitbucketConnectResult, BitbucketConnectTokenInput,
    BitbucketDeployment, BitbucketDetectServerResult, BitbucketDetectServerResultFailedCode,
    GitLabConnectErrorCode, GitLabConnectResult, GitLabConnectTokenInput, GitLabDetectServerResult,
    GitLabDetectServerResultFailedCode,
};
use kangentic_ui_common::dialogs::base_dialog::{BaseDialog, DialogSaveAction};
use kangentic_ui_common::marks::vendor_mark::ArtifactPlatformLogo;
use kangentic_ui_common::outside::{Outside, use_outside};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{KEY_ROUND, LOADER_CIRCLE};
use kangentic_ui_kit::link::{Core, use_core};
use kangentic_ui_stores_board::screen::{Life, use_effect_on};

use crate::connect::connect_parts::{
    ConnectChoice, ConnectChoices, ConnectError, ConnectFooter, ConnectStep, ConnectSteps,
};
use crate::import::import_providers::ProviderSetupDialogProps;
use crate::messages::{
    CancelBitbucketSignIn, CancelGitLabSignIn, ConnectBitbucketToken, ConnectGitLabToken,
    DetectBitbucketServer, DetectGitLabServer, ReopenBitbucketSignIn, ReopenGitLabSignIn,
    SignInToBitbucket, SignInToGitLab,
};
use kangentic_ui_common::asking::{Show, ask, ask_or_report, go_on, use_life};

/// An address as somebody would say it: no `https://`, no slash at the end.
#[must_use]
pub fn readable_server(server: &str) -> String {
    let server = js::trim(server);
    let scheme = "https://";
    let has_scheme = server
        .get(..scheme.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(scheme));
    let server = if has_scheme {
        &server[scheme.len()..]
    } else {
        server
    };
    server.trim_end_matches('/').to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerKind {
    GitLab,
    Bitbucket,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Detecting,
    Choices,
    Waiting,
    Steps,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureCode {
    Rejected,
    SignInFailed,
    Unreachable,
    /// `not-gitlab`, `not-bitbucket`
    OtherServer,
    Invalid,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerFailure {
    pub code: FailureCode,
    pub message: Option<String>,
    pub site: Option<String>,
    pub detail: Option<String>,
}

impl ServerFailure {
    const fn new(code: FailureCode, site: Option<String>) -> Self {
        Self {
            code,
            message: None,
            site,
            detail: None,
        }
    }
}

/// A server that answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedServer {
    pub site: String,
    /// It is the tracker's own: gitlab.com or bitbucket.org.
    pub is_hosted: bool,
    pub sign_in_available: bool,
}

type Answered<T> = Result<Result<T, ServerFailure>, CaughtError>;

impl ServerKind {
    const fn area(self) -> &'static str {
        match self {
            Self::GitLab => "gitlab-connect",
            Self::Bitbucket => "bitbucket-connect",
        }
    }

    const fn platform_id(self) -> &'static str {
        match self {
            Self::GitLab => "gitlab",
            Self::Bitbucket => "bitbucket",
        }
    }

    /// The tracker's own server.
    const fn hosted(self) -> &'static str {
        match self {
            Self::GitLab => "gitlab.com",
            Self::Bitbucket => "bitbucket.org",
        }
    }

    async fn detect(self, core: &Core, site_or_url: String) -> Answered<DetectedServer> {
        Ok(match self {
            Self::GitLab => match ask(core, DetectGitLabServer { site_or_url }).await? {
                GitLabDetectServerResult::Ok {
                    site,
                    is_git_lab_com,
                    sign_in_available,
                    ..
                } => Ok(DetectedServer {
                    site,
                    is_hosted: is_git_lab_com,
                    sign_in_available,
                }),
                GitLabDetectServerResult::Failed {
                    code, site, detail, ..
                } => Err(ServerFailure {
                    detail,
                    ..ServerFailure::new(
                        match code {
                            GitLabDetectServerResultFailedCode::NotGitlab => {
                                FailureCode::OtherServer
                            }
                            GitLabDetectServerResultFailedCode::Unreachable => {
                                FailureCode::Unreachable
                            }
                            GitLabDetectServerResultFailedCode::Invalid => FailureCode::Invalid,
                        },
                        site,
                    )
                }),
            },
            Self::Bitbucket => match ask(core, DetectBitbucketServer { site_or_url }).await? {
                BitbucketDetectServerResult::Ok {
                    site,
                    deployment,
                    sign_in_available,
                    ..
                } => Ok(DetectedServer {
                    site,
                    is_hosted: deployment == BitbucketDeployment::Cloud,
                    sign_in_available,
                }),
                BitbucketDetectServerResult::Failed {
                    code, site, detail, ..
                } => Err(ServerFailure {
                    detail,
                    ..ServerFailure::new(
                        match code {
                            BitbucketDetectServerResultFailedCode::NotBitbucket => {
                                FailureCode::OtherServer
                            }
                            BitbucketDetectServerResultFailedCode::Unreachable => {
                                FailureCode::Unreachable
                            }
                            BitbucketDetectServerResultFailedCode::Invalid => FailureCode::Invalid,
                        },
                        site,
                    )
                }),
            },
        })
    }

    async fn connect(
        self,
        core: &Core,
        site: String,
        token: String,
        email: Option<String>,
    ) -> Answered<()> {
        let token = token.into();
        Ok(match self {
            Self::GitLab => {
                let input = GitLabConnectTokenInput { site, token };
                gitlab_connected(ask(core, ConnectGitLabToken { input }).await?)
            }
            Self::Bitbucket => {
                let input = BitbucketConnectTokenInput { site, token, email };
                bitbucket_connected(ask(core, ConnectBitbucketToken { input }).await?)
            }
        })
    }

    async fn sign_in(self, core: &Core, site: String) -> Answered<()> {
        Ok(match self {
            Self::GitLab => gitlab_connected(ask(core, SignInToGitLab { site }).await?),
            Self::Bitbucket => bitbucket_connected(ask(core, SignInToBitbucket {}).await?),
        })
    }
}

fn gitlab_connected(result: GitLabConnectResult) -> Result<(), ServerFailure> {
    match result {
        GitLabConnectResult::Ok { .. } => Ok(()),
        GitLabConnectResult::Failed {
            code,
            message,
            site,
            detail,
            ..
        } => Err(ServerFailure {
            code: match code {
                GitLabConnectErrorCode::Rejected => FailureCode::Rejected,
                GitLabConnectErrorCode::Unreachable => FailureCode::Unreachable,
                GitLabConnectErrorCode::NotGitlab => FailureCode::OtherServer,
                GitLabConnectErrorCode::Invalid => FailureCode::Invalid,
                GitLabConnectErrorCode::SignInFailed => FailureCode::SignInFailed,
                GitLabConnectErrorCode::Cancelled => FailureCode::Cancelled,
            },
            message,
            site,
            detail,
        }),
    }
}

fn bitbucket_connected(result: BitbucketConnectResult) -> Result<(), ServerFailure> {
    match result {
        BitbucketConnectResult::Ok { .. } => Ok(()),
        BitbucketConnectResult::Failed {
            code,
            message,
            site,
            detail,
            ..
        } => Err(ServerFailure {
            code: match code {
                BitbucketConnectErrorCode::Rejected => FailureCode::Rejected,
                BitbucketConnectErrorCode::Unreachable => FailureCode::Unreachable,
                BitbucketConnectErrorCode::NotBitbucket => FailureCode::OtherServer,
                BitbucketConnectErrorCode::Invalid => FailureCode::Invalid,
                BitbucketConnectErrorCode::SignInFailed => FailureCode::SignInFailed,
                BitbucketConnectErrorCode::Cancelled => FailureCode::Cancelled,
            },
            message,
            site,
            detail,
        }),
    }
}

/// The state of one such dialog. Clones are the same one.
#[derive(Clone)]
pub struct ServerConnect {
    pub kind: ServerKind,
    pub server: Signal<String>,
    /// Only for Bitbucket Cloud.
    pub email: Signal<String>,
    pub token: Signal<String>,
    detected: Signal<Option<DetectedServer>>,
    phase: Signal<Phase>,
    came_from_choices: Signal<bool>,
    submitting: Signal<bool>,
    reopen_reason: Signal<Option<String>>,
    failure: Signal<Option<ServerFailure>>,
    detected_server: Rc<RefCell<Option<String>>>,
    core: Core,
    outside: Rc<dyn Outside>,
    life: Life,
    onclose: EventHandler<()>,
    onsaved: EventHandler<()>,
}

impl PartialEq for ServerConnect {
    fn eq(&self, other: &Self) -> bool {
        self.phase == other.phase
    }
}

pub fn use_server_connect(kind: ServerKind, props: &ProviderSetupDialogProps) -> ServerConnect {
    let (core, outside, life) = (use_core(), use_outside(), use_life());
    let prefill = props.prefill.as_ref();
    let filled = |text: Option<&String>| text.cloned().unwrap_or_default();
    let connect = ServerConnect {
        kind,
        server: use_signal(|| {
            let server =
                readable_server(&filled(prefill.and_then(|prefill| prefill.site.as_ref())));
            if server.is_empty() {
                kind.hosted().to_owned()
            } else {
                server
            }
        }),
        email: use_signal(|| filled(prefill.and_then(|prefill| prefill.email.as_ref()))),
        token: use_signal(String::new),
        detected: use_signal(|| None),
        phase: use_signal(|| Phase::Detecting),
        came_from_choices: use_signal(|| false),
        submitting: use_signal(|| false),
        reopen_reason: use_signal(|| props.initial_error.clone()),
        failure: use_signal(|| None),
        detected_server: use_hook(Rc::default),
        core,
        outside,
        life,
        onclose: props.onclose,
        onsaved: props.onsaved,
    };
    use_effect_on((), {
        let connect = connect.clone();
        move |()| connect.detect(true)
    });
    connect
}

impl ServerConnect {
    /// Asks what the server is. `opened_on_server` is for the one the dialog opened with.
    pub fn detect(&self, opened_on_server: bool) {
        let typed = js::trim(&self.server.peek()).to_owned();
        if typed.is_empty() || self.detected_server.borrow().as_ref() == Some(&typed) {
            return;
        }
        *self.detected_server.borrow_mut() = Some(typed.clone());
        let connect = self.clone();
        drop(go_on(async move {
            let answer = connect.kind.detect(&connect.core, typed.clone()).await;
            let is_newest = || connect.detected_server.borrow().as_ref() == Some(&typed);
            match answer {
                Ok(_) if !is_newest() => {}
                Ok(Ok(detected)) => {
                    let offers_sign_in = opened_on_server && detected.sign_in_available;
                    connect.detected.show(Some(detected));
                    connect.failure.show(None);
                    connect.phase.show(if offers_sign_in {
                        Phase::Choices
                    } else {
                        Phase::Steps
                    });
                }
                Ok(Err(failure)) => {
                    connect.detected.show(None);
                    connect.failure.show(Some(failure));
                    connect.phase.show(Phase::Steps);
                }
                Err(error) => {
                    connect.report("detect-server", &error);
                    if !is_newest() {
                        return;
                    }
                    *connect.detected_server.borrow_mut() = None;
                    let failure = ServerFailure::new(FailureCode::Invalid, None);
                    connect.failure.show(Some(failure));
                    connect.phase.show(Phase::Steps);
                }
            }
        }));
    }

    fn report(&self, operation: &'static str, error: &CaughtError) {
        let area = self.kind.area();
        self.outside.report_renderer_failure(area, operation, error);
    }

    /// The address its pages are under.
    #[must_use]
    pub fn base(&self) -> String {
        match &*self.detected.read() {
            Some(detected) => detected.site.clone(),
            None => format!("https://{}", readable_server(&self.server.read())),
        }
    }

    #[must_use]
    pub fn shown_server(&self) -> String {
        match &*self.detected.read() {
            Some(detected) => readable_server(&detected.site),
            None => readable_server(&self.server.read()),
        }
    }

    /// It is gitlab.com or bitbucket.org.
    #[must_use]
    pub fn is_hosted(&self) -> bool {
        match &*self.detected.read() {
            Some(detected) => detected.is_hosted,
            None => readable_server(&self.server.read()).to_lowercase() == self.kind.hosted(),
        }
    }

    fn needs_email(&self) -> bool {
        self.kind == ServerKind::Bitbucket && self.is_hosted()
    }

    fn can_connect(&self) -> bool {
        let is_filled = |text: &Signal<String>| !js::trim(&text.read()).is_empty();
        is_filled(&self.server)
            && is_filled(&self.token)
            && (!self.needs_email() || is_filled(&self.email))
    }

    /// Somebody typed. What went wrong before is no longer shown.
    pub fn type_in(&self, field: Signal<String>, text: String) {
        field.show(text);
        self.failure.show(None);
    }

    /// Somebody typed another server.
    pub fn type_server(&self, text: String) {
        if self.kind == ServerKind::Bitbucket {
            self.detected.show(None);
        }
        self.type_in(self.server, text);
    }

    pub fn connect_with_token(&self) {
        if !self.can_connect() || *self.submitting.peek() {
            return;
        }
        self.submitting.show(true);
        self.failure.show(None);
        self.reopen_reason.show(None);
        let connect = self.clone();
        let (site, token) = (self.server.peek().clone(), self.token.peek().clone());
        let email = self.needs_email().then(|| self.email.peek().clone());
        let shown_server = self.shown_server();
        drop(go_on(async move {
            let answer = connect
                .kind
                .connect(&connect.core, site, token, email)
                .await;
            if let Err(error) = &answer {
                connect.report("connect-token", error);
            }
            if connect.life.is_over() {
                return;
            }
            match answer {
                Ok(Ok(())) => connect.onsaved.call(()),
                Ok(Err(failure)) => connect.failure.show(Some(failure)),
                Err(_) => {
                    let failure = ServerFailure::new(FailureCode::Unreachable, Some(shown_server));
                    connect.failure.show(Some(failure));
                }
            }
            connect.submitting.show(false);
        }));
    }

    fn sign_in(&self) {
        self.phase.show(Phase::Waiting);
        self.failure.show(None);
        self.reopen_reason.show(None);
        let connect = self.clone();
        let (base, shown_server) = (self.base(), self.shown_server());
        drop(go_on(async move {
            let answer = connect.kind.sign_in(&connect.core, base).await;
            if let Err(error) = &answer {
                connect.report("sign-in", error);
            }
            if connect.life.is_over() {
                return;
            }
            let failure = match answer {
                Ok(Ok(())) => return connect.onsaved.call(()),
                Ok(Err(failure)) if failure.code == FailureCode::Cancelled => return,
                Ok(Err(failure)) => failure,
                Err(_) => ServerFailure::new(FailureCode::Unreachable, Some(shown_server)),
            };
            connect.failure.show(Some(failure));
            connect.phase.show(Phase::Choices);
        }));
    }

    fn cancel_sign_in(&self) {
        let (core, outside, area) = (&self.core, &self.outside, self.kind.area());
        let operation = "cancel-sign-in";
        match self.kind {
            ServerKind::GitLab => {
                ask_or_report(core, outside, CancelGitLabSignIn {}, area, operation)
            }
            ServerKind::Bitbucket => {
                ask_or_report(core, outside, CancelBitbucketSignIn {}, area, operation);
            }
        }
    }

    fn reopen_sign_in_page(&self) {
        let (core, outside, area) = (&self.core, &self.outside, self.kind.area());
        let operation = "reopen-sign-in";
        match self.kind {
            ServerKind::GitLab => {
                ask_or_report(core, outside, ReopenGitLabSignIn {}, area, operation)
            }
            ServerKind::Bitbucket => {
                ask_or_report(core, outside, ReopenBitbucketSignIn {}, area, operation);
            }
        }
    }

    fn close(&self) {
        if *self.phase.peek() == Phase::Waiting {
            self.cancel_sign_in();
        }
        self.onclose.call(());
    }

    fn choose(&self, choice: &str) {
        self.failure.show(None);
        if choice == "sign-in" {
            self.sign_in();
            return;
        }
        self.came_from_choices.show(true);
        self.phase.show(Phase::Steps);
    }

    fn back_to_choices(&self) {
        if *self.phase.peek() == Phase::Waiting {
            self.cancel_sign_in();
        } else {
            self.failure.show(None);
            self.token.show(String::new());
        }
        self.phase.show(Phase::Choices);
    }

    /// What went wrong, in a line.
    #[must_use]
    pub fn error_line(&self) -> Option<String> {
        let failure = self.failure.read();
        let Some(failure) = &*failure else {
            return self.reopen_reason.read().clone();
        };
        let server = failure.site.clone().unwrap_or_else(|| self.shown_server());
        let is_gitlab = self.kind == ServerKind::GitLab;
        let message = failure.message.clone();
        match failure.code {
            FailureCode::Rejected => Some(message.unwrap_or_else(|| {
                if is_gitlab {
                    t!("GitLab rejected this token.")
                } else {
                    t!("Bitbucket rejected this token.")
                }
            })),
            FailureCode::SignInFailed => Some(message.unwrap_or_else(|| {
                if is_gitlab {
                    t!("GitLab sign-in did not finish.")
                } else {
                    t!("Bitbucket sign-in did not finish.")
                }
            })),
            FailureCode::Unreachable => {
                let detail = failure.detail.as_ref().filter(|detail| !detail.is_empty());
                Some(match detail {
                    Some(detail) => {
                        t!(
                            "Couldn't reach {failedServer}: {0}.",
                            failedServer = server,
                            0 = detail
                        )
                    }
                    None => t!("Couldn't reach {failedServer}.", failedServer = server),
                })
            }
            FailureCode::OtherServer if is_gitlab => Some(t!(
                "{failedServer} is not a GitLab instance.",
                failedServer = server
            )),
            FailureCode::OtherServer => Some(t!(
                "{failedServer} is not a Bitbucket server.",
                failedServer = server
            )),
            FailureCode::Invalid
                if self.needs_email() && js::trim(&self.email.read()).is_empty() =>
            {
                Some(t!("Enter your Atlassian account email."))
            }
            FailureCode::Invalid => Some(t!("Check the server address.")),
            FailureCode::Cancelled => None,
        }
    }
}

/// The two ways in, in words.
#[derive(Clone, PartialEq)]
pub struct ServerConnectTexts {
    pub title: String,
    pub waiting: String,
    pub sign_in: String,
    pub token: String,
    pub token_hint: String,
}

/// Draws the dialog. `steps` are the ones for a token.
#[component]
pub fn ServerConnectDialog(
    connect: ServerConnect,
    texts: ServerConnectTexts,
    notice: Option<String>,
    steps: Vec<ConnectStep>,
) -> Element {
    let kind = connect.kind;
    let area = kind.area();
    let phase = *connect.phase.read();
    let platform_id = || Some(kind.platform_id().to_owned());
    let connect_now = use_callback({
        let connect = connect.clone();
        move |()| connect.connect_with_token()
    });
    let back = use_callback({
        let connect = connect.clone();
        move |()| connect.back_to_choices()
    });
    let close = use_callback({
        let connect = connect.clone();
        move |()| connect.close()
    });
    let notice = notice.filter(|notice| !notice.is_empty()).map(|notice| {
        rsx! {
            p { class: "text-xs text-fg-muted", "data-testid": "{area}-notice", {notice} }
        }
    });
    let body = match phase {
        Phase::Detecting => rsx! {
            div { class: "flex justify-center py-6", "data-testid": "{area}-detecting",
                Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin text-fg-faint" }
            }
        },
        Phase::Waiting => {
            let connect = connect.clone();
            rsx! {
                div {
                    class: "flex flex-col items-center gap-2.5 py-6 text-sm text-center",
                    "data-testid": "{area}-waiting",
                    Icon { icon: LOADER_CIRCLE, size: 24.0, class: "animate-spin text-fg-faint" }
                    span { {texts.waiting} }
                    button {
                        r#type: "button",
                        onclick: move |_| connect.reopen_sign_in_page(),
                        class: "text-xs text-accent-fg hover:underline",
                        "data-testid": "{area}-reopen-btn",
                        {t!("Open the page again")}
                    }
                }
            }
        }
        Phase::Choices => {
            let (sign_in_test_id, token_test_id) = match kind {
                ServerKind::GitLab => (
                    "gitlab-connect-choice-sign-in",
                    "gitlab-connect-choice-token",
                ),
                ServerKind::Bitbucket => (
                    "bitbucket-connect-choice-sign-in",
                    "bitbucket-connect-choice-token",
                ),
            };
            let choices = vec![
                ConnectChoice {
                    id: "sign-in",
                    icon: rsx! {
                        ArtifactPlatformLogo { platform_id: platform_id(), size: 16.0 }
                    },
                    label: texts.sign_in,
                    sublabel: t!("Approve Kangentic in your browser"),
                    accent: true,
                    test_id: sign_in_test_id,
                },
                ConnectChoice {
                    id: "token",
                    icon: rsx! {
                        Icon { icon: KEY_ROUND, size: 16.0 }
                    },
                    label: texts.token,
                    sublabel: texts.token_hint,
                    accent: false,
                    test_id: token_test_id,
                },
            ];
            let message = connect.error_line();
            let connect = connect.clone();
            rsx! {
                div { class: "flex flex-col gap-2.5",
                    {notice}
                    ConnectChoices { choices, onchoose: move |choice| connect.choose(choice) }
                    ConnectError { message, test_id: "{area}-error" }
                }
            }
        }
        Phase::Steps => match notice {
            Some(notice) => rsx! {
                div { class: "flex flex-col gap-2.5",
                    {notice}
                    ConnectSteps { steps }
                }
            },
            None => rsx! {
                ConnectSteps { steps }
            },
        },
    };
    let is_steps = phase == Phase::Steps;
    let has_back = phase == Phase::Waiting || is_steps && *connect.came_from_choices.read();
    let (can_connect, submitting) = (connect.can_connect(), *connect.submitting.read());
    rsx! {
        BaseDialog {
            onclose: close,
            title: rsx! { {texts.title} },
            icon: rsx! {
                span { class: "flex text-accent",
                    ArtifactPlatformLogo { platform_id: platform_id(), size: 18.0 }
                }
            },
            test_id: "{area}-dialog",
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
                    connect_disabled: is_steps && !can_connect,
                    submitting: is_steps && submitting,
                    test_id_prefix: area,
                }
            },
            {body}
        }
    }
}
