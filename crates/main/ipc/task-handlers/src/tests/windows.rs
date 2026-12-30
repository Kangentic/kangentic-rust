//! `fixtures/record/windows.ts`

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::Clock;
use kangentic_pop_out::Rect;
use kangentic_shared_types::{
    AutoCommandResultNotice, ConversationExpiredNotice, LeftoverProcessReport, McpConnectionCheck,
    MobileBridgeStatus, MobileCapabilityVerb, MobilePairedDevice, MobilePairingSasPayload,
    MobileStartPairingResult, MonitorSnapshot, Number, OrUnknown, PopOutAdoption, PopOutDescriptor,
    PopOutKind, Session, SpawnWarningKind, TaskDetailBundle,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::world::{FakeApp, World};
use crate::app::{Failure, MainWindow, PageEvent, RaisedWindow};
use crate::mcp_server::{ConnectionChecks, ConnectionQuestion, McpServerMessages, McpServerParts};
use crate::mobile_bridge::{MobileBridge, MobileBridgeMessages, MobileNews, RelayAnswer, Relays};
use crate::monitor::{
    MonitorMessages, MonitorParts, MonitorPeeks, MonitorPushes, MonitorReads, peek_sender,
};
use crate::pop_out::{Desk, OpenerWindow, PopOutMessages, PopOutWindows};

/// The app of a recording, with a main window that can close, and pages that asked for something.
pub(super) struct Desktop {
    pub(super) fake: Rc<FakeApp>,
    is_window_gone: Cell<bool>,
    peeking: RefCell<HashSet<u32>>,
    warming: RefCell<HashSet<u32>>,
}

impl Desktop {
    pub(super) fn new(bench: &Rc<Bench>, world: World) -> Rc<Self> {
        Rc::new(Self {
            fake: FakeApp::new(bench, world),
            is_window_gone: Cell::default(),
            peeking: RefCell::default(),
            warming: RefCell::default(),
        })
    }

    fn log(&self, event: Value) {
        self.fake.bench.log(event);
    }
}

pub(super) fn typed<T: DeserializeOwned>(answer: Value) -> T {
    serde_json::from_value(answer).unwrap()
}

impl MainWindow for Desktop {
    fn is_destroyed(&self) -> bool {
        self.is_window_gone.get() || self.fake.is_destroyed()
    }

    fn page_id(&self) -> u32 {
        1
    }

    fn project_list_changed(&self) {
        unreachable!()
    }

    fn task_changed_in_other_window(&self, _: &str) -> Result<(), Failure> {
        unreachable!()
    }

    fn leftover_processes(&self, _: &LeftoverProcessReport) -> Result<(), Failure> {
        unreachable!()
    }

    fn auto_command_result(&self, _: &AutoCommandResultNotice) -> Result<(), Failure> {
        unreachable!()
    }

    fn spawn_blocked(&self, _: &str, _: &str, _: &str, _: Option<&str>) {
        unreachable!()
    }

    fn spawn_warning(&self, _: &str, _: &str, _: Option<&str>, _: SpawnWarningKind) {
        unreachable!()
    }

    fn conversation_expired(&self, _: &ConversationExpiredNotice) {
        unreachable!()
    }

    fn close_browser_panes(&self, _: &str, _: &[String]) -> Result<(), Failure> {
        unreachable!()
    }
}

impl RaisedWindow for Desktop {
    fn stays_in_background(&self) -> bool {
        false
    }

    fn is_minimized(&self) -> bool {
        self.fake.quiet("minimized", "").unwrap_or(false)
    }

    fn restore(&self) {
        self.fake.tell("restore", json!([]))
    }

    fn focus(&self) {
        self.fake.tell("focus-window", json!([]))
    }
}

impl MonitorReads for Desktop {
    fn snapshot(&self) -> LocalBoxFuture<'static, Result<MonitorSnapshot, Failure>> {
        let answer = self.fake.later("snapshot", json!([]));
        Box::pin(async move { Ok(typed(answer.await?)) })
    }

    fn task_detail(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<TaskDetailBundle>, Failure> {
        self.fake
            .ask("task-detail", json!([project_id, task_id]))
            .map(typed)
    }

    fn browser_tasks(&self) -> HashSet<String> {
        self.fake.quiet("browser-tasks", "").unwrap_or_default()
    }
}

impl MonitorPushes for Desktop {
    fn changed(&self, snapshot: &MonitorSnapshot) -> Result<(), Failure> {
        let values = json!(["monitor:changed", snapshot]);
        self.fake.ask("broadcast", values).map(drop)
    }

    fn peeks(&self, peeks: &IndexMap<String, Vec<String>>) {
        self.fake.tell("broadcast", json!(["monitor:peek", peeks]))
    }

    fn notification_clicked(&self, project_id: &str, task_id: &str) {
        self.fake
            .tell("send", json!(["notification:clicked", project_id, task_id]))
    }
}

impl MonitorPeeks for Desktop {
    fn subscribe(&self, page_id: u32, session_ids: Option<HashSet<String>>) {
        self.peeking.borrow_mut().insert(page_id);
        let session_ids = session_ids.map(|ids| {
            let mut ids: Vec<String> = ids.into_iter().collect();
            ids.sort();
            ids
        });
        self.log(json!(["peek", page_id, session_ids]));
    }

    fn unsubscribe(&self, page_id: u32) {
        if self.peeking.borrow_mut().remove(&page_id) {
            self.log(json!(["stop-peeking", page_id]));
        }
    }
}

fn kind_and_params(descriptor: &PopOutDescriptor) -> (Value, Value) {
    let descriptor = json!(descriptor);
    (descriptor["kind"].clone(), descriptor["params"].clone())
}

fn bounds(rect: Rect) -> Value {
    let number = |value: f64| json!(Number::from(value));
    json!({
        "x": number(rect.x), "y": number(rect.y), "width": number(rect.width), "height": number(rect.height),
    })
}

impl PopOutWindows for Desktop {
    fn open(
        &self,
        descriptor: PopOutDescriptor,
        seed: Option<Value>,
        opener: Rect,
    ) -> Result<bool, Failure> {
        let (kind, params) = kind_and_params(&descriptor);
        let values = json!([kind, params, seed, { "bounds": bounds(opener) }]);
        self.fake.ask("open", values).map(typed)
    }

    fn close(&self, descriptor: &PopOutDescriptor) {
        self.fake.tell("close", json!(kind_and_params(descriptor)))
    }

    fn focus(&self, descriptor: &PopOutDescriptor, terminal: Option<&Session>) -> bool {
        let (kind, params) = kind_and_params(descriptor);
        let terminal = terminal.map(|session| &session.id);
        let answer: Option<bool> = self.fake.tell("focus", json!([kind, params, terminal]));
        answer.unwrap_or(false)
    }

    fn has(&self, descriptor: &PopOutDescriptor) -> bool {
        let answer: Option<bool> = self.fake.tell("has", json!(kind_and_params(descriptor)));
        answer.unwrap_or(false)
    }

    fn list_open_keys(&self) -> Vec<String> {
        self.fake.tell("open-keys", json!([]))
    }

    fn await_adoption(&self, page_id: u32) -> LocalBoxFuture<'static, Option<PopOutAdoption>> {
        let answer = self.fake.later("adopt", json!([page_id.to_string()]));
        Box::pin(async move { typed(answer.await.unwrap()) })
    }

    fn set_prewarm_demand(&self, page_id: u32, kind: PopOutKind, wanted: bool) {
        self.warming.borrow_mut().insert(page_id);
        self.fake.tell("prewarm", json!([page_id, kind, wanted]))
    }

    fn clear_prewarm_demand(&self, page_id: u32) {
        if self.warming.borrow_mut().remove(&page_id) {
            self.log(json!(["stop-prewarm", page_id]));
        }
    }
}

impl Desk for Desktop {
    fn window_of(&self, page_id: u32) -> Option<OpenerWindow> {
        if page_id == 1 && self.is_destroyed() {
            return Some(OpenerWindow::Destroyed);
        }
        let window: Value = self.fake.quiet("window-of", &page_id.to_string())?;
        if window == "gone" {
            return Some(OpenerWindow::Destroyed);
        }
        let number = |name: &str| window[name].as_f64().unwrap();
        Some(OpenerWindow::At(Rect {
            x: number("x"),
            y: number("y"),
            width: number("width"),
            height: number("height"),
        }))
    }

    fn primary_display(&self) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        }
    }
}

impl MobileBridge for Desktop {
    fn when_storage_ready(&self) -> LocalBoxFuture<'static, ()> {
        let ready = self.fake.later("storage-ready", json!([]));
        Box::pin(async move { drop(ready.await.unwrap()) })
    }

    fn status(&self) -> Result<MobileBridgeStatus, Failure> {
        self.fake.ask("mobile-status", json!([])).map(typed)
    }

    fn start_pairing(&self) -> LocalBoxFuture<'static, Result<MobileStartPairingResult, Failure>> {
        unreachable!()
    }

    fn cancel_pairing(&self) -> Result<(), Failure> {
        unreachable!()
    }

    fn devices(&self) -> Result<Vec<MobilePairedDevice>, Failure> {
        self.fake.ask("mobile-devices", json!([])).map(typed)
    }

    fn streamed_terminals(&self) -> Vec<String> {
        unreachable!()
    }

    fn revoke_device(&self, _: &str) -> Result<(), Failure> {
        unreachable!()
    }

    fn rename_device(&self, _: &str, _: &str) -> Result<(), Failure> {
        unreachable!()
    }

    fn set_device_capabilities(
        &self,
        _: &str,
        _: &[OrUnknown<MobileCapabilityVerb>],
    ) -> Result<(), Failure> {
        unreachable!()
    }
}

impl Relays for Desktop {
    fn get(
        &self,
        url: &str,
        timeout: Duration,
    ) -> LocalBoxFuture<'static, Result<RelayAnswer, Failure>> {
        let fake = self.fake.clone();
        let limit = u64::try_from(timeout.as_millis()).unwrap();
        let answer = fake.later("fetch", json!([url, "GET", limit]));
        Box::pin(async move {
            let status = typed(answer.await?);
            // Only what reads the body asks for it.
            let body = async move {
                let body = fake.later("body", json!([])).await.ok()?;
                Some(typed::<String>(body).into_bytes())
            };
            Ok(RelayAnswer {
                status,
                body: Box::pin(body),
            })
        })
    }
}

/// The bench's own time.
struct BenchClock(Rc<Bench>);

impl Clock for BenchClock {
    fn now_ms(&self) -> f64 {
        self.0.timers.now_ms()
    }

    fn elapsed(&self) -> Duration {
        Duration::from_secs_f64(self.now_ms() / 1000.0)
    }
}

impl ConnectionChecks for Desktop {
    fn distros_of(&self, cli_paths: &IndexMap<String, Option<String>>) -> Vec<String> {
        self.fake.tell("distros", json!([cli_paths]))
    }

    fn check(
        &self,
        question: ConnectionQuestion,
    ) -> LocalBoxFuture<'static, Result<McpConnectionCheck, Failure>> {
        let ConnectionQuestion {
            project_id,
            distros,
            start_stopped_distros,
        } = question;
        let asked = json!([project_id, distros, start_stopped_distros]);
        let answer = self.fake.later("check-connection", asked);
        Box::pin(async move { Ok(typed(answer.await?)) })
    }

    fn connection_failed(&self, error: &str) {
        let values = json!(["mcpServer:connectionFailed", { "error": error }]);
        self.fake.tell("broadcast", values)
    }
}

type SendPeeks = Box<dyn Fn(IndexMap<String, Vec<String>>)>;

struct App {
    desktop: Rc<Desktop>,
    monitor: MonitorMessages,
    send_peeks: SendPeeks,
    pop_outs: PopOutMessages,
    phones: MobileBridgeMessages,
    mcp: McpServerMessages,
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let desktop = Desktop::new(bench, world);
    let fake = desktop.fake.clone();
    let window = fake.clone();
    App {
        monitor: MonitorMessages::new(MonitorParts {
            reads: desktop.clone(),
            peeks: desktop.clone(),
            pushes: desktop.clone(),
            window: desktop.clone(),
            timers: bench.timers.clone(),
            background: bench.clone(),
            stamps: bench.clone(),
            reports: fake.clone(),
        }),
        send_peeks: Box::new(peek_sender(desktop.clone(), desktop.clone(), &**bench)),
        pop_outs: PopOutMessages {
            windows: desktop.clone(),
            desk: desktop.clone(),
            main_window: desktop.clone(),
            open: fake.clone(),
            sessions: fake.clone(),
        },
        phones: MobileBridgeMessages {
            service: desktop.clone(),
            relays: desktop.clone(),
            clock: Rc::new(BenchClock(bench.clone())),
            window: desktop.clone(),
            send: Rc::new(move |news| {
                let values = match news {
                    MobileNews::PairingSas(payload) => json!(["mobile:pairingSas", payload]),
                    MobileNews::PairingConfirmed(payload) => {
                        json!(["mobile:pairingConfirmed", payload])
                    }
                    MobileNews::PairingEnded(payload) => json!(["mobile:pairingEnded", payload]),
                    MobileNews::StateChanged => json!(["mobile:stateChanged"]),
                    MobileNews::TerminalStreamsChanged(ids) => {
                        json!(["mobile:terminalStreamsChanged", ids])
                    }
                };
                window.tell("send", values)
            }),
        },
        mcp: McpServerMessages::new(McpServerParts {
            settings: fake.clone(),
            open: fake.clone(),
            sessions: fake.clone(),
            checks: desktop.clone(),
            facts: fake.clone(),
            background: bench.clone(),
            reports: fake,
        }),
        desktop,
    }
}

fn now(answer: impl Serialize) -> Answer {
    Answer::Now(Ok(json!(answer)))
}

fn send(app: &App, values: &Values<'_>) -> Answer {
    let page: Value = values.get(0);
    let page = u32::try_from(page["id"].as_u64().unwrap()).unwrap();
    let descriptor = || {
        typed::<PopOutDescriptor>(
            json!({ "kind": values.text(2), "params": values.get::<Value>(3) }),
        )
    };
    let (monitor, phones, mcp) = (app.monitor.clone(), app.phones.clone(), app.mcp.clone());
    match values.text(1).as_str() {
        "monitor:getSnapshot" => {
            return Answer::later(async move { Ok(json!(monitor.snapshot().await)) });
        }
        "monitor:subscribe" => {
            let snapshot = monitor.subscribe(page);
            return Answer::later(async move { Ok(json!(snapshot.await)) });
        }
        "monitor:unsubscribe" => monitor.unsubscribe(page),
        "monitor:getTaskDetail" => {
            let detail = monitor.task_detail(&values.text(2), &values.text(3));
            return Answer::Now(detail.map(|detail| json!(detail)));
        }
        "monitor:revealTask" => monitor.reveal_task(&values.text(2), &values.text(3)),
        "monitor:setPeekSubscribed" => {
            monitor.set_peek_subscribed(page, values.get(2), values.get(3))
        }
        "popOut:open" => {
            let opened = app.pop_outs.open(page, descriptor(), values.get(4));
            return Answer::Now(opened.map(|is_open| json!(is_open)));
        }
        "popOut:close" => app.pop_outs.close(&descriptor()),
        "popOut:focus" => return now(app.pop_outs.focus(page, &descriptor())),
        "popOut:isOpen" => return now(app.pop_outs.is_open(&descriptor())),
        "popOut:listOpen" => return now(app.pop_outs.list_open()),
        "popOut:adopt" => {
            let adopted = app.pop_outs.adopt(page);
            return Answer::later(async move { Ok(json!(adopted.await)) });
        }
        "popOut:prewarm" => app.pop_outs.prewarm(page, values.get(2), values.get(3)),
        "mobile:getStatus" => {
            return Answer::later(async move { Ok(json!(phones.status().await?)) });
        }
        "mobile:listDevices" => {
            return Answer::later(async move { Ok(json!(phones.devices().await?)) });
        }
        "mobile:testRelay" => {
            let url = values.text(2);
            return Answer::later(async move { Ok(json!(phones.test_relay(&url).await)) });
        }
        "mcpServer:checkConnection" => {
            let options: Value = values.get(2);
            let is_explicit = options["explicit"] == true;
            return Answer::later(
                async move { Ok(json!(mcp.check_connection(is_explicit).await)) },
            );
        }
        other => panic!("nothing listens to {other}"),
    }
    Answer::Nothing
}

pub(super) fn page_event(name: &str, details: &Value) -> PageEvent {
    match name {
        "did-start-navigation" => PageEvent::StartedNavigation {
            is_main_frame: details["isMainFrame"] == true,
            is_same_document: details["isSameDocument"] == true,
        },
        "did-navigate" => PageEvent::Navigated,
        "render-process-gone" => PageEvent::RendererGone,
        "destroyed" => PageEvent::Destroyed,
        other => panic!("no page event {other}"),
    }
}

fn news(values: &Values<'_>) -> MobileNews {
    match values.text(0).as_str() {
        "pairingSas" => {
            let payload: Value = values.get(1);
            let text = |value: &Value| value.as_str().unwrap().to_owned();
            MobileNews::PairingSas(MobilePairingSasPayload {
                digits: text(&payload["sas"]["digits"]),
                phone_static_public_key_hex: text(&payload["phoneStaticPublicKeyHex"]),
            })
        }
        "pairingConfirmed" => MobileNews::PairingConfirmed(values.get(1)),
        "pairingEnded" => MobileNews::PairingEnded(values.get(1)),
        "stateChanged" => MobileNews::StateChanged,
        "terminalStreamsChanged" => MobileNews::TerminalStreamsChanged(values.get(1)),
        other => panic!("no news {other}"),
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    match method {
        "send" => return send(app, values),
        "now" => app.desktop.fake.now_answers(&values.text(0), values.get(1)),
        "window-goes" => app.desktop.is_window_gone.set(true),
        "leave" => {
            let (page, event) = (values.get(0), page_event(&values.text(1), &values.get(2)));
            app.monitor.page_event(page, event);
            app.pop_outs.page_event(page, event);
        }
        "session" => match values.text(0).as_str() {
            "first-output" => app.mcp.first_output(&values.text(1)),
            "session-changed" | "session-removed" | "exit" => app.monitor.changed(),
            other => panic!("no event {other}"),
        },
        "board-changed" | "workflow-changed" => app.monitor.changed(),
        "browsers-changed" => app.monitor.browsers_changed(),
        "peeks" => (app.send_peeks)(values.get(0)),
        "mobile" => app.phones.tell(&news(values)),
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

#[derive(Default)]
struct Kept(RefCell<Vec<LocalBoxFuture<'static, ()>>>);

impl crate::app::Background for Kept {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.0.borrow_mut().push(work);
    }
}

/// The tracker is dropped when the app ends, and the work that sends its peeks ends with it.
#[test]
fn what_was_seen_is_sent_and_the_sending_ends_with_its_sender() {
    use futures_util::FutureExt as _;

    let bench = Bench::new();
    let desktop = Desktop::new(&bench, World::default());
    let kept = Kept::default();
    let send = peek_sender(desktop.clone(), desktop, &kept);
    let sending = kept.0.borrow_mut().pop().unwrap();
    bench.events();
    send(IndexMap::from([(
        "s1".to_owned(),
        vec!["a line".to_owned()],
    )]));
    drop(send);
    sending.now_or_never().expect("it still waits");
    assert_eq!(
        bench.events(),
        [json!(["broadcast", "monitor:peek", { "s1": ["a line"] }])]
    );
}

#[test]
fn tells_the_monitor_what_changed() {
    replay("monitor", app, call);
}

#[test]
fn opens_and_finds_the_windows_of_their_own() {
    replay("pop-outs", app, call);
}

#[test]
fn answers_the_settings_of_the_phones() {
    replay("mobile-bridge", app, call);
}

#[test]
fn checks_whether_agents_reach_the_mcp_server() {
    replay("mcp-connections", app, call);
}
