use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::agent::is_signed_out_status;
use kangentic_shared_types::AgentAccountLoginEnded;
use kangentic_ui_common::dialogs::base_dialog::BaseDialog;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::USER_PLUS;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_board::format::agent_display_name::agent_display_name;

use super::login_terminal::LoginTerminal;
use crate::app::use_stats_accounts_app;

/// Whether the sign-in ended with an account that is signed in. A new sign-in of a signed-out account can turn
/// out to be another one, and then the account is still signed out.
fn did_sign_in(ended: &AgentAccountLoginEnded) -> bool {
    let status = ended.account.as_ref().map(|account| account.status.known());
    status.is_some_and(|status| !status.is_some_and(is_signed_out_status))
}

/// The window an account's sign-in runs in, with the terminal of the agent's own program. It closes by itself
/// once someone is signed in: the new row in the list says so.
#[component]
pub fn AccountLoginDialog() -> Element {
    let app = use_stats_accounts_app();
    let login = use_store(app.accounts.store(), |state| state.login.clone());
    let ended = use_store(app.accounts.store(), |state| state.login_ended.clone());
    let is_interactive = use_store(app.accounts.store(), |state| {
        let agent = state.login.as_ref().map(|login| login.agent.as_str());
        let card = state
            .cards
            .iter()
            .find(|card| Some(card.agent.as_str()) == agent);
        card.is_some_and(|card| card.sign_in_is_interactive)
    });
    let signed_in = ended.as_ref().is_some_and(|ended| did_sign_in(ended));
    let accounts = app.accounts.clone();
    use_effect_on(signed_in, move |signed_in| {
        if *signed_in {
            accounts.close_login();
        }
    });
    let Some(login) = login.filter(|_| !signed_in) else {
        return rsx! {};
    };
    let agent_name = agent_display_name(Some(&login.agent));
    let duplicate_email = ended
        .as_ref()
        .and_then(|ended| ended.duplicate_of.as_ref()?.email.clone())
        .filter(|email| !email.is_empty());
    let has_ended = ended.is_some();
    let terminal_label = t!("{agentName} sign-in", agentName = &agent_name);
    let (closes, cancels) = (app.accounts.clone(), app.accounts.clone());
    rsx! {
        BaseDialog {
            onclose: move |()| closes.close_login(),
            title: rsx! {
                {t!("Sign in to {agentName}", agentName = &agent_name)}
            },
            icon: rsx! {
                Icon { icon: USER_PLUS, size: 16.0, class: "text-accent-fg" }
            },
            class: "w-[720px] max-w-[92vw]",
            test_id: "account-login-dialog",
            // A click beside it must not end a sign-in the user finishes in the browser.
            prevent_backdrop_close: true,
            footer: rsx! {
                div { class: "flex justify-end",
                    button {
                        r#type: "button",
                        onclick: move |_| cancels.close_login(),
                        class: "rounded-md border border-edge-input px-3 py-1.5 text-sm text-fg-secondary hover:bg-surface-hover",
                        "data-testid": "account-login-close",
                        if has_ended {
                            {t!("Close")}
                        } else {
                            {t!("Cancel")}
                        }
                    }
                }
            },
            div { class: "flex flex-col gap-3",
                if has_ended {
                    p { class: "text-sm text-fg-secondary", "data-testid": "account-login-result",
                        if let Some(email) = duplicate_email {
                            {t!("{duplicateEmail} is already in the list.", duplicateEmail = email)}
                        } else {
                            {t!("The sign-in did not finish.")}
                        }
                    }
                } else {
                    if let Some(login_id) = login.login_id.filter(|id| !id.is_empty()) {
                        LoginTerminal { login_id, label: terminal_label }
                    } else {
                        // The terminal's box while the main process still starts the sign-in, so the window
                        // does not grow afterwards.
                        div {
                            role: "group",
                            aria_label: terminal_label,
                            aria_busy: "true",
                            class: "h-[320px] w-full overflow-hidden rounded-md border border-edge",
                            "data-testid": "account-login-terminal-starting",
                        }
                    }
                    p { class: "text-xs text-fg-muted", "data-testid": "account-login-hint",
                        if is_interactive {
                            {t!("Sign in here, then exit {agentName} to finish.", agentName = &agent_name)}
                        } else {
                            {t!("Your browser signs in the account it already has open, so use its Switch account to add a different one.")}
                        }
                    }
                }
            }
        }
    }
}
