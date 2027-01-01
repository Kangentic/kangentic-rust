//! What opens a finished task, a conversation and a window of its own.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_core_link::Failure;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{
    ArtifactsPlace, ConversationSessionMeta, ConversationTabRequest, Project,
    SerializedWorkspaceWindowKind, Session, Task,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::sessions::{ArtifactsVersion, build_session_by_task_id};
use kangentic_ui_task_detail::elsewhere::OpenWindow;
use kangentic_ui_task_detail::opening::open_completed_task::open_completed_task;
use kangentic_ui_task_detail::opening::open_task_conversation::open_task_conversation;
use kangentic_ui_task_detail::opening::open_task_pop_out::open_task_pop_out;
use kangentic_ui_utils_board::terminal::terminal_capture_registry::TerminalScrollbackCapture;
use kangentic_window_api::messages::{pop_out, tasks, transcripts};
use serde::Deserialize;
use serde_json::{Value, json};

use super::shared::{FakeApp, Queue, asked, sorted};

fn stage() -> (Rc<Queue>, FakeApp) {
    let queue = Rc::new(Queue::default());
    let stage = FakeApp::new(queue.clone());
    let project: Project = serde_json::from_value(json!({
        "id": "p1", "name": "p1", "path": "/mock/project", "github_url": null, "default_agent": "claude",
        "default_model": null, "default_effort": null, "group_id": null, "position": 0,
        "last_opened": "2026-04-30T00:00:00Z", "created_at": "2026-04-30T00:00:00Z",
    }))
    .unwrap();
    stage
        .app
        .projects
        .set(|projects| projects.current_project = Some(Shared::new(project)));
    (queue, stage)
}

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    visible_lines: Vec<String>,
    at_bottom: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    kind: SerializedWorkspaceWindowKind,
    anchor: String,
    z_index: i64,
}

#[derive(Deserialize)]
struct Talk {
    session: Option<Session>,
    listed: Option<Vec<ConversationSessionMeta>>,
    #[serde(default)]
    windows: Vec<Window>,
    shown: Option<Shown>,
}

#[test]
fn a_conversation_opens_where_the_original_opens_it() {
    for case in cases("open-conversation") {
        let talk: Talk = case.argument(0);
        let (queue, stage) = stage();
        let app = &stage.app;
        app.replica.set(|state| {
            state.conversation_session_id = Some("before".to_owned());
            state.conversation_tab = Some(Shared::new(ConversationTabRequest {
                swimlane_id: Some("before".to_owned()),
                visit_started_at: None,
            }));
            state.conversation_request_id = 7;
            if let Some(session) = &talk.session {
                let sessions = vec![Shared::new(session.clone())];
                state.session_by_task_id = build_session_by_task_id(&sessions);
                state.sessions = Shared::new(sessions);
            }
        });
        let windows = talk.windows.into_iter().map(|window| OpenWindow {
            kind: window.kind,
            anchor: window.anchor,
            z_index: window.z_index,
        });
        stage.elsewhere.windows.replace(windows.collect());
        if let Some((session, shown)) = talk.session.as_ref().zip(talk.shown) {
            let read = move || {
                Some(TerminalScrollbackCapture {
                    visible_lines: shown.visible_lines.clone(),
                    at_bottom: shown.at_bottom,
                })
            };
            app.captures.register(&session.id, Rc::new(read));
        }
        stage.core.answer::<transcripts::ListSessions>(move |_| {
            let listed = talk.listed.clone();
            listed.ok_or_else(|| Failure::new("Error", "ipc closed"))
        });

        drop(open_task_conversation(app, "task-1", Some("p1")));
        if let Some(session) = &talk.session {
            app.captures.unregister(&session.id, None);
        }
        queue.run();

        let state = app.replica.get();
        let toasts = stage.toasts.get();
        let toasts: Vec<_> = toasts
            .toasts
            .iter()
            .map(|toast| json!({ "message": toast.message, "title": toast.title, "variant": toast.variant }))
            .collect();
        let mut lines = asked(&stage.core);
        lines.push(json!([{
            "conversationRequestId": state.conversation_request_id,
            "conversationSessionId": state.conversation_session_id,
            "conversationTab": state.conversation_tab,
            "pendingTuiAnchor": state.pending_tui_anchor.as_ref().map(|anchor| sorted(json!(anchor))),
            "toasts": toasts,
        }]));
        case.assert_returns(&lines);
    }
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Ends {
    Opened,
    Saved,
    Fails,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Leaving {
    artifacts_shown: bool,
    picked: Option<ArtifactsVersion>,
    place: Option<ArtifactsPlace>,
    unsaved: Option<Ends>,
    opens: Ends,
}

#[test]
fn a_task_goes_to_its_own_window_with_what_the_original_sends_along() {
    let task: Value = cases("description-content")[0].argument(0);
    let mut task: Task = serde_json::from_value(task).unwrap();
    task.display_id = 42.0.into();
    task.title = "Fix the login".to_owned();
    for case in cases("open-pop-out") {
        let leaving: Leaving = case.argument(0);
        let (queue, stage) = stage();
        let app = &stage.app;
        app.sessions.set(|state| {
            let keyed = |picked: ArtifactsVersion| ("task-1".to_owned(), Shared::new(picked));
            state.artifacts_picked = Shared::new(leaving.picked.into_iter().map(keyed).collect());
            let keyed = |place: ArtifactsPlace| ("task-1".to_owned(), Shared::new(place));
            state.artifacts_place = Shared::new(leaving.place.into_iter().map(keyed).collect());
        });
        let is_saved = leaving.unsaved != Some(Ends::Fails);
        stage.core.answer::<tasks::SetDetailViewState>(move |_| {
            is_saved
                .then_some(())
                .ok_or_else(|| Failure::new("Error", "disk full"))
        });
        let opens = leaving.opens == Ends::Opened;
        stage.core.answer::<pop_out::Open>(move |_| {
            opens
                .then_some(true)
                .ok_or_else(|| Failure::new("Error", "no window"))
        });
        if leaving.unsaved.is_some() {
            app.sessions.set_changes_open("task-1", true, None);
        }

        let left = open_task_pop_out(app, &task, "p1", leaving.artifacts_shown);
        let ending = Rc::new(RefCell::new(None));
        let seen = ending.clone();
        drop(app.start(async move {
            seen.replace(Some(left.await));
        }));
        queue.run();

        let mut lines = asked(&stage.core);
        lines.push(match ending.take().expect("it ends") {
            Ok(()) => json!(["done"]),
            Err(error) => json!(["failed", error.message]),
        });
        case.assert_returns(&lines);
    }
}

#[test]
fn a_finished_task_opens_on_the_tab_that_was_asked_for() {
    for case in cases("open-completed") {
        let (queue, stage) = stage();
        open_completed_task(&stage.app, "task-1", case.argument(0));
        queue.run();
        let state = stage.app.replica.get();
        case.assert_returns(&json!({
            "completedViewRequest": state.completed_view_request,
            "detailTaskId": state.detail_task_id,
        }));
    }
}

/// `openTaskConversation` reads the terminal before it waits for the list, because the window that has the
/// terminal may close in between.
#[test]
fn the_terminal_is_read_before_the_list_is_asked_for() {
    let (_queue, stage) = stage();
    let reads = Rc::new(Cell::new(0));
    let session: Session = cases("open-conversation")[2]
        .argument::<Talk>(0)
        .session
        .expect("this case has one");
    let sessions = vec![Shared::new(session.clone())];
    stage
        .app
        .replica
        .set(|state| state.session_by_task_id = build_session_by_task_id(&sessions));
    let counted = reads.clone();
    let read = move || {
        counted.set(counted.get() + 1);
        None
    };
    stage.app.captures.register(&session.id, Rc::new(read));
    drop(open_task_conversation(&stage.app, "task-1", None));
    assert_eq!(reads.get(), 1);
}
