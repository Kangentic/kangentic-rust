//! The stores the original puts on `window.__zustandStores`, with the fields the specs write and the actions they
//! call. The names are the ones in use under `tests/ui/`, not all there are.

use kangentic_devtools_screens::renderer::state_mirror::PreviewStores;
use kangentic_devtools_screens::renderer::store_state::StateValue;
use kangentic_shared_types::{
    ActivityReason, ActivityState, BacklogTask, BoardProfile, ConfigPatch, ConversationTabRequest,
    MonitorView, Number, OnboardingStepKey, ProjectCreateInput, ProjectGroupCreateInput, Session,
    SessionUsage, Task, TaskMoveInput, TaskUnarchiveInput, ThemeMode,
};
use kangentic_ui_stores::accounts::{Accounts, AccountsField, AccountsState};
use kangentic_ui_stores::announcements::{Announcements, AnnouncementsField, AnnouncementsState};
use kangentic_ui_stores::backlog::{Backlog, BacklogField, BacklogState};
use kangentic_ui_stores::config::{ConfigField, ConfigState, Configs};
use kangentic_ui_stores::dictation::{DictationField, DictationState, DictationTarget, DictationTargetKind};
use kangentic_ui_stores::knowledge_graph::{KnowledgeGraph, KnowledgeGraphField, KnowledgeGraphState};
use kangentic_ui_stores::monitor::{Monitor, MonitorField, MonitorState};
use kangentic_ui_stores::pop_out::{PopOutField, PopOutState, PopOuts};
use kangentic_ui_stores::projects::{Projects, ProjectsField, ProjectsState};
use kangentic_ui_stores::sessions::{DetailOptions, SessionReplica};
use kangentic_ui_stores::toasts::{
    Callback, NewToast, ToastAction, ToastActionIcon, ToastStay, Toasts, ToastsField, ToastsState,
};
use kangentic_ui_stores::usage_dashboard::{
    LoadStats, UsageDashboard, UsageDashboardField, UsageDashboardState,
};
use kangentic_ui_stores::window::{InProject, ToastVariant};
use kangentic_ui_stores::workflows::{Workflows, WorkflowsField, WorkflowsState};
use kangentic_ui_stores::workflows_page::{
    WorkflowOrigin, WorkflowsPage, WorkflowsPageField, WorkflowsPageState,
};
use kangentic_ui_stores::{Shared, State, Store};
use kangentic_ui_stores_board::board::{CompletingTask, PendingChangesInfo};
use kangentic_ui_stores_board::sessions::BrowserOpenOptions;
use kangentic_ui_stores_board::{Board, BoardField, BoardState, SessionField, SessionState, Sessions};
use kangentic_ui_windows::store::types::FractionalRect;
use kangentic_ui_windows::store::window_store::{
    OpenWindow, WindowManager, WindowManagers, WindowStoreField, WindowStoreState,
};
use kangentic_ui_windows::tiling::tree_ops::TileInsertSide;
use serde::Deserialize;
use serde_json::Value;

use crate::store_view::{Answer, Arguments, StoreView, View};
use crate::{actions, fields};

/// An action that gives nothing back.
macro_rules! done {
    ($call:expr) => {{
        $call;
        Answer::Nothing
    }};
}

/// Every name on `window.__zustandStores` (`src/renderer/App.tsx`).
pub const STORE_NAMES: [&str; 20] = [
    "board",
    "backlog",
    "config",
    "project",
    "session",
    "window",
    "monitor",
    "commandWindow",
    "knowledgeGraphWindows",
    "monitorWindows",
    "workflowsWindows",
    "workflowsPage",
    "usageDashboard",
    "knowledgeGraph",
    "popOut",
    "dictation",
    "announcements",
    "accounts",
    "toast",
    "workflow",
];

/// Whether the original's store has no such member either, so that a spec reads `undefined` there.
///
/// The specs that drop a card on Done wait for `activeTask` to be other than `null`, and in the original only the
/// board's component has it.
#[must_use]
pub fn is_absent_in_original(store: &str, member: &str) -> bool {
    matches!((store, member), ("board", "activeTask"))
}

/// The stores of the page. One the app's root has not made yet is `None`.
#[derive(Clone)]
pub struct PageStores {
    pub board: Board,
    pub backlog: Backlog,
    pub configs: Configs,
    pub projects: Projects,
    pub replica: SessionReplica,
    pub sessions: Sessions,
    pub pop_outs: PopOuts,
    pub toasts: Toasts,
    pub workflows: Workflows,
    pub workflows_page: WorkflowsPage,
    pub windows: Option<WindowManagers>,
    pub monitor: Option<Monitor>,
    pub usage_dashboard: Option<UsageDashboard>,
    pub knowledge_graph: Option<KnowledgeGraph>,
    pub dictation: Option<Store<DictationState>>,
    pub announcements: Option<Announcements>,
    pub accounts: Option<Accounts>,
}

/// The two handles of the session store.
#[derive(Clone)]
struct BothSessions {
    replica: SessionReplica,
    panels: Sessions,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct DetailWish {
    initial_edit: bool,
    artifacts_view: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct BrowserWish {
    hold: bool,
    project_id: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CompletingWish {
    gated: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StatsWish {
    force: bool,
    even_if_closed: bool,
}

/// `DictationTarget`, without the elements, which no spec gives.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TargetWish {
    session_id: Option<String>,
    kind: Option<DictationTargetKind>,
    #[serde(default)]
    will_submit: bool,
    #[serde(default)]
    concealed: bool,
}

/// `ToastInput`. Its functions are in the arguments.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToastWish {
    title: String,
    title_tag: Option<String>,
    message: String,
    variant: Option<String>,
    since: Option<String>,
    #[serde(default)]
    on_open: Value,
    #[serde(default)]
    reported: bool,
    #[serde(default)]
    persistent: bool,
    duration_ms: Option<Number>,
    action: Option<ActionWish>,
    #[serde(default)]
    on_dismiss: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActionWish {
    label: String,
    icon: Option<IconWish>,
    #[serde(default)]
    on_click: Value,
}

/// `ToastActionIcon`, which the port only writes.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum IconWish {
    Review,
    Settings,
    Retry,
    Update,
}

impl From<IconWish> for ToastActionIcon {
    fn from(wish: IconWish) -> Self {
        match wish {
            IconWish::Review => Self::Review,
            IconWish::Settings => Self::Settings,
            IconWish::Retry => Self::Retry,
            IconWish::Update => Self::Update,
        }
    }
}

fn new_toast(wish: ToastWish, arguments: &Arguments) -> NewToast {
    let callback = |value: &Value| {
        let function = arguments.function(value)?;
        Some(Callback::new(move || function()))
    };
    let variant = match wish.variant.as_deref() {
        Some("success") => ToastVariant::Success,
        Some("warning") => ToastVariant::Warning,
        Some("error") => ToastVariant::Error,
        _ => ToastVariant::Info,
    };
    let stay = if wish.persistent {
        ToastStay::Persistent {
            action: wish.action.map(|action| ToastAction {
                label: action.label,
                icon: action.icon.map(ToastActionIcon::from),
                on_click: callback(&action.on_click).unwrap_or_else(|| Callback::new(|| ())),
            }),
            on_dismiss: callback(&wish.on_dismiss),
        }
    } else {
        ToastStay::Timed {
            duration_ms: wish.duration_ms,
        }
    };
    NewToast {
        title: wish.title,
        title_tag: wish.title_tag,
        message: wish.message,
        variant,
        since: wish.since,
        on_open: callback(&wish.on_open),
        reported: wish.reported,
        stay,
    }
}

/// An argument the original gives a default: none is the open project, and `null` is no project.
fn in_project(arguments: &mut Arguments) -> Result<InProject, serde_json::Error> {
    if arguments.values.is_empty() {
        return Ok(InProject::Open);
    }
    arguments.take::<Option<String>>().map(InProject::Named)
}

/// Runs a change of the state alone.
fn change<S: State>(store: &Store<S>, change: impl FnOnce(&mut S)) -> Answer {
    store.set(change);
    Answer::Nothing
}

fn window_view(name: &'static str, manager: &WindowManager) -> Box<dyn StoreView> {
    let store = manager.store().clone();
    let reads = store.clone();
    Box::new(View {
        name,
        store,
        handle: manager.clone(),
        read: Box::new(move || {
            let state = serde_json::to_value(&*reads.get()).map_err(|error| error.to_string())?;
            Ok(StateValue::from(state))
        }),
        field_name: WindowStoreField::as_str,
        write: fields!(WindowStoreState { "focusedWindowId" => focused_window_id, }),
        actions: actions!(|windows: WindowManager, _rest| {
            "openWindow"(input: OpenWindow) => Answer::now(&windows.open_window(input)),
            "closeWindow"(id: String) => done!(windows.close_window(&id)),
            "focusWindow"(id: String) => done!(windows.focus_window(&id)),
            "parkWindow"(id: String) => done!(windows.park_window(&id)),
            "maximizeWindow"(id: String) => done!(windows.maximize_window(&id)),
            "setGeometry"(id: String, geometry: FractionalRect) => done!(windows.set_geometry(&id, geometry)),
            "setTileTreeRect"(rect: FractionalRect) => done!(windows.set_tile_tree_rect(rect)),
            "setExpandedWindow"(id: Option<String>) => done!(windows.set_expanded_window(id.as_deref())),
            "dockIntoWindow"(dragged: String, target: String, side: TileInsertSide) => {
                done!(windows.dock_into_window(&dragged, &target, side))
            },
            "retainWindows"(project_id: String, anchors: Vec<String>) => {
                done!(windows.retain_windows(&project_id, &anchors))
            },
        }),
    })
}

/// Reads through the names of the developer tools, which know what the original keeps as a `Map` or a `Set`.
fn reads(stores: &PreviewStores, name: &'static str) -> Box<dyn Fn() -> Result<StateValue, String>> {
    let stores = stores.clone();
    Box::new(move || {
        stores
            .state(name)
            .unwrap_or_else(|| Err("no such store".to_owned()))
    })
}

impl PageStores {
    fn preview(&self) -> PreviewStores {
        let mut stores = PreviewStores {
            backlog: self.backlog.store().clone(),
            board: self.board.store().clone(),
            config: self.configs.store().clone(),
            pop_out: self.pop_outs.store().clone(),
            project: self.projects.store().clone(),
            session: self.sessions.store().clone(),
            toast: self.toasts.store().clone(),
            workflow: self.workflows.store().clone(),
            workflows_page: self.workflows_page.store().clone(),
            ..PreviewStores::default()
        };
        if let Some(accounts) = &self.accounts {
            stores.accounts = accounts.store().clone();
        }
        if let Some(announcements) = &self.announcements {
            stores.announcements = announcements.store().clone();
        }
        if let Some(dictation) = &self.dictation {
            stores.dictation = dictation.clone();
        }
        if let Some(knowledge_graph) = &self.knowledge_graph {
            stores.knowledge_graph = knowledge_graph.store().clone();
        }
        if let Some(monitor) = &self.monitor {
            stores.monitor = monitor.store().clone();
        }
        if let Some(usage_dashboard) = &self.usage_dashboard {
            stores.usage_dashboard = usage_dashboard.store().clone();
        }
        stores
    }

    /// The views of all stores there are.
    #[must_use]
    pub fn views(&self) -> Vec<Box<dyn StoreView>> {
        let preview = self.preview();
        let mut views = vec![
            self.board(&preview),
            self.backlog(&preview),
            self.config(&preview),
            self.project(&preview),
            self.session(&preview),
            self.pop_out(&preview),
            self.toast(&preview),
            self.workflow(&preview),
            self.workflows_page(&preview),
        ];
        if let Some(windows) = &self.windows {
            views.extend([
                window_view("window", &windows.board),
                window_view("commandWindow", &windows.command),
                window_view("monitorWindows", &windows.monitor),
                window_view("knowledgeGraphWindows", &windows.knowledge_graph),
                window_view("workflowsWindows", &windows.workflows),
            ]);
        }
        views.extend(self.later(&preview));
        views
    }

    fn board(&self, preview: &PreviewStores) -> Box<dyn StoreView> {
        Box::new(View {
            name: "board",
            store: self.board.store().clone(),
            handle: self.board.clone(),
            read: reads(preview, "board"),
            field_name: BoardField::as_str,
            write: fields!(BoardState {
                "activeView" => active_view,
                "automations" => automations,
                "hydrated" => hydrated,
                "loading" => loading,
                "swimlanes" => swimlanes,
                "tasks" => tasks,
            }),
            actions: actions!(|board: Board, rest| {
                "closeBoardManager"() => change(board.store(), BoardState::close_board_manager),
                "deleteTask"(id: String) => Answer::may_fail(board.delete_task(&id)),
                "finalizeCompletion"() => Answer::ends(board.finalize_completion()),
                "loadBoard"() => Answer::ends(board.load_board()),
                "loadBoardProfiles"() => Answer::ends(board.load_board_profiles()),
                "loadShortcuts"() => Answer::ends(board.load_shortcuts()),
                "moveTask"(input: TaskMoveInput, skip_confirmation: Option<bool>) => {
                    // Its project has no default in the original, and it takes the open one for a missing one.
                    let project = in_project(rest)?;
                    Answer::gives(board.move_task(input, skip_confirmation == Some(true), project))
                },
                "reorderSwimlanes"(ids: Vec<String>) => {
                    let project = in_project(rest)?;
                    Answer::ends(board.reorder_swimlanes(ids, project))
                },
                "requestDoneConfirmDirect"(
                    task: Shared<Task>, input: TaskMoveInput, changes: PendingChangesInfo
                ) => change(board.store(), |state| state.request_done_confirm_direct(&task, input, changes)),
                "requestNewTask"() => change(board.store(), BoardState::request_new_task),
                "saveBoardProfiles"(profiles: Vec<BoardProfile>) => {
                    let project = in_project(rest)?;
                    Answer::gives(board.save_board_profiles(profiles, project))
                },
                "setActiveView"(view: kangentic_ui_stores_board::board::BoardView) => {
                    done!(board.set_active_view(view))
                },
                "setBoardSearchQuery"(query: String) => {
                    change(board.store(), |state| state.board_search_query = query)
                },
                "setCompletingTask"(
                    completing: Option<Shared<CompletingTask>>, wish: Option<CompletingWish>
                ) => done!(board.set_completing_task(completing.as_ref(), wish.unwrap_or_default().gated)),
                "setConfigWarnings"(warnings: Vec<String>) => {
                    change(board.store(), |state| state.set_config_warnings(warnings))
                },
                "unarchiveTask"(input: TaskUnarchiveInput) => Answer::gives(board.unarchive_task(input)),
            }),
        })
    }

    fn backlog(&self, preview: &PreviewStores) -> Box<dyn StoreView> {
        Box::new(View {
            name: "backlog",
            store: self.backlog.store().clone(),
            handle: self.backlog.clone(),
            read: reads(preview, "backlog"),
            field_name: BacklogField::as_str,
            write: fields!(BacklogState {
                "backlogLabelFilters" => label_filters,
                "backlogPriorityFilters" => priority_filters,
                "backlogSearchQuery" => search_query,
                "showNewDialog" => show_new_dialog,
            }),
            actions: actions!(|backlog: Backlog, _rest| {
                "deleteItem"(id: String) => Answer::may_fail(backlog.delete_item(&id)),
                "loadBacklog"() => Answer::ends(backlog.load_backlog()),
                "setEditingItem"(item: Option<Shared<BacklogTask>>) => {
                    change(backlog.store(), |state| state.editing_item = item)
                },
            }),
        })
    }

    fn config(&self, preview: &PreviewStores) -> Box<dyn StoreView> {
        Box::new(View {
            name: "config",
            store: self.configs.store().clone(),
            handle: self.configs.clone(),
            read: reads(preview, "config"),
            field_name: ConfigField::as_str,
            write: fields!(ConfigState {
                "agentList" => agent_list,
                "config" => config,
                "globalConfig" => global_config,
                "lastSettingsTab" => last_settings_tab,
                "projectOverrides" => project_overrides,
            }),
            actions: actions!(|configs: Configs, rest| {
                "loadAgentList"(force: Option<bool>) => Answer::may_fail(configs.load_agent_list(force)),
                "loadConfig"() => Answer::may_fail(configs.load_config()),
                "markOnboardingStepCompleted"(project_id: String, step: OnboardingStepKey) => {
                    change(configs.store(), |state| state.mark_onboarding_step_completed(&project_id, step))
                },
                "openProjectSettings"(path: String, name: String, tab: Option<String>) => {
                    done!(configs.open_project_settings(&path, &name, tab.as_deref()))
                },
                "saveCommandTerminalPanelPlaces"() => {
                    done!(configs.save_command_terminal_panel_places(rest.take()?))
                },
                "setLastSettingsTab"(tab: String) => {
                    change(configs.store(), |state| state.set_last_settings_tab(&tab))
                },
                "setOnboardingChecklistOpen"(open: bool) => {
                    change(configs.store(), |state| state.set_onboarding_checklist_open(open))
                },
                "setSettingsOpen"(open: bool) => done!(configs.set_settings_open(open)),
                "setThemePreview"(theme: Option<ThemeMode>) => {
                    change(configs.store(), |state| state.set_theme_preview(theme))
                },
                "setWalkthroughStep"(step: Option<OnboardingStepKey>) => {
                    change(configs.store(), |state| state.set_walkthrough_step(step))
                },
                "updateConfig"(patch: ConfigPatch) => Answer::may_give(configs.update_config(patch)),
            }),
        })
    }

    fn project(&self, preview: &PreviewStores) -> Box<dyn StoreView> {
        Box::new(View {
            name: "project",
            store: self.projects.store().clone(),
            handle: self.projects.clone(),
            read: reads(preview, "project"),
            field_name: ProjectsField::as_str,
            write: fields!(ProjectsState { "currentProject" => current_project, }),
            actions: actions!(|projects: Projects, _rest| {
                "createGroup"(input: ProjectGroupCreateInput) => {
                    Answer::may_give(projects.create_group(&input))
                },
                "createProject"(input: ProjectCreateInput) => {
                    Answer::may_give(projects.create_project(&input))
                },
                "deleteProject"(id: String) => Answer::may_give(projects.delete_project(&id)),
                "loadCurrent"() => Answer::ends(projects.load_current()),
                "loadProjects"() => Answer::ends(projects.load_projects()),
                "openProject"(id: String) => Answer::gives(projects.open_project(&id)),
                "reorderProjects"(ids: Vec<String>) => Answer::ends(projects.reorder_projects(ids)),
                "setProjectGroup"(id: String, group_id: Option<String>) => {
                    Answer::ends(projects.set_project_group(&id, group_id.as_deref()))
                },
                "toggleGroupCollapsed"(id: String) => Answer::ends(projects.toggle_group_collapsed(&id)),
            }),
        })
    }

    fn session(&self, preview: &PreviewStores) -> Box<dyn StoreView> {
        Box::new(View {
            name: "session",
            store: self.sessions.store().clone(),
            handle: BothSessions {
                replica: self.replica.clone(),
                panels: self.sessions.clone(),
            },
            read: reads(preview, "session"),
            field_name: SessionField::as_str,
            write: fields!(SessionState {
                "_sessionByTaskId" => session_by_task_id,
                "activeSessionId" => active_session_id,
                "browserGuestTasks" => browser_guest_tasks,
                "browserHeldTasks" => browser_held_tasks,
                "commandBarVisible" => command_bar_visible,
                "latestRateLimits" => latest_rate_limits,
                "mobileTerminalStreamedSessionIds" => mobile_terminal_streamed_session_ids,
                "sessionActivity" => session_activity,
                "sessionEvents" => session_events,
                "sessionFirstOutput" => session_first_output,
                "sessionUsage" => session_usage,
                "sessions" => sessions,
                "spawnProgress" => spawn_progress,
                "transientSessions" => transient_sessions,
            }),
            actions: actions!(|session: BothSessions, _rest| {
                "markFirstOutput"(id: String) => done!(session.replica.mark_first_output(&id)),
                "requestBrowserNavigate"(owner: String, url: String) => {
                    done!(session.panels.request_browser_navigate(&owner, &url))
                },
                "requestCommandTerminalResume"(project_id: String, slot: String, agent_session: String) => {
                    change(session.panels.store(), |state| {
                        state.request_command_terminal_resume(&project_id, &slot, &agent_session);
                    })
                },
                "requestHideCommandBar"() => {
                    change(session.panels.store(), SessionState::request_hide_command_bar)
                },
                "requestTaskEdit"(task_id: String) => done!(session.replica.request_task_edit(&task_id)),
                "resumeSession"(task_id: String, prompt: Option<String>, project_id: Option<String>) => {
                    let resumed = session.replica.resume_session(
                        &task_id,
                        prompt.as_deref(),
                        project_id.as_deref(),
                    );
                    Answer::may_give(resumed)
                },
                "selectActiveSession"(id: Option<String>) => {
                    done!(session.replica.select_active_session(id.as_deref()))
                },
                "setActiveSession"(id: Option<String>) => {
                    change(session.panels.store(), |state| state.active_session_id = id)
                },
                "setBrowserGuest"(task_id: String, web_contents_id: i64) => {
                    change(session.panels.store(), |state| state.set_browser_guest(&task_id, web_contents_id))
                },
                "setBrowserOpen"(task_id: String, open: bool, wish: Option<BrowserWish>) => {
                    let wish = wish.unwrap_or_default();
                    let options = BrowserOpenOptions { hold: wish.hold, project_id: wish.project_id };
                    done!(session.panels.set_browser_open(&task_id, open, &options))
                },
                "setCommandBarVisible"(visible: bool) => {
                    change(session.panels.store(), |state| state.command_bar_visible = visible)
                },
                "setConversationSessionId"(id: Option<String>, tab: Option<Shared<ConversationTabRequest>>) => {
                    done!(session.replica.set_conversation_session_id(id.as_deref(), tab))
                },
                "setDetailTaskId"(task_id: Option<String>, wish: Option<DetailWish>) => {
                    let wish = wish.unwrap_or_default();
                    let options = DetailOptions {
                        initial_edit: wish.initial_edit,
                        artifacts_view: wish.artifacts_view,
                    };
                    done!(session.replica.set_detail_task_id(task_id.as_deref(), options))
                },
                "setDividerRatio"(task_id: String, ratio: Number) => {
                    done!(session.panels.set_divider_ratio(&task_id, ratio))
                },
                "setPendingCommandLabel"(task_id: String, label: String) => {
                    done!(session.replica.set_pending_command_label(&task_id, &label))
                },
                "setPendingDetailWindowsProjectId"(project_id: Option<String>) => {
                    change(session.panels.store(), |state| state.pending_detail_windows_project_id = project_id)
                },
                "setPendingOpenCommandTerminal"(value: bool) => {
                    change(session.panels.store(), |state| state.pending_open_command_terminal = value)
                },
                "setScrollToTurnUuid"(turn: Option<String>) => {
                    change(session.panels.store(), |state| state.scroll_to_turn_uuid = turn)
                },
                "setSpawnProgress"(task_id: String, label: Option<String>) => {
                    done!(session.replica.set_spawn_progress(&task_id, label.as_deref()))
                },
                "suspendSession"(task_id: String, project_id: Option<String>) => {
                    Answer::may_fail(session.replica.suspend_session(&task_id, project_id.as_deref()))
                },
                "syncSessions"() => Answer::gives(session.replica.sync_sessions()),
                "toggleArtifactsOpen"(task_id: String) => done!(session.panels.toggle_artifacts_open(&task_id)),
                "updateActivity"(id: String, activity: ActivityState, reason: Option<ActivityReason>) => {
                    done!(session.replica.update_activity(&id, activity, reason))
                },
                "updateUsage"(id: String, usage: SessionUsage) => {
                    done!(session.replica.update_usage(&id, usage))
                },
                "upsertSession"(row: Shared<Session>) => done!(session.replica.upsert_session(&row)),
            }),
        })
    }

    fn pop_out(&self, preview: &PreviewStores) -> Box<dyn StoreView> {
        Box::new(View {
            name: "popOut",
            store: self.pop_outs.store().clone(),
            handle: self.pop_outs.clone(),
            read: reads(preview, "pop-out"),
            field_name: PopOutField::as_str,
            write: fields!(PopOutState {}),
            actions: actions!(|pop_outs: PopOuts, _rest| {
                "setOpen"(keys: Vec<String>) => change(pop_outs.store(), |state| state.set_open(keys)),
            }),
        })
    }

    fn toast(&self, preview: &PreviewStores) -> Box<dyn StoreView> {
        Box::new(View {
            name: "toast",
            store: self.toasts.store().clone(),
            handle: self.toasts.clone(),
            read: reads(preview, "toast"),
            field_name: ToastsField::as_str,
            write: fields!(ToastsState {}),
            actions: actions!(|toasts: Toasts, rest| {
                "addToast"(input: ToastWish) => Answer::now(&toasts.add_toast(new_toast(input, rest))),
                "dismissToast"(id: String) => change(toasts.store(), |state| state.dismiss_toast(&id)),
            }),
        })
    }

    fn workflow(&self, preview: &PreviewStores) -> Box<dyn StoreView> {
        Box::new(View {
            name: "workflow",
            store: self.workflows.store().clone(),
            handle: self.workflows.clone(),
            read: reads(preview, "workflow"),
            field_name: WorkflowsField::as_str,
            write: fields!(WorkflowsState {}),
            actions: actions!(|workflows: Workflows, _rest| {
                "clearLinks"() => done!(workflows.clear_links()),
                "showLinks"(task_id: String, home_project_id: String, workflow_id: String) => {
                    Answer::ends(workflows.show_links(&task_id, &home_project_id, &workflow_id))
                },
            }),
        })
    }

    fn workflows_page(&self, preview: &PreviewStores) -> Box<dyn StoreView> {
        Box::new(View {
            name: "workflowsPage",
            store: self.workflows_page.store().clone(),
            handle: self.workflows_page.clone(),
            read: reads(preview, "workflows-page"),
            field_name: WorkflowsPageField::as_str,
            write: fields!(WorkflowsPageState {}),
            actions: actions!(|page: WorkflowsPage, _rest| {
                "close"() => done!(page.close()),
                "openWorkflow"(
                    home: String, workflow_id: String, task_key: Option<String>, origin: Option<WorkflowOrigin>
                ) => done!(page.open_workflow(&home, &workflow_id, task_key.as_deref(), origin)),
            }),
        })
    }

    /// The stores of screens that joined the app later than the board.
    fn later(&self, preview: &PreviewStores) -> Vec<Box<dyn StoreView>> {
        let mut views: Vec<Box<dyn StoreView>> = Vec::new();
        if let Some(monitor) = &self.monitor {
            views.push(Box::new(View {
                name: "monitor",
                store: monitor.store().clone(),
                handle: monitor.clone(),
                read: reads(preview, "monitor"),
                field_name: MonitorField::as_str,
                write: fields!(MonitorState {}),
                actions: actions!(|monitor: Monitor, rest| {
                    "setView"() => {
                        // A part of the view. The rest of it stays.
                        let mut view = serde_json::to_value(&*monitor.get().view)?;
                        let part: serde_json::Map<String, Value> = rest.take()?;
                        if let Value::Object(members) = &mut view {
                            members.extend(part);
                        }
                        let next: MonitorView = serde_json::from_value(view)?;
                        done!(monitor.set_view(|view| *view = next))
                    },
                    "toggle"() => done!(monitor.toggle()),
                }),
            }));
        }
        if let Some(usage_dashboard) = &self.usage_dashboard {
            views.push(Box::new(View {
                name: "usageDashboard",
                store: usage_dashboard.store().clone(),
                handle: usage_dashboard.clone(),
                read: reads(preview, "usage-dashboard"),
                field_name: UsageDashboardField::as_str,
                write: fields!(UsageDashboardState { "period" => period, }),
                actions: actions!(|usage: UsageDashboard, _rest| {
                    "loadDashboardStats"(wish: Option<StatsWish>) => {
                        let wish = wish.unwrap_or_default();
                        Answer::ends(usage.load_dashboard_stats(LoadStats {
                            force: wish.force,
                            even_if_closed: wish.even_if_closed,
                        }))
                    },
                    "open"() => done!(usage.open()),
                }),
            }));
        }
        if let Some(knowledge_graph) = &self.knowledge_graph {
            views.push(Box::new(View {
                name: "knowledgeGraph",
                store: knowledge_graph.store().clone(),
                handle: knowledge_graph.clone(),
                read: reads(preview, "knowledge-graph"),
                field_name: KnowledgeGraphField::as_str,
                write: fields!(KnowledgeGraphState {}),
                actions: actions!(|graph: KnowledgeGraph, _rest| {
                    "askInGraph"(question: String, project_id: Option<String>) => {
                        done!(graph.ask_in_graph(&question, project_id.as_deref()))
                    },
                    "loadSnapshot"(project_id: Option<String>) => {
                        Answer::ends(graph.load_snapshot(project_id.as_deref()))
                    },
                }),
            }));
        }
        if let Some(dictation) = &self.dictation {
            views.push(Box::new(View {
                name: "dictation",
                store: dictation.clone(),
                handle: dictation.clone(),
                read: reads(preview, "dictation"),
                field_name: DictationField::as_str,
                write: fields!(DictationState {}),
                actions: actions!(|dictation: Store<DictationState>, _rest| {
                    "beginRecording"(id: String, target: TargetWish) => {
                        let target = DictationTarget {
                            session_id: target.session_id,
                            kind: target.kind,
                            will_submit: target.will_submit,
                            concealed: target.concealed,
                            ..DictationTarget::default()
                        };
                        change(dictation, |state| state.begin_recording(&id, target))
                    },
                    "setFinalizing"() => change(dictation, DictationState::set_finalizing),
                }),
            }));
        }
        if let Some(announcements) = &self.announcements {
            views.push(Box::new(View {
                name: "announcements",
                store: announcements.store().clone(),
                handle: (),
                read: reads(preview, "announcements"),
                field_name: AnnouncementsField::as_str,
                write: fields!(AnnouncementsState {}),
                actions: actions!(|_none: (), _rest| {}),
            }));
        }
        if let Some(accounts) = &self.accounts {
            views.push(Box::new(View {
                name: "accounts",
                store: accounts.store().clone(),
                handle: (),
                read: reads(preview, "accounts"),
                field_name: AccountsField::as_str,
                write: fields!(AccountsState {}),
                actions: actions!(|_none: (), _rest| {}),
            }));
        }
        views
    }
}
