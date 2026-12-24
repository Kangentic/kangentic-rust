//! What this crate tells the usage and error reports, and what it asks about the terminal host.
//!
//! Other crates own both. [`AppReports`](crate::app_reports::AppReports) is the first.

use kangentic_browser_driver::HostGapMark;

use crate::guest_stores::GuestId;

/// Which part of the app reports a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FailureSource {
    Driver,
    DesignBrowser,
    IdleSweep,
    PasskeyGuard,
}

impl FailureSource {
    pub const ALL: [Self; 4] = [
        Self::Driver,
        Self::DesignBrowser,
        Self::IdleSweep,
        Self::PasskeyGuard,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Driver => "browser_driver",
            Self::DesignBrowser => "design_browser",
            Self::IdleSweep => "idle_browser_sweep",
            Self::PasskeyGuard => "browser_passkey_guard",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureLevel {
    /// The app recovered, or nothing showed.
    Warning,
    Error,
}

/// A failure the app handled, for the error reports. It holds fixed words only, never the error's own text,
/// which can carry what the user wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandledFailure {
    pub source: FailureSource,
    /// The name of the error, such as `CdpAttachFailedError`.
    pub name: String,
    /// They tell one failure from another: the same ones are sent once a run.
    pub tags: Vec<(&'static str, String)>,
    /// They describe this one time only.
    pub detail_tags: Vec<(&'static str, String)>,
    pub level: FailureLevel,
}

/// The usage and error reports. The port sends nothing, whatever is behind this.
pub trait Reports: Send + Sync {
    /// The receiver leaves out what is no defect, and sends the same one once a run.
    fn failure(&self, failure: HandledFailure);
    fn event(&self, name: &'static str, props: &[(&'static str, &'static str)]);
    /// Somebody opened a page.
    fn browser_pane_used(&self);
    /// A crash of this page is a browser page's, not the app's.
    fn mark_browser_guest(&self, guest: GuestId);
    fn mark_artifact_viewer(&self, guest: GuestId);
}

/// Whether the system ran the terminal host while something waited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostGap {
    /// The host wrote that it was not run.
    Yes,
    No,
    /// There is no host to ask, or it started again since.
    Unknown,
}

impl HostGap {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::Unknown => "unknown",
        }
    }
}

/// `hostSchedulingGap` and `appMayBeDescheduled`.
pub trait HostSchedule: Send + Sync {
    /// Where the host's log stands now.
    fn mark(&self) -> HostGapMark;
    /// Whether the mark was made with a host to read. Without one no later line can change the answer.
    fn can_change(&self, mark: &HostGapMark) -> bool;
    fn since(&self, mark: &HostGapMark) -> HostGap;
    /// The app is in the background on a Mac that may stop running it.
    fn app_may_be_descheduled(&self) -> bool;
}
