//! What the app says about programs that ran on after their task ended: `lib/leftover-processes.ts`.

use std::collections::HashSet;
use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};
use jiff::tz::TimeZone;
use kangentic_i18n::{Message, msg, t};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    LeftoverKeptReason, LeftoverProcess, LeftoverProcessOutcome, LeftoverProcessPlace,
    LeftoverProcessReport,
};
use kangentic_ui_stores::leftover_processes::LeftoverProcessesState;
use kangentic_ui_stores::open::LeftoverStopState;
use kangentic_ui_stores::window::ToastVariant;
use regex::Regex;
use serde::Serialize;

use crate::format::datetime::LocalTime;
use crate::ipc_error::pattern;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeftoverToast {
    pub title: String,
    pub message: String,
    pub variant: ToastVariant,
    /// It stays until the user closes it.
    pub sticky: bool,
    /// The report's time, for a toast that shows how old it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
}

/// What a report is about.
enum Source<'a> {
    Task(&'a str),
    Tasks(usize),
}

fn source_of(processes: &[LeftoverProcess]) -> Source<'_> {
    let task_ids: HashSet<&str> = processes
        .iter()
        .map(|entry| entry.task_id.as_str())
        .collect();
    match processes {
        [first, ..] if task_ids.len() == 1 => Source::Task(&first.task_title),
        _ => Source::Tasks(task_ids.len()),
    }
}

fn left_running_message(source: &Source<'_>, process_count: usize) -> String {
    match *source {
        Source::Task(task_title) => t!(
            "{processCount, plural, one {\"{taskTitle}\" left # process running.} other {\"{taskTitle}\" left # processes running.}}",
            processCount = process_count,
            taskTitle = task_title
        ),
        Source::Tasks(task_count) => t!(
            "{processCount, plural, one {{taskCount, plural, other {# tasks}} left # process running.} other {{taskCount, plural, other {# tasks}} left # processes running.}}",
            processCount = process_count,
            taskCount = task_count
        ),
    }
}

fn all_stopped_message(source: &Source<'_>, stopped_count: usize) -> String {
    match *source {
        Source::Task(task_title) => t!(
            "{stoppedCount, plural, one {Stopped # leftover process from \"{taskTitle}\".} other {Stopped # leftover processes from \"{taskTitle}\".}}",
            stoppedCount = stopped_count,
            taskTitle = task_title
        ),
        Source::Tasks(task_count) => t!(
            "{stoppedCount, plural, one {Stopped # leftover process from {taskCount, plural, other {# tasks}}.} other {Stopped # leftover processes from {taskCount, plural, other {# tasks}}.}}",
            stoppedCount = stopped_count,
            taskCount = task_count
        ),
    }
}

fn failed_message(source: &Source<'_>, failed_count: usize, kept_count: usize) -> String {
    match *source {
        Source::Task(task_title) if kept_count == 0 => t!(
            "{failedCount, plural, one {Couldn't stop # process from \"{taskTitle}\".} other {Couldn't stop # processes from \"{taskTitle}\".}}",
            failedCount = failed_count,
            taskTitle = task_title
        ),
        Source::Task(task_title) => t!(
            "{failedCount, plural, one {Couldn't stop # process from \"{taskTitle}\", and {keptCount, plural, one {# more is still running.} other {# more are still running.}}} other {Couldn't stop # processes from \"{taskTitle}\", and {keptCount, plural, one {# more is still running.} other {# more are still running.}}}}",
            failedCount = failed_count,
            taskTitle = task_title,
            keptCount = kept_count
        ),
        Source::Tasks(task_count) if kept_count == 0 => t!(
            "{failedCount, plural, one {Couldn't stop # process from {taskCount, plural, other {# tasks}}.} other {Couldn't stop # processes from {taskCount, plural, other {# tasks}}.}}",
            failedCount = failed_count,
            taskCount = task_count
        ),
        Source::Tasks(task_count) => t!(
            "{failedCount, plural, one {Couldn't stop # process from {taskCount, plural, other {# tasks}}, and {keptCount, plural, one {# more is still running.} other {# more are still running.}}} other {Couldn't stop # processes from {taskCount, plural, other {# tasks}}, and {keptCount, plural, one {# more is still running.} other {# more are still running.}}}}",
            failedCount = failed_count,
            taskCount = task_count,
            keptCount = kept_count
        ),
    }
}

fn still_running_message(source: &Source<'_>, kept_count: usize) -> String {
    match *source {
        Source::Task(task_title) => t!(
            "{keptCount, plural, one {# process from \"{taskTitle}\" is still running.} other {# processes from \"{taskTitle}\" are still running.}}",
            keptCount = kept_count,
            taskTitle = task_title
        ),
        Source::Tasks(task_count) => t!(
            "{keptCount, plural, one {# process from {taskCount, plural, other {# tasks}} is still running.} other {# processes from {taskCount, plural, other {# tasks}} are still running.}}",
            keptCount = kept_count,
            taskCount = task_count
        ),
    }
}

/// The toast for a new report. `None` when nothing was left running.
#[must_use]
pub fn describe_leftover_report(report: &LeftoverProcessReport) -> Option<LeftoverToast> {
    let processes = &report.processes;
    if processes.is_empty() {
        return None;
    }
    let source = source_of(processes);
    let closing = |title, message| LeftoverToast {
        title,
        message,
        variant: ToastVariant::Info,
        sticky: false,
        since: None,
    };
    let staying = |variant, title, message| LeftoverToast {
        title,
        message,
        variant,
        sticky: true,
        since: Some(report.reported_at.clone()),
    };
    if !report.stopping_enabled {
        return Some(closing(
            t!("Leftover processes"),
            left_running_message(&source, processes.len()),
        ));
    }
    let count = |outcome| {
        processes
            .iter()
            .filter(|entry| entry.outcome == outcome)
            .count()
    };
    let failed = count(LeftoverProcessOutcome::Failed);
    let kept = count(LeftoverProcessOutcome::Kept);
    Some(if failed > 0 {
        staying(
            ToastVariant::Warning,
            t!("Couldn't stop processes"),
            failed_message(&source, failed, kept),
        )
    } else if kept > 0 {
        staying(
            ToastVariant::Info,
            t!("Processes still running"),
            still_running_message(&source, kept),
        )
    } else {
        closing(
            t!("Leftover processes stopped"),
            all_stopped_message(&source, count(LeftoverProcessOutcome::Stopped)),
        )
    })
}

#[must_use]
pub fn report_age_of(report: &LeftoverProcessReport, time: &LocalTime) -> String {
    time.format_time_ago(&report.reported_at)
}

/// `node (vite)` as the program and what it runs.
#[must_use]
pub fn split_process_label(label: &str) -> (&str, Option<&str>) {
    static LABEL: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"^([^\n\r\u{2028}\u{2029}]+?) \(([^\n\r\u{2028}\u{2029}]+)\)$"));
    match LABEL.captures(label).map(|parts| parts.extract()) {
        Some((_, [program, script])) => (program, Some(script)),
        None => (label, None),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LeftoverRowState {
    Running,
    Stopping,
    Stopped,
    Ended,
    Failed,
}

/// What the user's Stop made of a row, or what the report says.
#[must_use]
pub fn row_state_of(
    entry: &LeftoverProcess,
    stop_state: Option<LeftoverStopState>,
) -> LeftoverRowState {
    match (stop_state, entry.outcome) {
        (Some(LeftoverStopState::Stopping), _) => LeftoverRowState::Stopping,
        (Some(LeftoverStopState::Ended), _) => LeftoverRowState::Ended,
        (Some(LeftoverStopState::Stopped), _) | (None, LeftoverProcessOutcome::Stopped) => {
            LeftoverRowState::Stopped
        }
        (Some(LeftoverStopState::Failed), _) | (None, LeftoverProcessOutcome::Failed) => {
            LeftoverRowState::Failed
        }
        (None, LeftoverProcessOutcome::Kept) => LeftoverRowState::Running,
    }
}

/// Whether everything the report said was running is over. A report of stopped programs alone never settles,
/// because its toast closes by itself.
#[must_use]
pub fn report_has_settled(
    report: &LeftoverProcessReport,
    stop_states: &IndexMap<String, LeftoverStopState>,
) -> bool {
    let mut named = report
        .processes
        .iter()
        .filter(|entry| entry.outcome != LeftoverProcessOutcome::Stopped)
        .peekable();
    named.peek().is_some()
        && named.all(|entry| {
            let state = row_state_of(entry, stop_states.get(&entry.id).copied());
            matches!(state, LeftoverRowState::Stopped | LeftoverRowState::Ended)
        })
}

pub const LEFTOVER_RECHECK_FAST_MS: u32 = 5_000;
pub const LEFTOVER_RECHECK_SLOW_MS: u32 = 30_000;
pub const LEFTOVER_RECHECK_FAST_WINDOW_MS: u32 = 60_000;

fn reported_at_ms(reported_at: &str) -> Option<i64> {
    js::parse_date(reported_at, &TimeZone::UTC)
}

/// How long to wait before asking again. `now` is in milliseconds since 1970.
#[must_use]
pub fn recheck_delay_ms(youngest_reported_at: &str, now: i64) -> u32 {
    match reported_at_ms(youngest_reported_at) {
        Some(reported_at) if now - reported_at < i64::from(LEFTOVER_RECHECK_FAST_WINDOW_MS) => {
            LEFTOVER_RECHECK_FAST_MS
        }
        _ => LEFTOVER_RECHECK_SLOW_MS,
    }
}

/// The programs to ask about, and the time of the newest report among them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recheck {
    pub process_ids: Vec<String>,
    pub youngest_reported_at: Option<String>,
}

/// The rows that say a program runs, in the reports the user can see: through a toast, or in the open list.
#[must_use]
pub fn rows_to_recheck(
    leftover: &LeftoverProcessesState,
    visible_toast_ids: &IndexSet<String>,
) -> Recheck {
    let mut recheck = Recheck::default();
    for (report_id, report) in leftover.reports.iter() {
        let toast = leftover.report_toasts.get(report_id);
        let is_on_screen = leftover.open_report_id.as_ref() == Some(report_id)
            || toast.is_some_and(|toast| visible_toast_ids.contains(toast));
        if !is_on_screen {
            continue;
        }
        let watched = report.processes.iter().filter(|entry| {
            let state = row_state_of(entry, leftover.stop_states.get(&entry.id).copied());
            matches!(state, LeftoverRowState::Running | LeftoverRowState::Failed)
        });
        let before = recheck.process_ids.len();
        recheck
            .process_ids
            .extend(watched.map(|entry| entry.id.clone()));
        if recheck.process_ids.len() == before {
            continue;
        }
        let is_younger = recheck
            .youngest_reported_at
            .as_ref()
            .is_none_or(|youngest| {
                reported_at_ms(&report.reported_at)
                    .zip(reported_at_ms(youngest))
                    .is_some_and(|(reported_at, youngest)| reported_at > youngest)
            });
        if is_younger {
            recheck.youngest_reported_at = Some(report.reported_at.clone());
        }
    }
    recheck
}

/// The line under a row, and whether it tells of a failure.
#[must_use]
pub fn row_detail_of(entry: &LeftoverProcess, state: LeftoverRowState) -> (Message, bool) {
    let in_worktree = entry.place == LeftoverProcessPlace::Worktree;
    let text = match (state, entry.reason) {
        (LeftoverRowState::Ended, _) => msg!("No longer running."),
        (LeftoverRowState::Failed, _) => {
            return (
                msg!("Couldn't stop it. Try again, or close it yourself."),
                true,
            );
        }
        (LeftoverRowState::Stopped, _) if in_worktree => msg!("Ran in the worktree."),
        (LeftoverRowState::Stopped, _) => msg!("Ran in the project folder."),
        (_, Some(LeftoverKeptReason::Window)) => msg!("Has an open window."),
        (_, Some(LeftoverKeptReason::Multiplexer)) => {
            msg!("A tmux server. Stopping it ends all your tmux sessions.")
        }
        (_, Some(LeftoverKeptReason::Shared)) => {
            msg!("Other work uses it too. Stopping it can break that work.")
        }
        (_, Some(LeftoverKeptReason::Outside)) => {
            msg!("Part of it runs outside this task's folders. Stopping it stops that too.")
        }
        _ if in_worktree => msg!("Runs in the worktree."),
        _ => msg!("Runs in the project folder."),
    };
    (text, false)
}

/// The rows of a report in the two parts of the list: still running, and stopped.
#[must_use]
pub fn sections_of(
    report: &LeftoverProcessReport,
) -> (Vec<&LeftoverProcess>, Vec<&LeftoverProcess>) {
    report
        .processes
        .iter()
        .partition(|entry| entry.outcome != LeftoverProcessOutcome::Stopped)
}

/// One task's programs.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskGroup<'a> {
    pub task_id: &'a str,
    pub task_title: &'a str,
    pub processes: Vec<&'a LeftoverProcess>,
}

#[must_use]
pub fn group_by_task<'a>(
    processes: impl IntoIterator<Item = &'a LeftoverProcess>,
) -> Vec<TaskGroup<'a>> {
    let mut groups: IndexMap<&str, TaskGroup<'_>> = IndexMap::new();
    for entry in processes {
        let group = groups.entry(&entry.task_id).or_insert_with(|| TaskGroup {
            task_id: &entry.task_id,
            task_title: &entry.task_title,
            processes: Vec::new(),
        });
        group.processes.push(entry);
    }
    groups.into_values().collect()
}

#[must_use]
pub fn report_title_of(report: &LeftoverProcessReport) -> String {
    match source_of(&report.processes) {
        Source::Task(task_title) => t!("Processes from \"{taskTitle}\"", taskTitle = task_title),
        Source::Tasks(task_count) => t!(
            "Processes from {taskCount, plural, other {# tasks}}",
            taskCount = task_count
        ),
    }
}
