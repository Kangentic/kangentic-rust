use std::cell::Cell;
use std::collections::BTreeMap;

use kangentic_activity_tracking::TimerId;
use kangentic_port_fixtures::load;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::*;
use crate::testing::log::StoryLog;
use crate::testing::main_thread::FakeMain;
use crate::testing::reports::session_manager_reporter;

const SESSION: &str = "session-1-long";
const START_MS: f64 = 1_700_000_000_000.0;

/// What happens in the session, as `['name', ...values]`.
#[derive(Clone, Deserialize)]
struct Action(Vec<Value>);

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Script {
    draws: Option<Vec<u64>>,
    drain_ms: Option<u64>,
    drain_fails: Option<String>,
    at: Vec<(u64, Action)>,
    on_write: Vec<(String, usize, u64, Action)>,
    write_fails: Option<(usize, String)>,
    #[serde(with = "serde_with_missing")]
    shown_after: Option<Option<f64>>,
    verifier_fails: Option<String>,
    verifier_ms: Option<u64>,
    recorder_fails: bool,
}

/// Tells a missing field from `null`.
mod serde_with_missing {
    use serde::{Deserialize, Deserializer};

    pub fn deserialize<'de, D: Deserializer<'de>>(
        value: D,
    ) -> Result<Option<Option<f64>>, D::Error> {
        Option::deserialize(value).map(Some)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[derive(Default)]
struct Options {
    origin: TypedOrigin,
    send_ctrl_c: Option<bool>,
    freshly_spawned: bool,
    pending_draft: Option<String>,
    interrupting_turn: bool,
    source: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Command {
    Text(String),
    Full(InjectionCommand),
}

/// A wait for quiet output.
struct Settling {
    idle: Duration,
    idle_timer: Cell<Option<TimerId>>,
    done: Cell<Option<oneshot::Sender<()>>>,
}

impl Settling {
    fn finish(&self) {
        if let Some(done) = self.done.take() {
            let _ = done.send(());
        }
    }
}

struct Session {
    main: MainThread,
    log: StoryLog,
    script: Script,
    signal: CancellationToken,
    written: RefCell<Vec<String>>,
    /// Whose texts the paste engine was asked to send.
    pasted_for: RefCell<Vec<TypedOrigin>>,
    is_blocked: Cell<bool>,
    /// By the order they came in.
    listeners: Rc<RefCell<BTreeMap<usize, EventListener>>>,
    listeners_so_far: Cell<usize>,
    settling: RefCell<Vec<Rc<Settling>>>,
    held: RefCell<Vec<oneshot::Sender<KeysClearance>>>,
    this: std::rc::Weak<Self>,
}

struct OnDrop<F: Fn()>(F);

impl<F: Fn()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl Session {
    fn log(&self, entry: impl std::fmt::Display) {
        note(&self.log, &self.main, &entry.to_string());
    }

    fn run(&self, action: &Action) {
        let text = |index: usize| action.0[index].as_str().map(str::to_owned);
        match text(0).unwrap().as_str() {
            "event" => {
                let at = self.main.timers.now_ms() + action.0[4].as_f64().unwrap();
                let mut event = json!({ "ts": at, "type": action.0[2] });
                if let Some(detail) = text(3) {
                    event["detail"] = json!(detail);
                }
                let event: SessionEvent = serde_json::from_value(event).unwrap();
                for listener in self.listeners.borrow().values() {
                    listener(&text(1).unwrap(), &event);
                }
            }
            "block" => {
                self.is_blocked.set(!action.0[1].is_null());
                if !self.is_blocked.get() {
                    self.release(KeysClearance::Clear);
                }
            }
            "exit" => {
                self.release(KeysClearance::Exited);
                for settling in self.settling.take() {
                    settling.finish();
                }
            }
            "abort" => self.signal.cancel(),
            "data" => {
                for settling in self.settling.borrow().iter() {
                    self.draw(settling);
                }
            }
            other => panic!("{other}"),
        }
    }

    fn release(&self, clearance: KeysClearance) {
        for held in self.held.take() {
            let _ = held.send(clearance);
        }
    }

    fn draw(&self, settling: &Rc<Settling>) {
        if let Some(timer) = settling.idle_timer.take() {
            self.main.timers.clear(timer);
        }
        let quiet = settling.clone();
        let timer = self
            .main
            .timers
            .after(settling.idle, move || quiet.finish());
        settling.idle_timer.set(Some(timer));
    }

    /// In the call itself when `delay` is 0.
    fn run_after(&self, delay: u64, action: &Action) {
        if delay == 0 {
            return self.run(action);
        }
        let (session, action) = (self.this.clone(), action.clone());
        self.main
            .timers
            .after(Duration::from_millis(delay), move || {
                if let Some(session) = session.upgrade() {
                    session.run(&action);
                }
            });
    }
}

fn note(log: &StoryLog, main: &MainThread, entry: &str) {
    log.push(format!("{} {entry}", main.timers.now_ms() - START_MS));
}

impl SubmitSessions for Session {
    fn mark_user_input(&self, session_id: &str, message_sent: bool) {
        self.log(format_args!("user input {session_id} {message_sent}"));
    }

    fn mark_system_submit(&self, session_id: &str) {
        self.log(format_args!("system submit {session_id}"));
    }

    fn write(&self, session_id: &str, data: &str) -> Result<(), Caught> {
        self.written.borrow_mut().push(data.to_owned());
        self.log(format_args!("write {session_id} {}", json!(data)));
        let written = self.written.borrow().clone();
        if let Some((number, message)) = &self.script.write_fails
            && *number == written.len()
        {
            return Err(Caught::named("Error", message));
        }
        for delay in self.script.draws.as_deref().unwrap_or(&[20]) {
            self.run_after((*delay).max(1), &Action(vec![json!("data")]));
        }
        let count = written.iter().filter(|text| *text == data).count();
        for (text, nth, delay, action) in &self.script.on_write {
            if text == data && *nth == count {
                self.run_after(*delay, action);
            }
        }
        Ok(())
    }

    fn drain(&self, _session_id: &str) -> LocalBoxFuture<'static, Result<(), Caught>> {
        self.log("drain");
        let main = self.main.clone();
        let delay = Duration::from_millis(self.script.drain_ms.unwrap_or(3));
        let failure = self.script.drain_fails.as_ref();
        let failure = failure.map(|message| Caught::named("Error", message));
        Box::pin(async move {
            main.sleep(delay).await;
            failure.map_or(Ok(()), Err)
        })
    }

    fn subscribe_data_tap(&self, session_id: &str) -> Box<dyn Any> {
        self.log(format_args!("tap {session_id}"));
        let (log, main) = (self.log.clone(), self.main.clone());
        Box::new(OnDrop(move || note(&log, &main, "tap ends")))
    }

    fn on_event(&self, listener: EventListener) -> Box<dyn Any> {
        let number = self.listeners_so_far.get() + 1;
        self.listeners_so_far.set(number);
        self.listeners.borrow_mut().insert(number, listener);
        let listeners = self.listeners.clone();
        Box::new(OnDrop(move || drop(listeners.borrow_mut().remove(&number))))
    }

    fn wait_for_output_settle(
        &self,
        _session_id: &str,
        settle: OutputSettle,
    ) -> LocalBoxFuture<'static, ()> {
        let (done, settled) = oneshot::channel();
        let settling = Rc::new(Settling {
            idle: settle.idle,
            idle_timer: Cell::default(),
            done: Cell::new(Some(done)),
        });
        self.settling.borrow_mut().push(settling.clone());
        self.main
            .timers
            .after(settle.cap, move || settling.finish());
        Box::pin(async move { settled.await.unwrap() })
    }

    fn wait_until_automated_keys_clear(
        &self,
        _session_id: &str,
        _source: &str,
    ) -> LocalBoxFuture<'static, KeysClearance> {
        if !self.is_blocked.get() {
            return Box::pin(std::future::ready(KeysClearance::Clear));
        }
        let (held, clearance) = oneshot::channel();
        self.held.borrow_mut().push(held);
        Box::pin(async move { clearance.await.unwrap() })
    }
}

struct Engine(Rc<Session>);

impl PasteEngine for Engine {
    type SubmitOptions = Value;
    type PasteOptions = Value;
    type Error = Caught;

    fn paste_and_submit<'a>(
        &'a self,
        session_id: &'a str,
        text: &'a str,
        origin: TypedOrigin,
        options: Value,
    ) -> LocalBoxFuture<'a, Result<(), Caught>> {
        self.0.pasted_for.borrow_mut().push(origin);
        self.0.log(format_args!(
            "paste and submit {session_id} {text} {options}"
        ));
        let failure = self.0.script.write_fails.as_ref();
        let failure = failure.map(|(_, message)| Caught::named("Error", message));
        Box::pin(std::future::ready(failure.map_or(Ok(()), Err)))
    }

    fn paste<'a>(
        &'a self,
        session_id: &'a str,
        packets: &'a [String],
        options: Value,
    ) -> LocalBoxFuture<'a, Result<(), Caught>> {
        self.0.log(format_args!(
            "paste {session_id} {} {options}",
            json!(packets)
        ));
        Box::pin(std::future::ready(Ok(())))
    }
}

/// Runs `body` on the clock until it ends. Gives its answer, and everything it logged.
fn played<Running>(
    script: Script,
    body: impl FnOnce(TerminalSubmit<Engine>, Rc<Session>) -> Running,
) -> Value
where
    Running: Future<Output = Result<Value, Caught>> + 'static,
{
    let (main, log) = (FakeMain::new(), StoryLog::default());
    assert_eq!(main.now_ms(), START_MS);
    let session = Rc::new_cyclic(|this| Session {
        main: main.main(),
        log: log.clone(),
        script,
        signal: CancellationToken::new(),
        written: RefCell::default(),
        pasted_for: RefCell::default(),
        is_blocked: Cell::default(),
        listeners: Rc::default(),
        listeners_so_far: Cell::default(),
        settling: RefCell::default(),
        held: RefCell::default(),
        this: this.clone(),
    });
    let recorder = |name: &'static str| -> Option<TypedTextRecorder> {
        let session = session.clone();
        Some(Box::new(move |session_id, text| {
            session.log(format_args!("{name} {session_id} {text}"));
            if session.script.recorder_fails {
                return Err(Caught::named("TypeError", "disk full"));
            }
            Ok(())
        }))
    };
    let submit = TerminalSubmit {
        main: main.main(),
        sessions: session.clone(),
        paste_engine: Engine(session.clone()),
        record_typed: recorder("typed"),
        record_not_delivered: recorder("not delivered"),
        reporter: session_manager_reporter(&log),
    };
    for (delay, action) in &session.script.at {
        session.run_after(*delay, action);
    }
    let answer = Rc::new(RefCell::new(None));
    let (answered, running) = (answer.clone(), body(submit, session.clone()));
    main.main().spawn(async move {
        *answered.borrow_mut() = Some(match running.await {
            Ok(result) => json!({ "result": result }),
            Err(error) => json!({ "fails": error.to_string() }),
        });
    });
    let mut calls = Vec::new();
    // A log line and a report carry no time of their own.
    let mut collect = |now: f64| {
        for entry in log.take() {
            let entry = entry.as_str().unwrap();
            let is_timed = entry.split(' ').next().unwrap().parse::<f64>().is_ok();
            calls.push(if is_timed {
                entry.to_owned()
            } else {
                format!("{} {entry}", now - START_MS)
            });
        }
    };
    log.with_warnings(|| {
        main.settle();
        collect(main.now_ms());
        while answer.borrow().is_none() {
            main.advance(1);
            collect(main.now_ms());
        }
    });
    let answer = answer.borrow().clone();
    let listeners = session.listeners.borrow().len();
    json!({ "answer": answer, "calls": calls, "listeners": listeners })
}

fn verifier_of(session: &Rc<Session>) -> Option<CommandVerifier> {
    let fails = session.script.verifier_fails.clone();
    let shown_after = session.script.shown_after;
    if fails.is_none() && shown_after.is_none() {
        return None;
    }
    let (session, asked) = (session.clone(), RefCell::new(HashSet::new()));
    Some(Rc::new(move |command, sent_at, mode| {
        let (mode, since) = (json!(mode), sent_at - START_MS);
        let mode = mode.as_str().unwrap();
        let question = format!("asks for {command} as {mode} since {since}");
        if asked.borrow_mut().insert(question.clone()) {
            session.log(question);
        }
        let shown_after = shown_after.unwrap_or(Some(0.0));
        let (main, fails) = (session.main.clone(), fails.clone());
        let delay = session.script.verifier_ms.map(Duration::from_millis);
        Box::pin(async move {
            if let Some(delay) = delay {
                main.sleep(delay).await;
            }
            match &fails {
                Some(message) => Err(Caught::named("Error", message)),
                None => {
                    Ok(shown_after.is_some_and(|after| main.timers.now_ms() >= sent_at + after))
                }
            }
        })
    }))
}

#[test]
fn commands_are_typed_as_in_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "submit-keystrokes") {
        let commands: Vec<InjectionCommand> = case
            .argument::<Vec<Command>>(0)
            .into_iter()
            .map(|command| match command {
                Command::Text(text) => text.as_str().into(),
                Command::Full(command) => command,
            })
            .collect();
        let options: Options = case.argument(1);
        let story = played(case.argument(2), |submit, session| {
            let options = SubmitKeystrokesOptions {
                origin: options.origin,
                send_ctrl_c: options.send_ctrl_c,
                freshly_spawned: options.freshly_spawned,
                pending_draft: options.pending_draft,
                interrupting_turn: options.interrupting_turn,
                verifier: verifier_of(&session),
                signal: Some(session.signal.clone()),
                source: options.source,
            };
            async move {
                let result = submit
                    .submit_keystrokes(SESSION, &commands, options)
                    .await?;
                Ok(json!(result))
            }
        });
        case.assert_returns(&story);
    }
}

#[test]
fn a_message_is_pasted_as_in_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "submit-content") {
        let text: String = case.argument(0);
        let origin = case.argument::<Option<TypedOrigin>>(1).unwrap_or_default();
        let mut played_session = None;
        let story = played(case.argument(2), |submit, session| {
            played_session = Some(session);
            async move {
                let options = json!({ "bracketed": true, "source": "test" });
                submit
                    .submit_content(SESSION, &text, origin, options)
                    .await?;
                let packets = ["one".to_owned(), text];
                submit
                    .paste_content(SESSION, &packets, json!({ "source": "test" }))
                    .await?;
                Ok(Value::Null)
            }
        });
        case.assert_returns(&story);
        // The engine has to know whose text it is: an id in a person's command can become the agent's own.
        assert_eq!(played_session.unwrap().pasted_for.take(), [origin]);
    }
}
