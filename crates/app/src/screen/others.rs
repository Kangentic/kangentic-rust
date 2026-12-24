//! What the board asks of screens that are not ported yet: small, but drawn as the original draws it before
//! anybody clicks. A dialog that is missing says so. Each part goes when the crate with the real one lands.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dioxus::core::{Runtime, current_scope_id};
use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::board_config;
use kangentic_core_link::Update;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::task_artifacts::artifact_display_name;
use kangentic_shared_content::board::prompts::{BoardPrompt, resolve_board_prompts};
use kangentic_shared_domain::sessions::{QueuePlace, queue_place_of};
use kangentic_shared_types::{
    AutomationTrigger, BoardPromptFiles, ColumnAutomation, ImportSource, Number, OrUnknown, Swimlane, Task,
    WorkflowBoardEnds, WorkflowColumnEnd, WorkflowRouteStep, WorkflowRouteStepState, WorkflowTaskPlace,
    WorkflowViewLink, WorkflowViewTask,
};
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_board::card_strip::CardStrip;
use kangentic_ui_board::open::{
    BoardOthers, CommandTerminalControl, CompletedTab, QueuedPlace, WorkflowCardStrip,
};
use kangentic_ui_common::activity_mark::ActivityMark;
use kangentic_ui_common::backlog::priority_meter::PriorityMeter;
use kangentic_ui_common::icon_slot::IconSlot;
use kangentic_ui_common::link_pill_classes::{CARD_REST_CLASS, CARD_SLOT_CLASS};
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_common::page::{Timeout, use_escape};
use kangentic_ui_common::pill::{PillShape, PillSize};
use kangentic_ui_common::stack_chevron::StackChevron;
use kangentic_ui_common::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_common::{Pill, Tooltip};
use kangentic_ui_dialogs::new_task_dialog::{NewTaskDialog, use_close_form};
use kangentic_ui_dialogs::task_changes_dialog::TaskChangesDialog;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::session_update_coalescer::ReloadKey;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{DOWNLOAD, LOADER_CIRCLE, TAGS, WALLPAPER, WORKFLOW};
use kangentic_ui_kit::link::use_core;
use kangentic_ui_stores::workflows_page::WorkflowOrigin;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::board::AutomationCounts;
use kangentic_ui_stores_board::screen::{Life, SESSIONS, Screens, use_effect_on, use_shown};
use kangentic_ui_stores_board::sessions::{
    CommandTerminalTone, CompletedTab as Tab, CompletedViewRequest, select_command_terminal_summary,
};

use crate::messages::{AppPushes, NOT_YET};

/// The board's stand-ins for screens to come.
#[derive(Default)]
pub struct Others {
    /// Set once the page is made, which needs this first.
    pub page: RefCell<Option<BoardPage>>,
}

/// The time, which moves every `tick_ms` while `is_on`.
pub fn use_clock(tick_ms: u32, is_on: bool) -> f64 {
    let mut now = use_signal(|| LocalTime::now().now);
    // Each new time sets the next timer.
    use_effect_on((is_on, now()), move |(is_on, _)| {
        let delay = i32::try_from(tick_ms).unwrap_or(i32::MAX);
        let next = is_on.then(|| Timeout::new(delay, move || now.set(LocalTime::now().now)));
        next.flatten()
    });
    now()
}

/// The prompts as they were read, and of which project.
type ReadPrompts = Option<(String, BoardPromptFiles)>;

/// `useProjectBoardPromptFiles`. A shut menu reads once. An open one reads as it opens and hears of changes.
fn use_prompt_files(project_path: Option<&str>, is_on: bool) -> Option<BoardPromptFiles> {
    let core = use_core();
    let mut read: Signal<ReadPrompts> = use_signal(|| None);
    let path = project_path.filter(|path| !path.is_empty()).map(str::to_owned);
    use_effect_on((path.clone(), is_on), move |(path, is_on)| {
        let (path, is_on) = (path.clone()?, *is_on);
        let (screens, scope) = (Screens::here(), current_scope_id());
        let life = Life::default();
        let newest = Rc::new(Cell::new(0_u32));
        let read_prompts = {
            let (core, path, life) = (core.clone(), path.clone(), life.clone());
            move || {
                let asked = newest.get() + 1;
                newest.set(asked);
                let (core, path) = (core.clone(), path.clone());
                let (life, newest) = (life.clone(), newest.clone());
                screens.spawn(async move {
                    let project_path = path.clone();
                    let message = board_config::GetPrompts { project_path };
                    let answer = core.request(&message).await;
                    if life.is_over() || newest.get() != asked {
                        return;
                    }
                    match answer {
                        Ok(files) => {
                            let now = Some((path, files));
                            // The work belongs to no component, and the signal to this one, which is still there.
                            Runtime::current().in_scope(scope, || {
                                if *read.peek() != now {
                                    read.set(now);
                                }
                            });
                        }
                        Err(error) => tracing::warn!("the prompts were not read: {error:?}"),
                    }
                });
            }
        };
        let is_known = read.peek().as_ref().is_some_and(|(known, _)| *known == path);
        // The core tells what it has as soon as somebody hears it, so that is the first read.
        let following = is_on.then(|| {
            let read_prompts = read_prompts.clone();
            core.follow::<AppPushes>(move |update| {
                let is_about_prompts = match &update {
                    Update::Whole { .. } => true,
                    Update::Change { change, .. } => {
                        let changed = change.read::<board_config::OnPromptsChanged>();
                        changed.is_some_and(|changed| changed.project_path == path)
                            || change.read::<board_config::OnChanged>().is_some()
                            || change.read::<board_config::OnLocalApplied>().is_some()
                    }
                };
                if is_about_prompts {
                    read_prompts();
                }
            })
        });
        if !is_on && !is_known {
            read_prompts();
        }
        Some((following, life.end_on_drop()))
    });
    let read = read.read();
    let (known, files) = read.as_ref()?;
    (Some(known) == path.as_ref()).then(|| files.clone())
}

const UNCOLORED: &str = "var(--color-fg-faint)";

struct TrackStop {
    column: WorkflowColumnEnd,
    /// `todo`, `done` or none.
    end: Option<&'static str>,
    state: WorkflowRouteStepState,
}

/// `trackStops`
fn track_stops(
    steps: &[WorkflowRouteStep],
    ends: &WorkflowBoardEnds,
    place: WorkflowTaskPlace,
) -> Vec<TrackStop> {
    let mut stops = Vec::new();
    if let Some(todo) = &ends.todo {
        let is_there = matches!(place, WorkflowTaskPlace::Planned | WorkflowTaskPlace::Todo);
        stops.push(TrackStop {
            column: todo.clone(),
            end: Some("todo"),
            state: if is_there {
                WorkflowRouteStepState::Current
            } else {
                WorkflowRouteStepState::Done
            },
        });
    }
    let visited = steps
        .iter()
        .filter(|step| step.state != WorkflowRouteStepState::Skipped);
    stops.extend(visited.map(|step| TrackStop {
        column: WorkflowColumnEnd {
            swimlane_id: step.swimlane_id.clone(),
            name: step.name.clone(),
            color: step.color.clone(),
            icon: step.icon.clone(),
        },
        end: None,
        state: step.state,
    }));
    if let Some(done) = &ends.done {
        let is_there = place == WorkflowTaskPlace::Done;
        stops.push(TrackStop {
            column: done.clone(),
            end: Some("done"),
            state: if is_there {
                WorkflowRouteStepState::Current
            } else {
                WorkflowRouteStepState::Ahead
            },
        });
    }
    stops
}

/// `WorkflowStepTrack` with bars alone.
#[component]
fn WorkflowStepTrack(strip: WorkflowCardStrip) -> Element {
    let bars = track_stops(&strip.steps, &strip.ends, strip.place)
        .into_iter()
        .map(|stop| {
            let color = stop.column.color.as_deref().unwrap_or(UNCOLORED);
            let name = stop.column.name.as_str();
            let (label, state, class, style) = match stop.state {
                WorkflowRouteStepState::Current => (
                    t!("{stopName}: now", stopName = name),
                    "current",
                    "block w-[15px] h-[6px] rounded-[3px]",
                    format!(
                        "background:{color};box-shadow:0 0 0 2px color-mix(in srgb, {color} 18%, transparent)"
                    ),
                ),
                WorkflowRouteStepState::Done => (
                    t!("{stopName}: done", stopName = name),
                    "done",
                    "block w-[11px] h-[4px] rounded-[2px]",
                    format!("background:{UNCOLORED};opacity:0.55"),
                ),
                _ => (
                    t!("{stopName}: next", stopName = name),
                    "ahead",
                    "block w-[11px] h-[4px] rounded-[2px]",
                    format!("background:color-mix(in srgb, {color} 45%, transparent)"),
                ),
            };
            let end = stop.end;
            let key = stop.column.swimlane_id;
            rsx! {
                Tooltip {
                    key: "{key}",
                    label: label.clone(),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        i {
                            role: "img",
                            aria_label: "{label}",
                            "data-step-state": state,
                            "data-step-end": end,
                            class,
                            style: "{style}",
                            ..tip,
                        }
                    },
                }
            }
        });
    rsx! {
        span { class: "inline-flex items-center gap-0.5 shrink-0", "data-testid": "workflow-step-track",
            {bars}
        }
    }
}

/// A toolbar button whose popover other crates own.
#[component]
fn ToolbarTrigger(
    label: String,
    test_id: &'static str,
    collapse: ToolbarControlCollapse,
    label_hidden: bool,
    icon: Element,
) -> Element {
    let tip = if label_hidden {
        label.clone()
    } else {
        String::new()
    };
    rsx! {
        div { class: "relative shrink-0",
            Tooltip {
                label: tip,
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        aria_label: "{label}",
                        class: "{POPOVER_TRIGGER} {collapse.button} {POPOVER_TRIGGER_REST}",
                        "data-testid": test_id,
                        ..tip,
                        {icon.clone()}
                        span { class: collapse.label, "{label}" }
                    }
                },
            }
        }
    }
}

const POPOVER_TRIGGER: &str = "flex items-center gap-1.5 py-1.5 text-sm border rounded transition-colors";
const POPOVER_TRIGGER_REST: &str = "text-fg-muted hover:text-fg border-edge/50 hover:bg-surface-hover/40";

#[component]
fn ArtifactsChip(names: Vec<String>, test_id: &'static str) -> Element {
    let count = names.len();
    let Some(first) = names.first().cloned() else {
        return VNode::empty();
    };
    let tip = if count > 1 {
        t!(
            "{count, plural, one {# artifact} other {# artifacts}}",
            count = count
        )
    } else {
        t!("Show artifacts")
    };
    let has_menu = count > 1;
    rsx! {
        span { class: CARD_SLOT_CLASS,
            Tooltip {
                label: tip,
                draw: move |tip: Vec<Attribute>| {
                    let mut attributes = tip;
                    attributes.push(Attribute::new("data-testid", test_id, None, false));
                    attributes.push(Attribute::new("data-artifact-count", count.to_string(), None, false));
                    if has_menu {
                        attributes.push(Attribute::new("aria-expanded", "false", None, false));
                        attributes.push(Attribute::new("aria-haspopup", "menu", None, false));
                    }
                    rsx! {
                        Pill {
                            shape: PillShape::Square,
                            size: PillSize::Card,
                            onclick: |event: MouseEvent| event.stop_propagation(),
                            class: "w-full min-w-0 transition-colors {CARD_REST_CLASS}",
                            attributes,
                            Icon { icon: WALLPAPER, size: 13.0, class: "flex-shrink-0" }
                            span { class: "min-w-0 truncate", "{first}" }
                            if has_menu {
                                StackChevron {}
                            }
                        }
                    }
                },
            }
        }
    }
}

/// Stands where a dialog comes that is not ported yet. It closes as that one does.
#[component]
fn DialogToCome(onclose: EventHandler<()>) -> Element {
    use_escape(true, move |_| onclose.call(()));
    rsx! {
        div {
            class: "fixed inset-0 bg-black/60 flex items-center justify-center z-50",
            "data-testid": "not-available-dialog",
            onclick: move |_| onclose.call(()),
            div {
                class: "rounded-lg border border-edge bg-surface-raised px-6 py-5 text-sm text-fg-muted shadow-xl",
                role: "dialog",
                onclick: |event| event.stop_propagation(),
                {NOT_YET}
            }
        }
    }
}

/// The form for a new task, which `crates/ui-dialogs` has.
#[component]
fn NewTask(swimlane_id: String, onclose: EventHandler<()>) -> Element {
    let close = use_close_form(move || onclose.call(()));
    rsx! {
        NewTaskDialog { swimlane_id, onclose: close }
    }
}

impl BoardOthers for Others {
    fn local_time(&self) -> LocalTime {
        LocalTime::now()
    }

    fn use_now(&self, tick_ms: u32, is_on: bool) -> f64 {
        use_clock(tick_ms, is_on)
    }

    fn use_queue_place(&self, session_id: Option<&str>) -> Option<QueuedPlace> {
        use_shown(&SESSIONS, session_id.map(str::to_owned), |state, session_id| {
            let place = queue_place_of(&state.queue_snapshot, session_id.as_deref()?)?;
            Some(match place {
                QueuePlace::Column { position, line, .. } => QueuedPlace {
                    position: Number::from(position as f64),
                    column_name: Some(line.column_name.clone()),
                },
                QueuePlace::Global { position, .. } => QueuedPlace {
                    position: Number::from(position as f64),
                    column_name: None,
                },
            })
        })
    }

    fn use_project_board_prompts(&self, project_path: Option<&str>, is_on: bool) -> Rc<Vec<BoardPrompt>> {
        let files = use_prompt_files(project_path, is_on);
        let language = kangentic_i18n::language();
        use_memo(use_reactive!(|(files, language)| {
            Rc::new(files.map_or_else(Vec::new, |files| resolve_board_prompts(&files, language)))
        }))()
    }

    fn reveal_task(&self, _: &str, _: &str) {}

    fn artifacts_card_chip(&self, task: Shared<Task>, test_id: &'static str) -> Element {
        let own = task
            .local_artifacts
            .iter()
            .flatten()
            .map(|artifact| artifact.name.clone());
        let links = task.artifacts.iter().map(artifact_display_name);
        let names: Vec<String> = own.chain(links).collect();
        rsx! {
            ArtifactsChip { names, test_id }
        }
    }

    fn workflow_card_strip(&self, strip: WorkflowCardStrip) -> Element {
        rsx! {
            CardStrip { "data-testid": "workflow-card-strip",
                {strip.leading.clone()}
                WorkflowStepTrack { strip }
            }
        }
    }

    fn workflow_glyph(&self, color_slot: Number) -> Element {
        let color = self.workflow_color(color_slot);
        rsx! {
            Icon { icon: WORKFLOW, size: 12.0, stroke_width: 2.0, class: "shrink-0", style: "color: {color}" }
        }
    }

    fn workflow_strip_label(&self, icon: Element, label: String, class: &'static str) -> Element {
        rsx! {
            span { class: "inline-flex items-center text-xs min-w-0 {class}",
                span { class: "inline-flex shrink-0", {icon} }
                Tooltip {
                    label: label.clone(),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span { class: "truncate", ..tip, "{label}" }
                    },
                }
            }
        }
    }

    fn workflow_color(&self, color_slot: Number) -> String {
        // Whole names: Tailwind leaves a color out of the styles when no source names it.
        let color = match color_slot.get().round() {
            2.0 => "var(--color-chart-2)",
            3.0 => "var(--color-chart-3)",
            4.0 => "var(--color-chart-4)",
            5.0 => "var(--color-chart-5)",
            slot if slot >= 6.0 => "var(--color-chart-6)",
            _ => "var(--color-chart-1)",
        };
        color.to_owned()
    }

    fn can_block(&self, task: &WorkflowViewTask) -> bool {
        task.place != WorkflowTaskPlace::Done
    }

    fn can_wait(&self, task: &WorkflowViewTask) -> bool {
        matches!(task.place, WorkflowTaskPlace::Planned | WorkflowTaskPlace::Todo)
    }

    fn transitive_reduction(&self, keys: &[String], links: &[WorkflowViewLink]) -> Vec<WorkflowViewLink> {
        let is_known = |key: &String| keys.contains(key);
        let valid = links.iter().filter(|link| {
            is_known(&link.blocker_key) && is_known(&link.blocked_key) && link.blocker_key != link.blocked_key
        });
        let valid: Vec<&WorkflowViewLink> = valid.collect();
        let mut next: HashMap<&str, Vec<&str>> = HashMap::new();
        for link in &valid {
            next.entry(&link.blocker_key).or_default().push(&link.blocked_key);
        }
        let after = |key: &str| next.get(key).cloned().unwrap_or_default();
        let is_said_already = |from: &str, to: &str| {
            let mut waiting: Vec<&str> = after(from).into_iter().filter(|middle| *middle != to).collect();
            let mut seen = HashSet::new();
            while let Some(current) = waiting.pop() {
                if current == to {
                    return true;
                }
                if seen.insert(current) {
                    waiting.extend(after(current));
                }
            }
            false
        };
        let mut seen = HashSet::new();
        valid
            .into_iter()
            .filter(|link| seen.insert((link.blocker_key.clone(), link.blocked_key.clone())))
            .filter(|link| !is_said_already(&link.blocker_key, &link.blocked_key))
            .cloned()
            .collect()
    }

    /// No page here has the Agent Monitor.
    fn current_workflow_origin(&self) -> Option<WorkflowOrigin> {
        let page = self.page.borrow().clone()?;
        let is_there = page.workflows_page.get().page_open;
        let project_id = page.project_id().filter(|_| !is_there)?;
        Some(WorkflowOrigin::Board { project_id })
    }

    fn priorities_popover(&self, collapse: ToolbarControlCollapse, label_hidden: bool) -> Element {
        rsx! {
            ToolbarTrigger {
                label: t!("Priorities", context: "toolbar button"),
                test_id: "manage-priorities-btn",
                collapse,
                label_hidden,
                icon: rsx! { PriorityMeter { level: 2, level_count: 5, color: "currentColor" } },
            }
        }
    }

    fn labels_popover(&self, collapse: ToolbarControlCollapse, label_hidden: bool) -> Element {
        rsx! {
            ToolbarTrigger {
                label: t!("Labels", context: "toolbar button"),
                test_id: "manage-labels-btn",
                collapse,
                label_hidden,
                icon: rsx! { Icon { icon: TAGS, size: 14.0, class: "shrink-0" } },
            }
        }
    }

    fn import_popover(
        &self,
        _: EventHandler<ImportSource>,
        collapse: ToolbarControlCollapse,
        label_hidden: bool,
    ) -> Element {
        rsx! {
            ToolbarTrigger {
                label: t!("Import Tasks"),
                test_id: "import-sources-btn",
                collapse,
                label_hidden,
                icon: rsx! { Icon { icon: DOWNLOAD, size: 14.0, class: "shrink-0" } },
            }
        }
    }

    fn use_command_terminal_control(&self, panel_open: bool) -> CommandTerminalControl {
        let page = self.page.borrow().clone();
        let project_id = page.and_then(|page| page.project_id());
        let (tone, count, opening) = use_shown(&SESSIONS, project_id, |state, project_id| {
            let summary = select_command_terminal_summary(
                &state.sessions,
                &state.session_activity,
                project_id.as_deref(),
            );
            (summary.tone, summary.count, state.command_bar_opening)
        });
        let tip = match (opening, panel_open, count, tone) {
            (true, ..) => t!("Resuming terminals..."),
            (_, true, ..) => t!("Hide Command Terminal"),
            (_, _, 0, _) => t!("No terminals running"),
            (.., CommandTerminalTone::Thinking) => t!(
                "{count, plural, one {# Command Terminal running (working)} other {# Command Terminals running (working)}}",
                count = count
            ),
            (.., CommandTerminalTone::Idle) => t!(
                "{count, plural, one {# Command Terminal running (needs you)} other {# Command Terminals running (needs you)}}",
                count = count
            ),
            (.., CommandTerminalTone::Rest) => t!(
                "{count, plural, one {# Command Terminal running (resting)} other {# Command Terminals running (resting)}}",
                count = count
            ),
        };
        CommandTerminalControl {
            tone,
            count,
            opening,
            tip,
            keys: (!panel_open && !opening).then(|| "commandBar.toggle".to_owned()),
        }
    }

    fn command_terminal_control_mark(
        &self,
        control: &CommandTerminalControl,
        size: f64,
        test_id_prefix: &'static str,
    ) -> Element {
        let (mark, tone, class) = match control.tone {
            CommandTerminalTone::Thinking => (ActivityMarkName::TerminalWorking, "thinking", "text-active"),
            CommandTerminalTone::Idle => (ActivityMarkName::TerminalIdle, "idle", "text-attention"),
            CommandTerminalTone::Rest => (ActivityMarkName::TerminalIdle, "rest", ""),
        };
        rsx! {
            IconSlot { size, class: "shrink-0",
                if control.opening {
                    Icon {
                        icon: LOADER_CIRCLE,
                        size: size - 2.0,
                        class: "animate-spin",
                        "data-testid": "{test_id_prefix}-opening",
                    }
                } else {
                    ActivityMark {
                        mark,
                        size,
                        class,
                        "data-testid": "{test_id_prefix}-icon",
                        "data-activity": tone,
                        "data-plus": "false",
                    }
                }
            }
        }
    }

    fn open_completed_task(&self, task_id: &str, tab: CompletedTab) {
        let Some(page) = self.page.borrow().clone() else {
            return;
        };
        let request = CompletedViewRequest {
            task_id: task_id.to_owned(),
            tab: match tab {
                CompletedTab::Conversation => Tab::Conversation,
                CompletedTab::Changes => Tab::Changes,
            },
            conversation_tab: None,
        };
        page.sessions.set(|state| state.request_completed_view(request));
        page.open_detail(task_id, false);
    }

    /// No page here has another project's board to forget.
    fn resync_board_after_monitor_write(&self, project_id: &str) {
        let page = self.page.borrow().clone();
        let Some(page) = page.filter(|page| page.project_id().as_deref() == Some(project_id)) else {
            return;
        };
        let (board, backlog) = (page.board.clone(), page.backlog.clone());
        page.session_updates
            .enqueue_reload(ReloadKey::Board, move || drop(board.load_board()));
        page.session_updates
            .enqueue_reload(ReloadKey::Backlog, move || drop(backlog.load_backlog()));
    }

    fn task_changes_dialog(&self, task: Shared<Task>, onclose: EventHandler<()>) -> Element {
        rsx! { TaskChangesDialog { task, onclose } }
    }

    fn new_task_dialog(&self, swimlane_id: &str, onclose: EventHandler<()>) -> Element {
        rsx! { NewTask { swimlane_id, onclose } }
    }

    fn completed_tasks_dialog(&self, onclose: EventHandler<()>) -> Element {
        rsx! { DialogToCome { onclose } }
    }

    fn board_manager_dialog(&self, _: Option<&str>, onclose: EventHandler<()>) -> Element {
        rsx! { DialogToCome { onclose } }
    }

    /// Every enabled one, as if each could run.
    fn runnable_automation_counts(
        &self,
        automations: &[&ColumnAutomation],
        _: &Swimlane,
        _: Option<bool>,
        _: Option<bool>,
    ) -> AutomationCounts {
        let mut counts = AutomationCounts::default();
        for automation in automations.iter().filter(|automation| automation.enabled) {
            match automation.trigger {
                OrUnknown::Known(AutomationTrigger::Enter) => counts.enter += 1,
                OrUnknown::Known(AutomationTrigger::TurnEnd) => counts.turn_end += 1,
                OrUnknown::Known(AutomationTrigger::Exit) => counts.exit += 1,
                OrUnknown::Unknown(_) => {}
            }
        }
        counts
    }
}
