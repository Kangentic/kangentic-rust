//! Connecting GitLab.

use dioxus::prelude::*;
use kangentic_i18n::t;

use crate::connect::connect_parts::{
    ConnectError, ConnectField, ConnectFootnote, ConnectOpenLink, ConnectStep, ConnectStepText,
};
use crate::connect::server_connect::{
    ServerConnectDialog, ServerConnectTexts, ServerKind, use_server_connect,
};
use crate::import::import_providers::ProviderSetupDialogProps;
use crate::rich::with_bright_words;

/// The page that makes a token, with the name and the scope filled in.
fn token_page_url(base: &str) -> String {
    format!("{base}/-/user_settings/personal_access_tokens?name=Kangentic&scopes=api")
}

/// Signs in to gitlab.com in the browser, or takes a token for any GitLab server.
#[component]
pub fn GitLabConnectDialog(props: ProviderSetupDialogProps) -> Element {
    let connect = use_server_connect(ServerKind::GitLab, &props);
    let steps = vec![
        ConnectStep {
            title: rsx! { {t!("Open your GitLab access tokens")} },
            content: rsx! {
                ConnectOpenLink {
                    href: token_page_url(&connect.base()),
                    label: t!("Open access tokens on {shownServer}", shownServer = connect.shown_server()),
                    test_id: "gitlab-connect-open-tokens-btn",
                }
            },
        },
        ConnectStep {
            title: rsx! { {t!("Create a personal access token")} },
            content: rsx! {
                ConnectStepText {
                    {
                        with_bright_words(
                            &t!("The name and <0>api</0> scope are filled in. Create it, then copy it."),
                        )
                    }
                }
            },
        },
        ConnectStep {
            title: rsx! { {t!("Paste it here")} },
            content: rsx! {
                if !connect.is_hosted() {
                    ConnectField {
                        id: "gitlab-connect-server",
                        label: t!("Server"),
                        value: connect.server.read().clone(),
                        onchange: {
                            let connect = connect.clone();
                            move |text| connect.type_server(text)
                        },
                        onblur: {
                            let connect = connect.clone();
                            move |()| connect.detect(false)
                        },
                        placeholder: "gitlab.example.com",
                        test_id: "gitlab-connect-server-input",
                    }
                }
                ConnectField {
                    id: "gitlab-connect-token",
                    label: t!("Personal access token"),
                    value: connect.token.read().clone(),
                    onchange: {
                        let connect = connect.clone();
                        move |text| connect.type_in(connect.token, text)
                    },
                    onenter: {
                        let connect = connect.clone();
                        move |()| connect.connect_with_token()
                    },
                    placeholder: t!("Paste your token"),
                    secret: true,
                    auto_focus: true,
                    test_id: "gitlab-connect-token-input",
                }
                ConnectFootnote {}
                ConnectError { message: connect.error_line(), test_id: "gitlab-connect-error" }
            },
        },
    ];
    let texts = ServerConnectTexts {
        title: t!("Connect GitLab"),
        waiting: t!("Waiting for GitLab in your browser"),
        sign_in: t!("Sign in with GitLab"),
        token: t!("Use a personal access token"),
        token_hint: t!("Paste a token from your GitLab settings"),
    };
    rsx! {
        ServerConnectDialog { connect, texts, notice: props.notice, steps }
    }
}
