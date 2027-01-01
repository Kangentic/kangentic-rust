//! `leftover-process-reports.ts`: tells the user what a task left running, once for a burst of moves.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_database::Stamps;
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use kangentic_shared_types::{
    LeftoverProcess, LeftoverProcessOutcome, LeftoverProcessPlace, LeftoverProcessReport,
};

use crate::app::{Failure, HANDLER_STEP, MainWindow, Reports};
use crate::cleanup::reap_verdict::is_left_in_worktree;

/// `REPORT_QUIET_MS`
pub const REPORT_QUIET: Duration = Duration::from_millis(400);
/// `REPORT_MAX_WAIT_MS`
pub const REPORT_MAX_WAIT: Duration = Duration::from_millis(8000);
pub const RETAINED_PROCESS_IDS: usize = 500;
const FALLBACK_TASK_TITLE: &str = "Task";

/// Sends a report to who shows it.
pub type ReportSender = Rc<dyn Fn(&LeftoverProcessReport) -> Result<(), Failure>>;

/// Hears of each report that was sent.
pub type ReportListener = Rc<dyn Fn(&LeftoverProcessReport)>;

/// `ReportedIdentity`: the process behind an id of a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportedIdentity {
    pub process: ProcessIdentity,
    pub task_id: String,
    pub project_path: Option<String>,
    pub place: LeftoverProcessPlace,
    pub outcome: LeftoverProcessOutcome,
}

impl ReportedIdentity {
    fn of(entry: &LeftoverEntry, project_path: Option<&str>) -> Self {
        Self {
            process: ProcessIdentity {
                pid: entry.pid,
                start_key: entry.start_key.clone(),
            },
            task_id: entry.task_id.clone(),
            project_path: project_path.map(str::to_owned),
            place: entry.place,
            outcome: entry.outcome,
        }
    }
}

struct PendingReport {
    processes: Vec<LeftoverProcess>,
    send: ReportSender,
    quiet_timer: Option<TimerId>,
    max_timer: TimerId,
}

/// The newest [`RETAINED_PROCESS_IDS`], the oldest first.
struct Newest<Key>(RefCell<IndexMap<Key, ReportedIdentity>>);

impl<Key: std::hash::Hash + Eq> Newest<Key> {
    fn retain(&self, key: Key, identity: ReportedIdentity) {
        let mut identities = self.0.borrow_mut();
        identities.insert(key, identity);
        while identities.len() > RETAINED_PROCESS_IDS {
            identities.shift_remove_index(0);
        }
    }
}

pub struct LeftoverProcessReports {
    timers: Rc<Timers>,
    stamps: Rc<dyn Stamps>,
    reports: Rc<dyn Reports>,
    quiet: Duration,
    max_wait: Duration,
    /// By whether stopping is on.
    pending: RefCell<IndexMap<bool, PendingReport>>,
    identities: Newest<String>,
    unreported_left: Newest<ProcessIdentity>,
    reaps_in_flight: Cell<usize>,
    listener: RefCell<Option<ReportListener>>,
    this: Weak<Self>,
}

/// A reap that goes on. Letting go of it ends it.
#[must_use = "the reap ends when this is let go of"]
pub struct ReapInFlight(Weak<LeftoverProcessReports>);

impl Drop for ReapInFlight {
    fn drop(&mut self) {
        let Some(reports) = self.0.upgrade() else {
            return;
        };
        let left = reports.reaps_in_flight.get() - 1;
        reports.reaps_in_flight.set(left);
        if left == 0 {
            let waiting: Vec<bool> = reports.pending.borrow().keys().copied().collect();
            for stopping_enabled in waiting {
                reports.arm_quiet_timer(stopping_enabled);
            }
        }
    }
}

impl fmt::Debug for ReapInFlight {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ReapInFlight")
            .finish_non_exhaustive()
    }
}

impl LeftoverProcessReports {
    /// `quiet` and `max_wait` are [`REPORT_QUIET`] and [`REPORT_MAX_WAIT`] in the app.
    #[must_use]
    pub fn new(
        timers: Rc<Timers>,
        stamps: Rc<dyn Stamps>,
        reports: Rc<dyn Reports>,
        quiet: Duration,
        max_wait: Duration,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            timers,
            stamps,
            reports,
            quiet,
            max_wait,
            pending: RefCell::default(),
            identities: Newest(RefCell::default()),
            unreported_left: Newest(RefCell::default()),
            reaps_in_flight: Cell::new(0),
            listener: RefCell::default(),
            this: this.clone(),
        })
    }

    /// `beginReap`: no quiet moment sends a report while a reap goes on.
    pub fn begin_reap(&self) -> ReapInFlight {
        self.reaps_in_flight.set(self.reaps_in_flight.get() + 1);
        ReapInFlight(self.this.clone())
    }

    /// `add`: puts the processes in the report that is sent next, through the last `send`.
    pub fn add(
        &self,
        send: ReportSender,
        entries: &[LeftoverEntry],
        task_titles: &HashMap<String, String>,
        stopping_enabled: bool,
        project_path: Option<&str>,
    ) {
        if entries.is_empty() {
            return;
        }
        let processes = entries.iter().map(|entry| {
            let id = self.stamps.new_id();
            self.identities
                .retain(id.clone(), ReportedIdentity::of(entry, project_path));
            let title = task_titles.get(&entry.task_id).map(String::as_str);
            LeftoverProcess {
                id,
                task_id: entry.task_id.clone(),
                task_title: title.unwrap_or(FALLBACK_TASK_TITLE).to_owned(),
                pid: entry.pid.into(),
                label: entry.label.clone(),
                outcome: entry.outcome,
                reason: entry.reason,
                place: entry.place,
            }
        });
        let processes: Vec<_> = processes.collect();
        {
            let mut pending = self.pending.borrow_mut();
            let report = pending
                .entry(stopping_enabled)
                .or_insert_with(|| PendingReport {
                    processes: Vec::new(),
                    send: send.clone(),
                    quiet_timer: None,
                    max_timer: self.later(self.max_wait, move |reports| {
                        reports.flush(stopping_enabled)
                    }),
                });
            report.processes.extend(processes);
            report.send = send;
        }
        self.arm_quiet_timer(stopping_enabled);
    }

    fn later(&self, delay: Duration, work: impl FnOnce(&Self) + 'static) -> TimerId {
        let this = self.this.clone();
        self.timers.after(delay, move || {
            if let Some(reports) = this.upgrade() {
                work(&reports);
            }
        })
    }

    /// `rememberLeft`: what is left in a worktree and no report names.
    pub fn remember_left(&self, entries: &[LeftoverEntry], project_path: &str) {
        for entry in entries {
            if is_left_in_worktree(entry.outcome, entry.place) {
                let identity = ReportedIdentity::of(entry, Some(project_path));
                self.unreported_left
                    .retain(identity.process.clone(), identity);
            }
        }
    }

    fn arm_quiet_timer(&self, stopping_enabled: bool) {
        let mut pending = self.pending.borrow_mut();
        let Some(report) = pending.get_mut(&stopping_enabled) else {
            return;
        };
        if let Some(timer) = report.quiet_timer.take() {
            self.timers.clear(timer);
        }
        report.quiet_timer = Some(self.later(self.quiet, move |reports| {
            if reports.reaps_in_flight.get() == 0 {
                reports.flush(stopping_enabled);
            }
        }));
    }

    /// `setReportListener`
    pub fn set_report_listener(&self, listener: Option<ReportListener>) {
        *self.listener.borrow_mut() = listener;
    }

    /// `resolve`: the process behind an id of a report.
    #[must_use]
    pub fn resolve(&self, process_id: &str) -> Option<ReportedIdentity> {
        self.identities.0.borrow().get(process_id).cloned()
    }

    /// `leftInWorktree`: what a task left in its worktree, reported or not.
    #[must_use]
    pub fn left_in_worktree(&self, project_path: &str, task_id: &str) -> Vec<ProcessIdentity> {
        let reported = self.identities.0.borrow();
        let unreported = self.unreported_left.0.borrow();
        let left = reported
            .values()
            .chain(unreported.values())
            .filter(|identity| {
                identity.task_id == task_id
                    && identity.project_path.as_deref() == Some(project_path)
                    && is_left_in_worktree(identity.outcome, identity.place)
            });
        let left: indexmap::IndexSet<_> = left.map(|identity| identity.process.clone()).collect();
        left.into_iter().collect()
    }

    fn flush(&self, stopping_enabled: bool) {
        let Some(report) = self.pending.borrow_mut().shift_remove(&stopping_enabled) else {
            return;
        };
        if let Some(timer) = report.quiet_timer {
            self.timers.clear(timer);
        }
        self.timers.clear(report.max_timer);
        let outgoing = LeftoverProcessReport {
            id: self.stamps.new_id(),
            stopping_enabled,
            processes: report.processes,
            reported_at: self.stamps.now(),
        };
        if let Err(error) = (report.send)(&outgoing) {
            let tags = [("area", "task_cleanup"), ("step", "leftover_report_send")];
            self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
            tracing::warn!(
                "[TASK-REAP] Could not send the leftover-process report (non-fatal): {error}"
            );
        }
        let listener = self.listener.borrow().clone();
        if let Some(listener) = listener {
            listener(&outgoing);
        }
    }

    /// `publishLeftoverProcesses`: the same, to the main window.
    pub fn publish(
        &self,
        window: &Rc<dyn MainWindow>,
        entries: &[LeftoverEntry],
        task_titles: &HashMap<String, String>,
        stopping_enabled: bool,
        project_path: Option<&str>,
    ) {
        let window = window.clone();
        let send = Rc::new(move |report: &LeftoverProcessReport| window.leftover_processes(report));
        self.add(send, entries, task_titles, stopping_enabled, project_path);
    }
}

impl fmt::Debug for LeftoverProcessReports {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LeftoverProcessReports")
            .finish_non_exhaustive()
    }
}
