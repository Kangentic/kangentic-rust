//! An unknown site of an artifact reaches the app's own error reports.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_analytics::analytics::crash_notice::CrashNoticeHolder;
use kangentic_analytics::analytics::error_reporting::{
    Capture, ErrorReporting, ErrorSink, ReportSurroundings, ReportedApp, SdkOptions,
};
use kangentic_analytics::analytics::focus_clock::FocusClock;
use kangentic_analytics::analytics::run_state::{MachineReadings, RunState, Tags};
use kangentic_analytics::analytics::run_uptime::{QuitBy, RunUptime};
use kangentic_analytics::outside::{BoxError, Clock, Platform, SystemFiles};
use kangentic_artifacts::artifacts::domain_report::ArtifactDomainReports;
use kangentic_error_reporting::breadcrumbs::Breadcrumb;
use kangentic_shared_types::TaskArtifactSource;
use serde_json::{Map, Value};

/// Stands in for the SDK.
#[derive(Default)]
struct Sdk(Mutex<usize>);

impl ErrorSink for Sdk {
    fn has_destination(&self) -> bool {
        true
    }

    fn start(&self, _options: &SdkOptions) -> Result<(), BoxError> {
        Ok(())
    }

    fn set_user(&self, _client_id: &str) {}

    fn set_context(&self, _name: &str, _context: Map<String, Value>) {}

    fn add_breadcrumb(&self, _crumb: Breadcrumb) {}

    fn capture(&self, _capture: Capture) -> Result<(), BoxError> {
        *self.0.lock().unwrap() += 1;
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
        version: "0.74.0".to_owned(),
        is_packaged: true,
        on_by_default: true,
        home_directory: "C:\\Users\\dev".to_owned(),
        hard_shutdown_deadline_ms: 6000,
        sqlite_busy_report_delay: Duration::from_secs(1),
        folder_patterns: Box::new(|_, _| None),
    };
    ErrorReporting::new(
        app,
        Arc::clone(sdk) as Arc<dyn ErrorSink>,
        Arc::new(Quiet),
        Arc::new(RunState::new(focus, runs, Box::new(Quiet))),
        Arc::new(CrashNoticeHolder::new(Arc::clone(&clock))),
        clock,
        tokio::runtime::Handle::current(),
    )
}

/// Reports that are off send nothing and use up no site's one report.
#[tokio::test]
async fn an_unknown_site_is_sent_once_reporting_is_on() {
    let sdk = Arc::new(Sdk::default());
    let reporting = reporting(&sdk);
    let claimed = Arc::new(Mutex::new(Vec::new()));
    let claims = Arc::clone(&claimed);
    let claim = move |domain: &str| {
        claims.lock().unwrap().push(domain.to_owned());
        true
    };
    let domains = ArtifactDomainReports::new(Arc::new(reporting.clone()), claim);
    let link = ["https://example.org/page"];
    domains.report(link, TaskArtifactSource::Agent);
    assert!(claimed.lock().unwrap().is_empty());
    assert_eq!(*sdk.0.lock().unwrap(), 0);

    reporting.init(None, None, None);
    domains.report(link, TaskArtifactSource::Agent);
    assert_eq!(*claimed.lock().unwrap(), ["example.org"]);
    assert_eq!(*sdk.0.lock().unwrap(), 1);
}
