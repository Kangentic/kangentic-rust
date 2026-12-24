//! The core through the app's window. `crates/app` has the other end.

use std::cell::Cell;
use std::rc::Rc;

use js_sys::{Object, Promise, Reflect};
use kangentic_core_link::Failure;
use serde_json::Value;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use super::{Answer, CoreLink, Following, RawUpdate};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = invoke, catch)]
    fn invoke(command: &str, arguments: &JsValue) -> Result<Promise, JsValue>;

    /// Messages from the window in the order it sent them.
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = Channel)]
    type Channel;
    #[wasm_bindgen(constructor, js_namespace = ["window", "__TAURI__", "core"], js_class = "Channel")]
    fn new() -> Channel;
    #[wasm_bindgen(method, setter, js_name = onmessage)]
    fn set_on_message(this: &Channel, hear: &Closure<dyn FnMut(JsValue)>);
}

/// The link of a page that is in the app's window.
pub struct WindowLink(());

impl WindowLink {
    /// `None` in a plain browser.
    #[must_use]
    pub fn new() -> Option<Self> {
        let window = web_sys::window()?;
        Reflect::has(&window, &"__TAURI__".into())
            .unwrap_or(false)
            .then_some(Self(()))
    }
}

fn arguments(members: &[(&str, JsValue)]) -> JsValue {
    let arguments = Object::new();
    for (name, value) in members {
        // Fails only on a frozen object, and this one is new.
        let _ = Reflect::set(&arguments, &(*name).into(), value);
    }
    arguments.into()
}

async fn call(command: &str, members: &[(&str, JsValue)]) -> Result<JsValue, Failure> {
    let answer = invoke(command, &arguments(members)).map(JsFuture::from);
    match answer {
        Ok(answer) => answer.await.map_err(|refused| failure(&refused)),
        Err(refused) => Err(failure(&refused)),
    }
}

/// The window sends a failure as JSON text. Tauri's own refusals are plain text.
fn failure(refused: &JsValue) -> Failure {
    let text = refused.as_string().unwrap_or_else(|| format!("{refused:?}"));
    serde_json::from_str(&text).unwrap_or_else(|_| Failure::new("LinkError", text))
}

fn read<T: serde::de::DeserializeOwned>(answer: &JsValue) -> Result<T, Failure> {
    let text = answer.as_string().unwrap_or_default();
    serde_json::from_str(&text).map_err(|error| super::unreadable(&error))
}

impl CoreLink for WindowLink {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        Box::pin(async move {
            let members = [("name", name.into()), ("params", params.to_string().into())];
            read(&call("core_request", &members).await?)
        })
    }

    fn follow(&self, topic: &'static str, hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        let channel = Channel::new();
        // The number the window gave this follower. The follower can stop before it is known.
        let (number, stopped) = (Rc::new(Cell::new(None)), Rc::new(Cell::new(false)));
        // Empty while it is called, and once it stopped.
        let hear = Rc::new(Cell::new(Some(hear)));
        let (hearing, has_stopped) = (hear.clone(), stopped.clone());
        let heard = Closure::<dyn FnMut(JsValue)>::new(move |update| {
            let Some(mut hear) = hearing.take() else {
                return;
            };
            match read(&update) {
                Ok(update) => hear(update),
                Err(error) => tracing::error!(topic, %error, "an update could not be read"),
            }
            if !has_stopped.get() {
                hearing.set(Some(hear));
            }
        });
        channel.set_on_message(&heard);
        let known = (number.clone(), stopped.clone());
        spawn_local(async move {
            let members = [("topic", topic.into()), ("updates", channel.into())];
            match call("core_follow", &members).await {
                Ok(given) => {
                    known.0.set(Some(given.clone()));
                    if known.1.get() {
                        unfollow(given);
                    }
                }
                Err(error) => tracing::error!(topic, %error, "the state could not be followed"),
            }
        });
        Following::new(move || {
            stopped.set(true);
            drop(hear.take());
            if let Some(number) = number.take() {
                unfollow(number);
            }
            // The channel may still call it for an update that is on its way. It hears nothing any more, and
            // what the screen gave it is let go.
            heard.forget();
        })
    }
}

fn unfollow(number: JsValue) {
    spawn_local(async move {
        if let Err(error) = call("core_unfollow", &[("number", number)]).await {
            tracing::error!(%error, "a state could not be let go");
        }
    });
}
