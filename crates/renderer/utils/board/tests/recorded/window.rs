//! What reports, starts or plays something for the window.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts,
};
use kangentic_shared_types::{
    ActivityState, AppConfig, NotificationConfig, NotificationEventKey, NotificationSound,
    PopOutDescriptor, SeenByCore, Session, SpawnTransientSessionResult,
};
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::after_sign_in_saved::{SignInHost, after_sign_in_saved};
use kangentic_ui_utils_board::board_prompt_start::*;
use kangentic_ui_utils_board::dev_restart::{DevRestart, DevRestartHost, count_working_agents};
use kangentic_ui_utils_board::event_sound_player::*;
use kangentic_ui_utils_board::open::*;
use kangentic_ui_utils_board::page::{Clock, Spawn};
use kangentic_ui_utils_board::renderer_failure::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::check;
use crate::fakes::{Background, FakeClock, Requests, failure};

type Step = Vec<Value>;
type Log = Rc<RefCell<Vec<Value>>>;

/// Stands in for the app's own reading of an error, for a message that is a sentence already.
fn failure_fields(error: &CaughtError) -> FailureFields {
    FailureFields {
        message: error.message.clone(),
        reported: false,
    }
}

fn reporting() -> (RendererFailures, Rc<RefCell<Vec<RendererFailure>>>) {
    let failures = RendererFailures::new(|| "Error\n    at here".to_owned());
    let reports: Rc<RefCell<Vec<RendererFailure>>> = Rc::default();
    let sent = Rc::clone(&reports);
    failures.set_sink(Some(Rc::new(move |report| sent.borrow_mut().push(report))));
    (failures, reports)
}

/// Else one failure of the core is in the reports twice.
#[test]
fn a_failure_the_core_has_seen_is_not_reported_again() {
    let (failures, reports) = reporting();
    for (operation, seen) in [
        ("seen", SeenByCore::Seen),
        ("reported", SeenByCore::Reported),
        ("only_here", SeenByCore::No),
    ] {
        let error = CaughtError {
            name: Some("Error".to_owned()),
            seen,
            ..CaughtError::default()
        };
        failures.report_renderer_failure(
            "board",
            operation,
            &error,
            HandledErrorContexts::default(),
        );
    }
    let reports = reports.borrow();
    let operations: Vec<_> = reports.iter().map(|report| report.tags.op).collect();
    assert_eq!(operations, ["only_here"]);
}

#[test]
fn renderer_failures() {
    check("renderer-failure", |case| {
        let (failures, reports) = reporting();
        let contexts: HandledErrorContexts =
            serde_json::from_value(json!({ "board": { "stage": "read" } })).unwrap();
        let sent = failures.report_renderer_failure("board", "load", &case.argument(0), contexts);
        let reports = reports.borrow();
        let show = |report: &RendererFailure| {
            json!([
                report.error,
                report.tags,
                report.contexts,
                report.fingerprint
            ])
        };
        json!([sent, reports.iter().map(show).collect::<Vec<_>>()])
    });
    check("renderer-failure-text", |case| {
        let (failures, reports) = reporting();
        failures.report_renderer_failure(
            "board",
            "load",
            &case.argument(0),
            HandledErrorContexts::default(),
        );
        let reports = reports.borrow();
        let show = |report: &RendererFailure| {
            assert!(report.error.stack.contains("at here"));
            let RendererFailure { error, tags, .. } = report;
            json!([
                error.name,
                error.message,
                tags,
                report.contexts,
                report.fingerprint
            ])
        };
        reports.iter().map(show).collect::<Vec<_>>()
    });
    check("renderer-failure-steps", |case| {
        let (failures, reports) = reporting();
        let steps: Vec<Step> = case.argument(0);
        let seen = steps.iter().map(|step| {
            match step[0].as_str().unwrap() {
                "off" => failures.set_sink(None),
                "on" => {
                    let sent = Rc::clone(&reports);
                    failures.set_sink(Some(Rc::new(move |report| sent.borrow_mut().push(report))));
                }
                "forget" => failures.reset_renderer_failure_reports(),
                _ => {
                    let operations = ["load", "save", "other"];
                    let operation = operations
                        .into_iter()
                        .find(|name| step[1] == *name)
                        .unwrap();
                    let area = step.get(3).map_or("board", |area| {
                        assert_eq!(area, "pr-sign-in");
                        "pr-sign-in"
                    });
                    let error: CaughtError = serde_json::from_value(step[2].clone()).unwrap();
                    let contexts = HandledErrorContexts::default();
                    return Some(
                        failures.report_renderer_failure(area, operation, &error, contexts),
                    );
                }
            }
            None
        });
        let seen: Vec<_> = seen.collect();
        json!([seen, reports.borrow().len()])
    });
}

// ---- A sign-in ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SignIn {
    before: IndexMap<String, Option<String>>,
    after: IndexMap<String, Option<String>>,
    project_id: Option<String>,
    tasks: Vec<(String, Option<String>)>,
    failing: Vec<String>,
}

struct Links {
    case: SignIn,
    is_loaded: Rc<Cell<bool>>,
    asked: RefCell<Vec<(String, Option<String>)>>,
    requests: Requests<Result<(), CaughtError>>,
}

impl SignInHost for Links {
    fn missing_by_url(&self) -> IndexMap<String, Option<String>> {
        let SignIn { before, after, .. } = &self.case;
        (if self.is_loaded.get() { after } else { before }).clone()
    }
    fn load_sign_ins(&self) -> LocalBoxFuture<'static, ()> {
        let is_loaded = Rc::clone(&self.is_loaded);
        async move { is_loaded.set(true) }.boxed_local()
    }
    fn current_project_id(&self) -> Option<String> {
        assert!(self.is_loaded.get());
        self.case.project_id.clone()
    }
    fn pull_request_links(&self) -> Vec<(String, String)> {
        assert!(self.is_loaded.get());
        let tasks = self.case.tasks.iter();
        tasks
            .filter_map(|(id, url)| Some((id.clone(), url.clone()?)))
            .collect()
    }
    fn resolve_pr(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        let asked = (task_id.to_owned(), project_id.map(str::to_owned));
        self.asked.borrow_mut().push(asked);
        self.requests.ask()
    }
}

#[test]
fn a_sign_in() {
    check("after-sign-in-saved", |case| {
        let host = Rc::new(Links {
            case: case.argument(0),
            is_loaded: Rc::default(),
            asked: RefCell::default(),
            requests: Requests::default(),
        });
        let (failures, reports) = reporting();
        let is_over = Rc::new(Cell::new(false));
        let background = Background::default();
        let (saved, over) = (Rc::clone(&host), Rc::clone(&is_over));
        background.spawn(
            async move {
                after_sign_in_saved(&*saved, &failures).await;
                over.set(true);
            }
            .boxed_local(),
        );
        background.run();
        let before = json!([host.asked.borrow().len(), is_over.get()]);
        for (index, (id, _)) in host.asked.borrow().iter().enumerate() {
            let fails = host.case.failing.contains(id);
            host.requests
                .answer(index, if fails { Err(failure("x")) } else { Ok(()) });
        }
        background.run();
        assert!(is_over.get());
        let tags: Vec<_> = reports
            .borrow()
            .iter()
            .map(|report| json!(report.tags))
            .collect();
        json!([before, *host.asked.borrow(), tags])
    });
}

// ---- A prompt ----

#[derive(Clone, Deserialize)]
struct Scene {
    project: Option<BTreeMap<String, String>>,
    page: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PromptStart {
    at_start: Scene,
    at_focus: Scene,
    start: Value,
    focus: Value,
    is_popped_out: bool,
    is_panel_visible: bool,
    opens_panel: bool,
}

struct Window {
    scene: Rc<RefCell<Scene>>,
    /// The case, and the answer a start that works gives.
    case: Option<(PromptStart, Value)>,
    log: Log,
}

impl Toasts for Window {
    fn add_toast(&self, toast: TimedToastInput) {
        let line = json!([
            "toast",
            toast.title,
            toast.message,
            toast.variant,
            toast.reported
        ]);
        self.log.borrow_mut().push(line);
    }
    fn add_persistent_toast(&self, _: PersistentToastInput) -> String {
        unreachable!("a prompt has no toast that stays")
    }
    fn dismiss_toast(&self, _: &str) {}
    fn is_toast_shown(&self, _: &str) -> bool {
        false
    }
}

impl Window {
    fn case(&self) -> &PromptStart {
        &self.case.as_ref().unwrap().0
    }
    /// Shows a scene when main answers, and gives the answer: a text is the error's.
    fn answer(
        &self,
        scene: &Scene,
        answer: &Value,
    ) -> LocalBoxFuture<'static, Result<Value, CaughtError>> {
        let (shown, scene) = (Rc::clone(&self.scene), scene.clone());
        let answer = answer
            .as_str()
            .map_or_else(|| Ok(answer.clone()), |message| Err(failure(message)));
        async move {
            shown.replace(scene);
            answer
        }
        .boxed_local()
    }
}

impl PromptHost for Window {
    fn current_project(&self) -> Option<OpenProject> {
        let scene = self.scene.borrow();
        let project = scene.project.as_ref()?;
        Some(OpenProject {
            id: project["id"].clone(),
            name: project["name"].clone(),
        })
    }
    fn is_cross_project_page_showing(&self) -> bool {
        self.scene.borrow().page
    }
    fn is_pop_out_open(&self, instance_key: &str) -> bool {
        instance_key == "command-terminal:p1" && self.case().is_popped_out
    }
    fn spawn_transient(
        &self,
        project_id: &str,
        prompt_id: &str,
    ) -> LocalBoxFuture<'static, Result<SpawnTransientSessionResult, CaughtError>> {
        let input = json!({ "projectId": project_id, "boardPromptId": prompt_id });
        self.log.borrow_mut().push(json!(["spawn", input]));
        let (case, started) = self.case.as_ref().unwrap();
        let mut answer = started.clone();
        match case.start.as_object() {
            Some(more) => answer.as_object_mut().unwrap().extend(more.clone()),
            None => answer = case.start.clone(),
        }
        let answer = self.answer(&case.at_start, &answer);
        async move { Ok(serde_json::from_value(answer.await?).unwrap()) }.boxed_local()
    }
    fn focus_pop_out(
        &self,
        window: PopOutDescriptor,
    ) -> LocalBoxFuture<'static, Result<bool, CaughtError>> {
        let PopOutDescriptor::CommandTerminal(params) = window else {
            unreachable!("the terminals have one kind of window")
        };
        let call = json!(["focus", "command-terminal", params]);
        self.log.borrow_mut().push(call);
        let answer = self.answer(&self.case().at_focus, &self.case().focus);
        async move { Ok(answer.await?.as_bool().unwrap()) }.boxed_local()
    }
    fn is_command_bar_visible(&self) -> bool {
        self.case().is_panel_visible
    }
    fn request_command_terminal_reveal(&self, session: &Session) {
        self.log.borrow_mut().push(json!(["reveal", session.id]));
    }
}

#[test]
fn board_prompts() {
    check("board-prompt-start", |case| {
        let start: PromptStart = case.argument(0);
        let opens_panel = start.opens_panel;
        let nothing = Scene {
            project: None,
            page: false,
        };
        let host = Window {
            scene: Rc::new(RefCell::new(nothing)),
            case: Some((start, case.argument(1))),
            log: Rc::default(),
        };
        let (failures, reports) = reporting();
        let log = Rc::clone(&host.log);
        let open_panel = opens_panel
            .then_some(move |session: &str| log.borrow_mut().push(json!(["open", session])));
        start_board_prompt_in_background(
            &host,
            &failures,
            failure_fields,
            "p1",
            "prompt",
            open_panel,
        )
        .now_or_never()
        .unwrap();
        let mut seen = host.log.take();
        seen.extend(
            reports
                .borrow()
                .iter()
                .map(|report| json!(["report", report.tags])),
        );
        seen
    });
    check("board-prompt-toasts", |case| {
        let scene = Scene {
            project: case.argument(0),
            page: true,
        };
        let host = Window {
            scene: Rc::new(RefCell::new(scene)),
            case: None,
            log: Rc::default(),
        };
        toast_board_prompt_failed(&host, "p1", &failure("The disk is full."), failure_fields);
        toast_no_terminal_for_board_prompt(&host);
        host.log.take()
    });
}

// ---- A restart ----

#[derive(Default)]
struct Development {
    toasts: RefCell<Vec<(String, PersistentToastInput)>>,
    added: Cell<usize>,
    log: Log,
    background: Background,
    requests: Requests<Result<(), CaughtError>>,
}

impl Development {
    fn next_id(&self) -> String {
        self.added.set(self.added.get() + 1);
        format!("toast-{}", self.added.get())
    }
}

impl Toasts for Development {
    fn add_toast(&self, toast: TimedToastInput) {
        let TimedToastInput {
            title,
            message,
            variant,
            ..
        } = toast;
        let id = self.next_id();
        let line = json!(["toast", id, title, message, variant, false, null, null]);
        self.log.borrow_mut().push(line);
    }
    fn add_persistent_toast(&self, toast: PersistentToastInput) -> String {
        let id = self.next_id();
        let action = toast.action.as_ref();
        self.log.borrow_mut().push(json!([
            "toast",
            id,
            toast.title,
            toast.message,
            toast.variant,
            true,
            action.map(|action| &action.label),
            action.and_then(|action| action.icon),
        ]));
        self.toasts.borrow_mut().push((id.clone(), toast));
        id
    }
    fn dismiss_toast(&self, id: &str) {
        self.toasts.borrow_mut().retain(|(shown, _)| shown != id);
    }
    fn is_toast_shown(&self, id: &str) -> bool {
        self.toasts.borrow().iter().any(|(shown, _)| shown == id)
    }
}

impl Spawn for Development {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.background.spawn(work);
    }
}

impl DevRestartHost for Development {
    fn restart(&self) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        self.log.borrow_mut().push(json!(["restart"]));
        self.requests.ask()
    }
}

#[test]
fn dev_restart() {
    check("dev-restart", |case| {
        let host = Rc::new(Development::default());
        let restart = DevRestart::new(Rc::clone(&host), failure_fields);
        let mut requesters: BTreeMap<String, Registration> = BTreeMap::new();
        let steps: Vec<Step> = case.argument(0);
        let mut seen = Vec::new();
        for step in &steps {
            let shown = host.toasts.borrow().first().cloned();
            let name = || step[1].as_str().unwrap().to_owned();
            match step[0].as_str().unwrap() {
                "stale" => restart.take_main_stale(&step[1]),
                "report" => {
                    let bundles: Vec<String> = serde_json::from_value(step[1].clone()).unwrap();
                    restart.report_main_stale(&bundles);
                }
                "enter" => {
                    let (log, asks) = (Rc::clone(&host.log), name());
                    let requester = move || log.borrow_mut().push(json!(["asks", asks]));
                    let entered = restart.set_dev_restart_requester(requester);
                    // The original never drops the one a name had before.
                    std::mem::forget(requesters.insert(name(), entered));
                }
                "leave" => drop(requesters.remove(&name())),
                "request" => restart.request_dev_restart(),
                "answer" => {
                    let answer = || {
                        step[1]
                            .as_str()
                            .map_or(Ok(()), |message| Err(failure(message)))
                    };
                    while host.requests.count() > 0 {
                        host.requests.answer(0, answer());
                        host.requests.forget_first();
                    }
                }
                action => {
                    if let Some((id, toast)) = shown {
                        match action {
                            "press" => (toast.action.unwrap().on_click)(),
                            "close" => {
                                host.dismiss_toast(&id);
                                (toast.on_dismiss.unwrap())();
                            }
                            _ => host.dismiss_toast(&id),
                        }
                    }
                }
            }
            host.background.run();
            let ids: Vec<_> = host
                .toasts
                .borrow()
                .iter()
                .map(|(id, _)| id.clone())
                .collect();
            seen.push(json!([host.log.take(), ids]));
        }
        seen
    });
    check("count-working-agents", |case| {
        let activity: BTreeMap<String, ActivityState> = case.argument(1);
        count_working_agents(&case.argument::<Vec<Session>>(0), |session| {
            activity.get(session).copied()
        })
    });
}

// ---- Sounds ----

type Listener = Rc<dyn Fn()>;
type Timer = (usize, i64, Box<dyn FnOnce()>);

struct Speaker {
    settings: NotificationConfig,
    clock: FakeClock,
    background: Background,
    reads: Requests<Result<Option<Vec<u8>>, CaughtError>>,
    timers: Rc<RefCell<Vec<Timer>>>,
    last_timer: Cell<usize>,
    players: RefCell<Vec<Rc<Player>>>,
    log: Log,
}

struct Player {
    number: usize,
    log: Log,
    on_over: Listener,
    is_stopped: Cell<bool>,
    starts: Requests<Result<(), CaughtError>>,
}

impl OpenSound for Player {
    fn play(&self) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        self.log.borrow_mut().push(json!(["play"]));
        self.starts.ask()
    }
    fn stop(&self) {
        assert!(!self.is_stopped.replace(true));
        self.log.borrow_mut().push(json!(["stop", self.number]));
        self.starts.answer(0, Err(failure("stopped")));
    }
}

impl Clock for Speaker {
    fn now(&self) -> i64 {
        self.clock.now()
    }
}

impl Spawn for Speaker {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.background.spawn(work);
    }
}

impl SoundHost for Speaker {
    fn notifications(&self) -> NotificationConfig {
        self.settings.clone()
    }
    fn read_sound(
        &self,
        event: NotificationEventKey,
    ) -> LocalBoxFuture<'static, Result<Option<Vec<u8>>, CaughtError>> {
        self.log.borrow_mut().push(json!(["read", event]));
        self.reads.ask()
    }
    fn open(&self, source: SoundSource, on_over: Listener) -> Rc<dyn OpenSound> {
        let shown = match source {
            SoundSource::BuiltIn(sound) => json!(sound),
            SoundSource::Custom(bytes) => json!(bytes),
        };
        self.log.borrow_mut().push(json!(["open", shown]));
        let player = Rc::new(Player {
            number: self.players.borrow().len(),
            log: Rc::clone(&self.log),
            on_over,
            is_stopped: Cell::default(),
            starts: Requests::default(),
        });
        self.players.borrow_mut().push(Rc::clone(&player));
        player
    }
    fn after(&self, milliseconds: u64, work: Box<dyn FnOnce()>) -> Registration {
        let id = self.last_timer.get();
        self.last_timer.set(id + 1);
        let at = self.now() + i64::try_from(milliseconds).unwrap();
        self.timers.borrow_mut().push((id, at, work));
        let timers = Rc::downgrade(&self.timers);
        Registration::new(move || {
            if let Some(timers) = timers.upgrade() {
                timers.borrow_mut().retain(|(timer, ..)| *timer != id);
            }
        })
    }
}

/// The app's default settings, with the ones a case gives.
fn notifications(given: Value) -> NotificationConfig {
    let mut settings = json!(AppConfig::default().notifications);
    for (key, value) in given.as_object().unwrap().clone() {
        match value.as_object() {
            Some(entries) => settings[key]
                .as_object_mut()
                .unwrap()
                .extend(entries.clone()),
            None => settings[key] = value,
        }
    }
    serde_json::from_value(settings).unwrap()
}

fn sound_player(settings: Value) -> (Rc<Speaker>, EventSoundPlayer<Speaker>) {
    let speaker = Rc::new(Speaker {
        settings: notifications(settings),
        clock: FakeClock::default(),
        background: Background::default(),
        reads: Requests::default(),
        timers: Rc::default(),
        last_timer: Cell::default(),
        players: RefCell::default(),
        log: Rc::default(),
    });
    let player = EventSoundPlayer::new(Rc::clone(&speaker));
    (speaker, player)
}

#[test]
fn event_sounds() {
    check("event-sounds", |case| {
        let (speaker, player) = sound_player(case.argument(1));
        let mut steps: Vec<Step> = case.argument(0);
        steps.push(vec![json!("event"), json!("onAgentIdle")]);
        steps.push(vec![json!("advance"), json!(20_000)]);
        let mut seen = Vec::new();
        for step in &steps {
            let event = || serde_json::from_value(step[1].clone()).unwrap();
            match step[0].as_str().unwrap() {
                "event" => player.play_event_sound(event()),
                "preview" => {
                    let sound: NotificationSound = serde_json::from_value(step[2].clone()).unwrap();
                    player.preview_event_sound(event(), sound);
                }
                "advance" => {
                    let now = speaker.clock.0.get() + step[1].as_i64().unwrap();
                    speaker.clock.0.set(now);
                    let mut timers = speaker.timers.borrow_mut();
                    let due: Vec<Timer> = timers.extract_if(.., |(_, at, _)| *at <= now).collect();
                    drop(timers);
                    due.into_iter().for_each(|(.., work)| work());
                }
                "read" if speaker.reads.count() > 0 => {
                    let answer = match step[1].as_str() {
                        Some(error) => Err(failure(error)),
                        None => Ok(serde_json::from_value(step[1].clone()).unwrap()),
                    };
                    speaker.reads.answer(0, answer);
                    speaker.reads.forget_first();
                }
                "started" => {
                    if let Some(last) = speaker.players.borrow().last() {
                        let answer = step[1].as_str().map_or(Ok(()), |error| Err(failure(error)));
                        last.starts.answer(0, answer);
                    }
                }
                "over" => {
                    let last = speaker.players.borrow().last().cloned();
                    // A page tells a stopped sound's end to nobody.
                    if let Some(last) = last.filter(|last| !last.is_stopped.get()) {
                        (last.on_over)();
                    }
                }
                _ => {}
            }
            speaker.background.run();
            seen.push(speaker.log.take());
        }
        let players = speaker.players.borrow();
        let open = players.iter().filter(|player| !player.is_stopped.get());
        json!([seen, open.count()])
    });
    check("notification-config-now", |case| {
        sound_player(case.argument(0)).1.notification_config_now()
    });
    check("sound-gate", |case| {
        let window = case.raw_argument(0).and_then(Value::as_i64);
        let gate = window.map_or_else(SoundGate::default, SoundGate::new);
        let steps: Vec<(NotificationEventKey, i64, bool)> = case.argument(1);
        let answers = steps
            .into_iter()
            .map(|(event, now, is_playing)| gate.may_play(event, now, is_playing));
        answers.collect::<Vec<_>>()
    });
}

#[test]
fn a_dropped_player_ends_its_timer() {
    let (speaker, player) = sound_player(json!({}));
    player.preview_event_sound(NotificationEventKey::OnAgentIdle, NotificationSound::Chime);
    speaker.background.run();
    assert_eq!(speaker.timers.borrow().len(), 1);
    drop(player);
    speaker.players.borrow()[0].starts.answer(0, Ok(()));
    speaker.background.run();
    assert!(speaker.timers.borrow().is_empty());
}
