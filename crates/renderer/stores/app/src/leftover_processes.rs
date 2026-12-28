//! The programs that ran on after their task ended: `leftover-processes-store.ts`.

use std::collections::HashSet;

use indexmap::IndexMap;
use kangentic_shared_types::{LeftoverProcessReport, LeftoverStopOutcome};

use crate::handle::{handle, state};
use crate::open::LeftoverStopState;
use crate::window::{Answer, Window};
use crate::{ById, Running, Shared};

/// How many reports are kept.
const RETAINED_REPORTS: usize = 20;

/// What the leftover programs need besides [`Window`].
pub trait LeftoverProcessesWindow: Window {
    /// `leftoverProcesses.stop`
    fn stop_leftover_process(&self, process_id: &str) -> Answer<LeftoverStopOutcome>;
    /// `leftoverProcesses.check`: which of these have ended.
    fn check_leftover_processes(&self, process_ids: &[String]) -> Answer<Vec<String>>;
}

state! {
    /// The reports, the oldest first, and what became of the programs they list.
    LeftoverProcessesState,
    /// The parts of [`LeftoverProcessesState`].
    LeftoverProcessesField {
        reports: ById<Shared<LeftoverProcessReport>> = Reports "reports",
        /// The toast that opens each report.
        report_toasts: ById<String> = ReportToasts "reportToasts",
        open_report_id: Option<String> = OpenReportId "openReportId",
        stop_states: ById<LeftoverStopState> = StopStates "stopStates",
    }
}

fn listed_process_ids<'a>(
    reports: impl IntoIterator<Item = &'a Shared<LeftoverProcessReport>>,
) -> HashSet<&'a str> {
    reports
        .into_iter()
        .flat_map(|report| report.processes.iter().map(|process| process.id.as_str()))
        .collect()
}

impl LeftoverProcessesState {
    /// Adds a report as the newest, and gives back the toasts of the reports it pushed out. The one that is
    /// open stays, whatever its age.
    #[must_use = "these toasts open a report that is gone"]
    pub fn add_report(
        &mut self,
        report: LeftoverProcessReport,
        toast_id: Option<String>,
    ) -> Vec<String> {
        let report_id = report.id.clone();
        let mut kept: Vec<String> = self
            .reports
            .keys()
            .filter(|id| **id != report_id)
            .cloned()
            .chain([report_id.clone()])
            .collect();
        kept.drain(..kept.len().saturating_sub(RETAINED_REPORTS));
        if let Some(open) = &self.open_report_id
            && self.reports.contains_key(open)
            && !kept.contains(open)
        {
            kept.insert(0, open.clone());
        }

        let report = Shared::new(report);
        let mut reports = IndexMap::new();
        let mut report_toasts = IndexMap::new();
        for id in &kept {
            let is_new = *id == report_id;
            let kept_report = if is_new {
                Some(&report)
            } else {
                self.reports.get(id)
            };
            reports.extend(kept_report.map(|report| (id.clone(), report.clone())));
            let toast = if is_new {
                toast_id.as_ref()
            } else {
                self.report_toasts.get(id)
            };
            report_toasts.extend(toast.map(|toast| (id.clone(), toast.clone())));
        }
        let evicted_toasts = self
            .report_toasts
            .iter()
            .filter(|(id, _)| !kept.contains(id))
            .map(|(_, toast)| toast.clone())
            .collect();
        let listed = listed_process_ids(reports.values());
        let stop_states = self
            .stop_states
            .iter()
            .filter(|(process_id, _)| listed.contains(process_id.as_str()))
            .map(|(process_id, stop_state)| (process_id.clone(), *stop_state))
            .collect();

        self.stop_states = Shared::new(stop_states);
        self.reports = reports.into();
        self.report_toasts = report_toasts.into();
        evicted_toasts
    }

    pub fn open_report(&mut self, report_id: &str) {
        if self.reports.contains_key(report_id) {
            self.open_report_id = Some(report_id.to_owned());
        }
    }

    pub fn close_report(&mut self) {
        self.open_report_id = None;
    }

    /// Takes the real end of a stop that took too long. Only a row that says it failed changes.
    pub fn settle_stop(&mut self, process_id: &str, outcome: LeftoverStopOutcome) {
        if self.stop_states.get(process_id) == Some(&LeftoverStopState::Failed) {
            self.set_stop_state(process_id, outcome.into());
        }
    }

    /// Forgets a report's toast, which closed.
    pub fn release_toast(&mut self, report_id: &str) {
        if self.report_toasts.contains_key(report_id) {
            self.report_toasts.change(|toasts| {
                toasts.shift_remove(report_id);
            });
        }
    }

    fn set_stop_state(&mut self, process_id: &str, stop_state: LeftoverStopState) {
        self.stop_states.change(|stop_states| {
            stop_states.insert(process_id.to_owned(), stop_state);
        });
    }

    /// Marks the programs that ended by themselves, and leaves a stop that runs or has its answer alone.
    fn mark_ended(&mut self, ended_ids: &[String]) {
        let ended: Vec<&String> = {
            let listed = listed_process_ids(self.reports.values());
            let is_open = |id: &String| {
                matches!(
                    self.stop_states.get(id),
                    None | Some(LeftoverStopState::Failed)
                )
            };
            ended_ids
                .iter()
                .filter(|id| listed.contains(id.as_str()) && is_open(id))
                .collect()
        };
        if !ended.is_empty() {
            self.stop_states.change(|stop_states| {
                stop_states.extend(
                    ended
                        .into_iter()
                        .map(|id| (id.clone(), LeftoverStopState::Ended)),
                );
            });
        }
    }
}

handle! {
    /// The leftover programs, and what can be done with them.
    LeftoverProcesses:
        LeftoverProcessesState, LeftoverProcessesField, LeftoverProcessesWindow, ()
}

impl LeftoverProcesses {
    pub fn stop_process(&self, process_id: &str) -> Running<()> {
        let (this, process_id) = (self.clone(), process_id.to_owned());
        self.start(async move {
            this.set(|state| state.set_stop_state(&process_id, LeftoverStopState::Stopping));
            let stopped = this.window().stop_leftover_process(&process_id).await;
            let outcome = stopped.map_or(LeftoverStopState::Failed, LeftoverStopState::from);
            // Its report may have been pushed out since.
            this.set(|state| {
                if state.stop_states.contains_key(&process_id) {
                    state.set_stop_state(&process_id, outcome);
                }
            });
        })
    }

    /// Asks which of these have ended by themselves. A failed question changes nothing.
    pub fn recheck(&self, process_ids: Vec<String>) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            if process_ids.is_empty() {
                return;
            }
            if let Ok(ended_ids) = this.window().check_leftover_processes(&process_ids).await {
                this.set(|state| state.mark_ended(&ended_ids));
            }
        })
    }
}
