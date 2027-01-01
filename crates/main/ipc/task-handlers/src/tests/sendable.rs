//! For what the port asks through a trait that is `Send`. [`FakeApp`] is not, so its stand-ins find it by themselves.

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::future::BoxFuture;
use kangentic_config::outside::Later;
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, WorkerFailure,
};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::world::FakeApp;
use crate::app::Background;

thread_local! {
    static APP: RefCell<Option<Rc<FakeApp>>> = const { RefCell::new(None) };
}

/// The app of the list that runs now.
pub(super) fn set_app(app: &Rc<FakeApp>) {
    APP.set(Some(app.clone()));
}

pub(super) fn app() -> Rc<FakeApp> {
    APP.with_borrow(|app| app.clone().unwrap())
}

/// `FakeApp::later`, with a failure's message.
pub(super) fn later(name: &str, values: Value) -> BoxFuture<'static, Result<Value, String>> {
    let app = app();
    let answer = app.later(name, values);
    let (tell, told) = oneshot::channel();
    app.bench.spawn(Box::pin(async move {
        // The one who asked may be gone.
        let _ = tell.send(answer.await.map_err(|error| error.to_string()));
    }));
    Box::pin(async move { told.await.unwrap() })
}

/// The search worker.
pub(super) struct FakeIndex;

impl RetrievalCalls for FakeIndex {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        timeout: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        assert!(matches!(timeout, CallTimeout::Interactive), "{method}");
        let answer = later("index", json!([method, params]));
        Box::pin(async move {
            answer.await.map_err(|message| {
                CallError::Failed(WorkerFailure {
                    message,
                    name: None,
                    code: None,
                })
            })
        })
    }

    fn notify_running(&self, _: &'static str, _: Value) {
        unreachable!()
    }

    fn unavailable_reason(&self) -> Option<String> {
        unreachable!()
    }
}
