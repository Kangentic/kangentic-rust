//! What the page writes to its console, and the errors nobody caught in it. The core keeps both, in its log and in a file
//! for each crash.
//!
//! In the original the main process hears the console of a page from the browser, and the preload script listens for the
//! errors. Here the page sends its own lines. It sends them past `first_link.rs`, because a page that fails before its
//! board is there has to say so too.

use std::fmt::{Debug, Write as _};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use js_sys::{Date, Error, Object, Promise, Reflect};
use kangentic_artifact_viewer::bridge::crash::{
    Thrown, WindowError, WindowNow, unhandled_rejection, window_error, window_versions,
};
use kangentic_artifact_viewer::bridge::messages::own::CrashReport;
use kangentic_core_link::Request;
use kangentic_shared_types::{CrashRecord, Number, SeenByCore};
use tracing::field::{Field, Visit};
#[cfg(not(feature = "devtools"))]
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};
#[cfg(feature = "devtools")]
use tracing_subscriber::{Layer as _, filter::filter_fn};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::console;

use crate::dev::IS_DEV;
use crate::page_logged::{PageLogged, give_seen_by_core, give_window_kind};
use crate::screen::place_again::page_has_panicked;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = invoke, catch)]
    fn invoke(command: &str, arguments: &JsValue) -> Result<Promise, JsValue>;

    /// `String(value)`. It throws for a few objects.
    #[wasm_bindgen(js_name = String, catch)]
    fn text_of(value: &JsValue) -> Result<String, JsValue>;
}

/// The panic has sent its record. The browser reports it once more, as an instruction that cannot be run, and what still runs
/// in the page fails after it. The window loads the page again.
static HAS_PANICKED: AtomicBool = AtomicBool::new(false);

/// What this window is for. Known once the page has started its reports.
static WINDOW_KIND: OnceLock<String> = OnceLock::new();

/// Every record from now on says what this window is for.
pub fn say_window_kind(kind: &str) {
    // A window stays what it is.
    let _ = WINDOW_KIND.set(kind.to_owned());
}

/// Sends it and waits for nothing. In a plain browser there is nobody to send it to.
fn send<R: Request>(message: &R) {
    if let Ok(params) = serde_json::to_string(message) {
        say("core_request", &[("name", R::NAME), ("params", &params)]);
    }
}

/// Calls a command of the window's program.
fn say(command: &str, members: &[(&str, &str)]) {
    let arguments = Object::new();
    for &(name, value) in members {
        // Fails only on a frozen object, and this one is new.
        let _ = Reflect::set(&arguments, &name.into(), &value.into());
    }
    if let Ok(sent) = invoke(command, &arguments) {
        // A refused promise that nobody takes would be reported as an error of the page, and sent again.
        spawn_local(async move { drop(JsFuture::from(sent).await) });
    }
}

fn member(of: &JsValue, name: &str) -> JsValue {
    // Fails on a value that is no object, and then there is no such member.
    Reflect::get(of, &name.into()).unwrap_or(JsValue::UNDEFINED)
}

fn thrown(value: &JsValue) -> Thrown {
    if value.is_null() {
        return Thrown::Null;
    }
    if value.is_undefined() {
        return Thrown::Undefined;
    }
    let stack = member(value, "stack").as_string();
    match value.dyn_ref::<Error>() {
        Some(error) => Thrown::Error {
            name: error.name().into(),
            message: error.message().into(),
            stack,
        },
        None => Thrown::Other {
            text: text_of(value).unwrap_or_default(),
            stack: stack.filter(|_| value.is_object()),
        },
    }
}

fn now() -> WindowNow {
    let href = web_sys::window().map(|window| member(&member(&window, "location"), "href"));
    WindowNow {
        time: Date::new_0().to_iso_string().into(),
        href: href.and_then(|href| href.as_string()).unwrap_or_default(),
        versions: window_versions(None, None, None),
    }
}

fn report_of(mut record: CrashRecord) -> CrashReport {
    if let Some(kind) = WINDOW_KIND.get() {
        give_window_kind(&mut record, kind);
    }
    CrashReport { record }
}

fn report(record: CrashRecord) {
    send(&report_of(record));
}

fn listen(name: &str, hear: impl Fn(JsValue) + 'static) {
    let hear = Closure::<dyn Fn(JsValue)>::new(hear);
    if let Some(window) = web_sys::window() {
        // It fails for no event of the browser.
        let _ = window.add_event_listener_with_callback(name, hear.as_ref().unchecked_ref());
    }
    // It listens as long as the page lives.
    hear.forget();
}

/// Call it before anything else of the page runs.
pub fn install() {
    #[cfg(not(feature = "devtools"))]
    // Fails when something writes the lines already.
    let _ = tracing::subscriber::set_global_default(PageLog);
    // It sets the page's subscriber, because the tools hear each component that is drawn.
    #[cfg(feature = "devtools")]
    kangentic_devtools_screens::preload::install_devtools_preload_hooks(
        PageLog.with_filter(filter_fn(PageLog::writes)),
    );
    hear_panics();
    listen("error", |event| {
        if HAS_PANICKED.load(Ordering::Relaxed) {
            return;
        }
        let number = |name| Number::new(member(&event, name).as_f64().unwrap_or_default());
        let failed = WindowError {
            message: member(&event, "message").as_string(),
            filename: member(&event, "filename").as_string(),
            line: number("lineno"),
            column: number("colno"),
        };
        report(window_error(
            &failed,
            &thrown(&member(&event, "error")),
            now(),
        ));
    });
    listen("unhandledrejection", |event| {
        if HAS_PANICKED.load(Ordering::Relaxed) {
            return;
        }
        let reason = member(&event, "reason");
        let mut record = unhandled_rejection(&thrown(&reason), now());
        if member(&reason, SeenByCore::MEMBER).is_truthy() {
            give_seen_by_core(&mut record);
        }
        report(record);
    });
}

/// Tells the window and the core of the page's panic. A page with live updates calls it again when it draws, because Dioxus
/// sets a hook of its own there as it starts.
pub fn hear_panics() {
    std::panic::set_hook(Box::new(|panic| {
        let text = panic.to_string();
        console::error_1(&text.as_str().into());
        // Each part of the page that runs into the first one panics too.
        if HAS_PANICKED.swap(true, Ordering::Relaxed) {
            return;
        }
        page_has_panicked();
        let error = Thrown::Error {
            name: "Error".to_owned(),
            message: text,
            stack: member(&Error::new(""), "stack").as_string(),
        };
        let place = panic.location();
        let event = WindowError {
            message: None,
            filename: place.map(|place| place.file().to_owned()),
            line: place.map_or(Number::ZERO, |place| place.line().into()),
            column: place.map_or(Number::ZERO, |place| place.column().into()),
        };
        let record = window_error(&event, &error, now());
        if let Ok(report) = serde_json::to_string(&report_of(record)) {
            say("page_panicked", &[("report", &report)]);
        }
    }));
}

/// Writes each event to the console, and sends the core what its log has a place for.
struct PageLog;

impl PageLog {
    fn writes(metadata: &Metadata<'_>) -> bool {
        let least = if IS_DEV { Level::DEBUG } else { Level::INFO };
        metadata.is_event() && *metadata.level() <= least
    }

    fn write(event: &Event<'_>) {
        let mut line = Line::default();
        event.record(&mut line);
        let text = line.0;
        let shown = JsValue::from_str(&text);
        // The browser's words for the levels.
        let level = match *event.metadata().level() {
            Level::ERROR => {
                console::error_1(&shown);
                "error"
            }
            Level::WARN => {
                console::warn_1(&shown);
                "warning"
            }
            Level::INFO => {
                console::info_1(&shown);
                "info"
            }
            // Only a build for developers writes these. The core keeps them only with the setting for it.
            _ => {
                console::debug_1(&shown);
                "debug"
            }
        };
        send(&PageLogged {
            level: level.to_owned(),
            text,
        });
    }
}

/// Beside the layer that hears the components. It leaves the spans to that one.
#[cfg(feature = "devtools")]
impl<S: Subscriber> tracing_subscriber::Layer<S> for PageLog {
    fn on_event(&self, event: &Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        Self::write(event);
    }
}

#[cfg(not(feature = "devtools"))]
impl Subscriber for PageLog {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        Self::writes(metadata)
    }

    fn event(&self, event: &Event<'_>) {
        Self::write(event);
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        // No span is enabled, so nobody asks for one.
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

/// The message, and after it each field as `name=value`.
#[derive(Default)]
struct Line(String);

impl Visit for Line {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.add(field, value);
    }

    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.add(field, &format!("{value:?}"));
    }
}

impl Line {
    fn add(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            let fields = std::mem::replace(&mut self.0, value.to_owned());
            self.0.push_str(&fields);
            return;
        }
        // Writing to a text cannot fail.
        let _ = write!(self.0, " {}={value}", field.name());
    }
}
