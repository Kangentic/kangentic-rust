//! One log line for each call that drove a page, and a warning when several share one.

use kangentic_browser_driver::DriveTier;
use kangentic_shared_domain::js;

const CONTENTION_DEPTH: usize = 3;
const CONTENTION_WAIT_MS: i64 = 1000;

/// One finished call.
#[derive(Debug, Clone, Copy)]
pub struct DriveRecord<'a> {
    pub capability: DriveTier,
    pub caller_session_id: Option<&'a str>,
    pub handle: &'a str,
    pub guest: u32,
    pub queue_depth_at_entry: usize,
    pub waited_ms: i64,
    pub duration_ms: i64,
    /// `ok`, or the kind of refusal.
    pub outcome: &'a str,
}

/// The setting that lets an agent do this, by the original's name for it.
#[must_use]
pub const fn capability_name(capability: DriveTier) -> &'static str {
    match capability {
        DriveTier::Observe => "observe",
        DriveTier::Interact => "interact",
        DriveTier::Navigate => "navigate",
        DriveTier::Eval => "eval",
    }
}

/// The line, and whether it is a warning. Two calls at once are normal for one agent, three are not.
#[must_use]
pub fn drive_line(record: &DriveRecord<'_>) -> (bool, String) {
    let caller = record
        .caller_session_id
        .filter(|caller| !caller.is_empty())
        .map_or("unattributed", |caller| js::first_units(caller, 8));
    let depth = record.queue_depth_at_entry;
    let line = format!(
        "[browser-drive] cap={} caller={caller} pane={} wc={} depth={depth} waited={}ms dur={}ms outcome={}",
        capability_name(record.capability),
        record.handle,
        record.guest,
        record.waited_ms,
        record.duration_ms,
        record.outcome,
    );
    if depth < CONTENTION_DEPTH && record.waited_ms < CONTENTION_WAIT_MS {
        return (false, line);
    }
    let warning = format!(
        "{line} CONTENTION - {depth} drives are sharing this Browser pane. Concurrent workers should each open \
         their own pane rather than share one."
    );
    (true, warning)
}

pub fn log_drive(record: &DriveRecord<'_>) {
    match drive_line(record) {
        (true, line) => tracing::warn!("{line}"),
        (false, line) => tracing::info!("{line}"),
    }
}
