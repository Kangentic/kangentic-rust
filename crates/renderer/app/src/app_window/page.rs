//! The page the stores really run in. Nothing here decides anything.

use js_sys::{Function, Promise, Reflect};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::SeenByCore;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_stores_board::Subscription;
use wasm_bindgen::{JsCast as _, JsValue};
use web_sys::{DomTokenList, HtmlElement};

use super::StorePage;

/// The document and its window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BrowserStorePage;

fn root_classes() -> Option<DomTokenList> {
    let root = page::document()?.document_element()?;
    Some(root.class_list())
}

/// Calls a method of one of the window's own objects. `None` when the window has no such object, or when the
/// method threw.
fn call(object: &str, method: &str, arguments: &[&str]) -> Option<JsValue> {
    let object = Reflect::get(page::window()?.as_ref(), &object.into()).ok()?;
    let method: Function = Reflect::get(&object, &method.into())
        .ok()?
        .dyn_into()
        .ok()?;
    let arguments = arguments.iter().copied().map(JsValue::from).collect();
    method.apply(&object, &arguments).ok()
}

impl StorePage for BrowserStorePage {
    fn leave_settings_field(&self) {
        let focused = page::focused().and_then(|focused| focused.dyn_into::<HtmlElement>().ok());
        let Some(focused) = focused else { return };
        let panel = focused.closest("[data-testid=\"settings-panel\"]");
        if panel.ok().flatten().is_some() {
            // Fails only for an element that is gone.
            let _ = focused.blur();
        }
    }

    fn remember_theme(&self, theme: &str) {
        // The storage may be turned off, and it only paints the next start's first moment.
        let _ = call("localStorage", "setItem", &["kng-resolved-theme", theme]);
    }

    fn paint_theme(&self, theme: &str) {
        let Some(classes) = root_classes() else {
            return;
        };
        let painted: Vec<String> = (0..classes.length())
            .filter_map(|place| classes.item(place))
            .filter(|class| class.starts_with("theme-"))
            .collect();
        for class in painted {
            // Fails only for a class with a space in it, here and below.
            let _ = classes.remove_1(&class);
        }
        if theme != "dark" {
            // As above.
            let _ = classes.add_1(&format!("theme-{theme}"));
        }
    }

    fn turn_motion(&self, on: bool) {
        if let Some(classes) = root_classes() {
            // The name is a fixed one with no space in it.
            let _ = classes.toggle_with_force("no-motion", !on);
        }
    }

    fn on_dark_change(&self, listener: Box<dyn Fn(bool)>) -> Subscription {
        let query = page::window()
            .and_then(|window| window.match_media("(prefers-color-scheme: dark)").ok());
        let hears = query.flatten().map(|query| {
            let asked = query.clone();
            Listener::bubble(&query, "change", move |_| listener(asked.matches()))
        });
        Subscription::new(move || drop(hears))
    }

    fn leave_unhandled(&self, error: &CaughtError) {
        let reason = error.name.as_ref().map_or_else(
            || JsValue::from_str(&error.message),
            |name| {
                let reason = js_sys::Error::new(&error.message);
                reason.set_name(name);
                if !error.seen.is_no() {
                    // Fails only on a frozen object, and this one is new.
                    let _ = Reflect::set(&reason, &SeenByCore::MEMBER.into(), &JsValue::TRUE);
                }
                reason.into()
            },
        );
        // Nobody hears it, and so the page tells of it.
        drop(Promise::reject(&reason));
    }

    fn new_id(&self) -> String {
        let id = call("crypto", "randomUUID", &[]).and_then(|id| id.as_string());
        id.unwrap_or_default()
    }
}
