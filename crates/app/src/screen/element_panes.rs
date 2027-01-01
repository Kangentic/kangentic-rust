//! The pages of the Browser panes where the app's root is in a plain browser: the element itself, as in the original.
//! Whoever puts it there, a test or a page of its own, gives it the methods of Electron's `<webview>` and sends its
//! events. A method that is not given is not there yet.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use futures_util::future::ready;
use js_sys::{Array, Function, JSON, Promise, Reflect};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_browser::webview_types::{
    Answer, GuestImage, PanePlace, Webview, WebviewEvent, WebviewSetup, Webviews, WheelInput,
};
use kangentic_ui_common::page::Listener;
use kangentic_ui_stores_board::Subscription;
use serde_json::{Value, json};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::Element;

use super::between::browser::webview_event;
use crate::pane_messages::PaneTells;

pub type Hears = Rc<dyn Fn(&PaneTells)>;

pub struct ElementPanes;

/// The page that is its element.
pub struct ElementPane {
    this: Weak<Self>,
    element: RefCell<Option<Element>>,
    listeners: RefCell<Vec<Listener>>,
    hears: RefCell<Vec<(u64, Hears)>>,
    next_listener: Cell<u64>,
}

const EVENTS: [&str; 9] = [
    "dom-ready",
    "did-navigate",
    "did-navigate-in-page",
    "did-frame-navigate",
    "did-fail-load",
    "did-stop-loading",
    "render-process-gone",
    "close",
    "destroyed",
];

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

fn told(name: &str, event: &JsValue) -> PaneTells {
    let is_main_frame = read(event, "isMainFrame").and_then(|is_main| is_main.as_bool());
    match name {
        "dom-ready" => PaneTells::DomReady,
        "did-navigate" => PaneTells::DidNavigate,
        "did-navigate-in-page" => PaneTells::DidNavigateInPage { is_main_frame },
        "did-frame-navigate" => PaneTells::DidFrameNavigate { is_main_frame },
        "did-fail-load" => {
            let code = read(event, "errorCode").and_then(|code| code.as_f64());
            #[expect(
                clippy::cast_possible_truncation,
                reason = "an error number of the browser"
            )]
            let code = code.map(|code| code as i32);
            PaneTells::DidFailLoad {
                code,
                is_main_frame,
            }
        }
        "did-stop-loading" => PaneTells::DidStopLoading,
        "render-process-gone" => {
            let details = read(event, "details");
            let reason = details.and_then(|details| read(&details, "reason"));
            PaneTells::RenderProcessGone {
                reason: reason.and_then(|reason| reason.as_string()),
            }
        }
        "close" => PaneTells::Close,
        _ => PaneTells::Destroyed,
    }
}

async fn settled(asked: Result<JsValue, JsValue>) -> Result<JsValue, CaughtError> {
    let asked = asked.map_err(|error| caught(&error))?;
    let answer = JsFuture::from(Promise::resolve(&asked)).await;
    answer.map_err(|error| caught(&error))
}

fn as_json(value: &JsValue) -> JsValue {
    // A value that has no JSON is one no page answers with.
    JSON::parse(&value.as_string().unwrap_or_default()).unwrap_or(JsValue::NULL)
}

impl ElementPanes {
    pub fn open_page(&self, _: WebviewSetup, _hears_frames: bool) -> Rc<ElementPane> {
        Rc::new_cyclic(|this| ElementPane {
            this: Weak::clone(this),
            element: RefCell::default(),
            listeners: RefCell::default(),
            hears: RefCell::default(),
            next_listener: Cell::default(),
        })
    }
}

impl Webviews for ElementPanes {
    fn open(&self, setup: WebviewSetup) -> Rc<dyn Webview> {
        self.open_page(setup, false)
    }
}

impl ElementPane {
    /// Calls a method of the element. One that is not there fails, as it does in JavaScript.
    fn call(&self, name: &str, given: &[JsValue]) -> Result<JsValue, JsValue> {
        let element = self.element.borrow().clone();
        let element = element.ok_or(JsValue::NULL)?;
        let method = Reflect::get(&element, &name.into())?;
        let Some(method) = method.dyn_ref::<Function>() else {
            return Err(
                js_sys::TypeError::new(&format!("webview.{name} is not a function")).into(),
            );
        };
        let given: Array = given.iter().collect();
        method.apply(&element, &given)
    }

    fn has(&self, name: &str) -> bool {
        let element = self.element.borrow();
        let method = element.as_ref().and_then(|element| read(element, name));
        method.is_some_and(|method| method.is_function())
    }

    fn tell(&self, name: &str, given: &[JsValue]) {
        // A pane that is closing or has no page yet refuses it, and there is nothing in it to load, scroll or focus.
        let _ = self.call(name, given);
    }

    fn is_so(&self, name: &str) -> bool {
        self.call(name, &[]).is_ok_and(|answer| answer.is_truthy())
    }

    pub fn hear_all(&self, listener: Hears) -> Subscription {
        let id = self.next_listener.get() + 1;
        self.next_listener.set(id);
        self.hears.borrow_mut().push((id, listener));
        let this = Weak::clone(&self.this);
        Subscription::new(move || {
            if let Some(pane) = this.upgrade() {
                pane.hears
                    .borrow_mut()
                    .retain(|(listener, _)| *listener != id);
            }
        })
    }

    pub fn focus_page(&self) {
        self.tell("focus", &[]);
    }

    /// Only a test gives the element this, to see what the app does where the page is one.
    pub fn is_own_window(&self) -> bool {
        self.is_so("isOwnWindow")
    }

    pub fn id(&self) -> Option<i64> {
        let id = self.call("getWebContentsId", &[]).ok()?.as_f64()?;
        #[expect(clippy::cast_possible_truncation, reason = "a small whole number")]
        let id = id as i64;
        Some(id)
    }
}

impl Webview for ElementPane {
    fn load_url(&self, url: &str) -> Answer<()> {
        let asked = self.call("loadURL", &[url.into()]);
        Box::pin(async move { settled(asked).await.map(drop) })
    }

    fn reload(&self) {
        self.tell("reload", &[]);
    }

    fn go_back(&self) {
        self.tell("goBack", &[]);
    }

    fn go_forward(&self) {
        self.tell("goForward", &[]);
    }

    fn can_go_back(&self) -> bool {
        self.is_so("canGoBack")
    }

    fn can_go_forward(&self) -> bool {
        self.is_so("canGoForward")
    }

    fn url(&self) -> Option<String> {
        self.call("getURL", &[]).ok()?.as_string()
    }

    fn web_contents_id(&self) -> Option<i64> {
        self.id()
    }

    fn capture_page(&self) -> Answer<GuestImage> {
        let asked = self.call("capturePage", &[]);
        Box::pin(async move {
            let image = settled(asked).await?;
            let ask = |name: &str| {
                let method =
                    read(&image, name).and_then(|method| method.dyn_into::<Function>().ok());
                method.and_then(|method| method.call0(&image).ok())
            };
            let size = ask("getSize").unwrap_or(JsValue::NULL);
            let length = |name: &str| read(&size, name).and_then(|length| length.as_f64());
            Ok(GuestImage {
                data_url: ask("toDataURL")
                    .and_then(|url| url.as_string())
                    .unwrap_or_default(),
                width: length("width").unwrap_or_default(),
                height: length("height").unwrap_or_default(),
            })
        })
    }

    /// The app draws over the element, so nothing has to stand in for it.
    fn still_picture(&self) -> Answer<Option<String>> {
        Box::pin(ready(Ok(None)))
    }

    fn run_script(&self, script: &str) -> Answer<Value> {
        let asked = self.call("executeJavaScript", &[script.into()]);
        Box::pin(async move {
            let answer = settled(asked).await?;
            let text = JSON::stringify(&answer)
                .ok()
                .and_then(|text| text.as_string());
            Ok(text
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default())
        })
    }

    fn send_wheel(&self, input: WheelInput) {
        let mut event = json!({
            "type": "mouseWheel",
            "x": input.x,
            "y": input.y,
            "deltaX": input.delta_x,
            "deltaY": input.delta_y,
            "canScroll": true,
        });
        if input.shift {
            event["modifiers"] = json!(["shift"]);
        }
        self.tell("sendInputEvent", &[as_json(&event.to_string().into())]);
    }

    /// The original asks whether the element has the method, and shows the zoom without it too.
    fn set_zoom_factor(&self, factor: f64) -> bool {
        !self.has("setZoomFactor") || self.call("setZoomFactor", &[factor.into()]).is_ok()
    }

    fn hear(&self, listener: Rc<dyn Fn(&WebviewEvent)>) -> Subscription {
        self.hear_all(Rc::new(move |told| {
            if let Some(event) = webview_event(told) {
                listener(&event);
            }
        }))
    }

    fn attach(&self, element: &Element) {
        self.element.replace(Some(element.clone()));
        let listen = |name: &'static str| {
            let this = Weak::clone(&self.this);
            Listener::bubble(element, name, move |event| {
                let Some(pane) = this.upgrade() else { return };
                let hears: Vec<_> = pane
                    .hears
                    .borrow()
                    .iter()
                    .map(|(_, hear)| Rc::clone(hear))
                    .collect();
                let told = told(name, &event);
                for hear in hears {
                    hear(&told);
                }
            })
        };
        self.listeners
            .replace(EVENTS.into_iter().map(listen).collect());
    }

    /// The element is placed by its styles. Only a test gives it this, to see what is cut out where the page is a window.
    fn place(&self, place: &PanePlace) {
        if !self.has("placed") {
            return;
        }
        let cuts = place.cuts.iter();
        let cuts = cuts.map(|cut| json!([cut.left, cut.top, cut.width, cut.height]));
        let given = json!({ "isShown": place.is_shown, "cuts": cuts.collect::<Vec<_>>() });
        self.tell("placed", &[as_json(&given.to_string().into())]);
    }

    fn close(&self) {
        self.hears.take();
        self.listeners.take();
    }
}
