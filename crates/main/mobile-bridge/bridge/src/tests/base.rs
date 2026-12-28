//! The small parts.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_mobile_bridge_relay::report::{BridgeReport, BridgeReports, Failure};
use kangentic_retrieval_index::calls::{CallError, WorkerFailure};
use kangentic_shared_content::error_reporting::handled_error_copy::ErrorCode;
use serde::Deserialize;

use crate::prompt_options_probe::{GridSize, extract_numbered_options, extract_prompt_options};
use crate::report::{MobileBridgeReporter, caught_error};
use crate::request_spans::{BlockProbe, RequestSpans};
use crate::session::forced_redial_reason::ForcedRedialReason;
use crate::session::subscription_registry::SubscriptionRegistry;
use crate::testing::{ManualClock, PlainFacts, cases};

#[test]
fn numbered_options() {
    for case in cases("numbered-options") {
        case.assert_returns(&extract_numbered_options(&case.argument::<String>(0)));
    }
}

#[derive(Deserialize)]
struct Dimensions {
    cols: usize,
    rows: usize,
}

#[test]
fn prompt_options() {
    for case in cases("prompt-options") {
        let size = case.argument::<Option<Dimensions>>(1).map(|size| GridSize {
            columns: size.cols,
            rows: size.rows,
        });
        case.assert_returns(&extract_prompt_options(&case.argument::<String>(0), size));
    }
}

#[test]
fn forced_redial_descriptions() {
    for case in cases("forced-redial-descriptions") {
        let described: IndexMap<&str, &str> = ForcedRedialReason::ALL
            .iter()
            .map(|reason| (reason.as_str(), reason.description()))
            .collect();
        case.assert_returns(&described);
    }
}

// The names and numbers below are those of `request-spans.test.ts`.

#[test]
fn collects_every_span_of_a_request_in_order_and_forgets_them_once_taken() {
    let spans = RequestSpans::default();
    spans.note("device-1", "req-1", "seed 412 ms, 180k chars".to_owned());
    spans.note("device-2", "req-1", "from two".to_owned());
    spans.note("device-1", "req-1", "transcript 30 ms".to_owned());
    assert_eq!(
        spans.take("device-1", "req-1"),
        ["seed 412 ms, 180k chars", "transcript 30 ms"]
    );
    assert!(spans.take("device-1", "req-1").is_empty());
    assert_eq!(spans.take("device-2", "req-1"), ["from two"]);
}

#[test]
fn evicts_the_oldest_request_once_256_are_held() {
    let spans = RequestSpans::default();
    for index in 0..257 {
        spans.note("device-1", &format!("req-{index}"), format!("span {index}"));
    }
    assert!(spans.take("device-1", "req-0").is_empty());
    assert_eq!(spans.take("device-1", "req-1"), ["span 1"]);
    assert_eq!(spans.take("device-1", "req-256"), ["span 256"]);
}

#[test]
fn one_timer_serves_every_request_until_the_last_one_stops() {
    let (clock, timers) = ManualClock::with_timers();
    let probe = BlockProbe::new(clock.clone(), Rc::clone(&timers));
    let (first, second) = (probe.start(), probe.start());
    clock.advance(&timers, 200);
    assert_eq!(first.stop(), 0);
    assert!(probe.is_ticking());
    assert_eq!(second.stop(), 0);
    assert!(!probe.is_ticking());
    let third = probe.start();
    assert!(probe.is_ticking());
    assert_eq!(third.stop(), 0);
    assert!(!probe.is_ticking());
}

#[test]
fn a_block_from_before_a_request_came_is_not_charged_to_it() {
    let (clock, timers) = ManualClock::with_timers();
    let probe = BlockProbe::new(clock.clone(), Rc::clone(&timers));
    let earlier = probe.start();
    clock.block(300);
    let later = probe.start();
    clock.block(1);
    timers.run_due();
    assert_eq!(earlier.stop(), 281);
    assert_eq!(later.stop(), 1);
}

#[test]
fn a_request_that_stops_before_any_tick_is_charged_from_its_arrival() {
    let (clock, timers) = ManualClock::with_timers();
    let probe = BlockProbe::new(clock.clone(), timers);
    let earlier = probe.start();
    clock.block(300);
    let later = probe.start();
    clock.block(5);
    assert_eq!(later.stop(), 5);
    assert_eq!(earlier.stop(), 285);
    assert!(!probe.is_ticking());
}

#[test]
fn a_request_is_watched_for_two_minutes() {
    let (clock, timers) = ManualClock::with_timers();
    let probe = BlockProbe::new(clock.clone(), Rc::clone(&timers));
    let expiring = probe.start();
    clock.advance(&timers, 60_000);
    let newer = probe.start();
    clock.advance(&timers, 60_000);
    assert_eq!(expiring.stop(), 0);
    assert!(probe.is_ticking());
    let _never_stopped = newer;
    clock.advance(&timers, 60_000);
    assert!(!probe.is_ticking());
}

/// A registry that writes each change and each teardown down.
fn registry() -> (Rc<SubscriptionRegistry>, Rc<RefCell<Vec<String>>>) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let changes = Rc::clone(&log);
    let on_changed = Box::new(move || changes.borrow_mut().push("changed".to_owned()));
    (Rc::new(SubscriptionRegistry::new(Some(on_changed))), log)
}

fn ends(log: &Rc<RefCell<Vec<String>>>, name: &str) -> impl FnOnce() + use<> {
    let (log, name) = (Rc::clone(log), name.to_owned());
    move || log.borrow_mut().push(name)
}

#[test]
fn a_key_holds_one_subscription() {
    let (registry, log) = registry();
    registry.set("stream:a", ends(&log, "a1"));
    registry.set("board:b", ends(&log, "b"));
    registry.set("stream:a", ends(&log, "a2"));
    assert_eq!(registry.keys(), ["board:b", "stream:a"]);
    assert_eq!(
        *log.borrow(),
        ["changed", "changed", "a1", "changed", "changed"]
    );
    log.borrow_mut().clear();
    registry.remove("ghost");
    assert!(log.borrow().is_empty());
    registry.dispose();
    registry.dispose();
    assert_eq!(*log.borrow(), ["b", "a2", "changed"]);
    assert!(!registry.has("board:b"));
}

#[test]
fn a_teardown_may_come_back_to_the_registry() {
    let (registry, _log) = registry();
    let inner = Rc::clone(&registry);
    registry.set("a", move || inner.set("b", || {}));
    registry.dispose();
    assert_eq!(registry.keys(), ["b"]);
}

#[derive(Default)]
struct Sent(Mutex<Vec<(Option<String>, Vec<String>)>>);

impl ErrorReports for Sent {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let tags = details
            .tags
            .iter()
            .map(|(name, value)| format!("{name}={value}"));
        let sent = (error.error().name.clone(), tags.collect());
        self.0.lock().unwrap().push(sent);
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

#[test]
fn a_failure_is_reported_once_under_the_bridges_name() {
    let sent = Arc::new(Sent::default());
    let reporter = MobileBridgeReporter::new(sent.clone());
    for stage in ["roster_load", "roster_load", "dispatch"] {
        reporter.report(BridgeReport::at(
            stage,
            Failure::named("TypeError", "secret text"),
        ));
    }
    reporter.report(BridgeReport::at(
        "dispatch",
        Failure::named("RefusalError", "no"),
    ));
    let sent = sent.0.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert!(
        sent.iter()
            .all(|(_, tags)| tags.contains(&"source=mobile_bridge".to_owned()))
    );
    assert!(sent[1].1.contains(&"stage=dispatch".to_owned()));
}

/// The names are those of `retrieval-client.ts`.
#[test]
fn a_failure_of_the_search_worker_has_the_name_and_the_code_of_its_error() {
    let named = |error: &CallError| {
        let caught = caught_error(error, &PlainFacts);
        let error = caught.error();
        let code = error.code.as_ref().map(|code| match code {
            ErrorCode::Text(code) => code.clone(),
            other => panic!("a worker gives no {other:?}"),
        });
        (error.name.clone().unwrap(), error.message.clone(), code)
    };
    let text = str::to_owned;
    let unavailable = CallError::Unavailable(text("no worker"));
    assert_eq!(
        named(&unavailable),
        (text("RetrievalUnavailableError"), text("no worker"), None)
    );
    let mut failure = WorkerFailure {
        message: text("busy"),
        name: Some(text("SqliteError")),
        code: Some(text("SQLITE_BUSY")),
    };
    let failed = named(&CallError::Failed(failure.clone()));
    assert_eq!(
        failed,
        (text("SqliteError"), text("busy"), Some(text("SQLITE_BUSY")))
    );
    failure.name = None;
    assert_eq!(named(&CallError::Failed(failure)).0, "Error");
}
