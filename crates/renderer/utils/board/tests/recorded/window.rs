//! What reports, starts or plays something for the window.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::{CaughtError, HandledErrorContexts};
use kangentic_shared_types::{
    ActivityState, PopOutDescriptor, SeenByCore, Session, SpawnTransientSessionResult,
};
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::board::board_prompt_start::*;
use kangentic_ui_utils_board::dev_restart::{DevRestart, DevRestartHost, count_working_agents};
use kangentic_ui_utils_board::open::*;
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_board::renderer_failure::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::check;
use crate::fakes::{Background, Requests, failure};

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
