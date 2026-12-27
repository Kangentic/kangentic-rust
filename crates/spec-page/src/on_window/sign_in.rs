//! `afterSignInSaved()` of `after-sign-in-saved.ts`, on the stores of the page.

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use js_sys::{Object, Promise};
use kangentic_artifact_viewer::bridge::messages::tasks::ResolvePr;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_app::app_window::AppStores;
use kangentic_ui_helpers_board::after_sign_in_saved::{SignInHost, after_sign_in_saved};
use kangentic_ui_kit::link::{Core, WindowLink};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::future_to_promise;

use super::{error, forever, put};

struct Host {
    stores: AppStores,
    core: Core,
}

impl SignInHost for Host {
    fn missing_by_url(&self) -> IndexMap<String, Option<String>> {
        (*self.stores.pr_sign_ins.get().missing_by_url).clone()
    }

    fn load_sign_ins(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(self.stores.pr_sign_ins.load_sign_ins())
    }

    fn current_project_id(&self) -> Option<String> {
        self.stores.project_id()
    }

    fn pull_request_links(&self) -> Vec<(String, String)> {
        let board = self.stores.board.get();
        let with_link = board
            .tasks
            .iter()
            .filter_map(|task| Some((task.id.clone(), task.pr_url.clone()?)));
        with_link.collect()
    }

    fn resolve_pr(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        let core = self.core.clone();
        let message = ResolvePr {
            task_id: task_id.to_owned(),
            project_id: project_id.map(str::to_owned),
        };
        Box::pin(async move {
            let asked = core.request(&message).await;
            asked.map(drop).map_err(|failure| CaughtError {
                name: Some(failure.name),
                message: failure.message,
                ..CaughtError::default()
            })
        })
    }
}

pub fn module(stores: &AppStores) -> Object {
    let stores = stores.clone();
    let run = Closure::<dyn Fn() -> Promise>::new(move || {
        let stores = stores.clone();
        future_to_promise(async move {
            let link = WindowLink::new().ok_or_else(|| error("rig: the page has no core"))?;
            let failures = stores.window.parts.failures.clone();
            let host = Host {
                stores,
                core: Core::new(link),
            };
            after_sign_in_saved(&host, &failures).await;
            Ok(JsValue::UNDEFINED)
        })
    });
    let module = Object::new();
    put(&module, "afterSignInSaved", &forever(run));
    module
}
