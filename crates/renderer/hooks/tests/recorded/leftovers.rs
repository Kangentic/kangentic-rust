//! What the app says about programs that ran on after their task ended.

use indexmap::{IndexMap, IndexSet};
use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_shared_types::{LeftoverProcess, LeftoverProcessReport};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::leftover_processes::{
    LeftoverRowState, describe_leftover_report, group_by_task, recheck_delay_ms, report_age_of,
    report_has_settled, report_title_of, row_detail_of, row_state_of, rows_to_recheck, sections_of,
    split_process_label,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::leftover_processes::LeftoverProcessesState;
use serde::Deserialize;
use serde_json::json;

use crate::check;

#[test]
fn describes_a_report() {
    check("describe-leftover-report", |case| {
        describe_leftover_report(&case.argument(0))
    });
    check("leftover-report-title", |case| {
        report_title_of(&case.argument(0))
    });
    check("leftover-report-age", |case| {
        let report = LeftoverProcessReport {
            id: String::new(),
            stopping_enabled: true,
            processes: Vec::new(),
            reported_at: case.argument(0),
        };
        let time = LocalTime {
            now: case.argument(1),
            zone: TimeZone::UTC,
            locale: Locale::En,
        };
        report_age_of(&report, &time)
    });
}

#[test]
fn describes_a_row() {
    check("split-process-label", |case| {
        let label: String = case.argument(0);
        let (program, script) = split_process_label(&label);
        json!({ "program": program, "script": script })
    });
    check("leftover-row-state", |case| {
        row_state_of(&case.argument(0), case.argument(1))
    });
    check("leftover-row-detail", |case| {
        let state = match case.argument::<String>(1).as_str() {
            "running" => LeftoverRowState::Running,
            "stopping" => LeftoverRowState::Stopping,
            "stopped" => LeftoverRowState::Stopped,
            "ended" => LeftoverRowState::Ended,
            _ => LeftoverRowState::Failed,
        };
        let (text, is_failure) = row_detail_of(&case.argument(0), state);
        json!({ "text": text.show(), "failure": is_failure })
    });
}

#[test]
fn sorts_the_rows() {
    check("leftover-sections", |case| {
        let report: LeftoverProcessReport = case.argument(0);
        let (still_running, stopped) = sections_of(&report);
        json!({ "stillRunning": still_running, "stopped": stopped })
    });
    check("leftover-groups", |case| {
        let processes: Vec<LeftoverProcess> = case.argument(0);
        json!(group_by_task(&processes))
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecheckInput {
    reports: IndexMap<String, Shared<LeftoverProcessReport>>,
    report_toasts: IndexMap<String, String>,
    open_report_id: Option<String>,
    stop_states: IndexMap<String, kangentic_ui_stores::open::LeftoverStopState>,
    visible_toast_ids: IndexSet<String>,
}

#[test]
fn knows_what_to_ask_again_and_when() {
    check("leftover-report-settled", |case| {
        report_has_settled(&case.argument(0), &case.argument(1))
    });
    check("recheck-delay", |case| {
        recheck_delay_ms(&case.argument::<String>(0), case.argument(1))
    });
    check("rows-to-recheck", |case| {
        let input: RecheckInput = case.argument(0);
        let state = LeftoverProcessesState {
            reports: input.reports.into(),
            report_toasts: input.report_toasts.into(),
            open_report_id: input.open_report_id,
            stop_states: input.stop_states.into(),
        };
        rows_to_recheck(&state, &input.visible_toast_ids)
    });
}
