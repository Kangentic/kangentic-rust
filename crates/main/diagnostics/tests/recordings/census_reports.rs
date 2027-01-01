//! Where a census goes: the app's error reports.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::crash_notice::CrashNoticeHolder;
use kangentic_analytics::analytics::error_reporting::{
    Capture, CaptureLevel, Captured, ErrorReporting, ErrorSink, ReportSurroundings, ReportedApp,
    SdkOptions,
};
use kangentic_analytics::analytics::focus_clock::FocusClock;
use kangentic_analytics::analytics::run_state::{MachineReadings, RunState, Tags};
use kangentic_analytics::analytics::run_uptime::{QuitBy, RunUptime};
use kangentic_analytics::outside::{BoxError, Clock, Platform, SystemFiles};
use kangentic_diagnostics::memory::host_memory_census::{CensusReports, ReportedCensus};
use kangentic_error_reporting::breadcrumbs::Breadcrumb;
use serde_json::{Map, Value};

/// Stands in for the SDK.
#[derive(Default)]
struct Sdk {
    captures: Mutex<Vec<Capture>>,
    contexts: Mutex<Vec<(String, Map<String, Value>)>>,
}

impl ErrorSink for Sdk {
    fn has_destination(&self) -> bool {
        true
    }

    fn start(&self, _options: &SdkOptions) -> Result<(), BoxError> {
        Ok(())
    }

    fn set_user(&self, _client_id: &str) {}

    fn set_context(&self, name: &str, context: Map<String, Value>) {
        self.contexts
            .lock()
            .unwrap()
            .push((name.to_owned(), context));
    }

    fn add_breadcrumb(&self, _crumb: Breadcrumb) {}

    fn capture(&self, capture: Capture) -> Result<(), BoxError> {
        self.captures.lock().unwrap().push(capture);
        Ok(())
    }
}

/// An app that runs and knows nothing of its computer.
struct Quiet;

impl ReportSurroundings for Quiet {
    fn is_shutting_down(&self) -> bool {
        false
    }

    fn descriptor_table(&self) -> Tags {
        Tags::default()
    }

    fn descriptor_kinds(&self) -> Option<Tags> {
        None
    }

    fn project_roots(&self) -> Vec<String> {
        Vec::new()
    }
}

impl MachineReadings for Quiet {
    fn since_wake_bucket(&self, _now: i64) -> String {
        "none".to_owned()
    }

    fn cpu_speed_limit_bucket(&self) -> String {
        "unknown".to_owned()
    }
}

struct Noon;

impl Clock for Noon {
    fn now(&self) -> i64 {
        1_800_000_000_000
    }
}

fn reporting(sdk: &Arc<Sdk>) -> ErrorReporting {
    let clock: Arc<dyn Clock> = Arc::new(Noon);
    let runs = Arc::new(RunUptime::new(
        Arc::new(SystemFiles),
        Box::new(|_, _| Ok(())),
        Box::new(|| QuitBy::User),
    ));
    let focus = Arc::new(FocusClock::default());
    let app = ReportedApp {
        platform: Platform::Windows,
        executable_path: "C:\\Programs\\Kangentic\\Kangentic.exe".to_owned(),
        version: "0.39.0".to_owned(),
        is_packaged: true,
        on_by_default: true,
        home_directory: "C:\\Users\\dev".to_owned(),
        hard_shutdown_deadline_ms: 6000,
        sqlite_busy_report_delay: Duration::from_secs(1),
        folder_patterns: Box::new(|_, _| None),
    };
    let reporting = ErrorReporting::new(
        app,
        Arc::clone(sdk) as Arc<dyn ErrorSink>,
        Arc::new(Quiet),
        Arc::new(RunState::new(focus, runs, Box::new(Quiet))),
        Arc::new(CrashNoticeHolder::new(Arc::clone(&clock))),
        clock,
        tokio::runtime::Handle::current(),
    );
    reporting.init(None, None, None);
    reporting
}

/// The maintainers see a computer that ran out of memory, and why a census could not be taken.
#[tokio::test]
async fn a_census_and_its_failure_reach_the_error_reports() {
    let sdk = Arc::new(Sdk::default());
    let census = ReportedCensus::new(reporting(&sdk));
    let tags = Tags::from([("census".to_owned(), "ok".to_owned())]);
    assert!(census.report(&tags));
    census.keep_on_scope(&tags);
    census.report_failure(&Caught::named("Error", "host timed out"));

    let captures = sdk.captures.lock().unwrap();
    assert_eq!(captures.len(), 2);
    assert!(
        matches!(&captures[0].what, Captured::Message(said) if said == "Host memory census at low commit")
    );
    assert_eq!(
        captures[0].tags.get("census").map(String::as_str),
        Some("ok")
    );
    assert_eq!(
        captures[1].tags.get("stage").map(String::as_str),
        Some("census_request")
    );
    assert!(matches!(captures[1].level, CaptureLevel::Warning));
    let contexts = sdk.contexts.lock().unwrap();
    let kept = contexts
        .iter()
        .find(|(name, _)| name == "host_memory_census")
        .unwrap();
    assert_eq!(kept.1.get("census"), Some(&Value::from("ok")));
}
