//! Fakes for what the crate reaches outside for, with those of kangentic-analytics.
#![allow(dead_code, unused_imports, reason = "each test file uses some of them")]

use std::sync::Mutex;

use kangentic_mobile_bridge_relay::report::{BridgeReport, BridgeReports};
use serde_json::{Value, json};

#[path = "../../../../analytics/tests/common/mod.rs"]
mod fakes;
pub use fakes::*;

/// Keeps reports as the recorder writes them.
#[derive(Default)]
pub struct KeptReports(Mutex<Vec<Value>>);

impl KeptReports {
    pub fn all(&self) -> Vec<Value> {
        self.0.lock().unwrap().clone()
    }
}

impl BridgeReports for KeptReports {
    fn report(&self, report: BridgeReport) {
        let tags: Value = report
            .tags
            .iter()
            .map(|(key, tag)| (*key, tag.as_str()))
            .collect();
        self.0.lock().unwrap().push(json!({
            "name": report.failure.name,
            "cause": report.failure.cause.map(|cause| cause.name),
            "tags": tags,
            "fingerprint": report.fingerprint,
        }));
    }
}
