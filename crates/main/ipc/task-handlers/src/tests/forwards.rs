//! What the thin parts hand on to the rest of the app, asked through the traits of this crate.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::FutureExt as _;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    ChokepointReporter, ErrorReports, ReportDetails, ReportLevel,
};
use kangentic_boards_shared::error::BoardError;
use kangentic_monitor::{ManagedSession, MonitorPeekTracker, MonitorSessions, SessionSignal};
use kangentic_pop_out::PREWARM_BUILD_DELAY;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    ActivityReason, ActivityState, PopOutDescriptor, PopOutKind, SessionEvent, SessionUsage,
};
use serde_json::json;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::desk::{Bench, rect};
use super::retrieval_fakes::App;
use crate::metrics_snapshot_timer::SnapshotReports;
use crate::monitor::MonitorPeeks;
use crate::pop_out::PopOutWindows;
use crate::search::SearchIndex;

/// The messages of the pop-out windows go to the app's own manager of them.
#[test]
fn the_app_window_manager_answers_what_the_messages_ask_of_it() {
    let bench = Bench::new();
    let windows: &dyn PopOutWindows = &bench.manager;
    let stats = PopOutDescriptor::Stats {};
    assert!(!windows.has(&stats));
    assert!(!windows.focus(&stats, None));

    let opener = rect(0.0, 0.0, 800.0, 600.0);
    assert!(windows.open(stats.clone(), None, opener).unwrap());
    assert!(windows.has(&stats));
    assert!(windows.focus(&stats, None));
    assert_eq!(windows.list_open_keys().len(), 1);
    let unknown = windows.await_adoption(9999).now_or_never();
    assert!(matches!(unknown, Some(None)));
    windows.close(&stats);
    assert!(!windows.has(&stats));

    // A page that is likely to open a window soon gets one built ahead.
    let bench = Bench::new();
    let windows: &dyn PopOutWindows = &bench.manager;
    windows.set_prewarm_demand(101, PopOutKind::ChangesFile, true);
    bench.passes(PREWARM_BUILD_DELAY);
    assert_eq!(bench.built(), 1);
}

/// Sessions of which each has a screen with its own id on it.
struct Screens(Mutex<Vec<UnboundedSender<SessionSignal>>>);

#[async_trait]
impl MonitorSessions for Screens {
    fn list(&self) -> Vec<ManagedSession> {
        ["s1", "s2"]
            .map(|id| {
                let session = json!({
                    "id": id, "taskId": "t", "projectId": "p", "status": "running",
                    "startedAt": "2026-01-01T00:00:00.000Z", "transient": false,
                });
                serde_json::from_value(session).unwrap()
            })
            .to_vec()
    }

    fn activity(&self, _: &str) -> Option<ActivityState> {
        None
    }

    fn activity_reason(&self, _: &str) -> Option<ActivityReason> {
        None
    }

    fn last_event(&self, _: &str) -> Option<SessionEvent> {
        None
    }

    fn usage(&self, _: &str) -> Option<SessionUsage> {
        None
    }

    async fn output_peek(&self, session_id: &str) -> Result<Vec<String>, BoardError> {
        Ok(vec![format!("screen of {session_id}")])
    }

    fn signals(&self) -> UnboundedReceiver<SessionSignal> {
        let (tell, signals) = unbounded_channel();
        self.0.lock().unwrap().push(tell);
        signals
    }
}

/// `MonitorPeekTracker.subscribe`: a window hears of the sessions it shows, and of no other.
#[tokio::test(start_paused = true)]
async fn a_window_that_shows_one_session_is_sent_its_screen_alone() {
    let (send, mut sent) = unbounded_channel();
    let tracker = MonitorPeekTracker::new(
        Arc::new(Screens(Mutex::default())),
        Box::new(move |peeks| send.send(peeks).unwrap()),
    );
    let windows: &dyn MonitorPeeks = &tracker;
    windows.subscribe(7, Some(HashSet::from(["s2".to_owned()])));
    let peeks = tokio::time::timeout(Duration::from_secs(30), sent.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(peeks.keys().collect::<Vec<_>>(), ["s2"]);
    assert_eq!(peeks["s2"], ["screen of s2"]);
}

#[derive(Default)]
struct Sent(Mutex<Vec<ReportDetails>>);

impl ErrorReports for Sent {
    fn report_handled_error(&self, _: &Caught, details: ReportDetails) -> bool {
        self.0.lock().unwrap().push(details);
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// `metricsSnapshotReporter.report(error, { tags: { stage }, level })`
#[test]
fn a_failed_snapshot_is_reported_with_where_it_failed() {
    let sent = Arc::new(Sent::default());
    let reporter = ChokepointReporter::new("metrics_snapshot", sent.clone());
    let error = CaughtError {
        name: Some("Error".to_owned()),
        message: "no such table".to_owned(),
        ..CaughtError::default()
    };
    let facts = Facts {
        error,
        ..Facts::default()
    };
    SnapshotReports::report(
        &reporter,
        &Caught::new(facts, None),
        "session",
        ReportLevel::Warning,
    );
    let sent = sent.0.lock().unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].tags["stage"], "session");
    assert_eq!(sent[0].level, ReportLevel::Warning);
}

/// What the search screen asks of the index goes to the app's own retrieval service.
#[tokio::test(start_paused = true)]
async fn the_search_screen_asks_the_retrieval_service() {
    let app = App::new(&["a", "b"]);
    let index: &dyn SearchIndex = &*app.service;
    index.prewarm_embed_worker();
    assert_eq!(*app.engine.prewarmed.lock().unwrap(), 1);

    let plan = index.rebuild_plan().await.unwrap();
    assert!(plan.summaries_to_rewrite > 0.0);
    assert_eq!(app.worker.asked("index.rebuildPlan").len(), 1);

    let method = "summary.forTask";
    app.worker.answers(method, Ok(json!("What it did.")));
    let summary = index.task_summary("a", "task").await;
    assert_eq!(summary.as_deref(), Some("What it did."));
    assert_eq!(
        app.worker.asked(method),
        [json!({ "projectId": "a", "taskId": "task" })]
    );
}
