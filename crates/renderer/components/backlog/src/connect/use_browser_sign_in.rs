//! Waiting for somebody to say yes in the browser.

use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{JiraSignInResult, LinearConnectResult, TrelloSignInResult};
use kangentic_ui_common::outside::{Outside, use_outside};
use kangentic_ui_hooks::ipc_error::describe_ipc_error;
use kangentic_ui_kit::link::{Core, use_core};
use kangentic_ui_stores_board::Running;

use crate::asking::{ask_or_report, go_on};
use crate::messages::{
    CancelJiraSignIn, CancelLinearSignIn, CancelTrelloSignIn, ReopenJiraSignIn, ReopenLinearSignIn,
    ReopenTrelloSignIn,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserSignInProvider {
    Jira,
    Trello,
    Linear,
}

impl BrowserSignInProvider {
    /// Where a report says it happened.
    const fn area(self) -> &'static str {
        match self {
            Self::Jira => "jira-connect",
            Self::Trello => "trello",
            Self::Linear => "linear",
        }
    }
}

/// What a sign-in ended with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrowserSignInAnswer {
    pub ok: bool,
    pub cancelled: bool,
    pub error: Option<String>,
}

impl BrowserSignInAnswer {
    fn saved() -> Self {
        Self {
            ok: true,
            ..Self::default()
        }
    }

    fn cancelled() -> Self {
        Self {
            cancelled: true,
            ..Self::default()
        }
    }

    fn failed(error: Option<String>) -> Self {
        Self {
            error,
            ..Self::default()
        }
    }
}

impl From<LinearConnectResult> for BrowserSignInAnswer {
    fn from(result: LinearConnectResult) -> Self {
        Self {
            ok: result.ok,
            cancelled: result.cancelled.unwrap_or_default(),
            error: result.error,
        }
    }
}

impl From<JiraSignInResult> for BrowserSignInAnswer {
    fn from(result: JiraSignInResult) -> Self {
        match result {
            JiraSignInResult::Ok { .. } => Self::saved(),
            JiraSignInResult::Cancelled { .. } => Self::cancelled(),
            JiraSignInResult::Failed { error, .. } => Self::failed(Some(error)),
        }
    }
}

impl From<TrelloSignInResult> for BrowserSignInAnswer {
    fn from(result: TrelloSignInResult) -> Self {
        match result {
            TrelloSignInResult::Ok { .. } => Self::saved(),
            TrelloSignInResult::Cancelled { .. } => Self::cancelled(),
            TrelloSignInResult::Failed { error, .. } => Self::failed(Some(error)),
        }
    }
}

/// What the dialog that started a sign-in makes of its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserSignInOutcome {
    Saved,
    Failed(Option<String>),
    Cancelled,
    /// The dialog has moved on. It does nothing.
    Stale,
}

/// The sign-in of one dialog. Clones are the same one.
#[derive(Clone)]
pub struct BrowserSignIn(Rc<Waiting>);

struct Waiting {
    provider: BrowserSignInProvider,
    core: Core,
    outside: Rc<dyn Outside>,
    attempt: Cell<u32>,
    is_pending: Cell<bool>,
    is_gone: Cell<bool>,
}

impl BrowserSignIn {
    #[must_use]
    pub fn new(provider: BrowserSignInProvider, core: Core, outside: Rc<dyn Outside>) -> Self {
        Self(Rc::new(Waiting {
            provider,
            core,
            outside,
            attempt: Cell::new(0),
            is_pending: Cell::new(false),
            is_gone: Cell::new(false),
        }))
    }

    /// Stops waiting. An answer that still comes is stale, unless it says the sign-in was saved.
    pub fn cancel(&self) {
        let waiting = &*self.0;
        waiting.attempt.set(waiting.attempt.get() + 1);
        if !waiting.is_pending.replace(false) {
            return;
        }
        let (core, outside, area) = (&waiting.core, &waiting.outside, waiting.provider.area());
        let operation = "cancel-sign-in";
        match waiting.provider {
            BrowserSignInProvider::Jira => {
                ask_or_report(core, outside, CancelJiraSignIn {}, area, operation);
            }
            BrowserSignInProvider::Trello => {
                ask_or_report(core, outside, CancelTrelloSignIn {}, area, operation);
            }
            BrowserSignInProvider::Linear => {
                ask_or_report(core, outside, CancelLinearSignIn {}, area, operation);
            }
        }
    }

    /// Opens the page in the browser again.
    pub fn reopen(&self) {
        let waiting = &*self.0;
        let (core, outside, area) = (&waiting.core, &waiting.outside, waiting.provider.area());
        let operation = "reopen-sign-in";
        match waiting.provider {
            BrowserSignInProvider::Jira => {
                ask_or_report(core, outside, ReopenJiraSignIn {}, area, operation);
            }
            BrowserSignInProvider::Trello => {
                ask_or_report(core, outside, ReopenTrelloSignIn {}, area, operation);
            }
            BrowserSignInProvider::Linear => {
                ask_or_report(core, outside, ReopenLinearSignIn {}, area, operation);
            }
        }
    }

    /// The dialog is gone. A sign-in that waits is cancelled.
    pub fn end(&self) {
        self.0.is_gone.set(true);
        self.cancel();
    }

    /// Asks with `start`, and says what came of it. It has asked when this returns.
    pub fn run(
        &self,
        start: impl Future<Output = Result<BrowserSignInAnswer, CaughtError>> + 'static,
    ) -> Running<BrowserSignInOutcome> {
        let waiting = Rc::clone(&self.0);
        let attempt = waiting.attempt.get() + 1;
        waiting.attempt.set(attempt);
        waiting.is_pending.set(true);
        go_on(async move {
            let answer = start.await;
            let is_newest = attempt == waiting.attempt.get();
            match answer {
                Ok(answer) => {
                    if is_newest {
                        waiting.is_pending.set(false);
                    }
                    match answer {
                        _ if waiting.is_gone.get() => BrowserSignInOutcome::Stale,
                        BrowserSignInAnswer { ok: true, .. } => BrowserSignInOutcome::Saved,
                        _ if !is_newest => BrowserSignInOutcome::Stale,
                        BrowserSignInAnswer {
                            cancelled: true, ..
                        } => BrowserSignInOutcome::Cancelled,
                        BrowserSignInAnswer { error, .. } => BrowserSignInOutcome::Failed(error),
                    }
                }
                Err(error) => {
                    let area = waiting.provider.area();
                    waiting
                        .outside
                        .report_renderer_failure(area, "sign-in", &error);
                    if !is_newest || waiting.is_gone.get() {
                        return BrowserSignInOutcome::Stale;
                    }
                    waiting.is_pending.set(false);
                    let is_error = error.name.is_some();
                    BrowserSignInOutcome::Failed(is_error.then(|| describe_ipc_error(&error, None)))
                }
            }
        })
    }
}

/// The sign-in of the dialog that calls it. It ends with the dialog.
pub fn use_browser_sign_in(provider: BrowserSignInProvider) -> BrowserSignIn {
    let (core, outside) = (use_core(), use_outside());
    let sign_in = use_hook(|| BrowserSignIn::new(provider, core, outside));
    use_drop({
        let sign_in = sign_in.clone();
        move || sign_in.end()
    });
    sign_in
}
