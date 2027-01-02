//! What the parts of this crate ask of the app's sessions reaches the real session manager, for the session or
//! the task that was named. The terminal host starts nothing.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{SystemClock, Timers};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_i18n::Locale;
use kangentic_ipc_session_handlers::sessions::in_app::AppTerminals;
use kangentic_ipc_session_handlers::system::windows::AppWindow as WindowOfApp;
use kangentic_ipc_task_lifecycle::agents::program_update_sessions::RestartEnd;
use kangentic_ipc_task_lifecycle::app::AgentSessionReport;
use kangentic_ipc_task_lifecycle::command_terminals::remote_command_terminals::TerminalSessions;
use kangentic_pop_out::MessageTarget;
use kangentic_pty_host::protocol::RemoteLinkState;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_pty_lifecycle::terminal_submit::{
    InjectionCommand, InjectionOutcome, SubmitKeystrokesOptions, SubmitKeystrokesResult,
};
use kangentic_pty_sessions::agent::SessionAgent;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent};
use kangentic_pty_sessions::manager::{CommandSettings, StartInput};
use kangentic_quiet_sessions::{PlainAgent, QuietSessions, play, settle};
use kangentic_shared_types::{
    ActivityState, AutoCommandMode, PtyResizeOrigin, SessionStatus, SpawnSessionInput,
};
use kangentic_transition_engine::main_thread::{Listening, MainThread};
use kangentic_transition_engine::messages::keystrokes::Keystrokes;
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    InjectionReport, ReportOutcome, ScheduleKeystrokesOptions, SchedulerSessions, StatusListener,
    TerminalSubmitScheduler,
};
use kangentic_transition_engine::messages::turn_completion::{
    ActivityListener, SessionListener, TurnSessions,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::accounts::AccountSessions;
use crate::app::{RestartedSessions, Sessions};
use crate::browser::PaneSessions;
use crate::command_terminals::{CommandTerminalSessions, TerminalRestartEnd};
use crate::register_all::answers::TerminalTags;
use crate::register_all::ipc_context::AppWindow;
use crate::register_all::send_to_renderer::Renderer;
use crate::sessions::auto_spawn_reconcile::TypedMessages;
use crate::sessions::sessions_in_app::{AppMainWindow, AppSessionManager};

/// An agent that says when it has started.
struct SaysWhenStarted;

impl AgentParser for SaysWhenStarted {
    fn reports_agent_start(&self) -> bool {
        true
    }
}

impl SessionAgent for SaysWhenStarted {}

/// Every session runs and takes what is typed at once.
struct Ready;

impl TurnSessions for Ready {
    fn activity(&self, _: &str) -> Option<ActivityState> {
        Some(ActivityState::Idle)
    }

    fn is_turn_held_by_background_work(&self, _: &str) -> bool {
        false
    }

    fn on_activity(&self, _: ActivityListener) -> Listening {
        Box::new(())
    }

    fn on_output_seen(&self, _: SessionListener) -> Listening {
        Box::new(())
    }

    fn on_exit(&self, _: SessionListener) -> Listening {
        Box::new(())
    }
}

impl SchedulerSessions for Ready {
    fn status(&self, _: &str) -> Option<SessionStatus> {
        Some(SessionStatus::Running)
    }

    fn is_agent_launching(&self, _: &str) -> bool {
        false
    }

    fn await_agent_launched(
        &self,
        _: &str,
        _: Duration,
        _: CancellationToken,
    ) -> LocalBoxFuture<'static, bool> {
        Box::pin(async { true })
    }

    fn read_pending_draft(
        &self,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>> {
        Box::pin(async { Ok(None) })
    }

    fn on_session_changed(&self, _: StatusListener) -> Listening {
        Box::new(())
    }
}

#[derive(Default)]
struct Typed(RefCell<Vec<(String, String)>>);

impl Keystrokes for Typed {
    fn submit_keystrokes(
        &self,
        session_id: &str,
        commands: Vec<InjectionCommand>,
        _: SubmitKeystrokesOptions,
    ) -> LocalBoxFuture<'static, Result<SubmitKeystrokesResult, Caught>> {
        for command in commands {
            let typed = (session_id.to_owned(), command.text);
            self.0.borrow_mut().push(typed);
        }
        Box::pin(async {
            Ok(SubmitKeystrokesResult {
                outcome: InjectionOutcome::Confirmed,
                unconfirmed_commands: Vec::new(),
                deliveries: Vec::new(),
                discarded_draft: None,
                interrupted_turn: false,
                held_by: None,
                reached_permission_prompt: false,
            })
        })
    }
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
    serde_json::from_value(input).unwrap()
}

fn request(input: SpawnSessionInput) -> SpawnRequest {
    SpawnRequest { input, agent: None }
}

struct World {
    quiet: QuietSessions,
    app: AppSessionManager,
    typed: Rc<Typed>,
}

/// Two shells of two projects run.
async fn world() -> World {
    let quiet = QuietSessions::new().await.unwrap();
    for number in [1, 2] {
        let agent = json!({ "agentName": format!("agent-{number}") });
        quiet.start(input(&quiet, number, agent)).await.unwrap();
    }
    let typed = Rc::new(Typed::default());
    let main = MainThread {
        timers: Rc::new(Timers::new(Rc::new(SystemClock::default()))),
        spawn: Rc::new(|work: LocalBoxFuture<'static, ()>| {
            tokio::task::spawn_local(work);
        }),
    };
    let app = AppSessionManager {
        terminals: AppTerminals(Rc::clone(&quiet.manager)),
        agent: Rc::new(|_| Rc::new(PlainAgent)),
        scheduler: TerminalSubmitScheduler::new(main, Rc::new(Ready), typed.clone()),
        locale: Rc::new(|| Locale::En),
    };
    let _ = quiet.take_asked();
    World { quiet, app, typed }
}

#[test]
fn what_is_asked_about_a_session_is_answered_for_that_session() {
    play(async {
        let World { quiet, app, .. } = world().await;
        assert_eq!(app.list().len(), 2);
        assert_eq!(app.get("s-2").unwrap().task_id, "task-2");
        assert_eq!(app.agent_name("s-1").as_deref(), Some("agent-1"));
        assert_eq!(app.cli_target("s-1"), quiet.manager.cli_target("s-1"));
        assert_eq!(app.home_account_id("s-1"), None);
        assert_eq!(app.reported_plan_mode("s-1"), None);
        assert_eq!(app.path_context("s-2").unwrap().project_id, "project-2");
        assert_eq!(app.project_of("s-2").as_deref(), Some("project-2"));
        assert_eq!(app.command_folder("s-1"), Some(quiet.folder()));
        assert_eq!(app.command_folder("none"), None);
        assert!(app.has_live_session_for_task("task-1"));
        assert!(!app.has_live_session_for_task("none"));
        assert!(TerminalTags::has_live_or_starting(&app, "task-2"));
        assert!(!TerminalTags::has_live_or_starting(&app, "none"));
        assert!(CommandTerminalSessions::has_live_or_starting(
            &app, "task-1"
        ));
        assert!(!CommandTerminalSessions::has_live_or_starting(&app, "none"));
        assert_eq!(app.live_of_task("task-2").unwrap().id, "s-2");

        let grid = app.grid("s-1").unwrap();
        let held = quiet.manager.dimensions("s-1").unwrap();
        assert_eq!(grid.cols, f64::from(held.cols));
        assert_eq!(grid.rows, f64::from(held.rows));
        assert!(app.grid("none").is_none());
        assert!(app.last_desktop_grid("s-1").is_none());
        quiet
            .manager
            .resize("s-1", 101.0, 31.0, PtyResizeOrigin::Desktop);
        let grid = app.last_desktop_grid("s-1").unwrap();
        assert_eq!(grid.cols, 101.0);
        assert_eq!(grid.rows, 31.0);
    })
    .unwrap();
}

/// An agent's delete of a project is refused on this, and would end whatever it misses.
// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn a_project_is_busy_from_the_first_moment_of_a_start_until_its_session_ends() {
    play(async {
        let World { quiet, .. } = world().await;
        let is_busy = |project_id: &str| {
            quiet
                .manager
                .has_live_or_starting_session_in_project(project_id)
        };
        assert!(is_busy("project-1") && is_busy("project-2"));
        assert!(!is_busy("project-3"));

        // Nobody can see this one yet, neither while it starts nor when it runs.
        let hidden = input(&quiet, 3, json!({ "hiddenUntilAdopted": true }));
        let mut starting = Box::pin(quiet.start(hidden));
        assert!(starting.as_mut().now_or_never().is_none());
        assert!(is_busy("project-3"));
        starting.await.unwrap();
        assert!(
            quiet
                .manager
                .find_live_session_by_task_id("task-3")
                .is_none()
        );
        assert!(is_busy("project-3"));

        quiet.exit("s-3", 0).await;
        assert!(!is_busy("project-3") && is_busy("project-1"));
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn a_session_started_through_the_app_is_in_the_manager() {
    play(async {
        let World { quiet, app, .. } = world().await;
        let shell = quiet.finish(CommandTerminalSessions::shell(&app)).await;
        assert_eq!(shell.unwrap(), "/bin/bash");
        let started = CommandTerminalSessions::spawn(&app, request(input(&quiet, 3, json!({}))));
        assert_eq!(quiet.finish(started).await.unwrap().id, "s-3");
        assert!(quiet.manager.sessions().has("s-3"));

        // A shell made ahead is kept for its start, or ended. Only one waits at a time.
        let ahead = app.open_ready_shell(request(input(&quiet, 4, json!({}))));
        quiet.finish(ahead).await.unwrap();
        assert!(app.is_shell_ready("s-4"));
        assert!(!app.is_shell_ready("none"));
        assert!(app.claim_ready_shell("s-4"));
        let ahead = app.open_ready_shell(request(input(&quiet, 5, json!({}))));
        quiet.finish(ahead).await.unwrap();
        assert!(app.is_shell_ready("s-5"));
        app.end_ready_shell("s-5");
        assert!(!app.claim_ready_shell("s-5"));

        // Without a host and a session id there is nothing to take back.
        let adopted = app.adopt_remote_session(request(input(&quiet, 6, json!({}))));
        assert!(quiet.finish(adopted).await.unwrap().is_none());
        let adopted = app.adopt_remote_session(request(input(&quiet, 1, json!({}))));
        assert_eq!(quiet.finish(adopted).await.unwrap().unwrap().id, "s-1");

        let mut agent = StartInput::from(input(&quiet, 7, json!({})));
        agent.agent = Some(Rc::new(SaysWhenStarted));
        quiet.finish(quiet.manager.spawn(agent)).await.unwrap();
        assert!(app.is_agent_starting("s-7"));
        assert!(!app.is_agent_starting("s-1"));

        // Only a start that waits in line, and can be built again, is built again.
        quiet.manager.set_max_concurrent(Some(1.0));
        let mut waiting = StartInput::from(input(&quiet, 8, json!({})));
        waiting.rebuild_command = Some(Rc::new(|_| Ok("echo".to_owned())));
        let waiting = quiet.finish(quiet.manager.spawn(waiting)).await.unwrap();
        assert_eq!(waiting.status, SessionStatus::Queued);
        let settings = CommandSettings::default();
        assert!(app.rebuild_queued_command("s-8", &settings));
        assert!(!app.rebuild_queued_command("s-1", &settings));
    })
    .unwrap();
}

#[test]
fn a_command_terminal_gets_the_name_and_the_branch_that_are_given() {
    play(async {
        let World { quiet, app, .. } = world().await;
        for number in [3, 4] {
            let slot = format!("slot-{number}");
            let terminal = json!({ "transient": true, "commandTerminalSlot": slot });
            quiet.start(input(&quiet, number, terminal)).await.unwrap();
        }
        let label = |id: &str| {
            let session = quiet.manager.sessions().session(id).unwrap();
            session.command_terminal_label.flatten()
        };

        app.set_command_terminal_label("s-3", "made up");
        assert_eq!(label("s-3").as_deref(), Some("made up"));
        assert!(app.rename_terminal("s-3", Some("mine")));
        assert_eq!(label("s-3").as_deref(), Some("mine"));
        assert_eq!(label("s-4"), None);
        TerminalSessions::rename_command_terminal(&app, "s-4", Some("other"));
        assert_eq!(label("s-4").as_deref(), Some("other"));
        assert_eq!(label("s-3").as_deref(), Some("mine"));
        assert!(!app.rename_terminal("s-1", Some("not a command terminal")));

        app.set_branch("s-4", "feature");
        let session = quiet.manager.sessions().session("s-4").unwrap();
        assert_eq!(
            session.command_terminal_branch.flatten().as_deref(),
            Some("feature")
        );
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn pausing_and_ending_reach_the_named_session_only() {
    play(async {
        let World { quiet, app, .. } = world().await;
        let status = |id: &str| {
            let session = quiet.manager.sessions().session(id);
            session.map(|session| session.status)
        };
        quiet
            .finish(RestartedSessions::suspend(&app, "s-1", None))
            .await
            .unwrap();
        assert_eq!(status("s-1"), Some(SessionStatus::Suspended));
        assert_eq!(status("s-2"), Some(SessionStatus::Running));

        app.end_command_terminal("s-2");
        quiet.finish(app.end_shell_pane("s-2")).await.unwrap();
        assert_eq!(status("s-2"), Some(SessionStatus::Running));

        let mut exited = app.await_exit("s-2");
        settle().await;
        assert!((&mut exited).now_or_never().is_none());
        quiet.exit("s-2", 0).await;
        quiet.finish(exited).await;
        assert_eq!(status("s-2"), Some(SessionStatus::Exited));

        let terminal = json!({ "transient": true, "commandTerminalSlot": "slot-3" });
        quiet.start(input(&quiet, 3, terminal)).await.unwrap();
        app.end_terminal("s-3", false);
        quiet.advance(5_000).await;
        assert_eq!(status("s-3"), None);

        let terminal = json!({ "transient": true, "commandTerminalSlot": "slot-4" });
        quiet.start(input(&quiet, 4, terminal)).await.unwrap();
        app.end_command_terminal("s-4");
        quiet.advance(5_000).await;
        assert_eq!(status("s-4"), None);

        let pane = json!({ "shellFor": { "kind": "task", "taskId": "task-2" } });
        quiet.start(input(&quiet, 5, pane)).await.unwrap();
        let ending = app.end_shell_pane("s-5");
        assert_eq!(status("s-5"), None);
        quiet.exit("s-5", 0).await;
        quiet.finish(ending).await.unwrap();
        assert_eq!(status("s-5"), None);
        assert_eq!(status("s-1"), Some(SessionStatus::Suspended));
    })
    .unwrap();
}

#[test]
fn what_the_app_hears_and_says_goes_through_the_managers_events() {
    play(async {
        let World { quiet, app, typed } = world().await;
        let heard = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&heard);
        let _agents = quiet
            .manager
            .events()
            .on(EventKind::AgentSessionId, move |event| {
                if let ManagerEvent::AgentSessionId {
                    session_id,
                    task_id,
                    project_id,
                    agent_session_id,
                } = event
                {
                    let told = [session_id, task_id, project_id, agent_session_id];
                    seen.borrow_mut().push(told.map(String::clone).join(" "));
                }
            });
        app.announce_agent_session_id(AgentSessionReport {
            session_id: "s-1",
            task_id: "task-1",
            project_id: "project-1",
            agent_session_id: "conversation",
        });
        assert_eq!(*heard.borrow(), ["s-1 task-1 project-1 conversation"]);

        let links = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&links);
        let listening = app.on_remote_link(Rc::new(move |host_id: &str, state| {
            seen.borrow_mut().push((host_id.to_owned(), state));
        }));
        quiet.manager.events().emit(&ManagerEvent::RemoteLink {
            host_id: "host".to_owned(),
            state: RemoteLinkState::Reconnecting,
            detail: None,
        });
        assert_eq!(links.borrow().len(), 1);
        assert_eq!(links.borrow()[0].0, "host");
        assert!(links.borrow()[0].1 == RemoteLinkState::Reconnecting);
        drop(listening);

        app.schedule_keystrokes("s-2", vec!["/model".to_owned(), "/effort".to_owned()]);
        settle().await;
        let expected = ["/model", "/effort"].map(|text| ("s-2".to_owned(), text.to_owned()));
        assert_eq!(*typed.0.borrow(), expected);

        let of_account = json!({ "accountId": "home" });
        quiet.start(input(&quiet, 3, of_account)).await.unwrap();
        assert_eq!(app.home_account_id("s-3").as_deref(), Some("home"));
        assert_eq!(app.repoint_account("home", "other"), 1);
        assert_eq!(app.get("s-3").unwrap().account_id.as_deref(), Some("other"));
    })
    .unwrap();
}

/// A program update asks again about a terminal that was put off, and gives up on one that cannot come back.
#[test]
fn a_terminal_that_is_put_off_is_not_told_as_failed() {
    assert!(matches!(
        RestartEnd::from(TerminalRestartEnd::Deferred),
        RestartEnd::Deferred
    ));
    assert!(matches!(
        RestartEnd::from(TerminalRestartEnd::Failed),
        RestartEnd::Failed
    ));
}

/// Writes down what is asked of it, and has the focus.
#[derive(Default)]
struct OneWindow(RefCell<Vec<Value>>);

impl MessageTarget for OneWindow {
    fn is_destroyed(&self) -> bool {
        false
    }

    fn send(&self, channel: &str, values: &[Value]) {
        self.0.borrow_mut().push(json!([channel, values]));
    }
}

impl WindowOfApp for OneWindow {
    fn minimize(&self) {}
    fn maximize(&self) {}
    fn unmaximize(&self) {}
    fn restore(&self) {}
    fn show(&self) {}
    fn focus(&self) {}
    fn close(&self) {}
    fn flash(&self, flashes: bool) {
        self.0.borrow_mut().push(json!(["flash", flashes]));
    }
    fn is_maximized(&self) -> bool {
        false
    }
    fn is_minimized(&self) -> bool {
        false
    }
    fn is_focused(&self) -> bool {
        true
    }
    fn once_focused(&self, _: Box<dyn FnOnce()>) {}
}

#[test]
fn what_is_said_to_the_main_window_reaches_it() {
    let window = Rc::new(OneWindow::default());
    let main = AppMainWindow(window.clone());
    assert!(!Renderer::is_destroyed(&main));
    assert!(AppWindow::is_focused(&main));
    main.send("channel", &[json!(1)]).unwrap();
    main.flash_frame();
    assert_eq!(
        *window.0.borrow(),
        [json!(["channel", [1]]), json!(["flash", true])]
    );
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn a_message_that_waits_for_a_turn_to_end_is_never_typed_once_it_is_called_off() {
    play(async {
        let World { app, typed, .. } = world().await;
        let told = Rc::new(RefCell::new(Vec::new()));
        let heard = Rc::clone(&told);
        let options = ScheduleKeystrokesOptions {
            mode: Some(AutoCommandMode::Deferred),
            on_outcome: Some(Rc::new(move |report: InjectionReport| {
                heard.borrow_mut().push(report.outcome);
            })),
            ..ScheduleKeystrokesOptions::default()
        };
        let commands = [InjectionCommand::from("/land")];
        app.scheduler
            .schedule_keystrokes("task-1", "s-1", &commands, options);
        assert!(app.scheduler.has_pending("task-1"));

        TypedMessages::cancel(&*app.scheduler, "task-1");

        assert!(!app.scheduler.has_pending("task-1"));
        settle().await;
        assert!(typed.0.borrow().is_empty());
        assert_eq!(*told.borrow(), [ReportOutcome::Cancelled]);
    })
    .unwrap();
}
