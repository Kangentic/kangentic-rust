//! Keeps macOS from slowing the worker down while the app says so (`worker-app-nap.ts`).
//!
//! The worker cannot report a failure, so it passes a fixed word on to the app. There is no `app_nap_load` here,
//! because the system's library is linked and not loaded.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use kangentic_config::platform::{
    AppNapActivity, AppNapActivityState, AppNapCheckResult, AppNapFailureStage, AppNapReporter,
    AppNapSwitch, ProcessAppNapState,
};
use kangentic_retrieval_index::worker_messages::{FromWorkerMessage, HandledErrorMessage};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;

use super::failures::name_and_code_of;
use crate::lock;

/// Sends a message to the app.
pub type Post = Arc<dyn Fn(FromWorkerMessage) + Send + Sync>;
type OnState = Box<dyn Fn(AppNapActivityState) + Send + Sync>;

/// The word for a failure. None for one of the holder, which only the app has.
const fn code_of(stage: AppNapFailureStage) -> Option<&'static str> {
    match stage {
        AppNapFailureStage::Begin => Some("app_nap_begin"),
        AppNapFailureStage::End => Some("app_nap_end"),
        AppNapFailureStage::Check => Some("app_nap_check"),
        AppNapFailureStage::Holder => None,
    }
}

const fn told_state(state: AppNapActivityState) -> ProcessAppNapState {
    match state {
        AppNapActivityState::Held => ProcessAppNapState::Held,
        AppNapActivityState::None => ProcessAppNapState::None,
        AppNapActivityState::Unsupported => ProcessAppNapState::Unsupported,
        AppNapActivityState::Failed => ProcessAppNapState::Failed,
    }
}

/// The worker's one activity.
pub struct WorkerAppNap(AppNapActivity);

impl WorkerAppNap {
    /// `create` makes the activity with the two who hear of it.
    #[must_use]
    pub fn new(
        create: impl FnOnce(AppNapReporter, OnState) -> AppNapActivity,
        post: &Post,
    ) -> Self {
        let relayed = Mutex::new(HashSet::new());
        let tell = Arc::clone(post);
        let reporter: AppNapReporter = Arc::new(move |error: &CaughtError, stage| {
            let Some(code) = code_of(stage).filter(|code| lock(&relayed).insert(*code)) else {
                return;
            };
            let (error_name, error_code) = name_and_code_of(error);
            tell(FromWorkerMessage::HandledError(HandledErrorMessage {
                code: code.to_owned(),
                error_name,
                error_code,
                ..HandledErrorMessage::default()
            }));
        });
        let tell = Arc::clone(post);
        let on_state = move |state| {
            tell(FromWorkerMessage::AppNapState {
                state: Some(told_state(state)),
            });
        };
        Self(create(reporter, Box::new(on_state)))
    }

    pub fn apply_held(&self, held: bool) {
        if held {
            self.0.begin();
        } else {
            self.0.end();
        }
    }

    #[must_use]
    pub fn self_check(&self) -> AppNapCheckResult {
        self.0.self_check()
    }
}

#[cfg(test)]
mod tests {
    use kangentic_config::platform::{AppNapCalls, AppNapToken, NativeCallError};
    use serde_json::{Value, json};

    use super::*;

    struct Token;

    impl AppNapToken for Token {
        fn end(self: Box<Self>) -> Result<(), NativeCallError> {
            Ok(())
        }
    }

    struct Calls;

    impl AppNapCalls for Calls {
        fn begin(&self) -> Result<Box<dyn AppNapToken>, NativeCallError> {
            Ok(Box::new(Token))
        }
    }

    fn told(use_it: impl FnOnce(&WorkerAppNap, &AppNapReporter)) -> Vec<Value> {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (list, kept) = (Arc::clone(&sent), Mutex::new(None));
        let post: Post = Arc::new(move |message| lock(&list).push(json!(message)));
        let app_nap = WorkerAppNap::new(
            |reporter, on_state| {
                *lock(&kept) = Some(Arc::clone(&reporter));
                AppNapActivity::new(Some(Box::new(Calls)), reporter, Some(on_state))
            },
            &post,
        );
        let reporter = lock(&kept).take().unwrap();
        use_it(&app_nap, &reporter);
        lock(&sent).clone()
    }

    #[test]
    fn a_system_without_app_nap_says_so() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let list = Arc::clone(&sent);
        let post: Post = Arc::new(move |message| lock(&list).push(json!(message)));
        let app_nap = WorkerAppNap::new(
            |reporter, on_state| AppNapActivity::new(None, reporter, Some(on_state)),
            &post,
        );
        app_nap.apply_held(true);
        assert_eq!(
            *lock(&sent),
            [json!({ "type": "appNapState", "state": "unsupported" })]
        );
    }

    /// `retrieval-worker-app-nap.test.ts`
    #[test]
    fn the_app_hears_of_the_state_and_once_of_each_kind_of_failure() {
        let states = told(|app_nap, _| {
            app_nap.apply_held(true);
            app_nap.apply_held(false);
        });
        let state = |state| json!({ "type": "appNapState", "state": state });
        // The first word comes when the activity is made.
        assert_eq!(states, [state("none"), state("held"), state("none")]);

        let failures = told(|_, report| {
            let error = CaughtError {
                name: Some("TypeError".to_owned()),
                message: "/Users/dev/secret".to_owned(),
                ..CaughtError::default()
            };
            for stage in [
                AppNapFailureStage::Begin,
                AppNapFailureStage::Begin,
                AppNapFailureStage::Holder,
                AppNapFailureStage::End,
                AppNapFailureStage::Check,
            ] {
                report(&error, stage);
            }
        });
        let failure =
            |code| json!({ "type": "handledError", "code": code, "errorName": "TypeError" });
        assert_eq!(
            failures,
            [
                state("none"),
                failure("app_nap_begin"),
                failure("app_nap_end"),
                failure("app_nap_check")
            ]
        );
    }
}
