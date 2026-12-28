//! `src/devtools/preload/`: what a page has for the inspection server before its app starts.

pub mod component_walker;
pub mod mutation_observer;
pub mod page_log;

use kangentic_ui_common::page;
use serde_json::json;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::{Layer, Registry};
use wasm_bindgen::JsValue;

use self::component_walker::{Clock, ComponentWalker};
use self::mutation_observer::install_mutation_observer;
use crate::page_globals::{PageGlobals, answer};

const INSTALLED: &str = "__kangenticDevtoolsPreloadInstalled";

/// Why there is no `queryReactComponent`, for a caller that asks the server itself.
const NO_COMPONENT_OF_AN_ELEMENT: &str =
    "Dioxus does not tell which component drew an element. Ask for the tree of the page instead.";

fn whole(value: &JsValue) -> i64 {
    value.as_f64().unwrap_or_default() as i64
}

/// Puts `__kangenticPreviewMutations` and `__kangenticPreviewReact` on `window`, for as long as the page lives. A
/// second call does nothing.
///
/// Call it before `dioxus::launch`. It hears each component from its first drawing on, so it also sets the page's
/// `tracing` subscriber. `log` writes what the page logs, such as [`page_log::PageLog`], because a page has one
/// subscriber only.
pub fn install_devtools_preload_hooks<Log>(log: Log)
where
    Log: Layer<Registry> + Send + Sync,
{
    let Some(window) = page::window() else { return };
    let is_installed = js_sys::Reflect::has(&window, &INSTALLED.into());
    if is_installed.unwrap_or_default() {
        return;
    }
    let Some(mut globals) = PageGlobals::new() else {
        return;
    };
    globals.put(INSTALLED, &true.into());

    let mutations = install_mutation_observer();
    globals.call("__kangenticPreviewMutations", move |since_ms, _| {
        let since_ms = since_ms.as_f64().unwrap_or(f64::NAN);
        answer(&mutations.borrow().since(since_ms, js_sys::Date::now()))
    });

    let walker = ComponentWalker::new(Clock {
        elapsed: page::now,
        now: js_sys::Date::now,
    });
    let subscriber = tracing_subscriber::registry()
        .with(log)
        .with(walker.layer());
    if tracing::subscriber::set_global_default(subscriber).is_err() {
        web_sys::console::warn_1(
            &"[devtools] The page has its log already, so the component tree stays empty.".into(),
        );
    }
    let drawn = walker.clone();
    globals.methods(
        "__kangenticPreviewReact",
        [
            (
                "query",
                Box::new(|_, _| answer(&json!({ "error": NO_COMPONENT_OF_AN_ELEMENT }))),
            ),
            (
                "tree",
                Box::new(move |root_selector, max_depth| {
                    // The server says `body` when it was given none.
                    if root_selector.as_string().is_some_and(|root| root != "body") {
                        return answer(&json!({ "error": NO_COMPONENT_OF_AN_ELEMENT }));
                    }
                    answer(&walker.tree(whole(&max_depth)))
                }),
            ),
            (
                "recentRenders",
                Box::new(move |limit, _| answer(&drawn.recent_renders(whole(&limit)))),
            ),
        ],
    );
    // They go only with the page.
    std::mem::forget(globals);
}
