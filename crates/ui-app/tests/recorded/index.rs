//! How a window starts. The original starts as it is imported, so no recording can call it. What is expected here
//! is what `src/renderer/index.tsx` says, step by step.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_i18n::Locale;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::PopOutKind;
use kangentic_ui_app::error_reporting::{ErrorReporting, NoErrorService};
use kangentic_ui_app::index::{IndexPage, WindowParts, WindowRoot, start_window};
use kangentic_ui_helpers_board::page::Spawn;
use kangentic_ui_helpers_board::renderer_failure::RendererFailures;
use kangentic_ui_kit::link::{Core, FakeCore};
use kangentic_ui_stores_board::Subscription;
use serde_json::{Value, json};

use crate::errors::Window;

type Hears = Box<dyn Fn(CaughtError)>;

#[derive(Default)]
struct Document {
    has_icon: bool,
    steps: Rc<RefCell<Vec<String>>>,
    hears: RefCell<Option<Hears>>,
}

impl Document {
    fn note(&self, step: &str) {
        self.steps.borrow_mut().push(step.to_owned());
    }
}

impl IndexPage for Document {
    fn on_unhandled_rejection(&self, listener: Hears) -> Subscription {
        self.note("listens");
        self.hears.replace(Some(listener));
        Subscription::new(|| {})
    }
    fn has_icon(&self) -> bool {
        self.has_icon
    }
    fn add_icon(&self) {
        self.note("icon");
    }
    fn set_language(&self, code: &str) {
        self.note(&format!("lang {code}"));
    }
}

/// The answer is there at once, so no work waits.
struct AtOnce;

impl Spawn for AtOnce {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        work.now_or_never().unwrap();
    }
}

/// Starts a window whose catalog loads, or does not.
fn starts(document: &Document, core: Core, loads: bool) {
    let asked = Cell::new(None);
    let steps = Rc::clone(&document.steps);
    let activate = |locale: Locale| {
        steps.borrow_mut().push("catalog".to_owned());
        asked.set(Some(locale));
        let failure = CaughtError {
            message: "gone".to_owned(),
            ..CaughtError::default()
        };
        std::future::ready(if loads { Ok(()) } else { Err(failure) }).boxed_local()
    };
    let reporting = ErrorReporting::new(Rc::new(NoErrorService));
    let failures = RendererFailures::new(String::new);
    let starting = start_window(WindowParts {
        index: document,
        page: Rc::new(Window::new(&Value::Null, None, "")),
        core,
        spawn: Rc::new(AtOnce),
        reporting: &reporting,
        failures: &failures,
        activate_locale: &activate,
    });
    drop(starting.now_or_never().unwrap());
    assert_eq!(asked.get(), Some(Locale::En));
}

#[test]
fn a_window_starts_in_the_order_of_the_original() {
    let document = Document::default();
    starts(&document, Core::new(FakeCore::default()), true);
    assert_eq!(
        *document.steps.borrow(),
        ["listens", "icon", "catalog", "lang en"]
    );

    let named = Document {
        has_icon: true,
        ..Document::default()
    };
    starts(&named, Core::new(FakeCore::default()), false);
    assert_eq!(*named.steps.borrow(), ["listens", "catalog", "lang en"]);
}

#[test]
fn a_promise_that_nobody_waits_for_is_told_without_its_mark() {
    let document = Document::default();
    let fake = FakeCore::default();
    starts(&document, Core::new(fake.clone()), true);
    let hears = document.hears.take().unwrap();
    hears(CaughtError {
        name: Some("Error".to_owned()),
        message: "No such task (kangentic:reported)".to_owned(),
        ..CaughtError::default()
    });
    let context = json!({ "boundary": "unhandled_rejection" });
    let told = json!({ "message": "No such task", "context": context });
    assert_eq!(fake.asked(), [("analytics:trackRendererError", told)]);
}

#[test]
fn a_window_draws_the_root_it_was_opened_for() {
    let stats = json!({ "kind": "stats", "params": {} });
    let of = |descriptor: &Value, warm: Option<&str>, hash: &str| {
        WindowRoot::of(&Window::new(descriptor, warm.map(str::to_owned), hash))
    };
    assert_eq!(of(&Value::Null, None, ""), WindowRoot::Main);
    assert_eq!(
        of(&Value::Null, Some("changes"), ""),
        WindowRoot::Warm(PopOutKind::Changes)
    );
    assert_eq!(of(&Value::Null, Some("no such kind"), ""), WindowRoot::Main);
    let pop_out = WindowRoot::PopOut(serde_json::from_value(stats.clone()).unwrap());
    assert_eq!(of(&stats, None, ""), pop_out);
    assert_eq!(of(&stats, Some("changes"), ""), pop_out);
    assert_eq!(of(&Value::Null, None, "#stats"), pop_out);
}
