//! The shell beside an agent: the cases of the original's `shell-pane-service.test.ts`. No shell starts.

use crate::service::folders;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use kangentic_config::outside::Later;
use kangentic_retrieval_index::app::{Caught, KnownProjects};
use kangentic_retrieval_index::shell_pane_service::{
    ShellPaneError, ShellPaneService, ShellPlaces, ShellSessions, ShellTask,
};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::sessions::find_live_shell_pane_session;
use kangentic_shared_types::{Project, Session, ShellPaneOwner, SpawnRemote, SpawnSessionInput};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::watch;

use folders::Folders;

const PROJECT: &str = "project-1";
const PROJECT_PATH: &str = "/mock/project";

fn task(id: &str) -> ShellPaneOwner {
    ShellPaneOwner::Task {
        task_id: id.to_owned(),
    }
}

fn terminal(slot: &str) -> ShellPaneOwner {
    ShellPaneOwner::CommandTerminal {
        slot: slot.to_owned(),
    }
}

fn session(id: &str, more: Value) -> Session {
    let mut session = json!({
        "id": id, "taskId": format!("tag of {id}"), "projectId": PROJECT, "pid": null, "status": "running",
        "shell": "bash", "cwd": "/work", "startedAt": "", "exitCode": null, "resuming": false, "transient": true,
        "agentSessionId": null,
    });
    let Value::Object(more) = more else {
        unreachable!("no object")
    };
    session.as_object_mut().unwrap().extend(more);
    serde_json::from_value(session).unwrap()
}

struct App {
    sessions: Arc<Mutex<Vec<Session>>>,
    spawned: Mutex<Vec<SpawnSessionInput>>,
    /// Shells start once this holds true.
    may_start: watch::Sender<bool>,
    start_fails: Mutex<bool>,
    ended: Arc<Mutex<Vec<String>>>,
    /// How the ends of these shells go. One without an answer never ends.
    ends: Mutex<HashMap<&'static str, Option<&'static str>>>,
    tasks: Mutex<HashMap<String, Option<String>>>,
    is_open: Mutex<bool>,
    /// A shell whose start ends right after somebody looked for it.
    late: Mutex<Option<Session>>,
    is_remote: Mutex<bool>,
    place: Mutex<Option<SpawnRemote>>,
    /// The project and the folder the place was asked for.
    asked_for: Mutex<Vec<[String; 2]>>,
}

impl ShellSessions for App {
    fn list(&self) -> Vec<Session> {
        self.sessions.lock().unwrap().clone()
    }

    fn live_shell_pane(&self, project_id: &str, owner: &ShellPaneOwner) -> Option<Session> {
        let live =
            find_live_shell_pane_session(&ShellSessions::list(self), project_id, owner).cloned();
        self.sessions
            .lock()
            .unwrap()
            .extend(self.late.lock().unwrap().take());
        live
    }

    fn shell_panes_of_task(&self, task_id: &str) -> Vec<String> {
        let owner = Some(Some(task(task_id)));
        let sessions = ShellSessions::list(self).into_iter();
        sessions
            .filter(|session| session.shell_for == owner)
            .map(|session| session.id)
            .collect()
    }

    fn shell_panes_of(&self, owner: &ShellPaneOwner, project_id: &str) -> Vec<String> {
        let owner = Some(Some(owner.clone()));
        let sessions = ShellSessions::list(self).into_iter();
        sessions
            .filter(|session| session.shell_for == owner && session.project_id == project_id)
            .map(|session| session.id)
            .collect()
    }

    fn spawn(&self, input: SpawnSessionInput) -> Later<Result<Session, Caught>> {
        let mut spawned = self.spawned.lock().unwrap();
        let shell = session(
            &format!("shell-{}", spawned.len() + 1),
            json!({ "shellFor": input.shell_for }),
        );
        spawned.push(input);
        let mut may_start = self.may_start.subscribe();
        let sessions = Arc::clone(&self.sessions);
        let fails = *self.start_fails.lock().unwrap();
        Box::pin(async move {
            may_start.wait_for(|may| *may).await.unwrap();
            if fails {
                return Err(Box::new(CaughtError {
                    message: "no shell".to_owned(),
                    ..CaughtError::default()
                }));
            }
            sessions.lock().unwrap().push(shell.clone());
            Ok(shell)
        })
    }

    fn end_shell_pane(&self, session_id: &str) -> Later<Result<(), Caught>> {
        let (sessions, ended) = (Arc::clone(&self.sessions), Arc::clone(&self.ended));
        let id = session_id.to_owned();
        let goes = self.ends.lock().unwrap().get(session_id).copied();
        Box::pin(async move {
            match goes {
                Some(Some(message)) => {
                    return Err(Box::new(CaughtError {
                        message: message.to_owned(),
                        ..CaughtError::default()
                    }));
                }
                Some(None) => std::future::pending().await,
                None => {}
            }
            sessions.lock().unwrap().retain(|session| session.id != id);
            ended.lock().unwrap().push(id);
            Ok(())
        })
    }
}

impl ShellPlaces for App {
    fn project_path(&self, _: &str) -> Result<Option<String>, Caught> {
        Ok(self
            .is_open
            .lock()
            .unwrap()
            .then(|| PROJECT_PATH.to_owned()))
    }

    fn task(&self, _: &str, task_id: &str) -> Result<Option<ShellTask>, Caught> {
        let tasks = self.tasks.lock().unwrap();
        Ok(tasks.get(task_id).map(|worktree_path| ShellTask {
            id: task_id.to_owned(),
            worktree_path: worktree_path.clone(),
        }))
    }

    fn shell_remote(
        &self,
        project_path: &str,
        cwd: &str,
    ) -> Later<Result<Option<SpawnRemote>, Caught>> {
        let asked_for = [project_path, cwd].map(str::to_owned);
        self.asked_for.lock().unwrap().push(asked_for);
        let place = self.place.lock().unwrap().clone();
        Box::pin(async move { Ok(place) })
    }
}

impl KnownProjects for App {
    fn list(&self) -> Result<Vec<Project>, Caught> {
        Ok(Vec::new())
    }

    fn get(&self, project_id: &str) -> Result<Option<Project>, Caught> {
        let mut project = json!({
            "id": project_id, "name": "One", "path": PROJECT_PATH, "github_url": null, "default_agent": "claude",
            "default_model": null, "default_effort": null, "group_id": null, "position": 0,
            "last_opened": "", "created_at": "", "remote": null,
        });
        if *self.is_remote.lock().unwrap() {
            project["remote"] = json!({ "hostId": "host-a", "path": "/home/dev/api" });
        }
        Ok(Some(serde_json::from_value(project).unwrap()))
    }

    fn open_project_id(&self) -> Option<String> {
        None
    }
}

/// An app with one task that has a worktree, where shells start at once.
fn app(sessions: Vec<Session>) -> (Arc<App>, ShellPaneService) {
    let app = Arc::new(App {
        sessions: Arc::new(Mutex::new(sessions)),
        spawned: Mutex::default(),
        may_start: watch::Sender::new(true),
        start_fails: Mutex::new(false),
        ended: Arc::default(),
        tasks: Mutex::new(HashMap::from([(
            "task-1".to_owned(),
            Some("/mock/worktree".to_owned()),
        )])),
        ends: Mutex::default(),
        is_open: Mutex::new(true),
        late: Mutex::default(),
        is_remote: Mutex::new(false),
        place: Mutex::default(),
        asked_for: Mutex::default(),
    });
    let service = ShellPaneService::new(
        app.clone(),
        app.clone(),
        app.clone(),
        Arc::new(Folders::new(["/mock/worktree".to_owned()])),
        Handle::current(),
    );
    (app, service)
}

impl App {
    fn spawned(&self) -> Vec<SpawnSessionInput> {
        self.spawned.lock().unwrap().clone()
    }

    fn ended(&self) -> Vec<String> {
        self.ended.lock().unwrap().clone()
    }

    fn set_worktree(&self, worktree: Option<&str>) {
        let worktree = worktree.map(str::to_owned);
        self.tasks
            .lock()
            .unwrap()
            .insert("task-1".to_owned(), worktree);
    }
}

/// Lets every task that can go on do so.
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn starts_the_shell_of_a_task_in_its_worktree() {
    let (app, service) = app(Vec::new());
    service.start(PROJECT, &task("task-1")).await.unwrap();
    let input = serde_json::to_value(app.spawned().remove(0)).unwrap();
    // An id of its own: the agent and the shell are two sessions.
    let id = input["taskId"].as_str().unwrap();
    assert_eq!(id.len(), 36);
    assert_eq!(
        input,
        json!({
            "taskId": id, "projectId": PROJECT, "command": "", "cwd": "/mock/worktree", "startPath": "shell_pane",
            "transient": true, "shellFor": { "kind": "task", "taskId": "task-1" }, "processTag": "task-1",
            "exitSequence": [],
        })
    );
}

#[tokio::test]
async fn starts_in_the_project_when_the_worktree_is_gone() {
    for worktree in [Some("/mock/missing"), Some(""), None] {
        let (app, service) = app(Vec::new());
        app.set_worktree(worktree);
        service.start(PROJECT, &task("task-1")).await.unwrap();
        assert_eq!(app.spawned()[0].cwd, PROJECT_PATH);
    }

    // Only the server can say that a folder there is gone, and it says where the shell starts.
    let (app, service) = app(Vec::new());
    app.set_worktree(Some("/mock/missing"));
    *app.is_remote.lock().unwrap() = true;
    let place = SpawnRemote {
        host_id: "host-a".to_owned(),
        cwd: "/home/dev/api".to_owned(),
        shell_name: "fish".to_owned(),
    };
    *app.place.lock().unwrap() = Some(place.clone());
    service.start(PROJECT, &task("task-1")).await.unwrap();
    let input = app.spawned().remove(0);
    assert_eq!(
        (input.cwd.as_str(), input.remote),
        ("/mock/missing", Some(place))
    );
    assert_eq!(
        *app.asked_for.lock().unwrap(),
        [[PROJECT_PATH, "/mock/missing"]]
    );
}

#[tokio::test]
async fn starts_the_shell_of_a_command_terminal_with_its_tag() {
    let (app, service) = app(vec![session(
        "terminal-1",
        json!({ "commandTerminalSlot": "slot-1" }),
    )]);
    service.start(PROJECT, &terminal("slot-1")).await.unwrap();
    let input = app.spawned().remove(0);
    assert_eq!(input.cwd, PROJECT_PATH);
    assert_eq!(input.process_tag.as_deref(), Some("tag of terminal-1"));
}

#[tokio::test]
async fn refuses_a_shell_with_no_place() {
    let (app, service) = app(Vec::new());
    let mut refusals = Vec::new();
    for owner in [terminal("slot-9"), task("gone")] {
        refusals.push(service.start(PROJECT, &owner).await.unwrap_err());
    }
    *app.is_open.lock().unwrap() = false;
    refusals.push(service.start(PROJECT, &task("task-1")).await.unwrap_err());
    assert!(refusals.iter().all(ShellPaneError::is_refusal));
    let texts: Vec<String> = refusals.iter().map(ToString::to_string).collect();
    assert_eq!(
        texts,
        [
            "This Command Terminal is not running.",
            "This task no longer exists.",
            "This project is not open."
        ]
    );
    assert!(app.spawned().is_empty());

    // A failure is none, and the next press tries again.
    *app.is_open.lock().unwrap() = true;
    *app.start_fails.lock().unwrap() = true;
    let failed = service.start(PROJECT, &task("task-1")).await.unwrap_err();
    assert_eq!(
        (failed.is_refusal(), failed.to_string().as_str()),
        (false, "no shell")
    );
    *app.start_fails.lock().unwrap() = false;
    assert!(service.start(PROJECT, &task("task-1")).await.is_ok());
}

#[tokio::test]
async fn starts_one_shell_for_two_presses() {
    let live = session(
        "live",
        json!({ "shellFor": { "kind": "task", "taskId": "task-2" } }),
    );
    let (app, service) = app(vec![live]);
    app.may_start.send_replace(false);
    let owner = task("task-1");
    let (first, second, ()) = tokio::join!(
        service.start(PROJECT, &owner),
        service.start(PROJECT, &owner),
        async {
            settle().await;
            app.may_start.send_replace(true);
        }
    );
    assert_eq!(first.unwrap().id, second.unwrap().id);
    assert_eq!(app.spawned().len(), 1);
    assert_eq!(
        service.start(PROJECT, &task("task-2")).await.unwrap().id,
        "live"
    );
    assert_eq!(app.spawned().len(), 1);
}

#[tokio::test]
async fn finds_a_shell_whose_start_ended_just_now() {
    let (app, service) = app(Vec::new());
    let owner = task("task-1");
    *app.late.lock().unwrap() = Some(session("late", json!({ "shellFor": owner })));
    assert_eq!(service.start(PROJECT, &owner).await.unwrap().id, "late");
    assert!(app.spawned().is_empty());
}

#[tokio::test]
async fn an_end_waits_for_a_shell_that_starts() {
    let terminals = vec![session(
        "terminal-1",
        json!({ "commandTerminalSlot": "slot-1" }),
    )];
    let (app, service) = app(terminals);
    app.may_start.send_replace(false);
    let (of_task, of_terminal) = (task("task-1"), terminal("slot-1"));
    let (first, second, ended, also_ended, ()) = tokio::join!(
        service.start(PROJECT, &of_task),
        service.start(PROJECT, &of_terminal),
        async {
            settle().await;
            service.end_of_task("task-1").await
        },
        async {
            settle().await;
            service.end_of_command_terminal(PROJECT, "slot-1").await
        },
        async {
            for _ in 0..3 {
                settle().await;
            }
            assert!(app.ended().is_empty());
            app.may_start.send_replace(true);
        }
    );
    ended.unwrap();
    also_ended.unwrap();
    let mut started = [first.unwrap().id, second.unwrap().id];
    started.sort();
    let mut ended = app.ended();
    ended.sort();
    assert_eq!(ended, started);
}

/// Two projects may each have a Command Terminal in the same slot.
#[tokio::test]
async fn an_end_waits_for_no_start_of_another_project() {
    let terminals = vec![session(
        "terminal-1",
        json!({ "commandTerminalSlot": "slot-1" }),
    )];
    let (app, service) = app(terminals);
    app.may_start.send_replace(false);
    let _starting = service.start(PROJECT, &terminal("slot-1"));
    settle().await;
    service
        .end_of_command_terminal("project-2", "slot-1")
        .await
        .unwrap();
    assert_eq!((app.spawned().len(), app.ended().len()), (1, 0));
}

#[tokio::test]
async fn an_end_finds_a_start_nobody_waits_for() {
    let (app, service) = app(Vec::new());
    drop(service.start(PROJECT, &task("task-1")));
    service.end_of_task("task-1").await.unwrap();
    assert_eq!(app.ended(), ["shell-1"]);
}

/// The first failure is the answer, and it does not wait for a shell that takes its time.
#[tokio::test]
async fn an_end_that_fails_says_so_at_once() {
    let shell = |id: &str| {
        session(
            id,
            json!({ "shellFor": { "kind": "task", "taskId": "task-1" } }),
        )
    };
    let (app, service) = app(vec![shell("slow"), shell("stuck"), shell("last")]);
    app.ends
        .lock()
        .unwrap()
        .extend([("slow", None), ("stuck", Some("it did not end"))]);
    let failed = service.end_of_task("task-1").await.unwrap_err();
    assert_eq!(failed.to_string(), "it did not end");
    settle().await;
    assert_eq!(app.ended(), ["last"]);
}

#[tokio::test]
async fn ends_the_shell_of_a_task_that_was_deleted_meanwhile() {
    let (app, service) = app(Vec::new());
    app.may_start.send_replace(false);
    let owner = task("task-1");
    let (started, ()) = tokio::join!(service.start(PROJECT, &owner), async {
        settle().await;
        app.tasks.lock().unwrap().clear();
        app.may_start.send_replace(true);
    });
    assert_eq!(
        started.unwrap_err().to_string(),
        "This task no longer exists."
    );
    assert_eq!(app.ended(), ["shell-1"]);
}

#[tokio::test]
async fn ends_only_the_shells_of_their_owner() {
    let shell = |id: &str, project_id: &str, owner: &ShellPaneOwner| {
        session(id, json!({ "projectId": project_id, "shellFor": owner }))
    };
    let (app, service) = app(vec![
        shell("task", PROJECT, &task("task-1")),
        shell("other task", PROJECT, &task("task-2")),
        shell("terminal", PROJECT, &terminal("slot-1")),
        shell("other slot", PROJECT, &terminal("slot-2")),
        shell("other project", "project-2", &terminal("slot-1")),
        // A task may be named like a slot.
        shell("named alike", PROJECT, &task("slot-1")),
    ]);
    service.end_of_task("task-1").await.unwrap();
    assert_eq!(app.ended(), ["task"]);
    service
        .end_of_command_terminal(PROJECT, "slot-1")
        .await
        .unwrap();
    assert_eq!(app.ended(), ["task", "terminal"]);
    service
        .end_of_command_terminal(PROJECT, "slot-9")
        .await
        .unwrap();
    assert_eq!(app.ended().len(), 2);
}

#[test]
fn says_that_a_start_was_given_up_when_the_app_ends_under_it() {
    let runtime = || {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
    };
    let (ends, waits) = (runtime(), runtime());
    let started = {
        let _inside = ends.enter();
        let (app, service) = app(Vec::new());
        app.may_start.send_replace(false);
        service.start(PROJECT, &task("task-1"))
    };
    drop(ends);
    let failed = waits.block_on(started);
    assert!(
        matches!(&failed, Err(ShellPaneError::Failed(error))
            if error.message == "The start of the shell was given up."),
        "{failed:?}"
    );
}
