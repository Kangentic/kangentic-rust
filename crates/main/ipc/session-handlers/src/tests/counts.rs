//! What the handlers count reaches the app's two counters.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use kangentic_analytics::analytics::client::{Analytics, AnalyticsEnvironment, AppFacts};
use kangentic_analytics::analytics::umami::{PropValue, UmamiProps, UmamiRequest, UsageTransport};
use kangentic_analytics::analytics::usage::{
    AnalyticsFeature, FlagWriter, OnboardingMilestone, UsageAnalytics, UsageEvents,
};
use kangentic_analytics::outside::{Platform, SystemClock, SystemFiles};
use kangentic_ipc_task_lifecycle::projects::project_create::AppUsageCounts;
use serde_json::{Value, json};

use crate::sessions::parts::SessionCounts;
use crate::task_parts::TaskCounts;

/// Keeps what would be sent. Nothing leaves the process.
#[derive(Default)]
struct Sent(Mutex<Vec<UmamiRequest>>);

impl UsageTransport for Sent {
    fn post(&self, request: UmamiRequest) {
        self.0.lock().unwrap().push(request);
    }
}

struct Direct;

impl FlagWriter for Direct {
    fn write(&self, path: PathBuf, text: String) {
        std::fs::write(path, text).unwrap();
    }
}

#[test]
fn a_task_event_a_feature_and_a_milestone_are_each_counted_under_their_name() {
    let folder = tempfile::tempdir().unwrap();
    let sent = Arc::new(Sent::default());
    let analytics = Arc::new(Analytics::new(
        AnalyticsEnvironment {
            telemetry: None,
            umami_url: Some("http://127.0.0.1:1/".to_owned()),
            on_by_default: true,
        },
        Arc::new(SystemClock),
        sent.clone(),
    ));
    analytics.init();
    analytics.set_client_id("id-1");
    analytics.app_ready(AppFacts {
        platform: Platform::Linux,
        arch: "x64".to_owned(),
        chrome_version: None,
        version: "0.74.0".to_owned(),
        locale: "en-US".to_owned(),
    });
    let usage = Arc::new(UsageAnalytics::new(
        analytics.clone() as Arc<dyn UsageEvents>,
        Arc::new(SystemClock),
        Arc::new(SystemFiles),
        Box::new(Direct),
    ));
    usage.init(&folder.path().join("analytics-usage.json"));
    let counts = AppUsageCounts { analytics, usage };

    let props: UmamiProps = [("from".to_owned(), PropValue::from("board"))]
        .into_iter()
        .collect();
    TaskCounts::event(&counts, "task_create", props);
    SessionCounts::feature(&counts, AnalyticsFeature::QuickFind);
    TaskCounts::milestone(&counts, OnboardingMilestone::FirstTask);

    let events: Vec<Value> = sent
        .0
        .lock()
        .unwrap()
        .iter()
        .map(|request| serde_json::from_str::<Value>(&request.body).unwrap()["payload"].clone())
        .collect();
    let of = |name: &str| {
        let found = events.iter().find(|payload| payload["name"] == name);
        found.unwrap_or_else(|| panic!("no {name} in {events:?}"))["data"].clone()
    };
    assert_eq!(of("task_create"), json!({ "from": "board" }));
    assert_eq!(of("feature_used"), json!({ "feature": "quick_find" }));
    assert_eq!(of("onboarding_milestone")["step"], "first_task");
}
