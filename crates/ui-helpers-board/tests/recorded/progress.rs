use std::cmp::Ordering;

use indexmap::{IndexMap, IndexSet};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{
    ActivityState, Number, Project, ProjectGroup, Session, SessionUsage, Swimlane, SwimlaneRole, Task,
};
use kangentic_ui_helpers_board::auto_focus::*;
use kangentic_ui_helpers_board::column_run_groups::*;
use kangentic_ui_helpers_board::cycle_targets::*;
use kangentic_ui_helpers_board::focused_sessions::*;
use kangentic_ui_helpers_board::task_progress::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::fakes::requires_user_interaction;
use crate::{cases, check};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    active_view: String,
    terminal_panel_visible: Option<bool>,
    panel_session_id: Option<String>,
    dialog_session_ids: Vec<String>,
    command_bar_visible: bool,
    transient_session_ids: Vec<String>,
    parked_session_ids: Option<IndexSet<String>>,
    remotely_owned_session_ids: Option<IndexSet<String>>,
    workflow_agent_session_id: Option<String>,
    #[serde(default)]
    shell_pane_session_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Panel {
    active_session_id: Option<String>,
    sessions: Vec<Session>,
    current_project_id: Option<String>,
    session_activity: IndexMap<String, ActivityState>,
    owned_session_ids: Option<IndexSet<String>>,
    panel_shows_terminal: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Change {
    session_id: String,
    new_state: ActivityState,
    previous_state: Option<ActivityState>,
    current_active_session_id: Option<String>,
    owned_session_ids: IndexSet<String>,
    session_activity: IndexMap<String, ActivityState>,
    sessions: Vec<Session>,
}

#[test]
fn sessions_on_the_screen() {
    check("focused-session-ids", |case| {
        let shown: Shown = case.argument(0);
        derive_focused_session_ids(&FocusedSessionsInput {
            is_board_view: shown.active_view == "board",
            terminal_panel_visible: shown.terminal_panel_visible,
            panel_session_id: shown.panel_session_id.as_deref(),
            dialog_session_ids: &shown.dialog_session_ids,
            command_bar_visible: shown.command_bar_visible,
            transient_session_ids: &shown.transient_session_ids,
            parked_session_ids: shown.parked_session_ids.as_ref(),
            remotely_owned_session_ids: shown.remotely_owned_session_ids.as_ref(),
            workflow_agent_session_id: shown.workflow_agent_session_id.as_deref(),
            shell_pane_session_ids: &shown.shell_pane_session_ids,
        })
    });
    check("panel-session-id", |case| {
        let panel: Panel = case.argument(0);
        let input = PanelSessionInput {
            active_session_id: panel.active_session_id.as_deref(),
            sessions: &panel.sessions,
            current_project_id: panel.current_project_id.as_deref(),
            session_activity: &panel.session_activity,
            owned_session_ids: panel.owned_session_ids.as_ref(),
            panel_shows_terminal: panel.panel_shows_terminal.unwrap_or(true),
        };
        derive_panel_session_id(&input, requires_user_interaction).map(str::to_owned)
    });
    check("auto-focus-target", |case| {
        let change: Change = case.argument(0);
        let input = AutoFocusInput {
            session_id: &change.session_id,
            new_state: change.new_state,
            previous_state: change.previous_state,
            current_active_session_id: change.current_active_session_id.as_deref(),
            owned_session_ids: &change.owned_session_ids,
            session_activity: &change.session_activity,
            sessions: &change.sessions,
        };
        resolve_auto_focus_target(&input, requires_user_interaction).map(str::to_owned)
    });
}

fn by_position(left: Number, right: Number) -> Ordering {
    left.get().total_cmp(&right.get())
}

/// `sidebarVisualOrder(groupSidebarProjects(...))`, which another task ports.
fn sidebar_order(projects: &[Project], groups: &[ProjectGroup]) -> Vec<Project> {
    if groups.is_empty() {
        return projects.to_vec();
    }
    let mut sorted = groups.to_vec();
    sorted.sort_by(|left, right| by_position(left.position, right.position));
    let inside = |group: Option<&str>| {
        let projects = projects
            .iter()
            .filter(move |project| project.group_id.as_deref() == group);
        projects.cloned().collect::<Vec<Project>>()
    };
    let mut order = Vec::new();
    for group in &sorted {
        let mut members = inside(Some(&group.id));
        members.sort_by(|left, right| by_position(left.position, right.position));
        order.extend(members);
    }
    order.extend(inside(None));
    order
}

fn is_command_terminal_session(session: &Session) -> bool {
    session.transient == Some(true)
        && session.workflow_id.clone().flatten().is_none()
        && session.shell_for.clone().flatten().is_none()
        && session.design_agent_for.clone().flatten().is_none()
}

fn direction(value: &Value) -> CycleDirection {
    if value.as_i64() == Some(1) {
        CycleDirection::Forward
    } else {
        CycleDirection::Back
    }
}

/// The original answers -1 for no place.
fn place(index: Option<usize>) -> Value {
    index.map_or(json!(-1), |index| json!(index))
}

fn text(value: &Value) -> Option<&str> {
    value.as_str()
}

fn read<T: serde::de::DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn stepping_through_terminals() {
    check("cycle-index", |case| {
        let current: i64 = case.argument(1);
        place(cycle_index(
            case.argument(0),
            usize::try_from(current).ok(),
            direction(&case.argument(2)),
        ))
    });
    check("project-cycle-order", |case| {
        project_cycle_order(
            &case.argument::<Vec<Project>>(0),
            &case.argument::<Vec<ProjectGroup>>(1),
            sidebar_order,
        )
    });
    check("terminal-cycle-list", |case| {
        let input: Value = case.argument(0);
        build_terminal_cycle_list(
            &TerminalCycleListInput {
                project_ids: &read::<Vec<String>>(&input["projectIds"]),
                sessions: &read::<Vec<Session>>(&input["sessions"]),
                remote_detail_task_ids: &read::<Vec<String>>(&input["remoteDetailTaskIds"]),
                command_terminals_elsewhere: &read(&input["commandTerminalsElsewhere"]),
            },
            is_command_terminal_session,
        )
    });
    check("cycle-step", |case| {
        let input: Value = case.argument(0);
        let agent = |target: &Value| CycleTarget::Agent {
            project_id: read(&target["projectId"]),
            session_id: read(&target["sessionId"]),
            task_id: read(&target["taskId"]),
        };
        let list: Vec<CycleTarget> = input["list"].as_array().unwrap().iter().map(agent).collect();
        place(cycle_step(&CycleStepInput {
            list: &list,
            current_session_id: text(&input["currentSessionId"]),
            current_project_id: text(&input["currentProjectId"]),
            project_ids: &read::<Vec<String>>(&input["projectIds"]),
            direction: direction(&input["direction"]),
        }))
    });
}

/// What the store holds, as the recording has it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Store {
    sessions: Vec<Session>,
    #[serde(rename = "_sessionByTaskId")]
    session_by_task_id: IndexMap<String, Session>,
    session_usage: IndexMap<String, SessionUsage>,
    session_activity: IndexMap<String, ActivityState>,
    spawn_progress: IndexMap<String, String>,
    pending_command_label: IndexMap<String, String>,
}

impl Store {
    fn view(&self) -> TaskSessions<'_> {
        TaskSessions {
            sessions: &self.sessions,
            session_by_task_id: &self.session_by_task_id,
            session_usage: &self.session_usage,
            session_activity: &self.session_activity,
            spawn_progress: &self.spawn_progress,
            pending_command_label: &self.pending_command_label,
        }
    }
}

#[test]
fn what_a_task_shows() {
    check("task-detail-surface", |case| {
        let kind: SessionDisplayKind = case.argument(0);
        // A role this version does not know counts as none.
        let role: Option<SwimlaneRole> = serde_json::from_value(case.argument(1)).unwrap_or(None);
        json!([
            lane_holds_session(role),
            task_detail_surface_for(kind, role),
            opens_on_edit_form(kind, role, false),
            opens_on_edit_form(kind, role, true),
            session_lifecycle_phase(kind),
            is_active_kind(kind),
            has_session_lifecycle(kind),
        ])
    });
    check("get-task-progress", |case| {
        let input: Value = case.argument(0);
        get_task_progress(TaskProgressInputs {
            session: read::<Option<Session>>(&input["session"]).as_ref(),
            usage: read::<Option<SessionUsage>>(&input["usage"]).as_ref(),
            activity: read(&input["activity"]),
            spawn_progress_label: text(&input["spawnProgressLabel"]),
        })
    });
    check("task-progress", |case| {
        let store: Store = case.argument(0);
        let task_id: String = case.argument(1);
        let session_id: Option<String> = case.argument(2);
        let shown = |asked_task: &str, asked_session: Option<&str>| {
            assert_eq!(
                (asked_task, asked_session),
                (task_id.as_str(), session_id.as_deref())
            );
            case.argument(3)
        };
        json!([
            task_progress(&store.view(), &task_id, session_id.as_deref(), shown),
            task_display_kind(&store.view(), &task_id),
        ])
    });
    check("terminal-overlay-label", |case| {
        let store: Store = case.argument(0);
        terminal_overlay_label(
            &store.view(),
            &case.argument::<Vec<Task>>(1),
            &case.argument::<Vec<Swimlane>>(2),
            &case.argument::<String>(3),
            &case.argument::<String>(4),
        )
    });
}

fn run_states(case: &Case) -> CardRunStates {
    CardRunStates::new(
        &case.argument::<Vec<String>>(0),
        &case.argument(1),
        &case.argument(2),
    )
}

#[test]
fn columns_with_a_limit() {
    check("card-run-states", |case| {
        let states = run_states(case);
        let asked: Vec<String> = case.argument(3);
        asked.iter().map(|id| states.of(id)).collect::<Vec<_>>()
    });
    let [first, other] = [&cases("card-run-states")[0], &cases("card-run-states")[1]];
    assert_eq!(run_states(first), run_states(first));
    assert_ne!(run_states(first), run_states(other));
    check("arriving-run-group", |case| {
        arriving_run_group(case.argument(0), case.argument(1))
    });
    check("column-run-groups", |case| {
        let steps: Vec<(Vec<RunColumn>, bool)> = case.argument(0);
        let mut drawn = ColumnRunGroups::default();
        let step = |(columns, frozen): &(Vec<RunColumn>, bool)| {
            drawn = next_column_run_groups(&drawn, columns, *frozen);
            let asked = run_group_of_column(&drawn, "c1").map(|group_of| ["a", "b", "gone"].map(group_of));
            json!([drawn, asked])
        };
        steps.iter().map(step).collect::<Vec<Value>>()
    });
}
