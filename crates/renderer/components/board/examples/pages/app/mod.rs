//! The app around the board, filled from JSON: `{ board, session, config, projects, workflows, backlog, ssh, popOut }`,
//! each with the fields the original's store has. The tests draw with it too, from the recordings.

#![expect(
    clippy::panic,
    reason = "a page whose data does not read as expected shows nothing useful"
)]

mod keyboard;
pub mod main_process;
mod others;
mod outside;
mod popover;
mod quiet;

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::git::CheckPendingChanges;
use kangentic_artifact_viewer::bridge::messages::sessions::GetActivityStats;
use kangentic_artifact_viewer::bridge::messages::tasks;
use kangentic_core_link::Failure;
use kangentic_shared_content::board::prompts::{
    BoardPrompt, BoardPromptTag, resolve_board_prompts,
};
use kangentic_shared_types::{
    ActivityStatsSnapshot, AppConfig, BoardPromptFiles, Session, Task, TaskMoveInput,
    WorkflowDetail,
};
use kangentic_ui_board::board_page::{BoardPage, BoardParts, use_board_page_provider};
use kangentic_ui_board::browser_page::{BrowserFocus, BrowserMicrotasks};
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::session_update_coalescer::SessionUpdates;
use kangentic_ui_hooks::use_keybinding::Shortcuts;
use kangentic_ui_hooks::window::WindowFocus;
use kangentic_ui_kit::drag::{DragHelp, DragNews, Over, provide_drag_help};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_stores::backlog::{Backlog, BacklogState};
use kangentic_ui_stores::config::{ConfigState, Configs};
use kangentic_ui_stores::pop_out::{PopOutState, PopOuts};
use kangentic_ui_stores::projects::{Projects, ProjectsState};
use kangentic_ui_stores::sessions::{SessionNeighbors, SessionReplica};
use kangentic_ui_stores::ssh::{SshHosts, SshState};
use kangentic_ui_stores::toasts::Toasts;
use kangentic_ui_stores::updater::Updater;
use kangentic_ui_stores::workflows::{LinkFocus, Workflows, WorkflowsState};
use kangentic_ui_stores::workflows_page::WorkflowsPage;
use kangentic_ui_stores_board::board::{DoneMove, PendingDoneConfirm};
use kangentic_ui_stores_board::screen::{BOARD, SESSIONS, show_store};
use kangentic_ui_stores_board::sessions::{plan_transient_recovery, set_sessions};
use kangentic_ui_stores_board::{Board, BoardState, SessionState, Sessions, Shared, Store};
use kangentic_ui_utils_board::activity_reason_start::ReasonStarts;
use kangentic_ui_utils_board::dnd_accessibility::{
    DragOver, drag_cancelled_text, drag_dropped_text, drag_instructions, drag_moved_text,
    drag_started_text, sortable_role_description,
};
use kangentic_ui_utils_text::rebind_state::RebindCapture;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use keyboard::FocusWay;
use main_process::MainProcess;
use others::Others;
use outside::AppOutside;
use quiet::{AlwaysHere, Quiet};

/// A value of the data, or none where the data says nothing.
pub fn read<T: DeserializeOwned>(value: &Value) -> T {
    match serde_json::from_value(value.clone()) {
        Ok(read) => read,
        Err(error) => panic!("{error} in {value}"),
    }
}

/// Puts what the data has in the fields of a state, by their names in the original.
macro_rules! filled {
    ($data:expr, $state:ident; $($rest:tt)*) => { filled!($data, over <$state>::default(); $($rest)*) };
    ($data:expr, over $state:expr; $($field:ident $name:literal),* $(,)?) => {{
        let mut state = $state;
        for (name, value) in $data.as_object().into_iter().flatten() {
            match name.as_str() {
                $($name => state.$field = read(value),)*
                _ => panic!("nothing fills {name}"),
            }
        }
        state
    }};
}

/// Lays one object over another, as `deepMergeConfig` does. A list replaces a list.
fn lay_over(under: &mut Value, over: &Value) {
    match (under, over) {
        (Value::Object(under), Value::Object(over)) => {
            for (name, value) in over {
                lay_over(under.entry(name.clone()).or_insert(Value::Null), value);
            }
        }
        (under, over) => *under = over.clone(),
    }
}

fn config_state(data: &Value) -> ConfigState {
    let mut state = ConfigState::default();
    if let Some(settings) = data.get("config") {
        let mut config = serde_json::to_value(AppConfig::default()).unwrap_or_default();
        lay_over(&mut config, settings);
        state.config = read(&config);
        state.global_config = state.config.clone();
    }
    if let Some(agents) = data.get("agentList") {
        state.agent_list = read(agents);
        state.agent_list_loaded = true;
    }
    state.config_loaded = true;
    state
}

fn session_state(data: &Value) -> SessionState {
    let mut data = data.clone();
    let sessions = data
        .as_object_mut()
        .and_then(|data| data.remove("sessions"));
    let mut state = filled!(data, SessionState;
        session_usage "sessionUsage", session_activity "sessionActivity",
        session_activity_reason "sessionActivityReason", session_message_trails "sessionMessageTrails",
        session_first_output "sessionFirstOutput", session_events "sessionEvents",
        queue_snapshot "queueSnapshot", pending_command_label "pendingCommandLabel",
        spawn_progress "spawnProgress", browser_open_tasks "browserOpenTasks",
        browser_guest_tasks "browserGuestTasks", browser_crashed_tasks "browserCrashedTasks",
        browser_offscreen_tasks "browserOffscreenTasks", command_bar_visible "commandBarVisible",
        command_bar_opening "commandBarOpening", detail_task_id "detailTaskId",
        active_session_id "activeSessionId",
    );
    let sessions: Vec<Shared<Session>> = sessions.as_ref().map(read).unwrap_or_default();
    set_sessions(&mut state, sessions);
    if let Some(terminals) = plan_transient_recovery(&state.sessions, &state.transient_sessions) {
        state.transient_sessions = Shared::new(terminals);
    }
    state
}

fn prompt(data: &Value) -> BoardPrompt {
    let text = |name: &str| read::<String>(&data[name]);
    BoardPrompt {
        id: text("id"),
        name: text("name"),
        body: text("body"),
        icon: text("icon"),
        tag: match data["tag"].as_str() {
            Some("team") => BoardPromptTag::Team,
            Some("personal") => BoardPromptTag::Personal,
            _ => BoardPromptTag::BuiltIn,
        },
        file: None,
        starter_id: None,
    }
}

/// A move a menu asked for, which waits for a yes.
fn done_confirm(data: &Value) -> Shared<PendingDoneConfirm> {
    let task: Shared<Task> = read(&data["task"]);
    let input = TaskMoveInput {
        task_id: task.id.clone(),
        target_swimlane_id: String::new(),
        target_position: None,
    };
    Shared::new(PendingDoneConfirm {
        task,
        how: DoneMove::Direct { input },
        changes: read(data),
    })
}

/// The windows that are open, which the original keeps as the names of an object.
fn pop_out_state(data: &Value) -> PopOutState {
    let keys = data["openInstanceKeys"].as_object().into_iter().flatten();
    PopOutState {
        open_instance_keys: Shared::new(keys.map(|(key, _)| key.clone()).collect()),
    }
}

fn workflows_state(data: &Value) -> WorkflowsState {
    let mut data = data.clone();
    let focus = data
        .as_object_mut()
        .and_then(|data| data.remove("linkFocus"));
    let mut state = filled!(data, WorkflowsState;
        project_id "projectId", summaries "summaries", home_summaries "homeSummaries",
        superseded_by "supersededBy");
    state.link_focus = focus.map(|focus| {
        Shared::new(LinkFocus {
            task_id: read(&focus["taskId"]),
            home_project_id: read(&focus["homeProjectId"]),
            detail: read(&focus["detail"]),
            kept: read(&focus["kept"]),
        })
    });
    state
}

/// Puts the fields `data` has over those of a state.
pub fn board_state(state: BoardState, data: &Value) -> BoardState {
    let mut data = data.clone();
    let confirm = data
        .as_object_mut()
        .and_then(|data| data.remove("pendingDoneConfirm"));
    let mut state = filled!(data, over state;
        tasks "tasks", swimlanes "swimlanes", archived_tasks "archivedTasks",
        archived_total_count "archivedTotalCount", recently_archived_id "recentlyArchivedId",
        completing_task "completingTask", new_task_request_nonce "newTaskRequestNonce",
        new_task_dismiss_nonce "newTaskDismissNonce",
        completing_task_ids "completingTaskIds", lane_pins "lanePins", config_warnings "configWarnings", loading "loading",
        hydrated "hydrated", active_view "activeView", priority_filters "priorityFilters",
        label_filters "labelFilters", board_search_query "boardSearchQuery", automations "automations",
        automations_loaded "automationsLoaded", board_manager_open "boardManagerOpen",
        board_manager_initial_id "boardManagerInitialId", pending_move_confirm "pendingMoveConfirm",
        pending_config_change "pendingConfigChange");
    if let Some(confirm) = confirm {
        state.pending_done_confirm = (!confirm.is_null()).then(|| done_confirm(&confirm));
    }
    state
}

/// The page, with the time held at `now` when there is one.
fn board_page(
    data: &Value,
    now: Option<LocalTime>,
    core: Core,
    main: Rc<MainProcess>,
) -> BoardPage {
    let part = |name: &str| data.get(name).cloned().unwrap_or(Value::Null);
    // A project that saved none has the built-in ones, as the demo's has.
    let prompts: Vec<BoardPrompt> = data.get("prompts").and_then(Value::as_array).map_or_else(
        || {
            let files = data.get("promptFiles").map_or_else(
                || BoardPromptFiles {
                    team: Vec::new(),
                    local: Vec::new(),
                },
                read,
            );
            resolve_board_prompts(&files, kangentic_i18n::language())
        },
        |prompts| prompts.iter().map(prompt).collect(),
    );
    let details: Vec<WorkflowDetail> = data.get("workflowDetails").map(read).unwrap_or_default();
    let is_held = now.is_some();
    let quiet = Rc::new(Quiet::here(
        now.as_ref()
            .map_or_else(|| LocalTime::now().now, |now| now.now),
        details,
        main,
    ));
    let projects_state = filled!(part("projects"), ProjectsState;
        projects "projects", current_project "currentProject");
    let others = Rc::new(Others {
        time: now,
        project_id: projects_state.current_id().map(str::to_owned),
        prompts: Rc::new(prompts),
        page: RefCell::default(),
    });
    let configs = Configs::new(Store::new(config_state(&part("config"))), quiet.clone());
    let toasts = Toasts::new(Store::default(), quiet.clone(), configs.clone());
    let projects = Projects::new(Store::new(projects_state), quiet.clone(), configs.clone());
    let pop_outs = PopOuts::new(Store::new(pop_out_state(&part("popOut"))), quiet.clone());
    let neighbors = SessionNeighbors {
        configs: configs.clone(),
        updater: Updater::new(Store::default(), quiet.clone()),
        reasons: Rc::new(ReasonStarts::default()),
    };
    let session_store = Store::new(session_state(&part("session")));
    let session_replica = SessionReplica::new(session_store.clone(), quiet.clone(), neighbors);
    let workflows = Workflows::new(
        Store::new(workflows_state(&part("workflows"))),
        quiet.clone(),
        session_replica.clone(),
    );
    let board = Board::new(
        Store::new(board_state(BoardState::default(), &part("board"))),
        session_store.clone(),
        quiet.clone(),
    );
    let focus: Rc<dyn WindowFocus> = if is_held {
        Rc::new(AlwaysHere)
    } else {
        Rc::new(BrowserFocus)
    };
    let page = BoardPage::new(BoardParts {
        core,
        window: quiet.clone(),
        sessions: Sessions::new(session_store, quiet.clone()),
        backlog: Backlog::new(
            Store::new(filled!(part("backlog"), BacklogState; items "items", hydrated "hydrated")),
            quiet.clone(),
            board.clone(),
        ),
        board,
        workflows_page: WorkflowsPage::new(
            Store::default(),
            quiet.clone(),
            (workflows.clone(), pop_outs.clone()),
        ),
        workflows,
        ssh: SshHosts::new(
            Store::new(
                filled!(part("ssh"), SshState; hosts "hosts", hosts_loaded "hostsLoaded", client "client"),
            ),
            quiet.clone(),
            projects.clone(),
        ),
        projects,
        session_updates: SessionUpdates::new(
            quiet.clone(),
            Rc::new(PageTimers::default()),
            Rc::new(BrowserMicrotasks::here()),
            focus,
        ),
        session_replica,
        configs,
        toasts,
        pop_outs,
        others: others.clone(),
    });
    others.page.replace(Some(page.clone()));
    quiet.page.replace(Some(page.clone()));
    page
}

struct Help(FocusWay);

fn place(over: Option<&Over>) -> Option<DragOver> {
    over.map(|over| match &over.place {
        Some(place) => DragOver::ListItem {
            index: place.index,
            total: place.total,
        },
        None => DragOver::Area,
    })
}

impl DragHelp for Help {
    fn instructions(&self) -> String {
        drag_instructions()
    }

    fn role_description(&self) -> String {
        sortable_role_description()
    }

    fn announce(&self, news: &DragNews) -> String {
        match news {
            DragNews::PickedUp => drag_started_text(),
            DragNews::Over(over) => drag_moved_text(place(over.as_ref())),
            DragNews::Dropped(over) => drag_dropped_text(place(over.as_ref())),
            DragNews::Cancelled => drag_cancelled_text(),
        }
    }

    fn reached_by_keyboard(&self, element: &web_sys::Element) -> bool {
        self.0.was_by_keyboard(element)
    }
}

/// Answers what the board asks the core itself.
fn fake_core(data: &Value, main: &Rc<MainProcess>) -> FakeCore {
    let core = FakeCore::default();
    let stats: Vec<ActivityStatsSnapshot> = data.get("stats").map(read).unwrap_or_default();
    core.answer(move |asked: GetActivityStats| {
        let snapshot = stats
            .iter()
            .find(|snapshot| snapshot.session_id == asked.session_id);
        Ok(snapshot.cloned())
    });
    let checks = main.clone();
    core.answer(move |asked: CheckPendingChanges| {
        let answer = checks.answer_now("git.checkPendingChanges", json!([asked.input]));
        answer.unwrap_or_else(|| Ok(quiet::clean_worktree()))
    });
    let moves = main.clone();
    core.answer(move |asked: tasks::Move| {
        let answer = moves.answer_now("tasks.move", json!([asked.input, asked.project_id]));
        answer.unwrap_or_else(|| Err(Failure::new("NoAnswer", "Nothing answers here")))
    });
    core
}

/// Gives a component below everything the board needs of the app.
pub fn use_app(data: &Value, now: Option<LocalTime>) -> BoardPage {
    use_app_with(data, now, &Rc::default())
}

/// The same with a main process that a walk answers for.
pub fn use_app_with(data: &Value, now: Option<LocalTime>, main: &Rc<MainProcess>) -> BoardPage {
    let core = use_core_provider(|| Core::new(fake_core(data, main)));
    let page = use_board_page_provider(|| board_page(data, now, core, main.clone()));
    let help = use_hook(|| Rc::new(Help(FocusWay::follow())));
    provide_drag_help(help);
    use_context_provider(|| page.drag_page());
    use_context_provider(|| Shortcuts {
        config: page.configs.store().clone(),
        rebind: Rc::new(RebindCapture::default()),
        page: Rc::new(BrowserInput),
        is_mac: false,
    });
    use_outside_provider(|| Rc::new(AppOutside { page: page.clone() }));
    // Kept as long as the page.
    use_hook(|| {
        let sessions = show_store(page.sessions.store(), &SESSIONS);
        Rc::new((sessions, show_store(page.board.store(), &BOARD)))
    });
    page
}
