//! Connecting Bitbucket.

use dioxus::prelude::*;
use kangentic_i18n::t;

use crate::connect::connect_parts::{
    ConnectError, ConnectField, ConnectFootnote, ConnectOpenLink, ConnectStep, ConnectStepText,
};
use crate::connect::server_connect::{
    ServerConnect, ServerConnectDialog, ServerConnectTexts, ServerKind, use_server_connect,
};
use crate::import::import_providers::ProviderSetupDialogProps;

const CLOUD_TOKEN_PAGE: &str = "https://id.atlassian.com/manage-profile/security/api-tokens";
const DATA_CENTER_TOKEN_PATH: &str = "/plugins/servlet/access-tokens/users/manage";

/// The field for the token, and what stands under it.
fn token_field_and_error(connect: &ServerConnect, label: String, auto_focus: bool) -> Element {
    rsx! {
        ConnectField {
            id: "bitbucket-connect-token",
            label,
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
            auto_focus,
            test_id: "bitbucket-connect-token-input",
        }
        ConnectFootnote {}
        ConnectError { message: connect.error_line(), test_id: "bitbucket-connect-error" }
    }
}

/// Signs in to bitbucket.org in the browser, or takes a token for it or for a Data Center server.
#[component]
pub fn BitbucketConnectDialog(props: ProviderSetupDialogProps) -> Element {
    let connect = use_server_connect(ServerKind::Bitbucket, &props);
    let is_cloud = connect.is_hosted();
    let has_email = !connect.email.read().is_empty();
    // The original takes other fields for the token when the server is no longer the same kind while somebody
    // types it. The new field takes the keyboard, so the rest of the address lands in the token.
    let fields = if is_cloud {
        rsx! {
            ConnectField {
                id: "bitbucket-connect-email",
                label: t!("Atlassian account email"),
                value: connect.email.read().clone(),
                onchange: {
                    let connect = connect.clone();
                    move |text| connect.type_in(connect.email, text)
                },
                placeholder: "you@example.com",
                auto_focus: !has_email,
                test_id: "bitbucket-connect-email-input",
            }
            {token_field_and_error(&connect, t!("API token"), has_email)}
        }
    } else {
        token_field_and_error(&connect, t!("HTTP access token"), true)
    };
    let (href, label) = if is_cloud {
        (CLOUD_TOKEN_PAGE.to_owned(), t!("Open API tokens"))
    } else {
        let label = t!(
            "Open access tokens on {shownServer}",
            shownServer = connect.shown_server()
        );
        (format!("{}{DATA_CENTER_TOKEN_PATH}", connect.base()), label)
    };
    let steps = vec![
        ConnectStep {
            title: if is_cloud {
                rsx! { {t!("Open your Atlassian API tokens")} }
            } else {
                rsx! { {t!("Open your HTTP access tokens")} }
            },
            content: rsx! {
                ConnectOpenLink { href, label, test_id: "bitbucket-connect-open-tokens-btn" }
            },
        },
        ConnectStep {
            title: if is_cloud {
                rsx! { {t!("Create an API token with scopes")} }
            } else {
                rsx! { {t!("Create an HTTP access token")} }
            },
            content: rsx! {
                ConnectStepText {
                    {
                        if is_cloud {
                            t!("Pick Bitbucket, read on user, repos, pipelines and PRs, and write on PRs.")
                        } else {
                            t!("Give it Repository write permission, then copy it.")
                        }
                    }
                }
            },
        },
        ConnectStep {
            title: rsx! { {t!("Paste it here")} },
            content: rsx! {
                ConnectField {
                    id: "bitbucket-connect-server",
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
                    placeholder: "bitbucket.example.com",
                    test_id: "bitbucket-connect-server-input",
                }
                {fields}
            },
        },
    ];
    let texts = ServerConnectTexts {
        title: t!("Connect Bitbucket"),
        waiting: t!("Waiting for Bitbucket in your browser"),
        sign_in: t!("Sign in with Bitbucket"),
        token: t!("Use an API token"),
        token_hint: t!("Paste a token from your Atlassian account"),
    };
    rsx! {
        ServerConnectDialog { connect, texts, notice: props.notice, steps }
    }
}
