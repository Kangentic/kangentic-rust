//! A window starts as the original's does, on every recorded start. `fixtures/record/start.ts` has them.
//!
//! The language belongs to the whole process, so this is a program of its own with one test in it.

#![expect(
    clippy::unwrap_used,
    reason = "a recording that does not read as expected fails its test"
)]

#[path = "../shared/window.rs"]
mod window;

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_i18n::{Locale, set_language};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_app::error_reporting::{
    ErrorReport, ErrorReporting, ErrorService, ServiceOptions,
};
use kangentic_ui_app::index::{IndexPage, WindowParts, WindowRoot, start_window};
use kangentic_ui_kit::link::{Core, FakeCore};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use serde_json::{Value, json};
use window::{Log, Window, hearing_errors};

type Hears = Box<dyn Fn(CaughtError)>;

/// What these windows report is told to nobody.
struct NoErrorService;

impl ErrorService for NoErrorService {
    fn start(&self, _: ServiceOptions) -> Result<(), Box<CaughtError>> {
        Ok(())
    }

    fn capture(&self, _: ErrorReport) {}
}

struct Document {
    has_icon: bool,
    log: Log,
    hears: RefCell<Option<Hears>>,
}

impl Document {
    fn note(&self, line: Value) {
        self.log.borrow_mut().push(line);
    }
}

impl IndexPage for Document {
    fn on_unhandled_rejection(&self, listener: Hears) -> Subscription {
        self.note(json!(["listens", "unhandledrejection"]));
        self.hears.replace(Some(listener));
        Subscription::new(|| {})
    }
    fn has_icon(&self) -> bool {
        self.has_icon
    }
    fn add_icon(&self) {
        // What the icon is, only `BrowserIndexPage` knows.
        self.note(json!(["icon", "link", "icon", "image/svg+xml"]));
    }
    fn set_language(&self, code: &str) {
        self.note(json!(["lang", code]));
    }
}

/// The answer is there at once, so no work waits.
struct AtOnce;

impl Spawn for AtOnce {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        work.now_or_never().unwrap();
    }
}

/// What a promise failed with: an error with this text, or in a list the text itself.
fn caught(reason: &Value) -> CaughtError {
    let name = reason.is_string().then(|| "Error".to_owned());
    let message = reason.as_str().or_else(|| reason[0].as_str());
    CaughtError {
        name,
        message: message.unwrap().to_owned(),
        ..CaughtError::default()
    }
}

/// The root a window draws, as the recording writes it.
fn drawn(window: &Window) -> Value {
    match WindowRoot::of(window) {
        WindowRoot::Main => json!(["draws", "main", {}]),
        WindowRoot::PopOut(descriptor) => json!(["draws", "popOut", { "descriptor": descriptor }]),
        WindowRoot::Warm(kind) => json!(["draws", "warm", { "kind": kind }]),
    }
}

fn starts(start: &Value) -> Vec<Value> {
    set_language(Locale::En);
    let log = Log::default();
    let document = Document {
        has_icon: start["hasIcon"] == true,
        log: Rc::clone(&log),
        hears: RefCell::default(),
    };
    let warm_kind = start["warmKind"].as_str().map(str::to_owned);
    let hash = start["hash"].as_str().unwrap_or_default();
    let window = Rc::new(Window::new(&start["descriptor"], warm_kind, hash));
    if let Some(code) = start["locale"].as_str() {
        let locale = Locale::ALL.iter().find(|locale| locale.code() == code);
        window.start.borrow_mut().locale = *locale.unwrap();
    }
    let failure = start["fails"].as_str().map(|text| caught(&json!(text)));
    let activate = |locale: Locale| {
        document.note(json!(["catalog", locale.code()]));
        let loaded = failure.clone().map_or(Ok(()), Err);
        if loaded.is_ok() {
            set_language(locale);
        }
        std::future::ready(loaded).boxed_local()
    };
    let core = FakeCore::default();
    let reporting = ErrorReporting::new(Rc::new(NoErrorService));
    let failures = RendererFailures::new(String::new);
    let starting = start_window(WindowParts {
        index: &document,
        page: Rc::clone(&window) as _,
        core: Core::new(core.clone()),
        spawn: Rc::new(AtOnce),
        reporting: &reporting,
        failures: &failures,
        activate_locale: &activate,
    });
    let _listening = hearing_errors(&log, || starting.now_or_never().unwrap());
    document.note(drawn(&window));
    for reason in start["reasons"].as_array().into_iter().flatten() {
        document.hears.borrow().as_ref().unwrap()(caught(reason));
    }
    for (channel, told) in core.asked() {
        assert_eq!(channel, "analytics:trackRendererError");
        document.note(json!(["tells", told["message"], told["context"]]));
    }
    set_language(Locale::En);
    log.take()
}

#[test]
fn a_window_starts_as_in_the_original() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "window-start") {
        case.assert_returns(&starts(&case.argument::<Value>(0)));
    }
}
