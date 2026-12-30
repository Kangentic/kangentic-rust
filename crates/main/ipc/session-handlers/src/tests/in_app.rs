//! What the app's thin parts hand on to the real session manager, over a terminal host that starts nothing.

use std::cell::Cell;
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_ipc_task_handlers::app::SessionManager as TaskSessionManager;
use kangentic_ipc_task_handlers::projects::ProjectSessions;
use kangentic_ipc_task_handlers::task_move::outside::MoveSessions;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_sessions::agent::SessionAgent;
use kangentic_pty_sessions::events::EventKind;
use kangentic_pty_sessions::manager::StartInput;
use kangentic_pty_sessions::reports::launch::LaunchRetryOutcome;
use kangentic_quiet_sessions::{QuietSessions, play, settle};
use kangentic_shared_types::{
    Number, OrUnknown, PermissionMode, SessionStatus, SpawnSessionInput, SuspendedBy,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::app::Sessions;
use crate::sessions::in_app::AppTerminals;
use crate::sessions::parts::LiveSessions;
use crate::task_parts::TaskAgents;
use crate::usage_stats::LiveUsage;

fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn input(quiet: &QuietSessions, number: u32, more: Value) -> SpawnSessionInput {
    let input = quiet
        .input(
            &format!("s-{number}"),
            &format!("task-{number}"),
            &format!("project-{number}"),
        )
        .unwrap();
    let mut input = serde_json::to_value(input).unwrap();
    let fields = input.as_object_mut().unwrap();
    fields.extend(more.as_object().unwrap().clone());
    read(input)
}

/// Two shells of two projects run. Every answer for one of them differs from the other's.
async fn two() -> (Rc<QuietSessions>, AppTerminals) {
    let quiet = Rc::new(QuietSessions::new().await.unwrap());
    for (number, more) in [
        (
            1,
            json!({ "agentName": "claude", "permissionMode": "plan" }),
        ),
        (2, json!({ "agentName": "codex" })),
    ] {
        quiet.start(input(&quiet, number, more)).await.unwrap();
    }
    let _ = quiet.take_asked();
    let app = AppTerminals(Rc::clone(&quiet.manager));
    (quiet, app)
}

fn seed_usage(quiet: &QuietSessions, session_id: &str, cost: u32, calls: u32) {
    let telemetry = quiet.manager.telemetry();
    telemetry.set_session_usage(
        session_id,
        read(json!({
            "cost": { "totalCostUsd": cost, "totalDurationMs": cost * 10 },
            "model": { "id": format!("model-{cost}"), "displayName": "A model" },
            "contextWindow": { "totalInputTokens": cost * 100, "totalOutputTokens": cost },
        })),
    );
    let tool = json!({
        "toolName": "Read", "callCount": calls, "totalDurationMs": 1, "interruptedCount": 0,
    });
    telemetry.restore_run_totals(session_id, &[read(tool)], Number::new(0.0));
}

fn keys<T>(map: &IndexMap<String, T>) -> Vec<&str> {
    let mut keys: Vec<&str> = map.keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

/// An agent that says when it has started.
struct SaysWhenStarted;

impl AgentParser for SaysWhenStarted {
    fn reports_agent_start(&self) -> bool {
        true
    }
}

impl SessionAgent for SaysWhenStarted {}

/// Whether the host was asked this of this terminal.
fn was_told(asked: &[Value], kind: &str, pty_id: u64) -> bool {
    asked
        .iter()
        .any(|entry| entry["type"] == kind && entry["ptyId"] == pty_id)
}

fn status(quiet: &QuietSessions, session_id: &str) -> Option<SessionStatus> {
    let sessions = quiet.manager.sessions();
    sessions.session(session_id).map(|session| session.status)
}

#[test]
fn what_is_asked_about_a_session_is_answered_for_that_session() {
    play(async {
        let (quiet, app) = two().await;
        let mut listed: Vec<String> = app.list().into_iter().map(|row| row.id).collect();
        listed.sort();
        assert_eq!(listed, ["s-1", "s-2"]);
        assert_eq!(app.get("s-2").unwrap().task_id, "task-2");
        assert_eq!(app.get("none"), None);
        assert_eq!(app.agent_name("s-1").as_deref(), Some("claude"));
        assert_eq!(app.agent_name("s-2").as_deref(), Some("codex"));
        assert_eq!(app.project_of("s-2").as_deref(), Some("project-2"));
        assert_eq!(app.task_of("s-1").as_deref(), Some("task-1"));
        assert_eq!(
            app.permission_mode("s-1"),
            Some(OrUnknown::Known(PermissionMode::Plan))
        );
        assert_eq!(app.permission_mode("s-2"), None);
        let context = app.path_context("s-2").unwrap();
        assert_eq!(context.project_id, "project-2");
        assert_eq!(context.command_folder, quiet.folder());
        assert!(app.path_context("none").is_none());
        assert_eq!(
            TaskSessionManager::project_id_of(&app, "s-1").as_deref(),
            Some("project-1")
        );
        assert_eq!(app.cli_target("s-1"), quiet.manager.cli_target("s-1"));
        assert_eq!(app.home_account_id("s-1"), None);
        assert_eq!(app.reported_plan_mode("s-1"), None);
    })
    .unwrap();
}

#[test]
fn the_numbers_of_the_agents_are_given_by_session_and_by_project() {
    play(async {
        let (quiet, app) = two().await;
        seed_usage(&quiet, "s-1", 1, 3);
        seed_usage(&quiet, "s-2", 2, 5);
        let telemetry = quiet.manager.telemetry();
        for session_id in ["s-1", "s-2"] {
            telemetry.init_session(session_id, None, false);
            let event = json!({ "ts": 1, "type": "tool_start", "tool": "Read" });
            telemetry.ingest_events(session_id, vec![read(event)], false);
        }

        assert_eq!(keys(&app.usage(None)), ["s-1", "s-2"]);
        assert_eq!(keys(&app.usage(Some("project-2"))), ["s-2"]);
        assert_eq!(keys(&app.activity(None)), ["s-1", "s-2"]);
        assert_eq!(keys(&app.activity(Some("project-1"))), ["s-1"]);
        assert_eq!(keys(&app.activity_reasons(Some("project-1"))), ["s-1"]);
        assert_eq!(keys(&app.events(Some("project-2"))), ["s-2"]);
        assert_eq!(
            app.usage_of("s-2").unwrap().cost.total_cost_usd,
            Number::new(2.0)
        );
        assert_eq!(app.usage_of("none"), None);
        assert!(app.activity_of("s-1").is_some());
        assert_eq!(app.activity_of("none"), None);
        assert_eq!(app.tool_calls("s-2"), Number::new(5.0));

        // The Usage page reads the same numbers from the manager.
        let manager = &*quiet.manager;
        assert_eq!(LiveUsage::sessions(manager).len(), 2);
        assert_eq!(keys(&LiveUsage::usage(manager, None)), ["s-1", "s-2"]);
        assert_eq!(keys(&LiveUsage::usage(manager, Some("project-1"))), ["s-1"]);
        assert_eq!(LiveUsage::tool_call_count(manager, "s-1"), Number::new(3.0));
        assert_eq!(
            LiveUsage::agent_name(manager, "s-2").as_deref(),
            Some("codex")
        );

        // So does a task's move, for what its agent is doing.
        let activity = TaskAgents::activity(manager, "s-1");
        assert_eq!(activity, app.activity_of("s-1"));
        assert!(activity.is_some());
        assert_eq!(TaskAgents::activity(manager, "none"), None);
    })
    .unwrap();
}

#[test]
fn what_a_page_shows_reaches_the_manager_for_that_page() {
    play(async {
        let (quiet, app) = two().await;
        app.set_focused(&["s-2".to_owned()], 7);
        assert!(app.is_focused("s-2"));
        assert!(!app.is_focused("s-1"));
        app.set_mounted(&["s-1".to_owned()], 7);
        assert!(quiet.manager.mounted_sessions().contains("s-1"));
        app.clear_focused(8);
        assert!(app.is_focused("s-2"), "another page's focus stays");
        app.clear_focused(7);
        assert!(!app.is_focused("s-2"));

        let _ = quiet.take_asked();
        app.page_connected(7);
        app.page_disconnected(8);
        app.page_disconnected(7);
        let forgotten: Vec<Value> = quiet
            .take_asked()
            .into_iter()
            .filter(|entry| entry["type"] == "forgetRenderer")
            .collect();
        assert_eq!(
            forgotten,
            [json!({ "type": "forgetRenderer", "rendererId": 7 })]
        );

        quiet.manager.set_task_window_lookup(|project_id, task_id| {
            project_id == "project-2" && task_id == "task-2"
        });
        assert!(app.is_task_open("s-2"));
        assert!(!app.is_task_open("s-1"));

        let draft = json!({ "type": "promptDraft", "sessionId": "s-2", "draft": "half a line" });
        assert!(quiet.host.tell(draft));
        // The client hands it to the manager in a later turn.
        settle().await;
        assert_eq!(app.pending_draft("s-2").as_deref(), Some("half a line"));
        assert_eq!(app.pending_draft("s-1"), None);
    })
    .unwrap();
}

#[test]
fn the_output_of_the_asked_session_is_read_from_the_host() {
    play(async {
        let (quiet, app) = two().await;
        quiet.host.answer("getScrollback", json!("screen text"));
        quiet.host.answer("getRawScrollback", json!("raw text"));

        let screen = quiet.finish(app.scrollback("s-2")).await.unwrap();
        assert_eq!(screen, "screen text");
        let raw = quiet.finish(app.raw_scrollback("s-1")).await.unwrap();
        assert_eq!(raw, "raw text");
        let paged = quiet.finish(app.scrollback_for_page("s-1", 3, 9)).await;
        paged.unwrap();

        let asked = quiet.take_asked();
        let params = |method: &str| {
            let entry = asked.iter().find(|entry| entry["ask"] == method);
            entry.unwrap()["params"].clone()
        };
        assert_eq!(params("getScrollback")["sessionId"], "s-2");
        assert_eq!(params("getRawScrollback")["sessionId"], "s-1");
        let page = params("getScrollbackForRenderer");
        assert_eq!(page["sessionId"], "s-1");
        assert_eq!(page["rendererId"], 3);
        assert_eq!(page["requestId"], 9);
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn a_session_that_is_paused_or_ended_is_the_one_that_was_named() {
    play(async {
        let (quiet, app) = two().await;
        let pausing = LiveSessions::suspend(&app, "s-1", SuspendedBy::User);
        quiet.finish(pausing).await.unwrap();
        assert_eq!(status(&quiet, "s-1"), Some(SessionStatus::Suspended));
        assert_eq!(status(&quiet, "s-2"), Some(SessionStatus::Running));

        let pausing = TaskSessionManager::suspend(&app, "s-2", None);
        quiet.finish(pausing).await.unwrap();
        assert_eq!(status(&quiet, "s-2"), Some(SessionStatus::Suspended));

        app.mark_start_blocked("s-1", read(json!("folder-missing")));
        let blocked = quiet.manager.sessions().session("s-1").unwrap();
        assert!(blocked.start_blocked_reason.is_some());
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn ending_a_session_asks_its_own_terminal_to_end() {
    type End = fn(&AppTerminals);
    let ends: [(&str, End); 3] = [
        ("kill", |app| LiveSessions::kill(app, "s-1").unwrap()),
        ("task kill", |app| {
            TaskSessionManager::kill(app, "s-1").unwrap()
        }),
        ("kill by task", |app| app.kill_by_task("task-1").unwrap()),
    ];
    for (name, end) in ends {
        play(async {
            let (quiet, app) = two().await;
            let [one, two] = ["s-1", "s-2"].map(|id| quiet.terminal_of(id).unwrap());
            end(&app);
            quiet.advance(5_000).await;
            let asked = quiet.take_asked();
            assert!(was_told(&asked, "kill", one), "{name}: {asked:?}");
            assert!(!was_told(&asked, "kill", two), "{name}: {asked:?}");
        })
        .unwrap();
    }
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn the_wait_for_an_exit_ends_with_that_sessions_exit() {
    play(async {
        let (quiet, app) = two().await;
        let waiting = TaskSessionManager::await_exit(&app, "s-2");
        let done = Rc::new(Cell::new(false));
        let flag = Rc::clone(&done);
        tokio::task::spawn_local(async move {
            waiting.await.unwrap();
            flag.set(true);
        });
        quiet.exit("s-1", 0).await;
        assert!(!done.get());
        quiet.exit("s-2", 0).await;
        assert!(done.get());
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn removing_a_tasks_sessions_keeps_its_shell_pane_unless_the_project_goes() {
    type Remove = fn(&AppTerminals);
    let removals: [(&str, Remove, bool); 4] = [
        (
            "a new start",
            |app| LiveSessions::remove_of_task(app, "task-1"),
            true,
        ),
        ("a move", |app| app.remove_by_task("task-1").unwrap(), true),
        (
            "a project that goes",
            |app| drop(ProjectSessions::remove_of_task(app, "task-1")),
            false,
        ),
        (
            "one session",
            |app| ProjectSessions::remove(app, "s-1").unwrap(),
            true,
        ),
    ];
    for (name, remove, keeps_the_pane) in removals {
        play(async {
            let (quiet, app) = two().await;
            // A pane's shell has an id of its own as its task, and names the task it is for.
            let pane = json!({ "shellFor": { "kind": "task", "taskId": "task-1" } });
            quiet.start(input(&quiet, 3, pane)).await.unwrap();
            remove(&app);
            quiet.advance(5_000).await;
            assert_eq!(status(&quiet, "s-1"), None, "{name}");
            assert_eq!(status(&quiet, "s-3").is_some(), keeps_the_pane, "{name}");
            assert!(status(&quiet, "s-2").is_some(), "{name}");
        })
        .unwrap();
    }
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn closing_a_shell_pane_or_a_command_terminal_takes_only_that_one() {
    play(async {
        let (quiet, app) = two().await;
        let pane = json!({ "shellFor": { "kind": "task", "taskId": "task-3" } });
        quiet.start(input(&quiet, 3, pane)).await.unwrap();
        let terminal = json!({ "transient": true, "commandTerminalSlot": "slot-1" });
        quiet.start(input(&quiet, 4, terminal)).await.unwrap();

        // Neither takes a task's agent.
        app.end_command_terminal("s-1");
        quiet.finish(app.end_shell_pane("s-1")).await.unwrap();
        assert_eq!(status(&quiet, "s-1"), Some(SessionStatus::Running));

        app.end_command_terminal("s-4");
        quiet.advance(5_000).await;
        assert_eq!(status(&quiet, "s-4"), None);
        assert!(status(&quiet, "s-3").is_some());

        let closing = app.end_shell_pane("s-3");
        quiet.exit("s-3", 0).await;
        quiet.finish(closing).await.unwrap();
        assert_eq!(status(&quiet, "s-3"), None);
        assert!(status(&quiet, "s-2").is_some());
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn a_start_and_a_wait_in_the_line_go_through_the_manager() {
    play(async {
        let (quiet, app) = two().await;
        let started = quiet.finish(LiveSessions::spawn(&app, input(&quiet, 3, json!({}))));
        assert_eq!(started.await.unwrap().id, "s-3");

        quiet.manager.set_max_concurrent(Some(3.0));
        let queued = quiet.start(input(&quiet, 4, json!({}))).await.unwrap();
        assert_eq!(queued.status, SessionStatus::Queued);
        let changes = Rc::new(Cell::new(0));
        let seen = Rc::clone(&changes);
        let _hearing = quiet
            .manager
            .events()
            .on(EventKind::QueueChanged, move |_| seen.set(seen.get() + 1));
        app.drain_queue();
        assert_eq!(changes.get(), 1);

        app.retire_refused("s-4");
        assert_eq!(status(&quiet, "s-4"), Some(SessionStatus::Exited));
        assert_eq!(status(&quiet, "s-1"), Some(SessionStatus::Running));
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn a_project_that_closes_is_let_go_by_the_host() {
    play(async {
        let (quiet, app) = two().await;
        let closing = ProjectSessions::close_in_host(&app, "project-2");
        quiet.finish(closing).await.unwrap();
        let asked = quiet.take_asked();
        let closed: Vec<&Value> = asked
            .iter()
            .filter(|entry| entry["ask"] == "closeProject")
            .collect();
        assert_eq!(closed.len(), 1, "{asked:?}");
        assert_eq!(closed[0]["params"]["projectId"], "project-2");

        // A shell waits for a terminal of the project, and no session has it yet.
        let ahead = input(&quiet, 3, json!({ "projectId": "project-2" }));
        let opening = quiet.manager.open_ready_shell(ahead.into());
        quiet.finish(opening).await.unwrap();
        settle().await;
        let shell = quiet.terminal_of("s-3").unwrap();
        for (project_id, ends) in [("project-1", false), ("project-2", true)] {
            let _ = quiet.take_asked();
            let ending = TaskSessionManager::end_ready_shells(&app, project_id);
            quiet.finish(ending).await.unwrap();
            let asked = quiet.take_asked();
            assert_eq!(
                was_told(&asked, "kill", shell),
                ends,
                "{project_id}: {asked:?}"
            );
        }
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn an_agent_whose_shell_died_at_once_is_shown_as_paused_and_may_start_again() {
    play(async {
        let quiet = QuietSessions::new().await.unwrap();
        let app = AppTerminals(Rc::clone(&quiet.manager));
        let line = json!({ "command": "claude", "agentName": "claude" });
        quiet
            .start_agent(input(&quiet, 1, line.clone()))
            .await
            .unwrap();
        quiet.start_agent(input(&quiet, 2, line)).await.unwrap();
        assert!(!quiet.finish(app.may_retry("none")).await.unwrap());

        assert!(!app.shell_died_before_launch("s-1"));
        assert!(!app.park_failed_launch("s-1"));
        quiet.exit("s-1", 1).await;
        assert!(app.shell_died_before_launch("s-1"));
        assert!(!app.shell_died_before_launch("s-2"));
        assert!(quiet.finish(app.may_retry("s-1")).await.unwrap());
        assert!(!quiet.finish(app.may_retry("s-2")).await.unwrap());
        assert!(app.park_failed_launch("s-1"));
        assert_eq!(status(&quiet, "s-1"), Some(SessionStatus::Suspended));
        assert_eq!(status(&quiet, "s-2"), Some(SessionStatus::Running));
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn what_a_failed_start_printed_is_read_once_its_agent_is_known_to_have_left() {
    play(async {
        let quiet = QuietSessions::new().await.unwrap();
        let app = AppTerminals(Rc::clone(&quiet.manager));
        let line = json!({ "command": "claude", "agentName": "claude" });
        quiet
            .start_agent(input(&quiet, 1, line.clone()))
            .await
            .unwrap();
        quiet.start_agent(input(&quiet, 2, line)).await.unwrap();

        app.note_exited_at_start("s-1");

        let read = quiet.finish(app.output_class("s-1")).await.unwrap();
        assert!(read.is_some(), "nobody read what the start printed");
        let other = quiet.finish(app.output_class("s-2")).await.unwrap();
        assert!(other.is_none(), "{other:?}");
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn an_agent_is_ended_as_one_that_left_only_once_its_start_is_known_to_have_failed() {
    play(async {
        let quiet = QuietSessions::new().await.unwrap();
        let app = AppTerminals(Rc::clone(&quiet.manager));
        // No process of a host is seen here, so what the terminal prints decides. A pane needs no link to its host.
        let line = json!({
            "command": "claude", "agentName": "claude",
            "remote": { "hostId": "host-a", "cwd": "/srv/app", "shellName": "zsh" },
            "shellFor": { "kind": "task", "taskId": "task-1" },
        });
        let mut start = StartInput::from(input(&quiet, 1, line));
        start.agent = Some(Rc::new(SaysWhenStarted));
        quiet.finish(quiet.manager.spawn(start)).await.unwrap();

        app.retire("s-1");
        quiet.advance(31_000).await;
        assert_eq!(status(&quiet, "s-1"), Some(SessionStatus::Running));

        // Whoever hears of the failed start decides what becomes of the session, so it still runs.
        let heard = Rc::new(Cell::new(0));
        let count = Rc::clone(&heard);
        let _hearing = quiet
            .manager
            .events()
            .on(EventKind::AgentNeverStarted, move |_| {
                count.set(count.get() + 1)
            });
        let refusal = json!("zsh: command not found: claude");
        quiet.host.answer("getRawScrollback", refusal);
        let printed = json!({ "type": "outputSeen", "sessionId": "s-1", "chunks": 1 });
        assert!(quiet.host.tell(printed));
        settle().await;
        assert_eq!(heard.get(), 1);
        assert_eq!(status(&quiet, "s-1"), Some(SessionStatus::Running));

        app.retire("s-1");
        assert_eq!(status(&quiet, "s-1"), Some(SessionStatus::Exited));
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn what_came_of_a_second_start_is_reported_for_the_session_it_was_made_for() {
    play(async {
        let quiet = QuietSessions::new().await.unwrap();
        let app = AppTerminals(Rc::clone(&quiet.manager));
        let line = json!({ "command": "claude", "agentName": "claude" });
        quiet.start_agent(input(&quiet, 1, line)).await.unwrap();
        assert_eq!(quiet.take_launch_reports(), Vec::<String>::new());

        app.retry_reporter("s-1")(LaunchRetryOutcome::Made);
        quiet.advance(1_000).await;

        assert_eq!(
            quiet.take_launch_reports(),
            ["agent-launch/retry_outcome/made"]
        );
    })
    .unwrap();
}

/// The app ends, and the work it was given goes with it.
struct Gone;

impl crate::app::Background for Gone {
    fn spawn(&self, work: futures_util::future::LocalBoxFuture<'static, ()>) {
        drop(work);
    }
}

#[test]
fn work_that_went_with_the_app_is_never_answered() {
    use futures_util::FutureExt as _;

    let gone: Rc<dyn crate::app::Background> = Rc::new(Gone);
    let answer = crate::task_parts::detach(&gone, Box::pin(async { 1 }));

    assert_eq!(answer.now_or_never(), None);
}
