use std::collections::HashSet;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{LeftoverProcess, LeftoverProcessReport};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::dialogs::base_dialog::BaseDialog;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::leftover_processes::{
    LeftoverRowState, group_by_task, report_age_of, report_title_of, row_detail_of, row_state_of,
    sections_of, split_process_label,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::use_leftover_recheck::use_leftover_recheck;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, CIRCLE_STOP, CPU, LOADER_CIRCLE};
use kangentic_ui_stores::Shared;

use crate::app::{DialogsApp, use_dialogs_app};

const AGE_TICK_MS: u32 = 30_000;

const ACTION_BASE_CLASS: &str = "flex h-7 w-[92px] flex-shrink-0 items-center justify-center gap-1.5 rounded border text-xs transition-colors";

/// The programs finished tasks left running. It also asks, as long as it is drawn, which of them have ended.
#[component]
pub fn LeftoverProcessesDialog() -> Element {
    use_leftover_recheck();
    let app = use_dialogs_app();
    let report = use_store(app.leftovers.store(), |leftovers| {
        let report_id = leftovers.open_report_id.as_ref()?;
        leftovers.reports.get(report_id).cloned()
    });
    let Some(report) = report else {
        return VNode::empty();
    };
    rsx! {
        LeftoverProcessesDialogBody {
            report,
            onclose: move |()| {
                app.leftovers.set(|leftovers| leftovers.close_report());
            },
        }
    }
}

fn open_behavior_settings(app: &DialogsApp, onclose: EventHandler<()>) {
    onclose.call(());
    app.configs
        .set(|configs| configs.set_last_settings_tab("behavior"));
    app.configs.set_settings_open(true);
}

#[component]
fn LeftoverProcessesDialogBody(report: Shared<LeftoverProcessReport>, onclose: EventHandler<()>) -> Element {
    let app = use_dialogs_app();
    let now = app.elsewhere.use_now(AGE_TICK_MS);
    let (still_running, stopped) = sections_of(&report);
    let tasks: HashSet<&str> = report
        .processes
        .iter()
        .map(|entry| entry.task_id.as_str())
        .collect();
    let spans_tasks = tasks.len() > 1;
    let time = LocalTime {
        now,
        ..app.window.local_time()
    };
    let age = report_age_of(&report, &time);
    let subtitle = (!age.is_empty()).then(|| {
        rsx! {
            Tooltip {
                label: time.format_date_time(report.reported_at.as_str()),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span { "data-testid": "leftover-processes-age", ..tip, {age.clone()} }
                },
            }
        }
    });
    rsx! {
        BaseDialog {
            onclose,
            title: rsx! {
                {report_title_of(&report)}
            },
            subtitle,
            icon: rsx! {
                Icon { icon: CPU, size: 16.0, class: "text-accent-fg" }
            },
            class: "w-[560px] max-w-[calc(100vw-2rem)]",
            body_class: "max-h-[60vh] overflow-y-auto",
            test_id: "leftover-processes-dialog",
            trap_focus: true,
            footer: rsx! {
                div { class: "flex justify-end",
                    button {
                        r#type: "button",
                        onclick: move |_| onclose.call(()),
                        "data-testid": "leftover-processes-close",
                        class: "px-6 py-1.5 min-w-[96px] text-xs text-fg-muted hover:text-fg-secondary border border-edge-input hover:border-fg-faint rounded transition-colors",
                        {t!("Close", context: "button")}
                    }
                }
            },
            div { class: "flex flex-col gap-4",
                if !report.stopping_enabled {
                    p {
                        class: "text-sm text-fg-muted",
                        "data-testid": "leftover-processes-stopping-off",
                        {t!("Stopping leftover processes is off, so these kept running.")}
                        " "
                        button {
                            r#type: "button",
                            onclick: move |_| open_behavior_settings(&app, onclose),
                            class: "text-accent-fg underline underline-offset-2 hover:opacity-80",
                            {t!("Change in Settings")}
                        }
                    }
                }
                LeftoverSection {
                    label: t!("Still running", context: "leftover section"),
                    processes: still_running.into_iter().cloned().collect::<Vec<_>>(),
                    spans_tasks,
                    test_id: "leftover-processes-running",
                }
                LeftoverSection {
                    label: t!("Stopped", context: "leftover section"),
                    processes: stopped.into_iter().cloned().collect::<Vec<_>>(),
                    spans_tasks,
                    test_id: "leftover-processes-stopped",
                }
            }
        }
    }
}

#[component]
fn LeftoverSection(
    label: String,
    processes: Vec<LeftoverProcess>,
    spans_tasks: bool,
    test_id: &'static str,
) -> Element {
    if processes.is_empty() {
        return VNode::empty();
    }
    let row = |entry: &LeftoverProcess| {
        rsx! {
            LeftoverRow { key: "{entry.id}", entry: entry.clone() }
        }
    };
    rsx! {
        section {
            class: "flex flex-col gap-1.5",
            "data-testid": test_id,
            "aria-label": label,
            div { class: "flex items-center gap-2 mb-0.5",
                span { class: "text-xs font-medium text-fg-muted", {label.clone()} }
                CountBadge {
                    count: processes.len(),
                    variant: CountBadgeVariant::Tinted,
                    size: CountBadgeSize::Pill,
                    class: "text-fg-muted",
                }
            }
            if spans_tasks {
                for group in group_by_task(&processes) {
                    div { key: "{group.task_id}", class: "flex flex-col gap-1.5",
                        div { class: "text-xs font-medium text-fg-secondary mt-1", {group.task_title} }
                        for entry in group.processes {
                            {row(entry)}
                        }
                    }
                }
            } else {
                for entry in &processes {
                    {row(entry)}
                }
            }
        }
    }
}

const fn state_name(state: LeftoverRowState) -> &'static str {
    match state {
        LeftoverRowState::Running => "running",
        LeftoverRowState::Stopping => "stopping",
        LeftoverRowState::Stopped => "stopped",
        LeftoverRowState::Ended => "ended",
        LeftoverRowState::Failed => "failed",
    }
}

#[component]
fn LeftoverRow(entry: LeftoverProcess) -> Element {
    let app = use_dialogs_app();
    let stop_state = use_store(app.leftovers.store(), {
        let id = entry.id.clone();
        move |leftovers| leftovers.stop_states.get(&id).copied()
    });
    let state = row_state_of(&entry, stop_state);
    let (detail, is_failure) = row_detail_of(&entry, state);
    let detail_class = if is_failure {
        "truncate text-xs text-red-400"
    } else {
        "truncate text-xs text-fg-tertiary"
    };
    let (program, script) = split_process_label(&entry.label);
    let id = entry.id.clone();
    rsx! {
        div {
            class: "flex items-center gap-3 rounded-md bg-surface-hover/40 px-3 py-2",
            "data-testid": "leftover-process-row",
            "data-state": state_name(state),
            div { class: "min-w-0 flex-1",
                div { class: "truncate text-sm text-fg",
                    {program}
                    if let Some(script) = script.filter(|script| !script.is_empty()) {
                        span { class: "text-fg-muted",
                            " ("
                            {script}
                            ")"
                        }
                    }
                }
                div { class: detail_class, {detail.show()} }
            }
            span { class: "w-[76px] flex-shrink-0 text-right font-mono text-[11px] text-fg-faint tabular-nums select-text",
                "PID "
                {entry.pid.to_string()}
            }
            RowAction {
                state,
                label: entry.label.clone(),
                onstop: move |()| drop(app.leftovers.stop_process(&id)),
            }
        }
    }
}

#[component]
fn RowAction(state: LeftoverRowState, label: String, onstop: EventHandler<()>) -> Element {
    let content = match state {
        LeftoverRowState::Running | LeftoverRowState::Failed => {
            return rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| onstop.call(()),
                    "aria-label": t!("Stop {label}", label = label),
                    "data-testid": "leftover-process-stop",
                    class: "{ACTION_BASE_CLASS} border-red-500/40 text-red-400 hover:bg-red-500/10",
                    Icon { icon: CIRCLE_STOP, size: 12.0, "aria-hidden": "true" }
                    {t!("Stop", context: "process action")}
                }
            };
        }
        LeftoverRowState::Stopping => rsx! {
            Icon {
                icon: LOADER_CIRCLE,
                size: 12.0,
                stroke_width: 2.5,
                class: "animate-spin",
                "aria-hidden": "true",
            }
            {t!("Stopping", context: "process state")}
        },
        LeftoverRowState::Stopped => rsx! {
            Icon { icon: CHECK, size: 12.0, stroke_width: 2.5, "aria-hidden": "true" }
            {t!("Stopped", context: "process state")}
        },
        LeftoverRowState::Ended => rsx! {
            {t!("Ended", context: "process state")}
        },
    };
    let tone = if state == LeftoverRowState::Stopping {
        "text-fg-muted"
    } else {
        "text-fg-faint"
    };
    rsx! {
        button {
            r#type: "button",
            disabled: true,
            "data-testid": "leftover-process-stop",
            class: "{ACTION_BASE_CLASS} border-edge {tone}",
            {content}
        }
    }
}
