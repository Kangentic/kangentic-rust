//! `fixtures/record/notices.ts`

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::LazyLock;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_ipc_task_lifecycle::app::{SessionPathContext, Sessions};
use kangentic_pty_sessions::events::{Events, ManagerEvent};
use kangentic_shared_types::{
    ActivityReason, ActivityState, AppConfig, NotificationConfig, NotificationInput, Session,
    StoredCliTarget,
};
use kangentic_workflows::turn::turn_app::{TaskNotice, TaskNoticeKind};
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::cases;
use super::world::{FakeApp, World};
use crate::app::{Failure, WatchedSessions};
use crate::notifications::app_badge::{AppBadge, AppBadgeParts, OfSession, OfTask};
use crate::notifications::app_badge_display::{BadgeWindow, TaskbarBadge, system_badge};
use crate::notifications::badge_overlay_image::{
    DrawingPage, OverlayImage, OverlayImages, overlay_draw_script, overlay_label,
};
use crate::notifications::design_agent_hold::DesignAgentHold;
use crate::notifications::desktop_notifier::{
    DesktopNotifier, DesktopNotifierParts, NoticeApp, wait_title, workflow_label,
};
use kangentic_ipc_session_handlers::system::settings::AppBadge as RefreshedBadge;
use kangentic_port_fixtures::Log;

/// The sessions of the app, with somebody to tell what happens to them.
struct Watched {
    fake: Rc<FakeApp>,
    events: Events,
}

impl Sessions for Watched {
    fn list(&self) -> Vec<Session> {
        Sessions::list(&*self.fake)
    }

    fn get(&self, session_id: &str) -> Option<Session> {
        Sessions::get(&*self.fake, session_id)
    }

    fn agent_name(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn cli_target(&self, _: &str) -> Option<StoredCliTarget> {
        unreachable!()
    }

    fn home_account_id(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn path_context(&self, _: &str) -> Option<SessionPathContext> {
        unreachable!()
    }

    fn reported_plan_mode(&self, _: &str) -> Option<bool> {
        unreachable!()
    }

    fn end_command_terminal(&self, _: &str) {
        unreachable!()
    }

    fn end_shell_pane(&self, _: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

impl WatchedSessions for Watched {
    fn events(&self) -> &Events {
        &self.events
    }

    fn activity(&self) -> IndexMap<String, ActivityState> {
        self.fake.quiet("activity", "").unwrap_or_default()
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        self.fake.quiet("reason", session_id)
    }
}

/// Reading 'the app's own settings' takes a while, so it is done once.
static NOTIFICATIONS: LazyLock<NotificationConfig> =
    LazyLock::new(|| AppConfig::default().notifications);

fn config(fake: &FakeApp) -> NotificationConfig {
    fake.quiet("config", "")
        .unwrap_or_else(|| NOTIFICATIONS.clone())
}

impl NoticeApp for FakeApp {
    fn notification_config(&self) -> NotificationConfig {
        config(self)
    }

    fn active_project_id(&self) -> Option<String> {
        self.quiet("active-project", "")
    }

    fn is_window_focused(&self) -> bool {
        self.quiet("focused", "").unwrap_or_default()
    }

    fn flash_frame(&self) {
        self.bench.log(json!(["flash"]));
    }

    fn task_title(&self, _: &str, task_id: &str) -> Option<String> {
        self.quiet("task-title", task_id)
    }

    fn project_name(&self, _: &str) -> Result<Option<String>, Failure> {
        // A recording may have it fail, which `quiet` cannot say.
        let known: Option<Value> = self.quiet("project-name", "");
        match known.unwrap_or_default() {
            Value::Object(failure) => Err(failure["$throws"].as_str().unwrap().into()),
            known => Ok(serde_json::from_value(known)?),
        }
    }

    fn workflow_title(&self, _: &str, task_id: &str) -> Option<String> {
        self.quiet("workflow-title", task_id)
    }

    fn show_notification(&self, input: NotificationInput) -> Result<(), Failure> {
        self.ask("notice", json!([input])).map(drop)
    }
}

struct App {
    fake: Rc<FakeApp>,
    sessions: Rc<Watched>,
    badge: Rc<AppBadge>,
    hold: Rc<DesignAgentHold>,
    notifier: Rc<DesktopNotifier>,
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let fake = FakeApp::new(bench, world);
    let sessions = Rc::new(Watched {
        fake: fake.clone(),
        events: Events::default(),
    });
    let asked = fake.clone();
    let is_in_own_call: OfSession =
        Rc::new(move |id| asked.quiet("own-call", id).unwrap_or_default());
    let asked = fake.clone();
    let is_workflow_step_task: OfTask = Rc::new(move |project_id, task_id| {
        let answer = asked.ask("is-step", json!([project_id, task_id])).unwrap();
        answer.as_bool().unwrap_or_default()
    });
    let (settings, shown) = (fake.clone(), bench.clone());
    let badge = AppBadge::new(AppBadgeParts {
        sessions: sessions.clone(),
        background: bench.clone(),
        notification_config: Rc::new(move || config(&settings)),
        is_in_own_call: is_in_own_call.clone(),
        is_workflow_step_task: is_workflow_step_task.clone(),
        show: Rc::new(move |count| shown.log(json!(["badge", count]))),
    });
    let hold = DesignAgentHold::new(sessions.clone(), bench.clone());
    let notifier = DesktopNotifier::new(DesktopNotifierParts {
        sessions: sessions.clone(),
        app: fake.clone(),
        timers: bench.timers.clone(),
        is_workflow_step_task,
        is_in_own_call,
        design_agent_hold: hold.clone(),
    });
    App {
        fake,
        sessions,
        badge,
        hold,
        notifier,
    }
}

/// An event as the recording has it. `None` for one that this crate does not hear.
fn event(values: &[Value]) -> Option<ManagerEvent> {
    let session_id = values
        .get(1)
        .map_or("", |id| id.as_str().unwrap())
        .to_owned();
    let read = |index: usize| values.get(index).cloned().unwrap_or_default();
    Some(match values[0].as_str().unwrap() {
        "activity" => ManagerEvent::Activity {
            session_id,
            activity: serde_json::from_value(read(2)).unwrap(),
            reason: serde_json::from_value(read(3)).ok(),
        },
        "activity-reason" => ManagerEvent::ActivityReason {
            session_id,
            activity: serde_json::from_value(read(2)).unwrap(),
            reason: ActivityReason::TurnActive,
        },
        "exit" => ManagerEvent::Exit {
            session_id,
            exit_code: read(2).as_i64().unwrap_or(1),
            intentional: read(3).as_bool().unwrap_or_default(),
        },
        "session-changed" => ManagerEvent::SessionChanged {
            session: Box::new(session(&session_id)),
            session_id,
        },
        "session-removed" => ManagerEvent::SessionRemoved {
            session: Box::new(session(&session_id)),
            session_id,
        },
        "pty-host-lost" => ManagerEvent::HostLost {
            session_ids: vec![session_id],
        },
        "usage" => return None,
        other => unreachable!("{other}"),
    })
}

fn session(id: &str) -> Session {
    let session = json!({
        "id": id, "taskId": "t", "projectId": "p", "pid": null, "status": "running", "shell": "bash", "cwd": "/p",
        "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": null,
    });
    serde_json::from_value(session).unwrap()
}

impl App {
    fn emit(&self, values: &[Value]) {
        if let Some(event) = event(values) {
            self.sessions.events.emit(&event);
        }
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    match method {
        "now" => app.fake.now_answers(&values.text(0), values.get(1)),
        "emit" => {
            for index in 0.. {
                let Some(event) = values.get::<Option<Vec<Value>>>(index) else {
                    break;
                };
                app.emit(&event);
            }
        }
        "listeners" => return Answer::Now(Ok(json!(app.sessions.events.listener_count()))),
        "badge" => app.badge.start(),
        "badge-refresh" => RefreshedBadge::refresh(&*app.badge),
        "badge-over" => app.badge.dispose(),
        "badge-over-after" => {
            app.emit(&[values.get(0), json!("a"), json!("idle")]);
            app.badge.dispose();
        }
        "hold" => {
            let (fake, name) = (app.fake.clone(), values.text(1));
            let replaces = values.get::<Option<bool>>(2).unwrap_or_default();
            let send = move || {
                // One that fails says so in the log and keeps no other back.
                let _ = fake.ask("sent", json!([name]));
            };
            let is_held = app.hold.hold(&values.text(0), Rc::new(send), replaces);
            return Answer::Now(Ok(json!(is_held)));
        }
        "hold-over" => app.hold.dispose(),
        "hold-over-after" => {
            app.emit(&[values.get(0), json!("a"), json!("idle")]);
            app.hold.dispose();
        }
        "start" => app.notifier.start(),
        "over" => app.notifier.dispose(),
        "workflow" => {
            let notice: Value = values.get(0);
            let text = |name: &str| notice[name].as_str().map(str::to_owned);
            let sent = app.notifier.notify_workflow_task(&TaskNotice {
                project_id: text("projectId").unwrap(),
                task_id: text("taskId").unwrap(),
                session_id: text("sessionId"),
                kind: match notice["kind"].as_str().unwrap() {
                    "stalled" => TaskNoticeKind::Stalled,
                    _ => TaskNoticeKind::Waiting,
                },
                reason: text("reason").unwrap(),
            });
            return match sent {
                Ok(()) => Answer::Nothing,
                Err(error) => Answer::Now(Err(error)),
            };
        }
        _ => unreachable!("{method}"),
    }
    Answer::Nothing
}

#[test]
fn the_icon_shows_how_many_agents_wait() {
    replay("app-badges", app, call);
}

#[test]
fn a_notice_waits_for_the_design_agent() {
    replay("design-agent-holds", app, call);
}

#[test]
fn the_system_shows_a_notice() {
    replay("desktop-notices", app, call);
}

#[test]
fn a_notice_has_its_words() {
    for case in cases("wait-titles") {
        let reason: Option<ActivityReason> = case.raw_argument(1).map(|_| case.argument(1));
        case.assert_returns(&wait_title(case.argument(0), reason.as_ref()));
    }
    for case in cases("workflow-labels") {
        case.assert_returns(&workflow_label(&case.argument::<String>(0)));
    }
}

#[test]
fn an_overlay_is_drawn_by_the_page() {
    for case in cases("overlay-labels") {
        case.assert_returns(&overlay_label(case.argument(0)));
    }
    for case in cases("overlay-scripts") {
        case.assert_returns(&overlay_draw_script(&case.argument::<String>(0)));
    }
}

/// What `desktop-notifier.ts` writes to the log when a notice cannot be made, also for one that was held.
#[test]
fn a_notice_that_cannot_be_shown_is_written_to_the_log() {
    let log = Log::listen();
    let bench = Bench::new();
    let of_task = |id: &str, design_agent_for: Option<&str>| {
        json!({
            "id": id, "taskId": "t", "projectId": "p", "pid": null, "status": "running", "shell": "bash",
            "cwd": "/p", "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": null,
            "designAgentFor": design_agent_for,
        })
    };
    let world: World = serde_json::from_value(json!({
        "answers": {
            "sessions": [of_task("a", None), of_task("d", Some("t"))],
            "activity": { "a": "idle", "d": "thinking" },
            "notice": { "$throws": "no notices here" },
        },
    }))
    .unwrap();
    let app = app(&bench, world);
    app.notifier.start();

    // The task's Design agent works, so the notice waits.
    app.emit(&[json!("activity"), json!("a"), json!("idle")]);
    bench.settle();
    assert!(bench.events().iter().all(|event| event[0] != "notice"));

    app.fake
        .now_answers("activity", json!({ "a": "idle", "d": "idle" }));
    app.emit(&[json!("activity"), json!("d"), json!("idle")]);
    bench.settle();
    assert!(bench.events().iter().any(|event| event[0] == "notice"));
    log.assert_says(&["held idle notice failed", "no notices here"], &[]);

    // A crash whose project cannot be read says so too, and shows nothing.
    app.fake
        .now_answers("project-name", json!({ "$throws": "no list of projects" }));
    app.emit(&[json!("exit"), json!("a"), json!(1), json!(false)]);
    assert!(bench.events().iter().all(|event| event[0] != "notice"));
    log.assert_says(
        &[
            "desktop notifier exit handler failed",
            "no list of projects",
        ],
        &[],
    );
}

/// A main window, which a rebuilt one replaces.
struct FakeWindow {
    id: u32,
    fake: Rc<FakeApp>,
    is_destroyed: Cell<bool>,
    listeners: RefCell<Vec<Rc<dyn Fn()>>>,
}

impl DrawingPage for FakeWindow {
    fn draw(&self, script: String) -> LocalBoxFuture<'static, Result<OverlayImage, Failure>> {
        let label = script.split("fillText(\"").nth(1).unwrap();
        let label = label.split('"').next().unwrap();
        let drawing = self.fake.later("draw", json!([label]));
        Box::pin(async move {
            let [standard, double]: [String; 2] = serde_json::from_value(drawing.await?)?;
            Ok(OverlayImage { standard, double })
        })
    }
}

impl BadgeWindow for FakeWindow {
    fn id(&self) -> u32 {
        self.id
    }

    fn is_destroyed(&self) -> bool {
        self.is_destroyed.get()
    }

    fn set_overlay(&self, image: Option<&OverlayImage>, description: &str) {
        let parts = image.map(|image| [&image.standard, &image.double]);
        self.fake
            .bench
            .log(json!(["overlay", self.id, parts, description]));
    }

    fn on_return(&self, listener: Rc<dyn Fn()>) {
        for event in ["show", "focus"] {
            self.fake.bench.log(json!(["listens", self.id, event]));
        }
        self.listeners.borrow_mut().push(listener);
    }
}

struct Taskbar {
    fake: Rc<FakeApp>,
    window: Rc<RefCell<Rc<FakeWindow>>>,
    badge: Rc<TaskbarBadge>,
}

fn window(fake: &Rc<FakeApp>, id: u32) -> Rc<FakeWindow> {
    Rc::new(FakeWindow {
        id,
        fake: fake.clone(),
        is_destroyed: Cell::new(false),
        listeners: RefCell::default(),
    })
}

#[test]
fn windows_shows_the_count_on_the_taskbar() {
    replay(
        "taskbar-overlays",
        |bench, world| {
            let fake = FakeApp::new(bench, world);
            let shown = Rc::new(RefCell::new(window(&fake, 1)));
            let main = shown.clone();
            let badge = TaskbarBadge::new(
                Rc::new(move || main.borrow().clone()),
                bench.clone(),
                OverlayImages::default(),
            );
            Taskbar {
                fake,
                window: shown,
                badge,
            }
        },
        |taskbar, method, values| {
            let shown = taskbar.window.borrow().clone();
            match method {
                "now" => taskbar.fake.now_answers(&values.text(0), values.get(1)),
                "show" => taskbar.badge.show(values.get(0)),
                "destroy" => shown.is_destroyed.set(true),
                "rebuild" => {
                    taskbar.window.replace(window(&taskbar.fake, shown.id + 1));
                }
                "back" => {
                    let listeners = shown.listeners.borrow().clone();
                    for listener in listeners {
                        listener();
                    }
                }
                _ => unreachable!("{method}"),
            }
            Answer::Nothing
        },
    );
}

#[test]
fn other_systems_count_themselves() {
    replay(
        "icon-counts",
        |bench, _: World| {
            let log = bench.clone();
            system_badge(move |count| {
                log.log(json!(["count", count]));
                false
            })
        },
        |show, _, values| {
            show(values.get(0));
            Answer::Nothing
        },
    );
}
