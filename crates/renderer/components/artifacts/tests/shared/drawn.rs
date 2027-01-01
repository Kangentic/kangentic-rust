//! What other crates draw in these screens: the original's `<webview>`, the agent's terminal and a running time.
//! `examples/original/guest.ts` gives such an element the methods of
//! Electron's, in the page of the original and in the port's.
#![allow(dead_code, reason = "each test and the example pages use a part of it")]

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use js_sys::{Array, Function, JSON, Promise, Reflect};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_artifacts::guest::{Guest, GuestEvent, GuestPage};
use kangentic_ui_common::page::{self, Listener};
use serde_json::Value;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// `rsx!` knows no `webview`.
mod dioxus_elements {
    pub use dioxus::prelude::dioxus_elements::*;
    pub use elements::webview;

    pub mod elements {
        pub use dioxus::prelude::dioxus_elements::elements::*;

        pub mod webview {
            pub const TAG_NAME: &str = "webview";
            pub const NAME_SPACE: Option<&str> = None;
        }
    }
}

fn read(object: &JsValue, name: &str) -> Option<JsValue> {
    let value = Reflect::get(object, &name.into()).ok()?;
    (!value.is_undefined() && !value.is_null()).then_some(value)
}

fn caught(error: &JsValue) -> CaughtError {
    let text = |name: &str| read(error, name).and_then(|text| text.as_string());
    CaughtError {
        name: text("name"),
        message: text("message").unwrap_or_default(),
        ..CaughtError::default()
    }
}

/// Asks `window.guest` of `examples/original/guest.ts`, which a walk loads. A test has no page, so nothing answers.
pub fn guest_stage(method: &str, given: Option<&Value>) -> Option<String> {
    let guest = read(&page::window()?.into(), "guest")?;
    let method = read(&guest, method)?.dyn_into::<Function>().ok()?;
    let answer = match given {
        Some(given) => method.call1(&guest, &given.to_string().into()),
        None => method.call0(&guest),
    };
    answer.ok()?.as_string()
}

struct Webview(web_sys::Element);

impl Webview {
    /// Calls a method of the element. One that is not there fails, as it does in JavaScript.
    fn call(&self, name: &str, given: &[JsValue]) -> Result<JsValue, JsValue> {
        let method = Reflect::get(&self.0, &name.into())?;
        let method: Function = method.dyn_into()?;
        let given: Array = given.iter().collect();
        method.apply(&self.0, &given)
    }

    fn answers(&self, name: &str) -> bool {
        self.call(name, &[]).is_ok_and(|answer| answer.is_truthy())
    }
}

async fn settled(asked: Result<JsValue, JsValue>) -> Result<JsValue, CaughtError> {
    let answer = JsFuture::from(Promise::resolve(&asked.map_err(|error| caught(&error))?)).await;
    answer.map_err(|error| caught(&error))
}

impl Guest for Webview {
    fn id(&self) -> Option<i64> {
        let id = self.call("getWebContentsId", &[]).ok()?.as_f64()?;
        Some(id as i64)
    }

    fn focus(&self) {
        let _ = self.call("focus", &[]);
    }

    /// As the page of the original.
    fn is_own_window(&self) -> bool {
        false
    }

    fn run(&self, script: String) -> LocalBoxFuture<'static, Result<Value, CaughtError>> {
        let asked = self.call("executeJavaScript", &[script.into()]);
        Box::pin(async move {
            let answer = settled(asked).await?;
            let text = JSON::stringify(&answer)
                .ok()
                .and_then(|text| text.as_string());
            Ok(text
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or(Value::Null))
        })
    }

    /// Without the outline of the Browser pane's Mark mode, which no page here has.
    fn capture(&self) -> LocalBoxFuture<'static, Result<Option<String>, CaughtError>> {
        let asked = self.call("capturePage", &[]);
        Box::pin(async move {
            let image = settled(asked).await?;
            let Some(encode) =
                read(&image, "toDataURL").and_then(|encode| encode.dyn_into::<Function>().ok())
            else {
                return Ok(None);
            };
            let url = encode
                .call0(&image)
                .map_err(|error| caught(&error))?
                .as_string();
            Ok(url.filter(|url| url.len() > "data:image/png;base64,".len()))
        })
    }

    fn corner(&self) -> (f64, f64) {
        let corner = self.0.get_bounding_client_rect();
        (corner.left(), corner.top())
    }

    fn can_go_back(&self) -> bool {
        self.answers("canGoBack")
    }

    fn can_go_forward(&self) -> bool {
        self.answers("canGoForward")
    }

    fn go_back(&self) {
        let _ = self.call("goBack", &[]);
    }

    fn go_forward(&self) {
        let _ = self.call("goForward", &[]);
    }
}

const EVENTS: [&str; 6] = [
    "dom-ready",
    "did-fail-load",
    "did-navigate",
    "did-navigate-in-page",
    "did-frame-navigate",
    "did-stop-loading",
];

fn event_of(name: &str, event: &web_sys::Event) -> GuestEvent {
    let is_main_frame = read(event, "isMainFrame").and_then(|is_main| is_main.as_bool());
    match name {
        "dom-ready" => GuestEvent::DomReady,
        "did-fail-load" => GuestEvent::LoadFailed {
            code: read(event, "errorCode")
                .and_then(|code| code.as_f64())
                .map(|code| code as i32),
            is_main_frame,
        },
        "did-navigate" => GuestEvent::Navigated,
        "did-navigate-in-page" => GuestEvent::NavigatedInPage { is_main_frame },
        "did-frame-navigate" => GuestEvent::FrameNavigated { is_main_frame },
        _ => GuestEvent::StoppedLoading,
    }
}

#[component]
fn FakeGuest(page: GuestPage) -> Element {
    let mut listeners = use_hook(|| CopyValue::new(Vec::<Listener>::new()));
    let GuestPage {
        src,
        partition,
        plugins,
        popups,
        shows_edge: _,
        test_id,
        onguest,
        onevent,
    } = page;
    rsx! {
        webview {
            onmounted: move |event: MountedEvent| {
                let Some(element) = page::mounted(&event) else {
                    return;
                };
                let listen = |name: &'static str| {
                    Listener::bubble(&element, name, move |event| onevent.call(event_of(name, &event)))
                };
                listeners.set(EVENTS.into_iter().map(listen).collect());
                onguest.call(Rc::new(Webview(element)));
            },
            "src": src,
            "partition": partition,
            "plugins": plugins.then_some(""),
            "allowpopups": popups.then_some(""),
            "style": "position:absolute;inset:0;width:100%;height:100%",
            "data-testid": test_id,
        }
    }
}

pub fn guest_page(page: GuestPage) -> Element {
    rsx! {
        FakeGuest { page }
    }
}

/// With the empty `FileDropOverlay` over it.
pub fn agent_terminal() -> Element {
    rsx! {
        div { class: "absolute inset-0 z-20 rounded ", style: "pointer-events:none" }
        div { class: "h-full", "data-testid": "artifact-agent-terminal" }
    }
}

/// The space is the original's, whose class ends with one that is not given.
pub fn elapsed_time(text: String) -> Element {
    rsx! {
        span { class: "tabular-nums ", {text} }
    }
}
