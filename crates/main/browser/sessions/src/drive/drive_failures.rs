//! What the error reports hear of a call that failed.
//!
//! Most failures are the page's or the agent's, and nobody hears of them. A screenshot that got no picture is
//! ours, unless the system kept the app from drawing or the page was still loading. Then it is counted once a run.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_cdp::{
    CaptureEmulation, CaptureExceedsSurfaceError, CaptureHoldDiagnostics, CaptureHoldOutcome,
    DriveTier, DriverError, HoldSettlement, HostGapMark, ScreenshotNotCompositedError,
};
use kangentic_shared_types::BrowserPaneVisibility;
use serde::Serialize;
use serde_json::Value;
use tokio::runtime::Handle;

use crate::drive::drive_log::capability_name;
use crate::drive::pane_driver::BodyError;
use crate::host::display_server::DisplayServer;
use crate::host::machine_state::WakeClock;
use crate::host::outside::{
    FailureLevel, FailureSource, HandledFailure, HostGap, HostSchedule, Reports,
};
use crate::pane::pop_out::{PopOutOwner, PopOutWindows};
use crate::registry::guests::Guests;
use crate::registry::{BrowserPaneEntry, BrowserSurfaceKind};
use crate::sync::lock;

/// How long a lost screenshot waits for the terminal host to say that the system did not run it. The host can
/// write that only once it runs again.
pub const CAPTURE_HOST_GAP_WAIT: Duration = Duration::from_secs(15);
const CAPTURE_HOST_GAP_POLL: Duration = Duration::from_secs(1);

type Tags = Vec<(&'static str, String)>;

/// Everything a report asks the rest of the app.
#[derive(Clone)]
pub struct FailureSources {
    pub reports: Arc<dyn Reports>,
    pub schedule: Arc<dyn HostSchedule>,
    pub pop_outs: Arc<dyn PopOutWindows>,
    pub wake: Arc<WakeClock>,
    pub display_server: DisplayServer,
}

pub(crate) struct DriveFailures {
    sources: FailureSources,
    guests: Arc<Guests>,
    runtime: Handle,
    counted: Mutex<HashSet<(&'static str, &'static str)>>,
}

/// The word a driver's enum has in the original.
fn word(value: impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(word)) => word,
        _ => String::new(),
    }
}

impl DriveFailures {
    pub fn new(sources: FailureSources, guests: Arc<Guests>, runtime: Handle) -> Self {
        Self {
            sources,
            guests,
            runtime,
            counted: Mutex::default(),
        }
    }

    pub fn attach_failed(&self, capability: DriveTier) {
        self.sources.reports.failure(HandledFailure {
            source: FailureSource::Driver,
            name: "CdpAttachFailedError".to_owned(),
            tags: vec![
                ("capability", capability_name(capability).to_owned()),
                ("kind", "cdp-attach-failed".to_owned()),
            ],
            detail_tags: Vec::new(),
            level: FailureLevel::Error,
        });
    }

    /// Where the page was, in the reports' words.
    fn surface(&self, entry: &BrowserPaneEntry) -> &'static str {
        if entry.kind == BrowserSurfaceKind::Lane {
            return "lane";
        }
        let project = entry
            .project_id
            .as_deref()
            .filter(|project| !project.is_empty());
        let is_popped_out = project.is_some_and(|project| {
            let owner = PopOutOwner {
                project_id: project.to_owned(),
                owner_key: entry.task_id.clone(),
            };
            let window = self.sources.pop_outs.window_for(&owner);
            window.is_some_and(|window| !window.is_destroyed())
        });
        match entry.visibility {
            _ if is_popped_out => "popout",
            BrowserPaneVisibility::Parked => "parked",
            BrowserPaneVisibility::Hidden => "hidden",
            _ => "pane",
        }
    }

    fn count_unavailable(&self, shape: &'static str, surface: &'static str) {
        if lock(&self.counted).insert((shape, surface)) {
            let props = [("shape", shape), ("surface", surface)];
            self.sources
                .reports
                .event("browser_capture_unavailable", &props);
        }
    }

    fn report(
        &self,
        name: &str,
        capability: DriveTier,
        failure_tags: Tags,
        detail_tags: Tags,
        level: FailureLevel,
    ) {
        let mut tags = vec![
            ("capability", capability_name(capability).to_owned()),
            ("kind", "driver-error".to_owned()),
        ];
        tags.extend(failure_tags);
        self.sources.reports.failure(HandledFailure {
            source: FailureSource::Driver,
            name: name.to_owned(),
            tags,
            detail_tags,
            level,
        });
    }

    /// `entry` as it was when the call failed.
    pub fn route(
        self: &Arc<Self>,
        error: &BodyError,
        capability: DriveTier,
        entry: &BrowserPaneEntry,
    ) {
        let BodyError::Driver(error) = error else {
            return;
        };
        match error {
            DriverError::ScreenshotNotComposited(error) => {
                self.route_timeout(error, capability, entry)
            }
            DriverError::CaptureExceedsSurface(error) => {
                let (tags, detail_tags) = refusal_tags(error, self.surface(entry));
                let level = FailureLevel::Warning;
                self.report(
                    "CaptureExceedsSurface",
                    capability,
                    tags,
                    detail_tags,
                    level,
                );
            }
            DriverError::ObserveTierInput(_) => {
                let level = FailureLevel::Error;
                self.report(
                    "ObserveTierInputError",
                    capability,
                    Vec::new(),
                    Vec::new(),
                    level,
                );
            }
            // The page's own failures, and the agent's.
            _ => {}
        }
    }

    fn route_timeout(
        self: &Arc<Self>,
        error: &ScreenshotNotCompositedError,
        capability: DriveTier,
        entry: &BrowserPaneEntry,
    ) {
        let surface = self.surface(entry);
        let schedule = &self.sources.schedule;
        if error.diagnostics.is_cpu_limited() {
            self.count_unavailable("cpu_limited", surface);
            return;
        }
        let needed_a_frame =
            error.diagnostics.hold == CaptureHoldOutcome::Armed || surface == "lane";
        if needed_a_frame && schedule.app_may_be_descheduled() {
            self.count_unavailable("not_scheduled", surface);
            return;
        }
        let lost = LostCapture {
            surface,
            capability,
            tags: self.timeout_tags(&error.diagnostics, surface),
            mark: error.host_gap_mark.clone(),
        };
        let gap = schedule.since(&lost.mark);
        // After what the computer did, because a retry would meet that again. An armed hold whose host side never
        // answered is still reported: that side is our own window, and no page keeps it from drawing.
        let found = &error.diagnostics;
        let is_our_window =
            found.hold == CaptureHoldOutcome::Armed && found.host_hold == HoldSettlement::None;
        if gap != HostGap::Yes && found.is_loading_page() && !is_our_window {
            self.count_unavailable("page_loading", surface);
            return;
        }
        if gap != HostGap::Yes
            && schedule.can_change(&lost.mark)
            && schedule.app_may_be_descheduled()
        {
            let this = Arc::clone(self);
            self.runtime
                .spawn(async move { this.wait_for_gap(lost).await });
        } else {
            self.settle_timeout(lost, gap);
        }
    }

    async fn wait_for_gap(&self, lost: LostCapture) {
        let wait = i64::try_from(CAPTURE_HOST_GAP_WAIT.as_millis()).unwrap_or(i64::MAX);
        let started_at = self.guests.now();
        loop {
            tokio::time::sleep(CAPTURE_HOST_GAP_POLL).await;
            let gap = self.sources.schedule.since(&lost.mark);
            if gap == HostGap::Yes || self.guests.now() - started_at >= wait {
                self.settle_timeout(lost, gap);
                return;
            }
        }
    }

    fn settle_timeout(&self, lost: LostCapture, gap: HostGap) {
        if gap == HostGap::Yes {
            self.count_unavailable("not_scheduled", lost.surface);
            return;
        }
        let detail_tags = vec![("host_gap", gap.as_str().to_owned())];
        let level = FailureLevel::Warning;
        self.report(
            "ScreenshotNotComposited",
            lost.capability,
            lost.tags,
            detail_tags,
            level,
        );
    }

    fn timeout_tags(&self, found: &CaptureHoldDiagnostics, surface: &'static str) -> Tags {
        let since_wake = self.sources.wake.since_wake(self.guests.now());
        vec![
            ("surface", surface.to_owned()),
            ("host_window", word(found.host_state)),
            ("hold", word(found.hold)),
            ("host_hold", word(found.host_hold)),
            ("guest_hold", word(found.guest_hold)),
            ("since_wake", since_wake.as_str().to_owned()),
            (
                "display_server",
                self.sources.display_server.as_str().to_owned(),
            ),
            ("cpu_speed_limit", word(found.cpu_speed_limit)),
            ("document_commits", word(found.document_commits)),
            ("page_loading", word(found.page_loading)),
            ("page_answered", word(found.page_answered)),
        ]
    }
}

struct LostCapture {
    surface: &'static str,
    capability: DriveTier,
    tags: Tags,
    mark: HostGapMark,
}

fn refusal_tags(error: &CaptureExceedsSurfaceError, surface: &'static str) -> (Tags, Tags) {
    let found = &error.diagnostics;
    let is_emulated = match found.emulation {
        CaptureEmulation::On => "yes",
        CaptureEmulation::Off => "no",
        CaptureEmulation::Unknown => "unknown",
    };
    let tags = vec![
        ("surface", surface.to_owned()),
        ("target", word(found.target)),
        (
            "clipped",
            if found.clipped { "yes" } else { "no" }.to_owned(),
        ),
        ("emulated", is_emulated.to_owned()),
        ("widget_size", word(found.widget_source)),
    ];
    let detail_tags = vec![
        ("capture_overshoot", word(found.overshoot)),
        ("capture_replan", word(found.replan)),
    ];
    (tags, detail_tags)
}
