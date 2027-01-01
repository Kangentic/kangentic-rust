//! Every workflow of every project, in a section for each state.

use std::collections::BTreeMap;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::{Message, msg, t};
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::workflow_shown_state;
use kangentic_shared_types::{
    AppConfig, ConfigPatch, PopOutWorkflowsParams, WorkflowListEntry, WorkflowState,
};
use kangentic_ui_board::activity::activity_cell_content::{ActivityCellContent, ActivityCellTip};
use kangentic_ui_board::activity::activity_line::{ActivityLineMark, activity_line_mark_class};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::badges::link_pill_classes::CARD_REST_CLASS;
use kangentic_ui_common::badges::pill::{Pill, PillShape, PillSize};
use kangentic_ui_common::layout::centered_spinner::CenteredSpinner;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_common::overlays::tooltip::TooltipRow;
use kangentic_ui_common::page::{SizeWatch, use_element_ref};
use kangentic_ui_common::pickers::projects_picker::{ProjectsPicker, ProjectsPickerItem};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CHEVRON_RIGHT, SEARCH, TIMER, WORKFLOW};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_board::format::format_session::format_duration;
use serde_json::{Map, json};

use crate::app::use_workflows_app;
use crate::list::new_workflow_menu::{NewWorkflowMenu, NewWorkflowPlace};
use crate::list::no_workflows_illustration::NoWorkflowsIllustration;
use crate::list::show_project_board::show_project_board;
use crate::list::workflows_page_header::WorkflowsPageHeader;
use crate::progress::use_workflow_live_state::{use_minute_now, use_workflow_live_state};
use crate::progress::workflow_live_tasks::WorkflowLiveTask;
use crate::progress::workflow_progress_pill::WorkflowProgressPill;
use crate::progress::workflow_run_span::{is_run_span_counting, row_clock, run_span_ms};
use crate::progress::workflow_state_chip::WorkflowStateChip;
use crate::progress::workflow_strip::WorkflowGlyph;

const ROW_GRID: &str = "grid items-center gap-x-4 grid-cols-[minmax(0,1fr)_96px_196px_minmax(0,1fr)_16px] @[1140px]:grid-cols-[minmax(180px,1fr)_96px_220px_196px_260px_76px_16px] @[1550px]:grid-cols-[minmax(180px,1fr)_110px_300px_240px_300px_140px_100px_16px] @[1550px]:gap-x-6";
const CELL_PROJECTS: &str = "hidden @[1140px]:flex";
const CELL_CREATED: &str = "hidden @[1550px]:block";
const CELL_DURATION: &str = "hidden @[1140px]:flex";

/// How many projects a row names when they do not all fit.
const SHOWN_PROJECT_CHIPS: usize = 2;
const STATIC_CHIP_CLASS: &str = "bg-surface-hover/50 text-fg-muted ring-1 ring-fg-muted/20";

const CLOCK_TICK_MS: u32 = 30_000;

/// The names of the projects, by id.
type Names = Rc<BTreeMap<String, String>>;

struct SectionOf {
    state: WorkflowState,
    title: Message,
    test_id: &'static str,
    fold_key: &'static str,
    is_folded: fn(&AppConfig) -> bool,
}

impl SectionOf {
    const ALL: [Self; 4] = [
        Self {
            state: WorkflowState::Running,
            title: msg!("Running", context: "workflow list section"),
            test_id: "workflows-running",
            fold_key: "workflowsRunningFolded",
            is_folded: |config| config.workflows_running_folded,
        },
        Self {
            state: WorkflowState::Paused,
            title: msg!("Paused", context: "workflow list section"),
            test_id: "workflows-paused",
            fold_key: "workflowsPausedFolded",
            is_folded: |config| config.workflows_paused_folded,
        },
        Self {
            state: WorkflowState::Draft,
            title: msg!("Draft", context: "workflow list section"),
            test_id: "workflows-draft",
            fold_key: "workflowsDraftFolded",
            is_folded: |config| config.workflows_draft_folded,
        },
        Self {
            state: WorkflowState::Done,
            title: msg!("Finished", context: "workflow list section"),
            test_id: "workflows-finished",
            fold_key: "workflowsFinishedFolded",
            is_folded: |config| config.workflows_finished_folded,
        },
    ];
}

#[derive(Debug, Clone, PartialEq)]
struct ProjectChip {
    id: String,
    name: String,
}

/// The projects a workflow has tasks in. When they do not fit, the first two and how many more there are.
#[component]
fn ProjectChips(projects: Vec<ProjectChip>, linked: bool) -> Element {
    let app = use_workflows_app();
    let (cell, measure) = (use_element_ref(), use_element_ref());
    let mut collapsed = use_signal(|| false);
    let can_collapse = projects.len() > SHOWN_PROJECT_CHIPS;
    let names: Vec<String> = projects
        .iter()
        .map(|project| project.name.clone())
        .collect();
    use_effect_on((can_collapse, names), {
        let (cell, measure) = (cell.clone(), measure.clone());
        move |(can_collapse, _)| {
            let mut show = move |next: bool| {
                if *collapsed.peek() != next {
                    collapsed.set(next);
                }
            };
            let (Some(cell), Some(measure)) = (cell.get(), measure.get().filter(|_| *can_collapse))
            else {
                show(false);
                return None;
            };
            let mut update = {
                let cell = cell.clone();
                move || {
                    show(f64::from(measure.scroll_width()) > f64::from(cell.client_width()) + 0.5)
                }
            };
            update();
            let sizes = SizeWatch::new(update)?;
            sizes.watch(&cell);
            Some(sizes)
        }
    });
    let shown = if collapsed() {
        SHOWN_PROJECT_CHIPS.min(projects.len())
    } else {
        projects.len()
    };
    let (shown, hidden) = projects.split_at(shown);
    let hidden_names: Vec<&str> = hidden.iter().map(|project| project.name.as_str()).collect();
    let hidden_names = hidden_names.join(", ");
    let hidden_count = hidden.len();
    let look = if linked {
        CARD_REST_CLASS
    } else {
        STATIC_CHIP_CLASS
    };
    let open_board = use_callback(move |(event, project_id): (MouseEvent, String)| {
        event.stop_propagation();
        show_project_board(&app, &project_id, None);
    });
    rsx! {
        span {
            onmounted: move |event| cell.keep(&event),
            class: "relative flex min-w-0 items-center gap-1 overflow-hidden",
            "data-testid": "workflows-row-projects",
            for project in shown.iter().cloned() {
                Pill {
                    key: "{project.id}",
                    shape: PillShape::Square,
                    size: PillSize::Card,
                    class: "min-w-0 max-w-full whitespace-nowrap transition-colors {look}",
                    "data-testid": "workflows-row-project",
                    "data-project-id": project.id.clone(),
                    onclick: linked
                        .then(|| {
                            let id = project.id.clone();
                            EventHandler::new(move |event| open_board.call((event, id.clone())))
                        }),
                    span { class: "min-w-0 truncate", {project.name} }
                }
            }
            if hidden_count > 0 {
                Tooltip {
                    label: hidden_names,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        Pill {
                            shape: PillShape::Square,
                            size: PillSize::Card,
                            class: "shrink-0 tabular-nums {STATIC_CHIP_CLASS}",
                            "data-testid": "workflows-row-projects-more",
                            attributes: tip,
                            {"+"}
                            {hidden_count.to_string()}
                        }
                    },
                }
            }
            if can_collapse {
                span {
                    onmounted: move |event| measure.keep(&event),
                    class: "pointer-events-none invisible absolute left-0 top-0 flex items-center gap-1 whitespace-nowrap",
                    "aria-hidden": "true",
                    for project in projects.iter().cloned() {
                        Pill {
                            key: "{project.id}",
                            shape: PillShape::Square,
                            size: PillSize::Card,
                            class: STATIC_CHIP_CLASS,
                            {project.name}
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn WorkflowActivityCell(live: Vec<WorkflowLiveTask>) -> Element {
    let app = use_workflows_app();
    let now = use_minute_now(&app);
    let Some(first) = live.first() else {
        return rsx! {
            span {
                class: "text-fg-faint",
                "data-testid": "workflows-row-activity",
                "data-activity-state": "none",
                "aria-hidden": "true",
                "-"
            }
        };
    };
    let rows = live.iter().map(|task| TooltipRow {
        id: Some(task.task_id.clone()),
        keys: Vec::new(),
        label: format!("#{} {}", task.display_id, task.line.tip_text),
        icon: match task.line.mark {
            ActivityLineMark::Finished => None,
            ActivityLineMark::Mark(mark) => Some(rsx! {
                ActivityMark { mark, size: 12.0, class: activity_line_mark_class(task.line.tone) }
            }),
        },
    });
    let tip = (live.len() > 1).then(|| ActivityCellTip {
        label: t!(
            "{count, plural, one {# task running} other {# tasks running}}",
            count = live.len()
        ),
        rows: rows.collect(),
    });
    #[expect(clippy::cast_precision_loss, reason = "a time in milliseconds")]
    let now = now as f64;
    rsx! {
        ActivityCellContent {
            line: first.line.clone(),
            now,
            tip,
            test_id: "workflows-row-activity",
        }
    }
}

/// `now` stands still for a row whose clock does, so such a row is not drawn again for it.
#[component]
fn WorkflowRow(
    entry: Shared<WorkflowListEntry>,
    shown_state: WorkflowState,
    names: Names,
    linked: bool,
    now: f64,
) -> Element {
    let app = use_workflows_app();
    let summary = &entry.summary;
    let workflow = &summary.workflow;
    let time = app.board.others.local_time();
    let span_ms = run_span_ms(summary, now, &time.zone);
    let live_state = use_workflow_live_state(summary);
    let projects = entry.project_ids.iter().filter_map(|project_id| {
        Some(ProjectChip {
            id: project_id.clone(),
            name: names.get(project_id)?.clone(),
        })
    });
    let projects: Vec<ProjectChip> = projects.collect();
    let open = {
        let entry = entry.clone();
        move |_| {
            let workflows_page = &app.board.workflows_page;
            workflows_page.open_workflow(
                &entry.home_project_id,
                &entry.summary.workflow.id,
                None,
                None,
            );
        }
    };
    let title = workflow.title.clone();
    let live = if shown_state == WorkflowState::Running {
        live_state.live
    } else {
        Vec::new()
    };
    rsx! {
        div {
            onclick: open,
            class: "{ROW_GRID} group/row h-10 cursor-pointer select-none px-3 hover:bg-surface-hover/50 focus-within:bg-surface-hover/50",
            "data-testid": "workflows-row",
            "data-workflow-id": workflow.id.clone(),
            "data-state": shown_state.as_str(),
            span { class: "flex min-w-0 items-center gap-2",
                WorkflowGlyph { color_slot: workflow.color_slot }
                Tooltip {
                    label: title.clone(),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            class: "min-w-0 truncate text-left text-sm font-medium text-fg focus:outline-none",
                            "data-testid": "workflows-row-name",
                            ..tip,
                            {title.clone()}
                        }
                    },
                }
            }
            span { class: "flex min-w-0",
                WorkflowStateChip { state: shown_state }
            }
            span { class: "min-w-0 {CELL_PROJECTS}",
                ProjectChips { projects, linked }
            }
            span { class: "flex min-w-0",
                WorkflowProgressPill { counts: live_state.counts, stretch: true }
            }
            span {
                class: "flex min-w-0 text-xs",
                "data-testid": "workflows-row-activity-cell",
                WorkflowActivityCell { live }
            }
            span {
                class: "min-w-0 truncate text-xs tabular-nums text-fg-tertiary {CELL_CREATED}",
                "data-testid": "workflows-row-created",
                {time.format_publish_time(workflow.created_at.as_str())}
            }
            span { class: "min-w-0 items-center gap-1 text-xs tabular-nums text-fg-faint {CELL_DURATION}",
                if let Some(span_ms) = span_ms {
                    span {
                        class: "flex min-w-0 items-center gap-1",
                        "data-testid": "workflows-row-duration",
                        Icon {
                            icon: TIMER,
                            size: 12.0,
                            class: "shrink-0",
                            "aria-hidden": "true",
                        }
                        {format_duration(span_ms)}
                    }
                }
            }
            span { class: "flex items-center",
                Icon {
                    icon: CHEVRON_RIGHT,
                    size: 16.0,
                    class: "text-fg-faint/60 transition-colors group-hover/row:text-fg-muted",
                    "aria-hidden": "true",
                    "data-testid": "workflows-row-chevron",
                }
            }
        }
    }
}

/// A row of a section, with the state it stands under.
type RowOf = (Shared<WorkflowListEntry>, WorkflowState);

#[component]
fn Section(
    title: String,
    test_id: &'static str,
    fold_key: &'static str,
    folded: bool,
    rows: Vec<RowOf>,
    searching: bool,
    names: Names,
    linked: bool,
    now: f64,
) -> Element {
    let app = use_workflows_app();
    let toggle = move |_| {
        let patch = Map::from_iter([(fold_key.to_owned(), json!(!folded))]);
        drop(app.board.configs.update_config(ConfigPatch(patch)));
    };
    let show_rows = !folded || searching;
    rsx! {
        section {
            class: "overflow-hidden rounded-lg border border-edge",
            "data-testid": test_id,
            "data-folded": "{folded}",
            button {
                r#type: "button",
                onclick: toggle,
                "aria-expanded": "{show_rows}",
                class: "flex h-10 w-full items-center gap-2 bg-surface-hover/30 px-3 text-left text-sm font-semibold text-fg hover:bg-surface-raised",
                "data-testid": "{test_id}-toggle",
                Icon {
                    icon: if show_rows { CHEVRON_DOWN } else { CHEVRON_RIGHT },
                    size: 14.0,
                    class: "shrink-0 text-fg-muted",
                    "aria-hidden": "true",
                }
                span { {title} }
                CountBadge {
                    count: rows.len(),
                    variant: CountBadgeVariant::Tinted,
                    size: CountBadgeSize::Pill,
                    class: "text-fg-muted",
                    test_id: "{test_id}-count",
                }
            }
            if show_rows {
                div { class: "border-t border-edge",
                    for (entry , shown_state) in rows {
                        WorkflowRow {
                            key: "{entry.home_project_id}:{entry.summary.workflow.id}",
                            now: row_clock(&entry.summary, now),
                            entry,
                            shown_state,
                            names: names.clone(),
                            linked,
                        }
                    }
                }
            }
        }
    }
}

/// The list with its bar, for each of the ways it can look.
#[component]
fn ListFrame(children: Element) -> Element {
    rsx! {
        div {
            class: "flex h-full min-h-0 flex-col",
            "data-testid": "workflows-list",
            WorkflowsPageHeader { params: PopOutWorkflowsParams::default(),
                span { class: "flex h-8 items-center gap-2 px-1",
                    Icon {
                        icon: WORKFLOW,
                        size: 18.0,
                        class: "shrink-0 text-fg-muted",
                        "aria-hidden": "true",
                    }
                    h1 { class: "text-[15px] font-semibold text-fg", {t!("Workflows")} }
                }
            }
            {children}
        }
    }
}

#[component]
pub fn WorkflowsListBody() -> Element {
    let app = use_workflows_app();
    let (entries, loaded, load_failed) = use_store(app.board.workflows.store(), |state| {
        (
            state.entries.clone(),
            state.entries_loaded,
            state.entries_load_failed,
        )
    });
    let (projects, open_project_id) = use_store(app.board.projects.store(), |state| {
        (
            state.projects.clone(),
            state.current_id().map(str::to_owned),
        )
    });
    let folded = use_store(app.board.configs.store(), |state| {
        SectionOf::ALL.map(|section| (section.is_folded)(&state.config))
    });
    let mut query = use_signal(String::new);
    // `None` is every project, the ones that come later too.
    let mut project_filter = use_signal(|| None::<Vec<String>>);
    let has_counting = entries
        .iter()
        .any(|entry| is_run_span_counting(&entry.summary));
    let now = app.board.others.use_now(CLOCK_TICK_MS, has_counting);
    let linked = !app.board.others.is_pop_out_window();
    use_effect_on((), {
        let workflows = app.board.workflows.clone();
        move |()| {
            if !workflows.get().entries_loaded {
                drop(workflows.load_all_workflows());
            }
        }
    });
    if !loaded {
        if !load_failed {
            return rsx! {
                ListFrame {
                    CenteredSpinner { class: "flex-1 min-h-0", test_id: "workflows-loading" }
                }
            };
        }
        let workflows = app.board.workflows.clone();
        return rsx! {
            ListFrame {
                div {
                    class: "flex flex-1 min-h-0 flex-col items-center justify-center gap-2 px-8 text-center",
                    "data-testid": "workflows-load-failed",
                    span { class: "text-sm text-fg-secondary",
                        {t!("Failed to load the workflows")}
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| drop(workflows.load_all_workflows()),
                        class: "text-xs px-3 py-1 rounded bg-surface-raised hover:bg-surface-raised/80 text-fg-secondary transition-colors",
                        "data-testid": "workflows-load-retry",
                        {t!("Retry", context: "Action")}
                    }
                }
            }
        };
    }
    if entries.is_empty() {
        return rsx! {
            ListFrame {
                div {
                    class: "flex flex-1 min-h-0 flex-col items-center justify-center px-8 text-center",
                    "data-testid": "workflows-empty",
                    NoWorkflowsIllustration {}
                    div { class: "mt-[18px] text-lg font-semibold text-fg", {t!("No workflows")} }
                    div {
                        class: "mt-1.5 max-w-[460px] text-sm text-fg-muted",
                        "data-testid": "workflows-empty-line",
                        {t!("Linked tasks that run through your board on their own.")}
                    }
                    NewWorkflowMenu { variant: NewWorkflowPlace::Empty }
                    div {
                        class: "mt-3 text-sm text-fg-faint",
                        "data-testid": "workflows-empty-hint",
                        {t!("Or right-click a task and choose New workflow.")}
                    }
                }
            }
        };
    }
    let names: Names = Rc::new(
        projects
            .iter()
            .map(|project| (project.id.clone(), project.name.clone()))
            .collect(),
    );
    let zone = app.board.others.local_time().zone;
    let picker_items = projects.iter().map(|project| {
        let holds = |entry: &&Shared<WorkflowListEntry>| entry.project_ids.contains(&project.id);
        let count = entries.iter().filter(holds).count();
        #[expect(clippy::cast_precision_loss, reason = "a time in milliseconds")]
        let last_activity =
            js::parse_date(&project.last_opened, &zone).map_or(0.0, |time| time as f64);
        ProjectsPickerItem {
            id: project.id.clone(),
            name: project.name.clone(),
            last_activity_ms: Some(last_activity),
            count: u32::try_from(count).ok(),
            count_tip: Some(t!(
                "{count, plural, one {# workflow} other {# workflows}}",
                count = count
            )),
        }
    });
    let picker_items: Vec<ProjectsPickerItem> = picker_items.collect();
    let all_project_ids: Vec<String> = projects.iter().map(|project| project.id.clone()).collect();
    let live_filter = project_filter.read().as_ref().map(|picked| {
        let there = picked
            .iter()
            .filter(|project_id| all_project_ids.contains(project_id));
        there.cloned().collect::<Vec<_>>()
    });
    let selected_ids = live_filter
        .clone()
        .unwrap_or_else(|| all_project_ids.clone());
    let trimmed_query = js::trim(&query.read()).to_lowercase();
    let searching = !trimmed_query.is_empty();
    let mut visible: Vec<Shared<WorkflowListEntry>> = entries
        .iter()
        .filter(|entry| {
            let in_projects = live_filter
                .as_ref()
                .is_none_or(|picked| entry.project_ids.iter().any(|id| picked.contains(id)));
            let title = &entry.summary.workflow.title;
            in_projects && (!searching || title.to_lowercase().contains(&trimmed_query))
        })
        .cloned()
        .collect();
    // The original compares them by the language. They are all written the same way, so it comes out the same.
    visible.sort_by(|left, right| {
        right
            .summary
            .workflow
            .created_at
            .cmp(&left.summary.workflow.created_at)
    });
    let sections = SectionOf::ALL
        .into_iter()
        .zip(folded)
        .map(|(section, folded)| {
            let rows = visible.iter().filter_map(|entry| {
                let shown_state = workflow_shown_state(&entry.summary);
                (shown_state == section.state).then(|| (entry.clone(), section.state))
            });
            let rows: Vec<RowOf> = rows.collect();
            (section, folded, rows)
        });
    let sections: Vec<_> = sections
        .collect::<Vec<_>>()
        .into_iter()
        .filter(|(_, _, rows)| !rows.is_empty())
        .collect();
    let all_count = all_project_ids.len();
    rsx! {
        ListFrame {
            div {
                class: "flex shrink-0 items-center gap-2 px-4 pb-[14px] pt-4",
                "data-testid": "workflows-toolbar",
                ProjectsPicker {
                    projects: picker_items,
                    open_project_id,
                    selected_ids,
                    onchange: move |picked: Vec<String>| {
                        project_filter.set((picked.len() != all_count).then_some(picked));
                    },
                    test_id_prefix: "workflows-projects",
                    trigger_class: "w-56 shrink-0",
                }
                div { class: "relative min-w-0 flex-1",
                    Icon {
                        icon: SEARCH,
                        size: 14.0,
                        class: "pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-fg-muted",
                        "aria-hidden": "true",
                    }
                    input {
                        value: "{query}",
                        oninput: move |event| query.set(event.value()),
                        placeholder: t!("Search workflows"),
                        "aria-label": t!("Search workflows"),
                        class: "h-8 w-full max-w-sm rounded border border-edge-input bg-surface-control pl-8 pr-2 text-sm text-fg placeholder:text-fg-muted outline-none focus:border-accent",
                        "data-testid": "workflows-search",
                    }
                }
                NewWorkflowMenu { variant: NewWorkflowPlace::Toolbar }
            }
            div {
                class: "@container flex min-h-0 flex-1 flex-col px-4",
                "data-testid": "workflows-columns",
                div {
                    class: "{ROW_GRID} shrink-0 px-[13px] pb-2.5 text-[11px] font-semibold uppercase tracking-wide text-fg-faint",
                    "data-testid": "workflows-column-headers",
                    span { {t!("Name")} }
                    span { {t!("State", context: "workflow list column")} }
                    span { class: CELL_PROJECTS, {t!("Projects")} }
                    span { {t!("Progress")} }
                    span { {t!("Activity", context: "activity column")} }
                    span { class: CELL_CREATED, {t!("Created")} }
                    span { class: CELL_DURATION,
                        {t!("Duration", context: "workflow list column")}
                    }
                    span { "aria-hidden": "true" }
                }
                div {
                    class: "min-h-0 flex-1 space-y-4 overflow-y-auto pb-4",
                    "data-testid": "workflows-sections",
                    for (section , folded , rows) in sections {
                        Section {
                            key: "{section.test_id}",
                            title: section.title.show(),
                            test_id: section.test_id,
                            fold_key: section.fold_key,
                            folded,
                            rows,
                            searching,
                            names: names.clone(),
                            linked,
                            now,
                        }
                    }
                }
            }
        }
    }
}
