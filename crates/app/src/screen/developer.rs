//! What the page of a build for developers has besides: the tools' own screens, and the restart of the app.
//!
//! Without the feature `devtools` nothing calls into the tools from here, and the linker leaves them out of the page.

use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;
use dioxus::subsecond;
use futures_channel::oneshot;
use futures_util::future::LocalBoxFuture;
use kangentic_devtools_screens::actions::{StoreActions, use_dev_actions_provider};
use kangentic_devtools_screens::app::use_devtools_app_provider;
use kangentic_devtools_screens::renderer::install::DevtoolsBootstrap;
use kangentic_devtools_screens::renderer::test_harness::TestHarness;
use kangentic_error_reporting::handled_error_copy::CaughtError;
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
use kangentic_ui_utils_text::page::Timers;
use kangentic_window_api::window_start::WindowStart;
use serde_json::Value;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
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
pub fn dev_build(
    core: &Core,
    stores: &AppStores,
    timers: &Rc<dyn Timers>,
    start: WindowStart,
) -> Option<DevBuild> {
    IS_DEV.then(|| {
        let host = Host {
            stores: stores.clone(),
            core: core.clone(),
        };
        let restart = Rc::new(DevRestart::new(Rc::new(host), ipc_failure_toast_fields));
        // The program answers one window. The notice is in the main one alone, and a window that was built ahead is never that.
        if start.pop_out.is_none() && start.warm_kind.is_none() {
            let heard = hear_what_is_stale(Rc::clone(&restart), Rc::clone(timers));
            stores.spawn(Box::pin(heard));
        }
        DevBuild {
            restart,
            preview_task_title: start.preview_task_title,
        }
    })
}

/// Where the program that builds the app says what a restart would bring (`front.rs` of `crates/port-tools/preview`).
const STALE: &str = "/_kangentic/stale";

/// A question can fail while the computer sleeps, in an app that runs all day.
const ASK_AGAIN_MS: f64 = 5000.0;

/// Brings the notice of a restart. The first question is answered at once, so a window that opens late hears it too. Each later
/// one is answered once the list is another one, or after a while with the same. It ends where nobody has an
/// answer: in a window whose page comes from the program itself, and in one that has asked again since.
async fn hear_what_is_stale(restart: Rc<DevRestart<Host>>, timers: Rc<dyn Timers>) {
    let mut asks = STALE.to_owned();
    loop {
        let Some(answer) = fetched(&asks).await else {
            let (rings, rang) = oneshot::channel::<()>();
            timers.set_timeout(ASK_AGAIN_MS, Box::new(move || drop(rings)));
            let _ = rang.await;
            continue;
        };
        let Some(said) = json_of(answer).await else {
            return;
        };
        let Some(names) = said.get("bundles").and_then(Value::as_array) else {
            return;
        };
        let names: Vec<&str> = names.iter().filter_map(Value::as_str).collect();
        let known = format!("{STALE}?{}", names.join(","));
        if known != asks {
            asks = known;
            restart.take_main_stale(&said);
        }
    }
}

/// `None` when nothing came back at all.
async fn fetched(address: &str) -> Option<JsValue> {
    let asked = web_sys::window()?.fetch_with_str(address);
    JsFuture::from(asked).await.ok()
}

/// `None` when it is no JSON.
async fn json_of(answer: JsValue) -> Option<Value> {
    let answer: web_sys::Response = answer.dyn_into().ok()?;
    if !answer.ok() {
        return None;
    }
    let text = JsFuture::from(answer.text().ok()?).await.ok()?;
    serde_json::from_str(&text.as_string()?).ok()
}

/// Where a preview hears that a patch is in (`front.rs` of `crates/port-tools/preview`).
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
/// programs of the app have `program/src/failures/on_purpose.rs` for it.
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
