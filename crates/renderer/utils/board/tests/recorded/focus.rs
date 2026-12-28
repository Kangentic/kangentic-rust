use std::cell::Cell;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::sessions::prefer_session_for_task;
use kangentic_shared_types::{ActivityState, Session};
use kangentic_ui_utils_board::agent_input_focus_guard::*;
use kangentic_ui_utils_board::dictation_sink::*;
use kangentic_ui_utils_board::dictation_target::*;
use kangentic_ui_utils_board::focus_top_board_terminal::*;
use kangentic_ui_utils_board::open::TransientSessionEntry;
use kangentic_ui_utils_board::page::{Element, Page, Spawn};
use kangentic_ui_utils_board::terminal_arrival_focus::*;
use kangentic_ui_utils_board::terminal_grid_registry::TerminalTrace;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::fake_page::{FakeElement, FakePage};
use crate::fakes::{Background, FakeClock, Requests, failure};
use crate::{cases, check};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    id: String,
    kind: String,
    anchor: String,
    z_index: f64,
    #[serde(default)]
    parked: bool,
    retained_project_id: Option<String>,
}

impl Window {
    fn is_dormant(&self) -> bool {
        self.parked || self.retained_project_id.is_some()
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Layer {
    mounted: bool,
    focused_window_id: Option<String>,
    windows: IndexMap<String, Window>,
}

/// The app's stores, as the recording has them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scene {
    layers: IndexMap<String, Layer>,
    sessions: Vec<Session>,
    session_activity: IndexMap<String, ActivityState>,
    active_session_id: Option<String>,
    command_bar_visible: bool,
    transient_sessions: IndexMap<String, TransientSessionEntry>,
    project_id: Option<String>,
}

/// `findSessionForTask`, which another task ports.
fn find_session_for_task<'a>(sessions: &'a [Session], task_id: &str) -> Option<&'a Session> {
    let of_task = sessions.iter().filter(|session| session.task_id == task_id);
    of_task.reduce(prefer_session_for_task)
}

impl Scene {
    fn layer(&self, name: &str) -> TerminalWindowLayer<'_> {
        let Some(layer) = self.layers.get(name) else {
            return TerminalWindowLayer::default();
        };
        let focused_window_id = layer.focused_window_id.as_deref();
        let window = focused_window_id.and_then(|id| layer.windows.get(id));
        TerminalWindowLayer {
            is_mounted: layer.mounted,
            focused_window_id,
            focused_window: window.map(|window| FocusedWindow {
                content: match window.kind.as_str() {
                    "conversation" => WindowContent::Conversation,
                    "command-terminal" => WindowContent::CommandTerminal {
                        slot: &window.anchor,
                    },
                    // The Monitor's windows and the Workflows page's say their project first.
                    _ => WindowContent::Task {
                        task_id: window
                            .anchor
                            .split_once(':')
                            .map_or(&window.anchor, |(_, task_id)| task_id),
                    },
                },
                is_dormant: window.is_dormant(),
            }),
        }
    }

    fn view(&self) -> TerminalView<'_> {
        TerminalView {
            layers: TerminalWindowLayers {
                board: self.layer("board"),
                command: self.layer("command"),
                monitor: self.layer("monitor"),
                knowledge_graph: self.layer("knowledgeGraph"),
                workflows: self.layer("workflows"),
            },
            sessions: &self.sessions,
            session_activity: &self.session_activity,
            active_session_id: self.active_session_id.as_deref(),
            command_bar_visible: self.command_bar_visible,
            transient_sessions: &self.transient_sessions,
            current_project_id: self.project_id.as_deref(),
            find_session_for_task,
        }
    }
}

/// The page `fixtures/record/focus.ts` calls `nodes`.
fn dictation_page(active: Option<&str>) -> FakePage {
    let typing = json!(["input, textarea, select, [contenteditable=\"true\"]"]);
    FakePage::new(json!({ "active": active, "nodes": [
        { "id": "body", "tag": "BODY" },
        { "id": "input", "tag": "INPUT", "type": "text", "matches": typing, "value": "note", "selection": [4, 4] },
        { "id": "password", "tag": "INPUT", "type": "password", "matches": typing },
        { "id": "editor", "tag": "DIV", "editable": true, "matches": typing },
        { "id": "xterm", "tag": "TEXTAREA", "type": "textarea", "classes": ["xterm-helper-textarea"], "matches": typing },
        { "id": "guest", "tag": "WEBVIEW" },
        { "id": "button", "tag": "BUTTON" },
    ] }))
}

#[test]
fn where_dictation_goes() {
    check("dictation-target", |case| {
        let scene: Scene = case.argument(0);
        let view = scene.view();
        let last_focused = LastFocusedTerminal::default();
        last_focused.note_terminal_focus(Some(&case.argument::<String>(2)));
        last_focused.note_terminal_focus(None);
        last_focused.note_terminal_focus(Some(""));
        let page = dictation_page(case.argument::<Option<String>>(1).as_deref());
        let target = resolve_dictation_target(&page, &view, &last_focused, case.argument(3));
        let target = target.map(|target| match target {
            DictationTarget::Terminal { session_id } => json!(["terminal", session_id]),
            DictationTarget::Input { element } => json!(["input", element.id()]),
            DictationTarget::ContentEditable { element } => {
                json!(["contenteditable", element.id()])
            }
            DictationTarget::Guest { webview } => json!(["guest", webview.id()]),
            DictationTarget::RefusedPassword => json!(["refused", null]),
        });
        let window = resolve_focused_window_terminal(&view)
            .map(|window| json!({ "sessionId": window.session_id }));
        json!([target, window, last_focused.session_id()])
    });
}

struct Main {
    page: FakePage,
    answers: Requests<Result<(), CaughtError>>,
}

impl DictationTerminal for Main {
    fn live_write(&self, session_id: &str, text: &str) {
        self.page.note(json!(["live", session_id, text]));
    }
    fn submit(
        &self,
        session_id: &str,
        text: &str,
        erase_count: usize,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        self.page
            .note(json!(["submit", session_id, text, erase_count]));
        self.answers.ask()
    }
}

#[test]
fn writing_dictated_text() {
    check("dictation-sink", |case| {
        let input: Value = case.argument(0);
        let page = FakePage::new(input["page"].clone());
        let field = || page.find(Some("field")).unwrap();
        let target = match input["kind"].as_str().unwrap() {
            "terminal" => DictationTarget::Terminal {
                session_id: "a".to_owned(),
            },
            "input" => DictationTarget::Input { element: field() },
            "contenteditable" => DictationTarget::ContentEditable { element: field() },
            "guest" => DictationTarget::Guest { webview: field() },
            _ => DictationTarget::RefusedPassword,
        };
        let has_field = !matches!(target, DictationTarget::Terminal { .. });
        let place =
            |name: &str| usize::try_from(input["guestAnchor"][name].as_u64().unwrap()).unwrap();
        let guest_anchor = input["guestAnchor"].is_object().then(|| GuestAnchor {
            base_value: input["guestAnchor"]["baseValue"]
                .as_str()
                .unwrap()
                .to_owned(),
            anchor_start: place("anchorStart"),
            anchor_end: place("anchorEnd"),
            rich_text: input["guestAnchor"]["richText"].as_bool().unwrap(),
        });
        let main = Rc::new(Main {
            page: page.clone(),
            answers: Requests::default(),
        });
        let background = Rc::new(Background::default());
        let says = |word: &'static str| -> Rc<dyn Fn()> {
            let page = page.clone();
            Rc::new(move || page.note(json!([word])))
        };
        let parts = SinkParts {
            page: page.clone(),
            terminal: Rc::<Main>::clone(&main),
            spawner: Rc::<Background>::clone(&background),
            on_submit_started: says("started"),
            on_submit_settled: says("settled"),
            guest_anchor,
        };
        let sink = create_dictation_sink(target, parts)?;
        let steps = input["steps"].as_array().unwrap().iter().map(|step| {
            let before = page.log().len();
            let text = || step[1].as_str().unwrap();
            match step[0].as_str().unwrap() {
                "write" => sink.write(text()),
                "submit" => sink.submit(text(), step[2].as_bool().unwrap()),
                "clear" => sink.clear(),
                "answer" => {
                    main.answers.answer(0, Ok(()));
                    main.answers.forget_first();
                }
                _ if has_field => page.disconnect("field"),
                _ => {}
            }
            background.run();
            page.log().split_off(before)
        });
        Some(steps.collect::<Vec<_>>())
    });
}

/// A main process that fails every request.
struct Broken;

impl DictationTerminal for Broken {
    fn live_write(&self, _: &str, _: &str) {}
    fn submit(
        &self,
        _: &str,
        _: &str,
        _: usize,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        ready(Err(failure("the terminal is gone"))).boxed_local()
    }
}

#[test]
fn a_failed_submit_settles_too() {
    let settled = Rc::new(Cell::new(false));
    let on_settled = Rc::clone(&settled);
    let background = Rc::new(Background::default());
    let parts = SinkParts {
        page: dictation_page(None),
        terminal: Rc::new(Broken),
        spawner: Rc::<Background>::clone(&background) as Rc<dyn Spawn>,
        on_submit_started: Rc::new(|| {}),
        on_submit_settled: Rc::new(move || on_settled.set(true)),
        guest_anchor: None,
    };
    let target = DictationTarget::Terminal {
        session_id: "a".to_owned(),
    };
    create_dictation_sink(target, parts)
        .unwrap()
        .submit("text", true);
    assert!(!settled.get());
    background.run();
    assert!(settled.get());
}

fn arrival_site(name: &str) -> ArrivalFocusSite {
    use ArrivalFocusSite as Site;
    let sites = [
        Site::TabInit,
        Site::DeferredInit,
        Site::MountReplay,
        Site::Reload,
        Site::ReplayWatchdog,
        Site::ReplayError,
    ];
    let is_named = |site: &Site| serde_json::to_value(site).unwrap() == json!(name);
    sites.into_iter().find(is_named).unwrap()
}

fn arrivals(is_dev: bool) -> (ArrivalFocus, Rc<FakeClock>, Rc<TerminalTrace>) {
    let clock = Rc::new(FakeClock::default());
    let trace = Rc::new(TerminalTrace::new(is_dev, Rc::<FakeClock>::clone(&clock)));
    let arrival = ArrivalFocus::new(Rc::<FakeClock>::clone(&clock), Rc::clone(&trace));
    (arrival, clock, trace)
}

fn calm_scene() -> Value {
    json!({
        "layers": {}, "sessions": [], "sessionActivity": {}, "activeSessionId": null, "commandBarVisible": false,
        "transientSessions": {}, "projectId": "p1",
    })
}

#[test]
fn arriving_terminals() {
    check("resolve-arrival-focus", |case| {
        let input: Value = case.argument(0);
        let claim: Option<ArrivalFocusClaim> =
            serde_json::from_value(input["claim"].clone()).unwrap();
        let window =
            input["focusedWindowTerminal"]
                .as_object()
                .map(|window| FocusedWindowTerminal {
                    session_id: window["sessionId"].as_str().map(str::to_owned),
                });
        let last_grant = input["lastGrant"].as_object().map(|grant| ArrivalGrant {
            session_id: grant["sessionId"].as_str().unwrap().to_owned(),
            at: grant["at"].as_i64().unwrap(),
        });
        resolve_arrival_focus(ArrivalFocusInput {
            session_id: input["sessionId"].as_str().unwrap(),
            terminal_visible: input["terminalVisible"].as_bool().unwrap(),
            claim: claim.as_ref(),
            now: input["now"].as_i64().unwrap(),
            window_focus_fingerprint: input["windowFocusFingerprint"].as_str().unwrap(),
            focused_window_terminal: window.as_ref(),
            focus_is_in_typing_surface: input["focusIsInTypingSurface"].as_bool().unwrap(),
            last_grant: last_grant.as_ref(),
        })
    });
    check("arriving-terminal-visible", |case| {
        let page = FakePage::new(case.argument(0));
        is_arriving_terminal_visible(&page, &page.find(Some("terminal")).unwrap())
    });
    check("arrival-focus-times", |_| {
        [ARRIVAL_CLAIM_TTL_MS, ARRIVAL_BURST_MS]
    });
}

#[test]
fn claims_and_grants_over_time() {
    check("arrival-focus-steps", |case| {
        let page = FakePage::new(case.argument(0));
        let (arrival, clock, _) = arrivals(false);
        let mut scene: Scene = serde_json::from_value(calm_scene()).unwrap();
        let steps: Vec<Value> = case.argument(1);
        let step = |step: &Value| {
            let id = step[1].as_str();
            match step[0].as_str().unwrap() {
                "scene" => {
                    scene = serde_json::from_value(step[1].clone()).unwrap();
                    json!(scene.view().layers.focus_fingerprint())
                }
                "focus" => {
                    page.set_active(id);
                    json!(focus_is_in_typing_surface(&page))
                }
                "tick" => {
                    clock.0.set(clock.0.get() + step[1].as_i64().unwrap());
                    Value::Null
                }
                "claim" => {
                    arrival.claim_arrival_focus(id, &scene.view().layers);
                    Value::Null
                }
                "claimed" => json!(arrival.is_arrival_claimed(id.unwrap(), &scene.view().layers)),
                _ => json!(arrival.may_take_arrival_focus(
                    &page,
                    &scene.view(),
                    id,
                    arrival_site(step[2].as_str().unwrap()),
                    page.find(step[3].as_str()).as_ref(),
                )),
            }
        };
        steps.iter().map(step).collect::<Vec<Value>>()
    });
}

/// The recorder builds the originals with development off, so the values here come from reading
/// `src/renderer/utils/terminal-arrival-focus.ts`.
#[test]
fn development_logs_every_decision() {
    let (arrival, clock, trace) = arrivals(true);
    let scene: Scene = serde_json::from_value(calm_scene()).unwrap();
    arrival.claim_arrival_focus(None, &scene.view().layers);
    arrival.claim_arrival_focus(Some("a"), &scene.view().layers);
    clock.0.set(40);
    let page = dictation_page(None);
    let site = ArrivalFocusSite::MountReplay;
    assert!(!arrival.may_take_arrival_focus(&page, &scene.view(), Some("b"), site, None));
    let fingerprint = "board:|cmd:|mon:|mem:|wf:";
    let events = serde_json::to_value(trace.read()).unwrap();
    assert_eq!(
        events,
        json!([
            { "ts": 0, "source": "renderer", "sessionId": null, "event": "arrival-claim-clear", "detail": {} },
            { "ts": 0, "source": "renderer", "sessionId": "a", "event": "arrival-claim",
              "detail": { "fingerprint": fingerprint } },
            { "ts": 40, "source": "renderer", "sessionId": "b", "event": "arrival-focus", "detail": {
                "allow": false, "reason": "claim-mismatch", "site": "mount-replay", "terminalVisible": true,
                "claimSessionId": "a", "claimFingerprint": fingerprint, "claimAgeMs": 40,
                "liveFingerprint": fingerprint, "focusedWindowSessionId": null,
            } },
        ])
    );
}

#[test]
fn the_terminal_under_what_closed() {
    check("top-board-terminal", |case| {
        let input: Value = case.argument(0);
        let page = FakePage::new(input["page"].clone());
        let windows: Vec<Window> = serde_json::from_value(input["windows"].clone()).unwrap();
        let windows: Vec<BoardWindow<'_>> = windows
            .iter()
            .map(|window| BoardWindow {
                id: &window.id,
                z_index: window.z_index,
                is_dormant: window.is_dormant(),
            })
            .collect();
        let is = |key: &str| input[key].as_bool().unwrap();
        let cover = BoardCover {
            windows: &windows,
            focused_window_id: input["focusedWindowId"].as_str(),
            is_overlay_open: is("isOverlayOpen"),
            is_app_page_showing: is("isAppPageShowing"),
            command_bar_visible: is("commandBarVisible"),
        };
        if let Some(terminal) = top_board_terminal(&page, &cover) {
            terminal.focus();
        }
        page.log()
    });
}

#[test]
fn guard_decisions() {
    check("arm-focus-guard", |case| {
        let input: Value = case.argument(0);
        let is = |key: &str| input[key].as_bool().unwrap();
        should_arm_focus_guard(is("hasActiveElement").then(|| ArmInput {
            active_is_body: is("activeIsBody"),
            active_inside_pane: is("activeInsidePane"),
            active_is_text_target: is("activeIsTextTarget"),
        }))
    });
    check("restore-stolen-focus", |case| {
        let input: Value = case.argument(0);
        let is = |key: &str| input[key].as_bool().unwrap();
        should_restore_stolen_focus(RestoreInput {
            restore_target_connected: is("restoreTargetConnected"),
            active_is_restore_target: is("activeIsRestoreTarget"),
            active_is_guest: is("activeIsGuest"),
            active_inside_pane: is("activeInsidePane"),
        })
    });
    check("agent-input-guard-tail", |_| AGENT_INPUT_GUARD_TAIL_MS);
}

fn guard_session(id: &str, status: &str) -> Session {
    serde_json::from_value(json!({
        "id": id, "taskId": "t", "projectId": "p", "pid": null, "status": status, "shell": "sh", "cwd": "/",
        "startedAt": "", "exitCode": null, "resuming": false, "agentSessionId": null,
    }))
    .unwrap()
}

/// A Browser pane's guard with a screen that runs its checks when they are due.
struct Pane {
    page: FakePage,
    element: Option<FakeElement>,
    guard: AgentInputFocusGuard<FakeElement>,
    last_focused: LastFocusedTerminal,
    sessions: [Session; 3],
    now: u64,
    waiting: Vec<(u64, bool, PendingChecks)>,
}

impl Pane {
    fn wait(&mut self, milliseconds: u64) {
        self.now += milliseconds;
        // The sort is stable, so of two that are due together the older one runs first.
        self.waiting.sort_by_key(|(at, ..)| *at);
        let still_waiting = self.waiting.partition_point(|(at, ..)| *at <= self.now);
        for (_, is_last, pending) in self.waiting.drain(..still_waiting) {
            if is_last {
                self.guard
                    .finish(pending, &self.page, self.element.as_ref());
            } else {
                self.guard.check(pending, &self.page, self.element.as_ref());
            }
        }
    }

    fn run(&mut self, step: &Value) {
        let text = step[1].as_str();
        match step[0].as_str().unwrap() {
            "agent" if step[1] == json!(true) => self.guard.agent_input_started(
                &self.page,
                self.element.as_ref(),
                self.last_focused.session_id(),
            ),
            "agent" => {
                let pending = self.guard.agent_input_ended();
                self.waiting.push((self.now, false, pending));
                let tail = u64::from(AGENT_INPUT_GUARD_TAIL_MS);
                self.waiting.push((self.now + tail, true, pending));
            }
            "wait" => self.wait(step[1].as_u64().unwrap()),
            "key" => {
                let bytes = text.unwrap();
                let session = self
                    .guard
                    .user_key_during_drive(&self.page, &self.sessions, bytes);
                if let Some(session_id) = session {
                    self.page.note(json!(["write", session_id, bytes]));
                }
            }
            "gesture" => {
                let target = self.page.find(step[2].as_str());
                self.guard
                    .user_gesture(step[1] == json!(true), target.as_ref());
            }
            "focus" => self.page.set_active(text),
            "leave" => self.page.disconnect(text.unwrap()),
            _ => self.last_focused.note_terminal_focus(text),
        }
    }
}

#[test]
fn giving_the_keyboard_back() {
    let mut focused = 0;
    for case in cases("agent-input-focus-guard") {
        let page = FakePage::new(case.argument(0));
        let mut pane = Pane {
            element: page.find(Some("pane")).filter(|_| case.argument(1)),
            page,
            guard: AgentInputFocusGuard::default(),
            last_focused: LastFocusedTerminal::default(),
            sessions: [
                guard_session("a", "running"),
                guard_session("b", "running"),
                guard_session("x", "exited"),
            ],
            now: 0,
            waiting: Vec::new(),
        };
        pane.last_focused.note_terminal_focus(Some("x"));
        let steps: Vec<Value> = case.argument(2);
        let step = |step: &Value| {
            let before = pane.page.log().len();
            pane.run(step);
            pane.page.log().split_off(before)
        };
        case.assert_returns(&steps.iter().map(step).collect::<Vec<_>>());
        focused += usize::from(
            pane.page
                .log()
                .iter()
                .any(|entry| entry[0] == json!("focus")),
        );
        assert!(pane.page.active_element().is_some());
    }
    assert!(focused > 20, "only {focused} cases give the keyboard back");
}
