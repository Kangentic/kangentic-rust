//! What this crate reports, through the app's own reporters.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::analytics::renderer_classification::RendererClassification;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::{FlagWriter, UsageAnalytics, UsageEvents};
use kangentic_analytics::outside::{SystemClock, SystemFiles};
use kangentic_browser_sessions::app_reports::{AppReports, AppReportsParts};
use kangentic_browser_sessions::outside::{FailureLevel, FailureSource, HandledFailure, Reports};
use serde_json::{Value, json};

/// One line for each thing that would be sent.
#[derive(Default)]
struct Sent(Mutex<Vec<Value>>);

impl Sent {
    fn take(&self) -> Vec<Value> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

impl ErrorReports for Sent {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let line = json!({
            "error": error.error().name,
            "message": error.error().message,
            "tags": details.tags,
            "level": details.level.as_str(),
        });
        self.0.lock().unwrap().push(line);
        true
    }
    fn is_shutting_down(&self) -> bool {
        false
    }
}

impl UsageEvents for Sent {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        self.0.lock().unwrap().push(json!([name, props]));
    }
    fn client_id(&self) -> Option<String> {
        None
    }
}

struct NoFlags;

impl FlagWriter for NoFlags {
    fn write(&self, _path: PathBuf, _text: String) {}
}

fn failure(source: FailureSource, detail: &str) -> HandledFailure {
    HandledFailure {
        source,
        name: "ScreenshotNotComposited".to_owned(),
        tags: vec![("surface", "lane".to_owned())],
        detail_tags: vec![("host_gap", detail.to_owned())],
        level: FailureLevel::Warning,
    }
}

#[test]
fn a_failure_is_sent_once_for_each_part_of_the_app() {
    let sent = Arc::new(Sent::default());
    let pages = Arc::new(RendererClassification::default());
    let events = Arc::clone(&sent) as Arc<dyn UsageEvents>;
    let reports = AppReports::new(AppReportsParts {
        errors: Arc::clone(&sent) as Arc<dyn ErrorReports>,
        events: Arc::clone(&events),
        // Never told its file, so it touches no disk.
        usage: Arc::new(UsageAnalytics::new(
            events,
            Arc::new(SystemClock),
            Arc::new(SystemFiles),
            Box::new(NoFlags),
        )),
        pages: Arc::clone(&pages),
    });

    reports.failure(failure(FailureSource::Driver, "no"));
    reports.failure(failure(FailureSource::Driver, "unknown"));
    let first = sent.take();
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0]["error"], "ScreenshotNotComposited");
    assert_eq!(
        first[0]["message"],
        "Handled browser_driver failure: ScreenshotNotComposited"
    );
    assert_eq!(first[0]["level"], "warning");
    for (tag, value) in [
        ("source", "browser_driver"),
        ("surface", "lane"),
        ("host_gap", "no"),
    ] {
        assert_eq!(first[0]["tags"][tag], value, "{first:?}");
    }
    reports.failure(failure(FailureSource::IdleSweep, "no"));
    assert_eq!(sent.take().len(), 1);

    reports.event(
        "browser_capture_unavailable",
        &[("shape", "cpu_limited"), ("surface", "pane")],
    );
    reports.browser_pane_used();
    assert_eq!(
        sent.take(),
        [
            json!(["browser_capture_unavailable", {"shape": "cpu_limited", "surface": "pane"}]),
            json!(["feature_used", {"feature": "browser_pane"}]),
        ]
    );

    reports.mark_browser_guest(7);
    reports.mark_artifact_viewer(8);
    let name = |id| pages.renderer_name(Some(id), Some("window"));
    assert!(name(7).is_some() && name(8).is_some());
    assert_ne!(name(7), name(8));
}
