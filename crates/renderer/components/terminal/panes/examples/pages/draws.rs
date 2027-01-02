//! The components from their JSON props: `fixtures/record/draw.ts` is this for the original. The tests and the walks
//! draw with it.

use std::future::ready;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    PopOutTaskParams, RateLimitWindow, Task, TaskDetailBundleConfig, TaskMoveInput,
    TaskUnarchiveInput, TaskUpdateInput,
};
use kangentic_ui_common::overlays::popover_position::PopoverVertical;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_stores_board::sessions::PaneViewMode;
use kangentic_ui_stores_board::{Rows, Running, Shared, start};
use kangentic_ui_task_detail::task_detail_host::TaskDetailActions;
use kangentic_ui_task_detail::{TaskDetailHost, TaskDetailHostProvider};
use kangentic_ui_terminal::activity_log::ActivityLog;
use kangentic_ui_terminal::context_bar::ContextBar;
use kangentic_ui_terminal::context_bar::by_tool_table::ByToolTable;
use kangentic_ui_terminal::context_bar::context_bar_fold::ContextBarFoldId;
use kangentic_ui_terminal::context_bar::context_bar_overflow::{
    ContextBarOverflow, ContextBarOverflowItem,
};
use kangentic_ui_terminal::context_bar::context_bar_popover::{
    AliasPopoverOption, ContextBarPopover, PopoverOption,
};
use kangentic_ui_terminal::context_bar::elapsed_time::ElapsedTime;
use kangentic_ui_terminal::context_bar::model_effort_picker::{
    ModelEffortPicker, ModelEffortTarget, PickerMode, RuntimePatch,
};
use kangentic_ui_terminal::context_bar::pre_spawn_context_bar::PreSpawnContextBar;
use kangentic_ui_terminal::context_bar::profile_picker::ProfilePicker;
use kangentic_ui_terminal::context_bar::queued_context_bar::QueuedContextBar;
use kangentic_ui_terminal::context_bar::rate_limit_meter::RateLimitTrack;
use kangentic_ui_terminal::context_bar::tool_breakdown_popover::{
    ToolBreakdownPopover, ToolBreakdownSource,
};
use kangentic_ui_terminal::file_drop_overlay::FileDropOverlay;
use kangentic_ui_terminal::monitor::monitor_body::MonitorBody;
use kangentic_ui_terminal::monitor::monitor_card::MonitorCard;
use kangentic_ui_terminal::monitor::monitor_summary_cards::MonitorSummaryCards;
use kangentic_ui_terminal::monitor::monitor_table::MonitorTable;
use kangentic_ui_terminal::monitor::monitor_toolbar::MonitorToolbar;
use kangentic_ui_terminal::open::FileDrop;
use kangentic_ui_terminal::shell_pane::ShellPane;
use kangentic_ui_terminal::terminal_panel::TerminalPanel;
use kangentic_ui_terminal::terminal_tab::TerminalTab;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::board::main_process::MainProcess;
use super::board::read;

/// Hears what a component tells the one that draws it.
#[derive(Clone)]
pub struct Told(pub Rc<MainProcess>);

impl Told {
    pub fn say(&self, what: Value) {
        self.0.tell("told", what);
    }

    fn handler<Heard: 'static>(
        &self,
        say: impl Fn(Heard) -> Value + 'static,
    ) -> EventHandler<Heard> {
        let told = self.clone();
        EventHandler::new(move |heard| told.say(say(heard)))
    }
}

/// The props of one case.
#[derive(Clone, PartialEq)]
pub struct Given(pub Value);

impl Given {
    fn get<T: DeserializeOwned>(&self, name: &str) -> T {
        read(self.0.get(name).unwrap_or(&Value::Null))
    }

    fn or<T: DeserializeOwned>(&self, name: &str, default: T) -> T {
        self.get::<Option<T>>(name).unwrap_or(default)
    }

    fn list(&self, name: &str) -> Vec<Given> {
        let list: Vec<Value> = self.or(name, Vec::new());
        list.into_iter().map(Given).collect()
    }
}

fn options(props: &Given, name: &str) -> Vec<PopoverOption> {
    let option = |option: &Given| PopoverOption {
        value: option.get("value"),
        label: option.get("label"),
        one_million_value: option.get("oneMillionValue"),
        context_label: option.get("contextLabel"),
    };
    props.list(name).iter().map(option).collect()
}

fn alias_options(props: &Given) -> Vec<AliasPopoverOption> {
    let option = |option: &Given| AliasPopoverOption {
        value: option.get("value"),
        label: option.get("label"),
        target: option.get("target"),
        title: option.get("title"),
    };
    props.list("aliasOptions").iter().map(option).collect()
}

#[component]
fn Popover(given: Given) -> Element {
    let props = given;
    let trigger = use_element_ref();
    rsx! {
        ContextBarPopover {
            trigger,
            title: props.get::<String>("title"),
            alias_options: alias_options(&props),
            options: options(&props, "options"),
            pinned_options: options(&props, "pinnedOptions"),
            current_value: props.get::<Option<String>>("currentValue"),
            expand_to_current: props.or("expandToCurrent", true),
            swimlane_default: props.get::<Option<String>>("swimlaneDefault"),
            swimlane_default_label: props.get::<Option<String>>("swimlaneDefaultLabel"),
            onselect: |_| {},
            onclose: |()| {},
            test_id: props.get::<Option<String>>("testId"),
        }
    }
}

#[component]
fn Tools(given: Given) -> Element {
    let props = given;
    let trigger = use_element_ref();
    rsx! {
        ToolBreakdownPopover {
            trigger,
            source: ToolBreakdownSource::Rows(props.get("rows")),
            placement: PopoverVertical::Below,
            onclose: |()| {},
            test_id: props.get::<Option<String>>("testId"),
        }
    }
}

#[component]
fn Overflow(given: Given) -> Element {
    let props = given;
    let button = use_element_ref();
    let ids: Vec<String> = props.get("items");
    let items = ids.into_iter().filter_map(|id| {
        Some(ContextBarOverflowItem {
            id: ContextBarFoldId::from_name(&id)?,
            node: rsx! { span { "{id}" } },
        })
    });
    rsx! {
        ContextBarOverflow {
            button,
            items: items.collect::<Vec<_>>(),
            open: props.get::<bool>("open"),
            onopenchange: |_| {},
        }
    }
}

#[component]
fn Drop(given: Given) -> Element {
    let props = given;
    let drop = FileDrop {
        file_drag_active: props.get("fileDragActive"),
        hovering_overlay: props.get("hoveringOverlay"),
        handle_overlay_drag_enter: use_callback(|_| {}),
        handle_overlay_drag_leave: use_callback(|_| {}),
        handle_overlay_drag_over: use_callback(|_| {}),
        handle_overlay_drop: use_callback(|_| {}),
    };
    rsx! { FileDropOverlay { drop } }
}

/// A pick as the original's object has it: what it leaves as it is has no field.
fn written(patch: &RuntimePatch) -> Value {
    let mut fields = Map::new();
    for (name, value) in [("model", &patch.model), ("effort", &patch.effort)] {
        if let Some(value) = value {
            fields.insert(name.to_owned(), json!(value));
        }
    }
    Value::Object(fields)
}

fn picker(props: &Given, told: &Told) -> Element {
    let target: Value = props.get("target");
    let target = match target["taskId"].as_str() {
        Some(task_id) => ModelEffortTarget::Task {
            task_id: task_id.to_owned(),
        },
        None => ModelEffortTarget::Session {
            oninject: told.handler(|patch: RuntimePatch| json!(["inject", written(&patch)])),
        },
    };
    let mode: String = props.get("mode");
    rsx! {
        ModelEffortPicker {
            target,
            agent: props.get::<Option<String>>("agent"),
            live_model_name: props.get::<Option<String>>("liveModelName"),
            live_model_id: props.get::<Option<String>>("liveModelId"),
            live_effort: props.get::<Option<String>>("liveEffort"),
            telemetry_landed: props.or("telemetryLanded", false),
            mode: if mode == "live" { PickerMode::Live } else { PickerMode::Prespawn },
        }
    }
}

/// Does nothing. A bar of a task writes nothing through its host.
struct NoActions;

impl TaskDetailActions for NoActions {
    fn update_task(&self, _: TaskUpdateInput) -> Running<Result<Shared<Task>, CaughtError>> {
        nothing()
    }

    fn delete_task(&self, _: &str) -> Running<Result<(), CaughtError>> {
        nothing()
    }

    fn move_task(&self, _: TaskMoveInput, _: bool) -> Running<Result<bool, CaughtError>> {
        nothing()
    }

    fn unarchive_task(&self, _: TaskUnarchiveInput) -> Running<Result<bool, CaughtError>> {
        nothing()
    }

    fn send_to_backlog(&self, _: &str) -> Running<Result<(), CaughtError>> {
        nothing()
    }

    fn archive_task(&self, _: &str) {}

    fn update_attachment_count(&self, _: &str, _: i32) {}

    fn refresh(&self) -> Running<()> {
        start(drop, ready(()))
    }

    fn is_move_confirm_pending(&self) -> bool {
        false
    }

    fn open_column_manager(&self, _: &str) {}

    fn use_live_task_title(&self, _: &str) -> Option<String> {
        None
    }
}

fn nothing<Answer: 'static>() -> Running<Result<Answer, CaughtError>> {
    start(drop, ready(Err(CaughtError::default())))
}

/// The host of the drawn task, as far as the props say.
fn host(props: &Given) -> TaskDetailHost {
    let host = Given(props.0["host"].clone());
    TaskDetailHost {
        project_id: host.or("projectId", String::new()),
        project_path: String::new(),
        default_agent: host.get("defaultAgent"),
        swimlanes: host.or("swimlanes", Rows::default()),
        boards: host.or("boards", Vec::new()),
        shortcuts: Shared::default(),
        config: Rc::new(TaskDetailBundleConfig {
            label_colors: IndexMap::new(),
            default_base_branch: String::new(),
            worktrees_enabled: false,
            agent_execution: IndexMap::new(),
            browser_enabled: false,
        }),
        shortcuts_suppressed: false,
        can_open_conversation: false,
        has_column_manager: false,
        actions: Rc::new(NoActions),
    }
}

/// A component by its name.
pub fn whole(component: &str, props: &Given) -> Element {
    let told = use_context::<Told>();
    // A handler that is there, or not.
    let handler = |name: &str, says: &'static str| {
        props
            .or(name, false)
            .then(|| told.handler(move |()| json!([says])))
    };
    match component {
        "ActivityLog" => rsx! {
            ActivityLog {
                active: props.get::<bool>("active"),
                session_ids: props.get::<Vec<String>>("sessionIds"),
                task_labels: Shared::new(props.get("taskLabels")),
            }
        },
        "ByToolTable" => rsx! { ByToolTable { rows: props.get::<Vec<_>>("rows") } },
        "ContextBar" => rsx! {
            ContextBar {
                session_id: props.get::<String>("sessionId"),
                agent_fallback: props.get::<Option<String>>("agentFallback"),
            }
        },
        "ContextBarOverflow" => rsx! { Overflow { given: props.clone() } },
        "ContextBarPopover" => rsx! { Popover { given: props.clone() } },
        "ElapsedTime" => rsx! {
            ElapsedTime { started_at: props.get::<String>("startedAt"), class: props.or("className", String::new()) }
        },
        "FileDropOverlay" => rsx! { Drop { given: props.clone() } },
        "ModelEffortPicker" => picker(props, &told),
        "MonitorBody" => rsx! { MonitorBody {} },
        "MonitorCard" => rsx! {
            MonitorCard {
                row: Shared::new(props.get("row")),
                label_colors: Rc::new(props.get("labelColors")),
                dense: props.or("dense", false),
                onopen: |_| {},
                hide_project: props.or("hideProject", false),
            }
        },
        "MonitorSummaryCards" => {
            rsx! { MonitorSummaryCards { rows: props.get::<Rows<_>>("rows") } }
        }
        "MonitorTable" => rsx! {
            MonitorTable {
                rows: props.get::<Vec<_>>("rows"),
                onopen: |_| {},
                hide_project_column: props.or("hideProjectColumn", false),
            }
        },
        "MonitorToolbar" => rsx! {
            MonitorToolbar {
                view: Shared::new(props.get("view")),
                rows: props.get::<Vec<_>>("rows"),
                visible_count: props.get::<usize>("visibleCount"),
            }
        },
        "PreSpawnContextBar" => {
            rsx! { PreSpawnContextBar { task_id: props.get::<String>("taskId") } }
        }
        "ProfilePicker" => rsx! { ProfilePicker { task_id: props.get::<String>("taskId") } },
        "QueuedContextBar" => rsx! {
            TaskDetailHostProvider { value: host(props),
                QueuedContextBar { task: props.get("task") }
            }
        },
        "RateLimitTrack" => match props.get::<Option<String>>("className").as_deref() {
            Some("w-24") => rsx! {
                RateLimitTrack { limit_window: props.get::<Option<RateLimitWindow>>("limitWindow"), now: props.get::<f64>("now"), class: "w-24" }
            },
            _ => rsx! {
                RateLimitTrack { limit_window: props.get::<Option<RateLimitWindow>>("limitWindow"), now: props.get::<f64>("now") }
            },
        },
        "ShellPane" => rsx! {
            ShellPane {
                session_id: props.get::<String>("sessionId"),
                panel_mode: props.get::<Option<PaneViewMode>>("panelMode"),
                onexpand: handler("canExpand", "expand"),
                oncollapse: handler("canCollapse", "collapse"),
                pop_out_params: props.get::<Option<PopOutTaskParams>>("popOutParams"),
            }
        },
        "TerminalPanel" => rsx! {
            TerminalPanel {
                collapsed: props.or("collapsed", false),
                show_content: props.or("showContent", true),
                ontogglecollapse: handler("canToggle", "toggle"),
            }
        },
        "TerminalTab" => rsx! {
            TerminalTab {
                session_id: props.get::<String>("sessionId"),
                task_id: props.get::<String>("taskId"),
                active: props.get::<bool>("active"),
                release_escape_when_pointer_outside: props.or("releaseEscapeWhenPointerOutside", false),
                defer_container_resize: props.or("deferContainerResize", false),
                immediate_panel_resize: props.or("immediatePanelResize", false),
            }
        },
        "ToolBreakdownPopover" => rsx! { Tools { given: props.clone() } },
        other => rsx! { "There is no {other}" },
    }
}
