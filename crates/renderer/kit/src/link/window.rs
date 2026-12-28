//! The core through the app's window. `crates/app` has the other end.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use js_sys::{ArrayBuffer, Object, Promise, Reflect, Uint8Array};
use kangentic_core_link::{Failure, JoinFrom, TerminalId};
use serde_json::Value;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use super::terminal::Utf8;
use super::{
    Answer, CoreLink, Following, Given, Joined, RawAnswer, RawUpdate, TerminalEnds, TerminalUpdate,
};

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

/// Tells the window's program something that the core has no part in.
///
/// # Errors
/// When the program has no such command, and in a plain browser.
pub async fn tell_window(command: &str, given: &[(&str, Value)]) -> Result<(), Failure> {
    call_window(command, given).await.map(drop)
}

/// Asks the window's program something that the core has no part in.
///
/// # Errors
/// As [`tell_window`], and for an answer of another kind.
pub async fn ask_window<T: serde::de::DeserializeOwned>(
    command: &str,
    given: &[(&str, Value)],
) -> Result<T, Failure> {
    let answer = call_window(command, given).await?;
    let text = js_sys::JSON::stringify(&answer).map_err(|error| failure(&error))?;
    serde_json::from_str(&String::from(text)).map_err(|error| super::unreadable(&error))
}

/// Asks the window's program for the bytes of something, such as a file.
///
/// # Errors
/// As [`tell_window`].
pub async fn ask_window_for_bytes(
    command: &str,
    given: &[(&str, Value)],
) -> Result<Uint8Array, Failure> {
    // Tauri gives a list of numbers where the browser cannot fetch from the program.
    call_window(command, given)
        .await
        .map(|bytes| Uint8Array::new(&bytes))
}

async fn call_window(command: &str, given: &[(&str, Value)]) -> Result<JsValue, Failure> {
    let mut members = Vec::new();
    for (name, value) in given {
        let value = js_sys::JSON::parse(&value.to_string()).map_err(|error| failure(&error))?;
        members.push((*name, value));
    }
    call(command, &members).await
}

/// The window sends a failure as JSON text. Tauri's own refusals are plain text.
fn failure(refused: &JsValue) -> Failure {
    let text = refused
        .as_string()
        .unwrap_or_else(|| format!("{refused:?}"));
    serde_json::from_str(&text).unwrap_or_else(|_| Failure::new("LinkError", text))
}

fn read<T: serde::de::DeserializeOwned>(answer: &JsValue) -> Result<T, Failure> {
    let text = answer.as_string().unwrap_or_default();
    serde_json::from_str(&text).map_err(|error| super::unreadable(&error))
}

impl CoreLink for WindowLink {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        let answer = self.request_raw(name, params);
        Box::pin(async move { answer.await?.read() })
    }

    /// The answer comes as bytes. As text it would be written into a second JSON, read by the browser and copied.
    fn request_raw(&self, name: &'static str, params: Value) -> RawAnswer {
        Box::pin(async move {
            let members = [
                ("name", name.into()),
                ("params", params.to_string().into()),
                ("inBytes", true.into()),
            ];
            let answer = call("core_request", &members).await?;
            Ok(Given::Json(match answer.as_string() {
                // A window that stands in for the app's.
                Some(text) => text.into_bytes(),
                // Tauri gives a list of numbers where the browser cannot fetch from the program.
                None => Uint8Array::new(&answer).to_vec(),
            }))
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

    fn join(&self, terminal: TerminalId, from: JoinFrom, hear: Hear) -> Joined {
        let channel = Channel::new();
        let ends = Rc::new(Ends {
            hear: Cell::new(Some(hear)),
            ..Ends::default()
        });
        let hearing = ends.clone();
        let heard = Closure::<dyn FnMut(JsValue)>::new(move |update: JsValue| {
            if let Some(bytes) = update.dyn_ref::<ArrayBuffer>() {
                return hearing.take_output(&Uint8Array::new(bytes));
            }
            hearing.take(match update.as_string().as_deref() {
                Some("gap") => {
                    hearing.decoder.borrow_mut().forget();
                    TerminalUpdate::Gap
                }
                Some("ended") => TerminalUpdate::Ended,
                _ => TerminalUpdate::Lost,
            });
        });
        channel.set_on_message(&heard);
        // The closure can be running when the page leaves, so it stays. What the page gave it is let go.
        heard.forget();
        let joining = ends.clone();
        spawn_local(async move {
            let terminal = serde_json::to_string(&terminal).ok();
            let number = terminal.and_then(|number| number.parse::<f64>().ok());
            #[expect(
                clippy::cast_precision_loss,
                reason = "a terminal prints far less than 8 PiB"
            )]
            let offset = match from {
                JoinFrom::Oldest => JsValue::NULL,
                JoinFrom::Offset(offset) => (offset as f64).into(),
            };
            let members = [
                ("terminal", number.into()),
                ("offset", offset),
                ("updates", channel.into()),
            ];
            match call("terminal_join", &members).await {
                Ok(number) => {
                    *joining.number.borrow_mut() = Some(number);
                    joining.send();
                }
                Err(error) => tracing::error!(%error, "a terminal could not be joined"),
            }
        });
        Joined::new(ends)
    }
}

type Hear = Box<dyn FnMut(TerminalUpdate)>;

/// What the window is asked, with the text that goes with it.
type Call = (&'static str, Option<String>);

/// A page's end of one terminal. Calls to the window can overtake each other, so what is typed goes one call at a time,
/// and what is typed meanwhile goes together in the next. The note that output is drawn has a line of its own, because
/// no key may wait for its answer.
#[derive(Default)]
struct Ends {
    /// The window's number for it, once it is known.
    number: RefCell<Option<JsValue>>,
    typed: RefCell<String>,
    is_drawn: Cell<bool>,
    has_left: Cell<bool>,
    is_typing: Cell<bool>,
    is_noting: Cell<bool>,
    /// Empty while it is called, and once the page left.
    hear: Cell<Option<Hear>>,
    decoder: RefCell<Utf8>,
}

impl Ends {
    fn take(&self, update: TerminalUpdate) {
        let Some(mut hear) = self.hear.take() else {
            return;
        };
        hear(update);
        if !self.has_left.get() {
            self.hear.set(Some(hear));
        }
    }

    fn take_output(&self, bytes: &Uint8Array) {
        let text = self.decoder.borrow_mut().decode(&bytes.to_vec());
        self.take(TerminalUpdate::Output(text));
    }

    fn send(self: &Rc<Self>) {
        self.send_on(|ends| &ends.is_typing, Self::next_typed);
        self.send_on(|ends| &ends.is_noting, Self::next_drawn);
    }

    fn send_on(
        self: &Rc<Self>,
        is_busy: fn(&Self) -> &Cell<bool>,
        next: fn(&Self) -> Option<Call>,
    ) {
        let number = self.number.borrow().clone();
        let Some(number) = number.filter(|_| !is_busy(self).get()) else {
            return;
        };
        let Some(first) = next(self) else {
            return;
        };
        is_busy(self).set(true);
        let ends = self.clone();
        spawn_local(async move {
            let mut asked = Some(first);
            while let Some((command, text)) = asked {
                let mut members = vec![("number", number.clone())];
                members.extend(text.map(|text| ("text", text.into())));
                match call(command, &members).await {
                    // The output that came while the last was drawn. Other calls have an empty answer.
                    Ok(answer) => {
                        let bytes = Uint8Array::new(&answer);
                        if bytes.length() > 0 {
                            ends.take_output(&bytes);
                        }
                    }
                    Err(error) => {
                        tracing::error!(command, %error, "the window refused a call about a terminal");
                    }
                }
                asked = next(&ends);
            }
            is_busy(&ends).set(false);
            if ends.has_left.get() {
                // The leaving waited for the note that went last.
                ends.send();
            }
        });
    }

    fn next_typed(&self) -> Option<Call> {
        let typed = std::mem::take(&mut *self.typed.borrow_mut());
        if !typed.is_empty() {
            return Some(("terminal_type", Some(typed)));
        }
        if self.has_left.get() && !self.is_noting.get() {
            // There is nothing to send after this.
            return self.number.take().map(|_| ("terminal_leave", None));
        }
        None
    }

    fn next_drawn(&self) -> Option<Call> {
        let is_told = !self.has_left.get() && self.is_drawn.replace(false);
        is_told.then_some(("terminal_drawn", None))
    }
}

impl TerminalEnds for Rc<Ends> {
    fn drawn(&self) {
        self.is_drawn.set(true);
        self.send();
    }

    fn type_text(&self, text: &str) {
        self.typed.borrow_mut().push_str(text);
        self.send();
    }

    fn leave(&self) {
        self.has_left.set(true);
        drop(self.hear.take());
        self.send();
    }
}

fn unfollow(number: JsValue) {
    spawn_local(async move {
        if let Err(error) = call("core_unfollow", &[("number", number)]).await {
            tracing::error!(%error, "a state could not be let go");
        }
    });
}
