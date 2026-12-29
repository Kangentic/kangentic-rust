//! What the page of a build for developers has besides: the tools' own screens, and the restart of the app.
//!
//! Without the feature `devtools` nothing calls into the tools from here, and the linker leaves them out of the page.

use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;
use dioxus::subsecond;
use futures_util::future::LocalBoxFuture;
use kangentic_devtools_screens::actions::{StoreActions, use_dev_actions_provider};
use kangentic_devtools_screens::app::use_devtools_app_provider;
use kangentic_devtools_screens::renderer::install::DevtoolsBootstrap;
use kangentic_devtools_screens::renderer::test_harness::TestHarness;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_app::app_window::AppStores;
use kangentic_ui_artifacts::artifacts::artifacts_focus::open_artifacts_view;
use kangentic_ui_common::messages::Restart;
use kangentic_ui_conversation::app::DevBuild;
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores_board::screen::ask;
use kangentic_ui_utils_board::dev_restart::{DevRestart, DevRestartHost};
use kangentic_ui_utils_board::open::{PersistentToastInput, TimedToastInput, Toasts};
use kangentic_ui_utils_board::page::Spawn;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::CustomEvent;

use super::app::App;
use crate::dev::IS_DEV;

struct Host {
    stores: AppStores,
    core: Core,
}

impl Toasts for Host {
    fn add_toast(&self, toast: TimedToastInput) {
        Toasts::add_toast(&self.stores, toast);
    }

    fn add_persistent_toast(&self, toast: PersistentToastInput) -> String {
        self.stores.add_persistent_toast(toast)
    }

    fn dismiss_toast(&self, id: &str) {
        Toasts::dismiss_toast(&self.stores, id);
    }

    fn is_toast_shown(&self, id: &str) -> bool {
        self.stores.is_toast_shown(id)
    }
}

impl Spawn for Host {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.stores.spawn(work);
    }
}

impl DevRestartHost for Host {
    fn restart(&self) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        Box::pin(ask(&self.core, spawn_local, Restart {}))
    }
}

/// `None` in a build for users, whose title bar has no badge.
///
/// The original's development script also tells the window when the main process was built again. Nothing here does.
pub fn dev_build(
    core: &Core,
    stores: &AppStores,
    preview_task_title: Option<String>,
) -> Option<DevBuild> {
    IS_DEV.then(|| {
        let host = Host {
            stores: stores.clone(),
            core: core.clone(),
        };
        DevBuild {
            restart: Rc::new(DevRestart::new(Rc::new(host), ipc_failure_toast_fields)),
            preview_task_title,
        }
    })
}

/// Where a preview hears that a patch is in (`preview/front.rs`).
const SHOWN: &str = "/_kangentic/shown";

/// Has the page of a preview say when it runs new code. Only the page knows: `dx` sends a patch and hears nothing back.
fn use_word_after_a_patch() {
    use_hook(|| {
        subsecond::register_handler(Arc::new(|| {
            if let Some(window) = web_sys::window() {
                // The preview goes on without it, and says that it heard nothing.
                let _ = window.navigator().send_beacon(SHOWN);
            }
        }));
    });
}

/// The page panics when a developer sends this event to its window, with the event's text as the words of the panic. The
/// programs of the app have `failures/on_purpose.rs` for it.
const FAILS: &str = "kangentic-fail-now";

#[expect(clippy::panic, reason = "that is what it is for")]
fn use_failure_on_purpose() {
    use_hook(|| {
        let fails = Closure::<dyn Fn(CustomEvent)>::new(|event: CustomEvent| {
            panic!("{}", event.detail().as_string().unwrap_or_default());
        });
        if let Some(window) = web_sys::window() {
            // It fails for no event of the browser.
            let _ = window.add_event_listener_with_callback(FAILS, fails.as_ref().unchecked_ref());
        }
        // It listens as long as the page lives.
        fails.forget();
    });
}

/// Gives the tools' screens what they show and do.
pub fn provide_devtools(app: &App) {
    if IS_DEV {
        use_word_after_a_patch();
        use_failure_on_purpose();
    }
    let Some(devtools) = &app.screens.devtools else {
        return;
    };
    use_devtools_app_provider(|| devtools.clone());
    use_dev_actions_provider(|| {
        let (stores, artifacts) = (&app.stores, app.artifacts.clone());
        Rc::new(StoreActions {
            dev: Some(app.core.clone()),
            board: stores.board.clone(),
            projects: stores.projects.clone(),
            configs: stores.configs.clone(),
            sessions: stores.replica.clone(),
            toasts: stores.toasts.clone(),
            usage: stores.usage_dashboard.clone(),
            updater: stores.updater.store().clone(),
            announcements: stores.announcements.store().clone(),
            open_artifacts_view: Rc::new(move |task_id| {
                open_artifacts_view(&artifacts, task_id, None)
            }),
        })
    });
}

pub fn devtools_bootstrap() -> Element {
    if !IS_DEV {
        return VNode::empty();
    }
    rsx! {
        DevtoolsBootstrap {}
    }
}

pub fn test_harness() -> Element {
    if !IS_DEV {
        return VNode::empty();
    }
    rsx! {
        TestHarness {}
    }
}
