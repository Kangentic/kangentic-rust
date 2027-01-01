//! What a finished task came to: `SummaryTab.tsx`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::retrieval::answer_agent::{
    AgentJob, agent_job_choice, answer_setup_gap,
};
use kangentic_shared_types::{
    ConversationTabRequest, GitTaskChangesFile, GitTaskChangesResult, Number, TaskReport,
    TaskReportSummaryState,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::marks::swimlane_icons::ColumnIcon;
use kangentic_ui_common::page::{SizeWatch, use_element_ref};
use kangentic_ui_common::text::markdown_renderer::MarkdownRenderer;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CLOCK, SETTINGS};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_board::format::format_session::{format_span, format_span_compact};

use super::report_parts::{
    ColumnPill, LinkButton, OPENS_CONVERSATION_DETAIL, ReportCard, elapsed_ms_of,
};
use super::route_timeline::{RouteTimeline, TimelineSwatch};
use super::route_timeline_layout::TimelineKind;
use super::use_task_report::use_task_last_message;
use crate::app::use_task_detail_app;
use crate::elsewhere::SourceRequirementsInput;

/// A shorter stay in a column has no row of its own.
const VISIT_CARD_MIN_MS: f64 = 60_000.0;

/// A file of the task, and the commit to open it in. Without one it opens in the whole diff.
pub type OpenFile = (String, Option<String>);

#[component]
pub fn SummaryTab(
    report: Shared<TaskReport>,
    project_id: String,
    task_id: String,
    task_changes: Option<Shared<GitTaskChangesResult>>,
    task_changes_loading: bool,
    onopenconversation: EventHandler<ConversationTabRequest>,
    onopencommit: EventHandler<String>,
    onopenfile: EventHandler<OpenFile>,
) -> Element {
    let has_commits = report
        .knowledge
        .as_ref()
        .is_some_and(|knowledge| !knowledge.commits.is_empty());
    rsx! {
        div { class: "flex flex-col gap-4",
            TaskSummaryCard { state: report.summary_state.clone(), project_id, task_id }
            if !report.route.is_empty() {
                RouteCard { report: report.clone(), onopenconversation }
            }
            if has_commits {
                CommitsCard { report: report.clone(), task_changes: task_changes.clone(), onopencommit }
            }
            FilesChangedCard {
                report,
                task_changes,
                loading: task_changes_loading,
                onopenfile,
            }
        }
    }
}

/// What the settings still need before a summary is written.
fn use_summary_requirement() -> Option<String> {
    let app = use_task_detail_app();
    let (knowledge_graph, agents) = use_store(app.configs.store(), |state| {
        (
            state.config.knowledge_graph.clone(),
            state.agent_list.clone(),
        )
    });
    let choice = agent_job_choice(knowledge_graph.as_ref(), AgentJob::Summary);
    let is_capable = |agent: &&_| {
        let agent: &kangentic_shared_types::AgentDetectionInfo = agent;
        agent.found && agent.supports_answer_from_context == Some(true)
    };
    app.elsewhere.summary_requirement(SourceRequirementsInput {
        knowledge_graph_supported: app.computer.knowledge_graph_supported(),
        semantic_enabled: app.computer.knowledge_graph_on(knowledge_graph.as_ref()),
        answer_capable_agents: agents.iter().filter(is_capable).count(),
        agent_setup: answer_setup_gap(&agents, choice.agent, choice.model, true),
        agent_chosen: choice.agent.is_some_and(|agent| !agent.is_empty()),
    })
}

#[component]
fn TaskSummaryCard(state: TaskReportSummaryState, project_id: String, task_id: String) -> Element {
    let app = use_task_detail_app();
    let is_written = matches!(state, TaskReportSummaryState::Written { .. });
    let last_message = use_task_last_message(&project_id, &task_id, !is_written);
    let requirement = use_summary_requirement();
    let (kind, text, opens_settings) = match (state, requirement) {
        (TaskReportSummaryState::Written { text }, _) => {
            return rsx! {
                ReportCard { title: t!("Task summary"), test_id: "completed-task-summary",
                    p {
                        class: "max-w-[900px] whitespace-pre-wrap text-sm leading-relaxed text-fg-secondary",
                        "data-testid": "completed-task-summary-text",
                        {text}
                    }
                }
            };
        }
        (TaskReportSummaryState::Pending, Some(requirement)) if !requirement.is_empty() => {
            ("completed-summary-state-pending", requirement, true)
        }
        (TaskReportSummaryState::Pending, _) => (
            "completed-summary-state-pending",
            t!("Summary pending"),
            false,
        ),
        (TaskReportSummaryState::Off, _) => (
            "completed-summary-state-off",
            t!("Task summaries are off"),
            true,
        ),
        (TaskReportSummaryState::IndexingOff, _) => (
            "completed-summary-state-indexing-off",
            t!("Knowledge Graph indexing is off"),
            true,
        ),
    };
    rsx! {
        ReportCard { title: t!("Task summary"), test_id: "completed-task-summary",
            div { class: "flex items-center gap-3 text-sm text-fg-muted", "data-testid": kind,
                if !opens_settings {
                    Icon { icon: CLOCK, size: 14.0, class: "flex-shrink-0 text-fg-faint" }
                }
                span { {text} }
                if opens_settings {
                    button {
                        r#type: "button",
                        onclick: move |_| app.elsewhere.open_knowledge_graph_settings(),
                        class: "inline-flex items-center gap-1.5 rounded border border-edge px-2 py-0.5 text-xs text-fg-secondary hover:bg-surface-hover focus:outline-none focus-visible:ring-1 focus-visible:ring-accent",
                        "data-testid": "completed-summary-open-settings",
                        Icon { icon: SETTINGS, size: 12.0 }
                        {t!("Open Settings")}
                    }
                }
            }
            if last_message.is_loading || last_message.value.is_some() {
                div { class: "mt-3.5", "data-testid": "completed-last-message",
                    div { class: "mb-1.5 text-xs font-semibold text-fg-muted", {t!("Last message")} }
                    if let Some(message) = last_message.value {
                        ClampedMarkdown { text: message.text.clone() }
                    } else {
                        div { class: "h-4 w-2/3 animate-pulse rounded bg-surface-hover" }
                    }
                }
            }
        }
    }
}

/// A long text, cut until it is opened.
#[component]
fn ClampedMarkdown(text: String) -> Element {
    let body = use_element_ref();
    let mut expanded = use_signal(|| false);
    let mut overflows = use_signal(|| false);
    let watch = use_hook(|| Rc::new(RefCell::new(None::<SizeWatch>)));
    let is_expanded = expanded();
    let measured = body.clone();
    use_effect_on((text.clone(), is_expanded), move |(_, is_expanded)| {
        watch.borrow_mut().take();
        let Some(body) = measured.get().filter(|_| !is_expanded) else {
            return;
        };
        let of = body.clone();
        let mut measure = move || {
            let is_cut = of.scroll_height() > of.client_height() + 1;
            if *overflows.peek() != is_cut {
                overflows.set(is_cut);
            }
        };
        measure();
        let size = SizeWatch::new(measure);
        if let Some(size) = &size {
            size.watch(&body);
        }
        watch.replace(size);
    });
    let look = if is_expanded {
        "max-w-[900px] text-sm text-fg-secondary"
    } else {
        "max-w-[900px] text-sm text-fg-secondary max-h-[7.5rem] overflow-hidden"
    };
    rsx! {
        div { onmounted: move |event| body.keep(&event), class: look,
            MarkdownRenderer { content: text }
        }
        if overflows() || is_expanded {
            div { class: "mt-1.5",
                LinkButton {
                    onclick: move |()| expanded.toggle(),
                    test_id: "completed-last-message-toggle",
                    if is_expanded {
                        {t!("Show less")}
                    } else {
                        {t!("Show all")}
                    }
                }
            }
        }
    }
}

/// The lead, and how the agent spent that time where it is known.
fn with_split(lead: String, active_ms: Option<Number>, waiting_ms: Option<Number>) -> String {
    let (Some(active_ms), Some(waiting_ms)) = (active_ms, waiting_ms) else {
        return lead;
    };
    t!(
        "{lead}. Active {activeText}, waiting {waitingText}",
        lead = lead,
        activeText = format_span(active_ms.get()),
        waitingText = format_span(waiting_ms.get())
    )
}

/// The name of the timeline, and what stands at the right end of its card.
fn route_legend(report: &TaskReport, zone: &jiff::tz::TimeZone) -> Option<(String, Element)> {
    let activity = report.activity.as_ref()?;
    let (active_ms, waiting_ms) = (activity.active_ms.get(), activity.waiting_ms.get());
    let no_agent_ms = elapsed_ms_of(report, zone).map_or(0.0, |elapsed_ms| {
        (elapsed_ms - active_ms - waiting_ms).max(0.0)
    });
    let active = format_span(active_ms);
    let waiting = format_span(waiting_ms);
    let no_agent = format_span(no_agent_ms);
    let label = t!(
        "Timeline: active {activeText}, waiting {waitingText}, no agent {noAgentText}",
        activeText = active.as_str(),
        waitingText = waiting.as_str(),
        noAgentText = no_agent.as_str()
    );
    let entries = [
        (
            TimelineKind::Activity(kangentic_shared_types::TaskReportActivityKind::Active),
            t!("Active {activeText}", context: "route timeline legend", activeText = active),
            "route-legend-active",
        ),
        (
            TimelineKind::Activity(kangentic_shared_types::TaskReportActivityKind::Waiting),
            t!("Waiting {waitingText}", context: "route timeline legend", waitingText = waiting),
            "route-legend-waiting",
        ),
        (
            TimelineKind::None,
            t!("No agent {noAgentText}", context: "route timeline legend", noAgentText = no_agent),
            "route-legend-no-agent",
        ),
    ];
    let legend = rsx! {
        span { class: "flex items-center gap-3.5 text-xs tabular-nums text-fg-muted",
            for (kind, label, test_id) in entries {
                span {
                    key: "{test_id}",
                    class: "flex items-center gap-1.5 whitespace-nowrap",
                    "data-testid": test_id,
                    TimelineSwatch { kind }
                    {label}
                }
            }
        }
    };
    Some((label, legend))
}

#[component]
fn RouteCard(
    report: Shared<TaskReport>,
    onopenconversation: EventHandler<ConversationTabRequest>,
) -> Element {
    let time = use_task_detail_app().window.local_time();
    let (label, legend) = route_legend(&report, &time.zone).unzip();
    let columns = report.route.iter().map(|column| {
        let open = {
            let swimlane_id = column.swimlane_id.clone();
            move |visit_started_at: Option<String>| {
                onopenconversation.call(ConversationTabRequest {
                    swimlane_id: Some(swimlane_id.clone()),
                    visit_started_at,
                });
            }
        };
        let visits = column.visits.iter();
        let stays: Vec<_> = visits.filter(|visit| visit.duration_ms.get() >= VISIT_CARD_MIN_MS).collect();
        // Two visits can start at the same moment.
        let keys = unique_keys(stays.iter().map(|visit| visit.started_at.as_str()));
        let stays = stays.iter().zip(keys).filter(|_| stays.len() >= 2).map(|(visit, key)| {
            let (started_at, open) = (visit.started_at.clone(), open.clone());
            let lead = format!(
                "{}: {}",
                time.format_date_time(&visit.started_at),
                format_span(visit.duration_ms.get())
            );
            let label = with_split(lead, visit.active_ms, visit.waiting_ms);
            let started = time.format_month_day_time(&visit.started_at);
            let length = format_span_compact(visit.duration_ms.get());
            let color = column.color.clone();
            rsx! {
                Tooltip {
                    key: "{key}",
                    label,
                    detail: OPENS_CONVERSATION_DETAIL.show(),
                    draw: move |tip: Vec<Attribute>| {
                        let (started_at, open) = (started_at.clone(), open.clone());
                        rsx! {
                            button {
                                r#type: "button",
                                onclick: move |_| open(Some(started_at.clone())),
                                class: "flex h-[30px] w-full items-center whitespace-nowrap rounded-md border px-2.5 text-xs tabular-nums cursor-pointer transition-colors hover:bg-surface-hover/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent",
                                style: "border-color:{color}",
                                "data-testid": "route-visit",
                                ..tip,
                                span { class: "text-fg-muted", {started.clone()} }
                                span { class: "ml-auto pl-3.5 font-medium text-fg-secondary", {length.clone()} }
                            }
                        }
                    },
                }
            }
        });
        let total_ms = column.total_ms.get();
        let lead = format!("{}: {}", column.name, format_span(total_ms));
        let open = open.clone();
        rsx! {
            div {
                key: "{column.swimlane_id}",
                class: "flex flex-col gap-[3px]",
                style: "flex:{Number::new(total_ms.max(1.0))} 1 0",
                ColumnPill {
                    name: column.name.clone(),
                    color: column.color.clone(),
                    icon: ColumnIcon { icon: column.icon.clone(), role: column.role.clone() },
                    label: format_span_compact(total_ms),
                    tip: with_split(lead, column.active_ms, column.waiting_ms),
                    onclick: move |()| open(None),
                }
                {stays}
            }
        }
    });
    rsx! {
        ReportCard {
            title: t!("Route", context: "completed task card"),
            action: legend,
            test_id: "completed-route",
            if let Some(aria_label) = label {
                RouteTimeline { report: report.clone(), aria_label }
            }
            div { class: "flex items-start gap-[3px] overflow-x-auto", {columns} }
        }
    }
}

#[component]
fn CommitsCard(
    report: Shared<TaskReport>,
    task_changes: Option<Shared<GitTaskChangesResult>>,
    onopencommit: EventHandler<String>,
) -> Element {
    let time = use_task_detail_app().window.local_time();
    let Some(knowledge) = &report.knowledge else {
        return VNode::empty();
    };
    let shown_count = knowledge.commits.len();
    let total_count = knowledge.commit_count.get();
    #[expect(clippy::cast_precision_loss, reason = "a list is never that long")]
    let is_cut = total_count > shown_count as f64;
    let aside = is_cut.then(|| {
        t!(
            "{shownCount} of {totalCount}",
            shownCount = shown_count,
            totalCount = total_count
        )
    });
    // Only a commit that is in this clone opens.
    let in_clone: HashSet<&str> = task_changes
        .iter()
        .flat_map(|changes| changes.commits.iter().map(|commit| commit.hash.as_str()))
        .collect();
    let rows = knowledge.commits.iter().map(|commit| {
        let short_sha: String = commit.sha.chars().take(7).collect();
        let (sha, subject) = (commit.sha.clone(), commit.subject.clone());
        let ago = time.format_time_ago(&commit.committed_at);
        let opens = in_clone.contains(commit.sha.as_str());
        let content = rsx! {
            span { class: "flex-shrink-0 font-mono text-xs text-accent-fg", {short_sha} }
            span { class: "min-w-0 truncate", {subject} }
            span { class: "ml-auto flex-shrink-0 pl-3 text-xs text-fg-faint", {ago} }
        };
        rsx! {
            Tooltip {
                key: "{commit.sha}",
                label: commit.subject.clone(),
                detail: time.format_date_time(&commit.committed_at),
                draw: move |tip: Vec<Attribute>| {
                    let (sha, content) = (sha.clone(), content.clone());
                    if opens {
                        rsx! {
                            button {
                                r#type: "button",
                                onclick: move |_| onopencommit.call(sha.clone()),
                                class: "-mx-1.5 flex w-[calc(100%+0.75rem)] min-w-0 items-center gap-2 rounded-md px-1.5 py-[3px] text-left text-[13px] text-fg-secondary transition-colors hover:bg-surface-hover/60 focus:outline-none focus-visible:ring-1 focus-visible:ring-accent",
                                "data-testid": "completed-commit-row",
                                ..tip,
                                {content}
                            }
                        }
                    } else {
                        rsx! {
                            div {
                                class: "flex min-w-0 items-center gap-2 py-[3px] text-[13px] text-fg-secondary",
                                "data-testid": "completed-commit-row",
                                ..tip,
                                {content}
                            }
                        }
                    }
                },
            }
        }
    });
    rsx! {
        ReportCard { title: t!("Commits"), aside, test_id: "completed-commits", {rows} }
    }
}

/// Eight rows of 24 pixels, and the rest scrolls.
const FILES_BOX_STYLE: &str = "max-height:192px";

#[component]
fn FilesChangedCard(
    report: Shared<TaskReport>,
    task_changes: Option<Shared<GitTaskChangesResult>>,
    loading: bool,
    onopenfile: EventHandler<OpenFile>,
) -> Element {
    let git_files = task_changes
        .as_ref()
        .map_or(&[][..], |changes| &changes.files);
    let index_files = report
        .knowledge
        .as_ref()
        .map_or(&[][..], |knowledge| &knowledge.changed_files);
    // While git is asked and the index knows no file, there is no card at all, as in the original.
    if git_files.is_empty() && index_files.is_empty() {
        return VNode::empty();
    }
    if loading {
        return rsx! {
            ReportCard { title: t!("Files changed"), test_id: "completed-files-changed",
                div { class: "grid grid-cols-2 gap-x-8 gap-y-2", "data-testid": "completed-files-loading",
                    for index in 0..4 {
                        div { key: "{index}", class: "h-4 animate-pulse rounded bg-surface-hover" }
                    }
                }
            }
        };
    }
    if git_files.is_empty() {
        let aside = report
            .knowledge
            .as_ref()
            .map(|knowledge| knowledge.changed_file_count.to_string());
        return rsx! {
            ReportCard { title: t!("Files changed"), aside, test_id: "completed-files-changed",
                div { class: "grid grid-cols-2 gap-x-8 overflow-y-auto", style: FILES_BOX_STYLE,
                    for file in index_files.iter().cloned() {
                        Tooltip {
                            key: "{file}",
                            label: file.clone(),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                div {
                                    class: "min-w-0 truncate py-[3px] font-mono text-xs text-fg-secondary",
                                    "data-testid": "completed-changed-file",
                                    ..tip,
                                    {file.clone()}
                                }
                            },
                        }
                    }
                }
            }
        };
    }
    let has_range = task_changes
        .as_ref()
        .is_some_and(|changes| changes.range.is_some());
    rsx! {
        ReportCard {
            title: t!("Files changed"),
            aside: git_files.len().to_string(),
            test_id: "completed-files-changed",
            div {
                class: "-mx-1.5 grid grid-cols-2 gap-x-5 overflow-y-auto overflow-x-hidden",
                style: FILES_BOX_STYLE,
                "data-testid": "completed-files-box",
                for file in git_files.iter().cloned() {
                    FileRow {
                        key: "{file.path}",
                        onopen: {
                            let commit = file.newest_commit_sha.clone().filter(|_| !has_range);
                            let path = file.path.clone();
                            move |()| onopenfile.call((path.clone(), commit.clone()))
                        },
                        file,
                    }
                }
            }
        }
    }
}

#[component]
fn FileRow(file: GitTaskChangesFile, onopen: EventHandler<()>) -> Element {
    let status = use_task_detail_app().elsewhere.file_status(file.status);
    let old_path = file.old_path.as_deref().filter(|path| !path.is_empty());
    let label = old_path.map_or_else(
        || file.path.clone(),
        |old_path| {
            t!(
                "{oldPath} to {newPath}",
                oldPath = old_path,
                newPath = file.path.as_str()
            )
        },
    );
    rsx! {
        Tooltip {
            label,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| onopen.call(()),
                    class: "flex min-w-0 items-center gap-1.5 rounded-md px-1.5 text-left transition-colors hover:bg-surface-hover/60 focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent",
                    style: "height:24px",
                    "data-testid": "completed-changed-file",
                    ..tip,
                    Icon {
                        icon: status.icon.clone(),
                        size: 12.0,
                        class: "flex-shrink-0 {status.color_class}",
                        label: status.label.show(),
                    }
                    span { class: "min-w-0 truncate font-mono text-xs text-fg-secondary", {file.path.clone()} }
                    span { class: "ml-auto flex flex-shrink-0 gap-1 pl-3 text-[11px] tabular-nums",
                        if file.binary {
                            span { class: "text-fg-faint", {t!("binary")} }
                        } else {
                            span { class: "text-green-400", "+" {file.insertions.to_string()} }
                            span { class: "text-red-400", "-" {file.deletions.to_string()} }
                        }
                    }
                }
            },
        }
    }
}
