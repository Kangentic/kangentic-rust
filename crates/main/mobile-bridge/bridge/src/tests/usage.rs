//! What the usage statistics get of the phone link.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use kangentic_analytics::analytics::client::{Analytics, AnalyticsEnvironment, AppFacts};
use kangentic_analytics::analytics::umami::{UmamiProps, UmamiRequest, UsageTransport};
use kangentic_analytics::analytics::usage::{FlagWriter, UsageAnalytics, UsageEvents};
use kangentic_analytics::outside::Platform;
use serde_json::{Value, json};

use crate::service::{BridgeUsage, DesktopUsage};
use crate::session::forced_redial_reason::ForcedRedialReason;
use crate::testing::{FixedDate, MemoryDisk};

/// What would go to the server.
#[derive(Default)]
struct Sent(Mutex<Vec<UmamiRequest>>);

impl UsageTransport for Sent {
    fn post(&self, request: UmamiRequest) {
        self.0.lock().unwrap().push(request);
    }
}

#[derive(Default)]
struct Features(Mutex<Vec<Value>>);

impl UsageEvents for Features {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        self.0.lock().unwrap().push(json!([name, props]));
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

/// No flags file is read here, so nothing is written.
struct NoFlags;

impl FlagWriter for NoFlags {
    fn write(&self, path: PathBuf, _text: String) {
        panic!("wrote {}", path.display());
    }
}

#[test]
fn a_phone_that_connects_and_a_forced_redial_are_counted() {
    let sent = Arc::new(Sent::default());
    let analytics = Arc::new(Analytics::new(
        AnalyticsEnvironment {
            telemetry: None,
            umami_url: Some("http://127.0.0.1:1/".to_owned()),
            on_by_default: true,
        },
        FixedDate::now(),
        sent.clone(),
    ));
    analytics.init();
    analytics.set_client_id("id");
    analytics.app_ready(AppFacts {
        platform: Platform::Windows,
        arch: "x64".to_owned(),
        chrome_version: None,
        version: "0.74.0".to_owned(),
        locale: "en-US".to_owned(),
    });
    let features = Arc::new(Features::default());
    let usage = DesktopUsage {
        usage: Arc::new(UsageAnalytics::new(
            features.clone(),
            FixedDate::now(),
            MemoryDisk::with(&Default::default()),
            Box::new(NoFlags),
        )),
        analytics,
    };

    usage.bridge_used();
    assert_eq!(
        *features.0.lock().unwrap(),
        [json!(["feature_used", { "feature": "mobile_bridge" }])]
    );

    for reason in ForcedRedialReason::ALL {
        usage.forced_redial(reason);
    }
    let events: Vec<Value> = sent
        .0
        .lock()
        .unwrap()
        .iter()
        .map(|request| serde_json::from_str::<Value>(&request.body).unwrap()["payload"].clone())
        .filter(|payload| payload.get("name").is_some())
        .map(|payload| json!([payload["name"], payload["data"]]))
        .collect();
    let redial = |reason: &str| json!(["mobile_bridge_forced_redial", { "reason": reason }]);
    assert_eq!(
        events,
        [
            redial("paired-silent"),
            redial("parked-stale"),
            redial("parked-ping-silent")
        ]
    );
}
