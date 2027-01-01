//! What a task's window shows under its header, and the small parts beside it.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{
    AgentCommand, AppConfig, OrUnknown, Session, StartBlockedReason, SuspendedBy, Swimlane,
    SwimlaneRole, Task, TaskAttachment,
};
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_stores::Shared;
use kangentic_ui_task_detail::elsewhere::DesignerState;
use kangentic_ui_task_detail::task_detail_body::handoff_timeline::HandoffTimeline;
use kangentic_ui_task_detail::task_detail_body::queued_placeholder::QueuedPlaceholder;
use kangentic_ui_task_detail::task_detail_body::{PendingAction, TaskDetailBody};
use kangentic_ui_task_detail::task_detail_header::artifacts_header_button::{
    ArtifactsHeaderButton, TaskArtifactsButton,
};
use kangentic_ui_task_detail::task_detail_header::command_palette_popover::CommandPalettePopover;
use kangentic_ui_task_detail::task_detail_header::command_search_list::CommandSearchList;
use kangentic_ui_task_detail::{AttachmentWithPreview, TaskDetailHost, TaskDetailHostProvider};
use kangentic_ui_utils_board::board::task_progress::SessionDisplayKind;
use serde_json::{Value, json};

use super::stage::{Scene, Shown, Stage, read, scene_host};

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// A callback that writes this down.
fn says(line: Value) -> EventHandler<()> {
    let scene = use_context::<Rc<Scene>>();
    use_callback(move |()| scene.note(line.clone()))
}

#[component]
fn Small(with: Value) -> Element {
    let scene = use_context::<Rc<Scene>>();
    let trigger = use_element_ref();
    let selected = use_callback(move |command: AgentCommand| {
        scene.note(json!(["selected", command.name]));
    });
    let closed = says(json!(["closed"]));
    let toggled = says(json!(["toggled"]));
    let (open, cwd) = (with["open"] == true, text(&with["cwd"]));
    match with["part"].as_str().unwrap() {
        "commands" => rsx! {
            CommandSearchList { cwd, onselect: selected, onclose: closed }
        },
        "palette" => rsx! {
            CommandPalettePopover { trigger, cwd, onselect: selected, onclose: closed }
        },
        "handoffs" => rsx! {
            HandoffTimeline { task_id: text(&with["taskId"]).unwrap() }
        },
        "button" => {
            let designer_state = with["designerState"].as_str().map(|state| match state {
                "working" => DesignerState::Working,
                "asking" => DesignerState::Asking,
                "waiting" => DesignerState::Waiting,
                other => unreachable!("{other}"),
            });
            rsx! {
                ArtifactsHeaderButton { open, designer_state, ontoggle: toggled }
            }
        }
        _ => rsx! {
            TaskArtifactsButton {
                open,
                project_id: text(&with["projectId"]).unwrap(),
                task_id: "task-1",
                ontoggle: toggled,
            }
        },
    }
}

#[component]
fn Queued(with: Value) -> Element {
    let mut host = scene_host();
    let lanes: Vec<Swimlane> = read(&with["swimlanes"]);
    host.swimlanes = Shared::new(lanes.into_iter().map(Shared::new).collect());
    host.has_column_manager = with["hasColumnManager"] == true;
    let host = use_same_host(host);
    rsx! {
        TaskDetailHostProvider { value: host,
            QueuedPlaceholder { session_id: text(&with["sessionId"]) }
        }
    }
}

/// The host with the actions of the first drawing, as a window gives it.
fn use_same_host(mut host: TaskDetailHost) -> TaskDetailHost {
    host.actions = use_hook(|| host.actions.clone());
    host
}

fn attachment(value: &Value) -> AttachmentWithPreview {
    let mut file = value.clone();
    let preview_url = file.as_object_mut().unwrap().shift_remove("previewUrl");
    AttachmentWithPreview {
        file: read::<TaskAttachment>(&file),
        preview_url: preview_url.as_ref().and_then(text),
    }
}

#[component]
fn Body(with: Value) -> Element {
    let scene = use_context::<Rc<Scene>>();
    let mut host = scene_host();
    if let Some(change) = with.get("host") {
        if let Some(agent) = change.get("defaultAgent") {
            host.default_agent = text(agent);
        }
        if let Some(project_id) = change.get("projectId") {
            host.project_id = read(project_id);
        }
        if let Some(config) = change.get("config") {
            host.config = Rc::new(read(config));
        }
    }
    let host = use_same_host(host);
    let hears = Rc::clone(&scene);
    let previews = use_callback(move |one: AttachmentWithPreview| {
        hears.note(json!(["previews", one.file.id]))
    });
    let hears = Rc::clone(&scene);
    let opens =
        use_callback(move |one: AttachmentWithPreview| hears.note(json!(["opens", one.file.id])));
    let toggled = says(json!(["toggled"]));
    let reset = says(json!(["reset"]));
    let browser = use_callback(move |url: String| scene.note(json!(["browser", url])));
    let or = |name: &str, default: Value| with.get(name).cloned().unwrap_or(default);
    let is = |name: &str| with[name] == true;
    let task: Shared<Task> = Shared::new(read(&with["task"]));
    let attachments = or("savedAttachments", json!([]));
    rsx! {
        TaskDetailHostProvider { value: host,
            TaskDetailBody {
                task,
                is_focused: is("isFocused"),
                is_archived: is("isArchived"),
                is_in_todo: is("isInTodo"),
                is_in_done: is("isInDone"),
                lane_role: read::<Option<SwimlaneRole>>(&with["laneRole"]),
                has_session_context: or("hasSessionContext", json!(true)) == true,
                session_id: text(&or("sessionId", json!("s1"))),
                display_kind: read::<SessionDisplayKind>(&or("displayKind", json!("running"))),
                is_suspended: is("isSuspended"),
                suspended_by: read::<Option<OrUnknown<SuspendedBy>>>(&with["suspendedBy"]),
                start_blocked_reason: read::<Option<OrUnknown<StartBlockedReason>>>(&with["startBlockedReason"]),
                toggling: is("toggling"),
                pending_action: match with["pendingAction"].as_str() {
                    Some("pausing") => Some(PendingAction::Pausing),
                    Some(_) => Some(PendingAction::Resuming),
                    None => None,
                },
                pending_command_label: text(&with["pendingCommandLabel"]),
                saved_attachments: attachments.as_array().unwrap().iter().map(attachment).collect::<Vec<_>>(),
                onpreview: previews,
                onopenexternal: opens,
                ontoggle: toggled,
                changes_open: is("changesOpen"),
                project_path: "/mock/project",
                resume_failed: is("resumeFailed"),
                resume_error: text(&with["resumeError"]),
                onresetsession: is("canReset").then_some(reset),
                browser_open: is("browserOpen"),
                description_peek_open: is("descriptionPeekOpen"),
                retained_project_id: text(&with["retainedProjectId"]),
                dormant: with["dormant"].as_bool(),
                parked: is("parked"),
                concealed: is("concealed"),
                link_browser: is("linksInBrowser").then_some(browser),
            }
        }
    }
}

fn step(stage: &Stage, name: &str, values: &[Value]) {
    let app = &stage.fake.app;
    match name {
        "store" => {
            for (name, value) in values[0].as_object().unwrap() {
                store(stage, name, value);
            }
        }
        "drives" => drop(stage.fake.veil.drives.set(|state| {
            state.set_agent_driving(values[0].as_str().unwrap(), values[1] == true, None);
        })),
        "modes" => {
            let state = app.replica.get();
            stage.scene.note(json!([
                "modes",
                *state.changes_view_mode,
                *state.shell_view_mode
            ]));
        }
        "settings" => {
            let state = app.configs.store().get();
            stage.scene.note(json!([
                "settings",
                state.settings_open,
                state.last_settings_tab
            ]));
        }
        "popOuts" => drop(app.pages.pop_outs.set(|state| {
            let keys: Vec<String> = read(&values[0]);
            state.set_open(keys);
        })),
        other => unreachable!("{other}"),
    }
}

/// Puts one part of the session store in place, or `limit`: how many agents may run.
fn store(stage: &Stage, name: &str, value: &Value) {
    if name == "limit" {
        stage.fake.app.configs.store().set(|state| {
            let mut config = serde_json::to_value(&*state.config).unwrap();
            config["agent"]["maxConcurrentSessionsEnabled"] = json!(*value != 0);
            config["agent"]["maxConcurrentSessions"] = value.clone();
            state.config = Shared::new(read::<AppConfig>(&config));
        });
        return;
    }
    stage.fake.app.replica.set(|state| match name {
        "sessions" => {
            let sessions: Vec<Session> = read(value);
            state.sessions = Shared::new(sessions.into_iter().map(Shared::new).collect());
        }
        "queueSnapshot" => state.queue_snapshot = Shared::new(read(value)),
        "sessionActivity" => state.session_activity = read(value),
        "sessionActivityReason" => state.session_activity_reason = read(value),
        "spawnProgress" => state.spawn_progress = read(value),
        "changesViewMode" => state.changes_view_mode = read(value),
        "browserHeldTasks" => state.browser_held_tasks = read(value),
        "shellOpenEntities" => state.shell_open_entities = read(value),
        other => unreachable!("{other}"),
    });
}

pub const PARTS: Shown = Shown {
    view: |with| {
        rsx! {
            Small { with: with.clone() }
        }
    },
    step,
};

pub const QUEUED: Shown = Shown {
    view: |with| {
        rsx! {
            Queued { with: with.clone() }
        }
    },
    step,
};

pub const BODY: Shown = Shown {
    view: |with| {
        rsx! {
            Body { with: with.clone() }
        }
    },
    step,
};

#[test]
fn the_small_parts_are_those_of_the_original() {
    super::play::check_drawn("body-parts", PARTS);
}

#[test]
fn the_button_tells_of_the_designer_while_the_view_is_closed() {
    super::play::check_drawn("newer/artifacts-button", PARTS);
}

#[test]
fn a_task_waits_in_line_as_in_the_original() {
    super::play::check_drawn("queued-placeholder", QUEUED);
}

#[test]
fn the_body_of_the_window_is_that_of_the_original() {
    super::play::check_drawn("task-detail-body", BODY);
}
