//! What a window reports of its errors.
//!
//! What goes to the service is compared with the cases of `tests/unit/error-reporting-renderer.test.ts`, because
//! a recording cannot reach the original's service.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_shared_content::error_reporting::data_collection::SENTRY_DATA_COLLECTION;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{RendererErrorContext, RendererErrorContextBoundary};
use kangentic_ui_app::diff_viewer::DiffViewers;
use kangentic_ui_app::diff_viewer::monaco_diff_view_model::{
    AttachedViewModel, DiffEditor, DisposableViewModel, TextPair, read_attached_view_model,
};
use kangentic_ui_app::diff_viewer::monaco_error_funnel::{DiffViewerSnapshot, to_call_site_frames};
use kangentic_ui_app::error_reporting::{
    BoundaryReportTags, ErrorReport, ErrorReporting, ErrorService, ReportTags, ServiceOptions,
    component_names_of, window_kind,
};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::window::Window as _;
use kangentic_ui_utils_board::page::Clock;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use serde_json::{Value, json};

use crate::app_stores::Scene;
use crate::check;
use crate::window::{Log, Window, hearing_errors};

const STACK_HERE: &str = "Error: x\n    at here (own.ts:1:1)";

#[test]
fn a_window_says_which_one_it_is() {
    check("window-kind", |case| {
        window_kind(&Window::new(
            &case.argument(0),
            case.argument(1),
            &case.argument::<String>(2),
        ))
    });
}

#[test]
fn a_component_stack_keeps_only_names() {
    check("component-names", |case| {
        component_names_of(&case.argument::<String>(0))
    });
}

#[test]
fn a_stack_keeps_no_folder() {
    check("call-site-frames", |case| {
        let stack: Value = case.argument(0);
        to_call_site_frames(stack.as_str())
    });
}

#[derive(Default)]
struct Service {
    refuses: bool,
    options: RefCell<Option<ServiceOptions>>,
    reports: RefCell<Vec<ErrorReport>>,
}

impl ErrorService for Service {
    fn start(&self, options: ServiceOptions) -> Result<(), Box<CaughtError>> {
        if self.refuses {
            return Err(Box::new(error("Error", "no service")));
        }
        self.options.replace(Some(options));
        Ok(())
    }
    fn capture(&self, report: ErrorReport) {
        self.reports.borrow_mut().push(report);
    }
}

fn error(name: &str, message: &str) -> CaughtError {
    CaughtError {
        name: Some(name.to_owned()),
        message: message.to_owned(),
        ..CaughtError::default()
    }
}

/// Starts the reports of a window, and gives whether a failure then reaches the service.
fn starts(service: &Rc<Service>, is_on: bool, window: Window) -> bool {
    window.start.borrow_mut().error_reporting = is_on;
    let failures = RendererFailures::new(|| STACK_HERE.to_owned());
    ErrorReporting::new(Rc::clone(service) as _)
        .init_renderer_error_reporting(Rc::new(window), &failures);
    let failure = error("RangeError", "Invalid time value");
    failures.report_renderer_failure("board", "load", &failure, Default::default())
}

#[test]
fn a_failure_reaches_the_service_only_when_reporting_is_on() {
    let main = || Window::new(&Value::Null, None, "");
    let service = Rc::new(Service::default());
    assert!(!starts(&service, false, main()));
    assert!(service.options.borrow().is_none());
    assert!(starts(&service, true, main()));
    let report = &json!(*service.reports.borrow())[0];
    assert_eq!(
        report["error"]["message"],
        "Handled board_load failure: RangeError"
    );
    let tags =
        json!({ "source": "renderer", "area": "board", "op": "load", "error_name": "RangeError" });
    assert_eq!(report["tags"], tags);
    assert_eq!(
        report["fingerprint"],
        json!(["renderer", "board", "load", "RangeError"])
    );

    let refusing = Rc::new(Service {
        refuses: true,
        ..Service::default()
    });
    assert!(!starts(&refusing, true, main()));
}

/// `ArtifactViewerFrame.tsx` hands its report `{ viewer_page: { error_code } }`.
#[test]
fn the_window_sends_the_facts_beside_a_failure() {
    let scene = Scene::new();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    scene.failures.set_sink(Some(Rc::new(move |failure| {
        sink.borrow_mut().push(json!(failure.contexts));
    })));
    let facts = json!({ "viewer_page": { "error_code": -102 } });
    let failure = error("Error", "The artifact viewer page did not load");
    let window = &scene.app.stores.window;
    let contexts = serde_json::from_value(facts.clone()).unwrap();
    window.report_failure_with("artifacts", "viewer_page_load", &failure, contexts);
    window.report_failure("board", "load", &failure);
    assert_eq!(*sent.borrow(), [facts, json!({})]);
}

#[test]
fn every_event_says_which_window_sent_it() {
    let service = Rc::new(Service::default());
    let window = Rc::new(Window::new(
        &Value::Null,
        Some("changes-file".to_owned()),
        "",
    ));
    window.start.borrow_mut().error_reporting = true;
    let failures = RendererFailures::new(String::new);
    ErrorReporting::new(Rc::clone(&service) as _)
        .init_renderer_error_reporting(Rc::clone(&window) as _, &failures);
    let options = service.options.take().unwrap();
    assert_eq!(options.data_collection, SENTRY_DATA_COLLECTION);
    let sent = |mut tags: ReportTags| {
        (options.before_send)(&mut tags);
        json!(tags)
    };
    let own = ReportTags::from([("source".to_owned(), "renderer".to_owned())]);
    assert_eq!(
        sent(own),
        json!({ "source": "renderer", "window_kind": "changes-file" })
    );
    let descriptor = json!({ "kind": "stats", "params": {} });
    window.start.borrow_mut().pop_out = serde_json::from_value(descriptor).unwrap();
    assert_eq!(sent(ReportTags::new()), json!({ "window_kind": "stats" }));
}

#[test]
fn a_caught_render_error_is_sent_without_its_text() {
    let service = Rc::new(Service::default());
    let reporting = ErrorReporting::new(Rc::clone(&service) as _);
    let failure = error("TypeError", "Cannot read 'title' for Fix Acme billing");
    let panel = RendererErrorContext {
        boundary: RendererErrorContextBoundary::Panel,
        panel: Some("agent monitor".to_owned()),
    };
    let stack =
        "\n    at MonitorBody (file:///C:/Users/dev/index.js:12:345)\n    at div (<anonymous>)";
    reporting.report_caught_render_error(&failure, Some(&(&panel).into()), Some(stack), STACK_HERE);
    reporting.report_caught_render_error(&error("Error", "x"), None, None, STACK_HERE);
    let diff = BoundaryReportTags::DIFF;
    reporting.report_caught_render_error(&error("Error", "x"), Some(&diff), None, STACK_HERE);
    let reports = json!(*service.reports.borrow());
    assert_eq!(
        reports[0]["error"]["message"],
        "Handled render failure: TypeError"
    );
    let tags = json!({
        "boundary": "panel", "panel": "agent monitor", "source": "react_boundary", "error_name": "TypeError",
    });
    assert_eq!(reports[0]["tags"], tags);
    let contexts = json!({ "react": { "componentStack": "MonitorBody\ndiv" } });
    assert_eq!(reports[0]["contexts"], contexts);
    assert!(!reports.to_string().contains("Acme"));
    assert_eq!(reports[1]["tags"]["boundary"], "unknown");
    assert_eq!(reports[1]["contexts"], json!({}));
    let tags = json!({ "boundary": "diff", "source": "react_boundary", "error_name": "Error" });
    assert_eq!(reports[2]["tags"], tags);
}

struct SetClock(Cell<i64>);

impl Clock for SetClock {
    fn now(&self) -> i64 {
        self.0.get()
    }
}

/// Writes down each report as the recording does.
struct NotedReports(Log);

impl ErrorService for NotedReports {
    fn start(&self, _: ServiceOptions) -> Result<(), Box<CaughtError>> {
        Ok(())
    }
    fn capture(&self, report: ErrorReport) {
        let report = json!(report);
        let mut contexts = report["contexts"].clone();
        let site: Vec<_> = contexts["call_site"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        contexts["call_site"] = json!(site);
        self.0.borrow_mut().push(json!([
            "reports",
            report["error"]["message"],
            report["tags"],
            contexts
        ]));
    }
}

fn viewers(log: &Log, clock: &Rc<SetClock>) -> DiffViewers {
    let thrown = Rc::clone(log);
    DiffViewers::new(
        ErrorReporting::new(Rc::new(NotedReports(Rc::clone(log)))),
        Rc::clone(clock) as _,
        move |error| thrown.borrow_mut().push(json!(["throws", error.message])),
        || STACK_HERE.to_owned(),
    )
}

#[test]
fn a_viewers_error_goes_where_the_original_sent_it() {
    check("monaco-error-funnel", |case| {
        let log = Log::default();
        let clock = Rc::new(SetClock(Cell::new(1_767_268_800_000)));
        let errors = viewers(&log, &clock).errors;
        let mut open = HashMap::new();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            let text = step[1].as_str().unwrap_or_default().to_owned();
            match step[0].as_str().unwrap() {
                "open" => {
                    let (reader, funnel) = (step[2].clone(), Rc::downgrade(&errors));
                    let read = move || {
                        if let Some(raised) = reader["raises"].as_str() {
                            funnel.upgrade().unwrap().handle(&error("Error", raised));
                        }
                        if let Some(message) = reader["fails"].as_str() {
                            return Err(error("Error", message));
                        }
                        let snapshot: Option<DiffViewerSnapshot> =
                            serde_json::from_value(reader["snapshot"].clone()).unwrap();
                        Ok(snapshot)
                    };
                    open.insert(
                        text,
                        errors.register_diff_viewer_snapshot_reader(Rc::new(read)),
                    );
                }
                "close" => drop(open.remove(&text)),
                "error" => hearing_errors(&log, || errors.handle(&error("Error", &text))),
                "text" => errors.handle(&CaughtError {
                    message: text,
                    ..CaughtError::default()
                }),
                "wait" => clock.0.set(clock.0.get() + step[1].as_i64().unwrap()),
                other => panic!("no step {other}"),
            }
        }
        log.take()
    });
}

struct Comparison {
    name: String,
    log: Log,
}

impl DisposableViewModel for Comparison {
    fn dispose(&self) {
        self.log.borrow_mut().push(json!(["ends", self.name]));
    }
}

type Listeners<Run> = Rc<RefCell<Vec<Run>>>;

#[derive(Default)]
struct Viewer {
    log: Log,
    texts: Cell<Option<TextPair>>,
    attached: RefCell<Option<AttachedViewModel>>,
    changed: Listeners<Rc<dyn Fn()>>,
    disposed: Listeners<Box<dyn FnOnce()>>,
}

impl DiffEditor for Viewer {
    fn attached(&self) -> Option<AttachedViewModel> {
        self.attached.borrow().clone()
    }
    fn texts(&self) -> Option<TextPair> {
        self.texts.get()
    }
    fn on_did_change_model(&self, run: Box<dyn Fn()>) -> Subscription {
        self.changed.borrow_mut().push(run.into());
        let (changed, log) = (Rc::clone(&self.changed), Rc::clone(&self.log));
        Subscription::new(move || {
            log.borrow_mut().push(json!("stops"));
            changed.borrow_mut().clear();
        })
    }
    fn on_did_dispose(&self, run: Box<dyn FnOnce()>) {
        self.disposed.borrow_mut().push(run);
    }
}

#[test]
fn a_comparison_ends_with_its_viewer() {
    check("diff-view-model", |case| {
        let viewer = Rc::new(Viewer::default());
        let editor: Rc<dyn DiffEditor> = Rc::clone(&viewer) as _;
        let clock = Rc::new(SetClock(Cell::default()));
        let shared = viewers(&viewer.log, &clock);
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            match step[0].as_str().unwrap() {
                "created" => shared.created(&editor),
                "attach" => {
                    let pair = |value: &Value| {
                        let id = value.as_u64()?;
                        Some(TextPair(usize::try_from(id).unwrap()))
                    };
                    viewer.texts.set(pair(&step[2]));
                    let attached = step[1].as_str().map(|name| AttachedViewModel {
                        view_model: Rc::new(Comparison {
                            name: name.to_owned(),
                            log: Rc::clone(&viewer.log),
                        }),
                        texts: pair(&step[3]).unwrap(),
                    });
                    viewer.attached.replace(attached);
                    let changed = viewer.changed.borrow().clone();
                    changed.iter().for_each(|run| run());
                }
                "read" => {
                    let read = read_attached_view_model(&*editor);
                    viewer
                        .log
                        .borrow_mut()
                        .push(json!(["reads", read.is_some()]));
                    if let Some(read) = read {
                        read.dispose();
                    }
                }
                "dispose" => viewer.disposed.take().into_iter().for_each(|run| run()),
                other => panic!("no step {other}"),
            }
        }
        viewer.log.take()
    });
}
