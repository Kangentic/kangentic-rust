//! The hooks behind a task's window.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{Session, Swimlane, SwimlaneRole, Task, TaskDetailBundleConfig};
use kangentic_ui_hooks::use_branch_settings::BranchChoice;
use kangentic_ui_stores::{Shared, rows};
use kangentic_ui_stores_board::sessions::build_session_by_task_id;
use kangentic_ui_task_detail::TaskDetailHost;
use kangentic_ui_task_detail::completed::use_task_report::{
    use_task_changes, use_task_last_message, use_task_report,
};
use kangentic_ui_task_detail::use_attachments::{LocalFile, PastedFile, use_attachments};
use kangentic_ui_task_detail::use_branch_config::branch_config;
use kangentic_ui_task_detail::use_copy_display_id::use_copy_display_id;
use kangentic_ui_task_detail::use_header_pill_overflow::compute_hidden_pills;
use kangentic_ui_task_detail::use_task_session_state::{TaskSessionInput, use_task_session_state};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::play::check;
use crate::stage::{Act, Played, Stage, host, read};

fn no_step(_: &Stage, name: &str, _: &[Value]) {
    unreachable!("{name}");
}

fn no_act() -> Act {
    Rc::new(|name, _| unreachable!("{name}"))
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

#[test]
fn the_header_keeps_the_buttons_the_original_keeps() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "hidden-pills") {
        let pills: Vec<_> = case.argument(0);
        case.assert_returns(&compute_hidden_pills(&pills, &case.argument(1)));
    }
}

#[test]
fn the_number_of_a_task_is_copied() {
    check(
        "copy-display-id",
        Played {
            hook: |props, stage| {
                let number = use_copy_display_id(read(&props["displayId"]));
                let stage = stage.clone();
                let view = move || json!({ "copied": number.copied, "toasts": stage.toasts() });
                (Rc::new(view), Rc::new(move |_, _| number.copy.call(())))
            },
            step: no_step,
            host: |stage| host(&stage.scene),
        },
    );
}

#[test]
fn a_report_is_read_once_for_each_task() {
    check(
        "task-report",
        Played {
            hook: |props, _| {
                let read = use_task_report(text(&props["projectId"]), text(&props["taskId"]));
                let started_at = read.value.and_then(|report| report.started_at.clone());
                let view = json!({ "loading": read.is_loading, "report": started_at });
                (Rc::new(move || view.clone()), no_act())
            },
            step: no_step,
            host: |stage| host(&stage.scene),
        },
    );
}

#[test]
fn the_changes_are_read_again_when_asked() {
    check(
        "task-changes",
        Played {
            hook: |props, _| {
                let (read, retry) = use_task_changes(text(&props["projectId"]), text(&props["taskId"]));
                let branch = read.changes.and_then(|changes| changes.branch_name.clone());
                let view = json!({ "changes": branch, "error": read.error, "loading": read.is_loading });
                (Rc::new(move || view.clone()), Rc::new(move |_, _| retry.call(())))
            },
            step: no_step,
            host: |stage| host(&stage.scene),
        },
    );
}

#[test]
fn the_last_message_is_read_once_it_is_wanted() {
    check(
        "last-message",
        Played {
            hook: |props, _| {
                let is_wanted = props["enabled"] == true;
                let (project_id, task_id) = (text(&props["projectId"]), text(&props["taskId"]));
                let read = use_task_last_message(project_id, task_id, is_wanted);
                let view = json!({ "lastMessage": read.value, "loading": read.is_loading });
                (Rc::new(move || view.clone()), no_act())
            },
            step: no_step,
            host: |stage| host(&stage.scene),
        },
    );
}

/// The step that says which sessions there are, and with a second value what they do.
pub fn put_sessions(stage: &Stage, values: &[Value]) {
    let sessions: Vec<Session> = read(&values[0]);
    let sessions: Vec<_> = sessions.into_iter().map(Shared::new).collect();
    let known = |name: &str| values.get(1).and_then(|known| known.get(name)).cloned();
    let activity = known("activity").unwrap_or_else(|| json!({}));
    let progress = known("progress").unwrap_or_else(|| json!({}));
    stage.fake.app.replica.set(|state| {
        state.session_by_task_id = build_session_by_task_id(&sessions);
        state.sessions = Shared::new(sessions);
        state.session_activity = Shared::new(read(&activity));
        state.spawn_progress = Shared::new(read(&progress));
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(clippy::struct_excessive_bools, reason = "the original's question")]
struct Shows {
    task: Task,
    is_editing: bool,
    is_archived: bool,
    is_in_todo: bool,
    current_swimlane_role: Option<SwimlaneRole>,
    #[serde(default)]
    dormant: bool,
}

#[test]
fn a_window_knows_the_session_of_its_task() {
    check(
        "session-state",
        Played {
            hook: |props, stage| {
                let shows: Shows = read(props);
                let state = use_task_session_state(TaskSessionInput {
                    task: Shared::new(shows.task),
                    is_editing: shows.is_editing,
                    is_archived: shows.is_archived,
                    is_in_todo: shows.is_in_todo,
                    current_swimlane_role: shows.current_swimlane_role,
                    dormant: shows.dormant,
                });
                let replica = stage.fake.app.replica.clone();
                let view = move || {
                    json!({
                        "session": state.session.as_ref().map(|session| &session.id),
                        "displayState": state.display_state,
                        "canToggle": state.can_toggle,
                        "isSessionActive": state.is_session_active,
                        "isQueued": state.is_queued,
                        "isSuspended": state.is_suspended,
                        "isThinking": state.is_thinking,
                        "isIdle": state.is_idle,
                        "hasSessionContext": state.has_session_context,
                        "isInDone": state.is_in_done,
                        "canShowChanges": state.can_show_changes,
                        "claimed": replica.get().dialog_session_ids,
                    })
                };
                (Rc::new(view), no_act())
            },
            step: |stage, name, values| {
                assert_eq!(name, "sessions");
                put_sessions(stage, values);
            },
            host: |stage| host(&stage.scene),
        },
    );
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    project_id: String,
    project_path: String,
    default_agent: Option<String>,
    swimlanes: Vec<Swimlane>,
    config: TaskDetailBundleConfig,
}

#[test]
fn the_branch_row_is_asked_with_what_the_task_and_its_window_say() {
    let choice = |choice: &BranchChoice| {
        json!({
            "baseBranch": choice.base_branch,
            "customBranchName": choice.custom_branch_name,
            "useWorktree": choice.use_worktree,
        })
    };
    for case in load(env!("CARGO_MANIFEST_DIR"), "branch-config") {
        let window: Window = case.argument(4);
        let host = TaskDetailHost {
            project_id: window.project_id,
            project_path: window.project_path,
            default_agent: window.default_agent,
            swimlanes: rows(window.swimlanes).into(),
            config: Rc::new(window.config),
            ..host(&Rc::default())
        };
        let (task, title): (Task, String) = (case.argument(0), case.argument(1));
        let asked = branch_config(&task, &title, case.argument(2), case.argument(3), &host);
        let options = &asked.options;
        case.assert_returns(&json!({
            "asked": {
                "title": options.title,
                "initial": choice(&asked.of_task),
                "worktreesEnabled": options.worktrees_enabled,
                "defaultBaseBranch": options.default_base_branch,
                "active": options.active,
                "probesFolder": options.probes_folder,
                "projectPath": options.project_path,
                "remoteAgent": options.remote_agent,
                "projectId": options.project_id,
            },
            "offersWorktreePastTodo": asked.offers_worktree_past_todo,
            "resetsTo": choice(&asked.of_task),
        }));
    }
}

#[derive(Clone, Deserialize)]
struct Picked {
    name: String,
    #[serde(rename = "type")]
    browser_type: String,
    text: String,
    size: Option<f64>,
    #[serde(default)]
    unreadable: bool,
    becomes: Option<String>,
}

impl From<Picked> for LocalFile {
    fn from(picked: Picked) -> Self {
        #[expect(clippy::cast_precision_loss, reason = "a few letters")]
        let size = picked.size.unwrap_or(picked.text.len() as f64);
        let bytes = if picked.unreadable {
            Err("gone".to_owned())
        } else {
            Ok(picked.text.into_bytes())
        };
        Self {
            name: picked.name,
            browser_type: picked.browser_type,
            size,
            bytes: Box::new(move || Box::pin(std::future::ready(bytes))),
        }
    }
}

impl From<Picked> for PastedFile {
    fn from(picked: Picked) -> Self {
        let (name, browser_type) = (picked.name.clone(), picked.browser_type.clone());
        // `compress_clipboard_image` of `ui-common` makes it, and has tests of its own.
        let attached = match picked.becomes.clone() {
            Some(text) => Picked {
                name: "photo.webp".to_owned(),
                browser_type: "image/webp".to_owned(),
                text,
                size: None,
                ..picked
            },
            None => picked,
        };
        let made_smaller: LocalBoxFuture<'static, LocalFile> = Box::pin(std::future::ready(attached.into()));
        Self {
            name,
            browser_type,
            made_smaller,
        }
    }
}

#[test]
fn the_files_of_a_task_come_and_go() {
    check(
        "attachments",
        Played {
            hook: |props, stage| {
                let files = use_attachments(text(&props["taskId"]));
                let (shown, stage) = (files.clone(), stage.clone());
                let view = move || {
                    let saved = shown.saved();
                    let saved = saved.iter().map(|saved| {
                        json!({ "filename": saved.file.filename, "id": saved.file.id, "previewUrl": saved.preview_url })
                    });
                    let preview = shown.preview();
                    let preview =
                        preview.map(|shown| json!({ "filename": shown.filename, "url": shown.url }));
                    json!({
                        "saved": saved.collect::<Vec<_>>(),
                        "preview": preview,
                        "isPreviewOpen": shown.is_preview_open(),
                        "toasts": stage.toasts(),
                    })
                };
                let act = move |name: &str, values: &[Value]| {
                    let saved = |index: usize| files.saved()[read::<usize>(&values[index])].clone();
                    match name {
                        "add" => {
                            let filename = values.get(1).map(read);
                            drop(files.add_file(read::<Picked>(&values[0]).into(), filename));
                        }
                        "remove" => drop(files.remove(text(&values[0]))),
                        "paste" => files.add_pasted(values.iter().map(|file| read::<Picked>(file).into())),
                        "preview" => files.open_preview(&saved(0)),
                        "closePreview" => files.close_preview(),
                        "open" => drop(files.open_external(&saved(0))),
                        other => unreachable!("{other}"),
                    }
                };
                (Rc::new(view), Rc::new(act))
            },
            step: no_step,
            host: |stage| host(&stage.scene),
        },
    );
}
