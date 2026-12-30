//! A stand-in for the user's passkeys while an agent has the page.
//!
//! A sign-in page can ask for a passkey as it loads. The browser hands that to Windows, which opens "Choose
//! a passkey" on the user's screen with nobody to answer it. A virtual authenticator takes those requests
//! instead, so the system is never asked. It starts empty, and it answers for the user's presence itself: a
//! passkey an agent makes works until the authenticator goes, and a request with no passkey fails at once.
//!
//! [`PageDriver::attach`] never installs it, because the inspection bridge attaches to Kangentic's own window,
//! and the user's own passkeys in a pane no agent drives have to keep reaching Windows.

use serde_json::{Value, json};
use tokio::sync::watch;

use crate::driver::PageDriver;
use crate::started::Started;

/// The authenticator of one session, installed or on its way.
pub(crate) struct Authenticator {
    /// Whether the install worked, once it is over. Also what tells one install from the next.
    installed: watch::Receiver<Option<bool>>,
}

impl Authenticator {
    fn is_ready(&self) -> bool {
        *self.installed.borrow() == Some(true)
    }
}

fn authenticator_params() -> Value {
    json!({
        "options": {
            "protocol": "ctap2",
            "ctap2Version": "ctap2_1",
            "transport": "internal",
            "hasResidentKey": true,
            "hasUserVerification": true,
            "isUserVerified": true,
            "automaticPresenceSimulation": true,
        },
    })
}

async fn installed(mut install: watch::Receiver<Option<bool>>) -> bool {
    match install.wait_for(Option::is_some).await {
        Ok(outcome) => *outcome == Some(true),
        // The install went away without an end, as when the program closes.
        Err(_) => false,
    }
}

impl PageDriver {
    /// Sends the page's passkey requests to a virtual authenticator. Every caller while one is being
    /// installed waits for that one. `false` when it is not in place: nothing is attached, or the page
    /// refused, and then the next call tries again.
    pub fn ensure_virtual_authenticator(&self) -> Started<bool> {
        let Some(session) = self.session() else {
            return Started::ended(false);
        };
        let (enabled, outcome) = {
            let mut state = session.lock();
            if let Some(authenticator) = &state.authenticator {
                let install = authenticator.installed.clone();
                drop(state);
                return self.run(|_| installed(install));
            }
            let (outcome, installed) = watch::channel(None);
            state.authenticator = Some(Authenticator { installed });
            let params = json!({ "enableUI": false });
            (self.send("WebAuthn.enable", Some(params)), outcome)
        };
        self.run(move |driver| async move {
            let is_installed = enabled.await.is_ok()
                && driver
                    .send(
                        "WebAuthn.addVirtualAuthenticator",
                        Some(authenticator_params()),
                    )
                    .await
                    .is_ok();
            // Under the lock, so nobody hears the outcome before the session knows it.
            let mut state = session.lock();
            let is_this_one = state
                .authenticator
                .as_ref()
                .is_some_and(|current| current.installed.same_channel(&outcome.subscribe()));
            if is_this_one && !is_installed {
                state.authenticator = None;
            }
            outcome.send_replace(Some(is_installed));
            is_installed
        })
    }

    /// Whether this session asked for a virtual authenticator.
    #[must_use]
    pub fn has_virtual_authenticator(&self) -> bool {
        self.session()
            .is_some_and(|session| session.lock().authenticator.is_some())
    }

    /// Hands passkeys back to the system, because the user took the page back. Every passkey an agent made
    /// goes with it. A request the page already made stays where it is.
    ///
    /// One that is installed is switched off inside this call. The user's press is the call, and the click
    /// after it is what asks for a passkey, so a later send would race that click.
    pub fn remove_virtual_authenticator(&self) -> Started<()> {
        self.run(|driver| async move {
            if driver.page().is_destroyed() {
                return;
            }
            let Some(session) = driver.session() else {
                return;
            };
            let removed = {
                let mut state = session.lock();
                match state.authenticator.take() {
                    None => return,
                    Some(authenticator) if authenticator.is_ready() => {
                        Ok(driver.send("WebAuthn.disable", None))
                    }
                    Some(authenticator) => Err(authenticator.installed),
                }
            };
            let disabled = match removed {
                Ok(disabled) => disabled,
                Err(install) => {
                    // An install under way could land after the switch-off and take the page over again.
                    installed(install).await;
                    let state = session.lock();
                    // An agent that came back meanwhile wins.
                    if state.authenticator.is_some() || driver.page().is_destroyed() {
                        return;
                    }
                    driver.send("WebAuthn.disable", None)
                }
            };
            // A refusal means the page or the session is gone, and the authenticator with it.
            let _ = disabled.await;
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_install_that_goes_away_without_a_word_is_not_in_place() {
        let (install, waits) = watch::channel(None);
        drop(install);
        assert!(!installed(waits).await);
    }
}
