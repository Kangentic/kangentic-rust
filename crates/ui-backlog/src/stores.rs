//! The stores these screens read and change. The app hands over one [`BacklogStores`] with
//! `use_context_provider`, above everything of this crate that is not a dialog for one tracker.
//!
//! A toast, the open project and a failure to report go through [`Outside`], as in `ui-common`. It has no toast that
//! tells of a success, so the one there is goes to the store of the toasts.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_common::outside::Outside;
use kangentic_ui_helpers_board::after_sign_in_saved::{SignInHost, after_sign_in_saved};
use kangentic_ui_helpers_board::renderer_failure::RendererFailures;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores::backlog::Backlog;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::pr_sign_in::PrSignIns;
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::toasts::Toasts;
use kangentic_ui_stores::{Board, Store};
use kangentic_ui_stores_board::SessionState;

use crate::asking::{ask, go_on};
use crate::messages::ResolvePr;

#[derive(Clone)]
pub struct BacklogStores {
    pub backlog: Backlog,
    pub board: Board,
    pub configs: Configs,
    pub pr_sign_ins: PrSignIns,
    /// For the folder of the open project.
    pub projects: Store<ProjectsState>,
    /// For the dialogs that fill the window.
    pub sessions: Store<SessionState>,
    pub toasts: Toasts,
    pub failures: Rc<RendererFailures>,
}

pub fn use_backlog_stores() -> BacklogStores {
    use_context()
}

impl BacklogStores {
    /// `void afterSignInSaved()`: what every save of a dialog that connects a tracker is followed by.
    pub fn after_sign_in_saved(&self, core: &Core, outside: &Rc<dyn Outside>) {
        let host = Host {
            stores: self.clone(),
            core: core.clone(),
            outside: Rc::clone(outside),
        };
        drop(go_on(async move {
            after_sign_in_saved(&host, &host.stores.failures).await;
        }));
    }
}

struct Host {
    stores: BacklogStores,
    core: Core,
    outside: Rc<dyn Outside>,
}

impl SignInHost for Host {
    fn missing_by_url(&self) -> IndexMap<String, Option<String>> {
        (*self.stores.pr_sign_ins.get().missing_by_url).clone()
    }

    fn load_sign_ins(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(self.stores.pr_sign_ins.load_sign_ins())
    }

    fn current_project_id(&self) -> Option<String> {
        self.outside.current_project_id()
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
        Box::pin(async move { ask(&core, message).await.map(drop) })
    }
}
