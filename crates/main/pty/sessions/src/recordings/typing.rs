//! `fixtures/recordings/typing.ts`

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::{OpenBackgroundShell, OpenSubagent, OpenWork};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_port_fixtures::Case;
use kangentic_pty_host::core::PromptDrafts;
use kangentic_pty_host::protocol::WriteOrigin;
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_pty_lifecycle::terminal_submit::{PasteEngine as _, TypedOrigin};
use kangentic_shared_types::{
    ActivityState, ActivityStatsSnapshot, Number, SessionEvent, SessionStatus,
};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::load;
use crate::events::{Events, ManagerEvent};
use crate::testing::{FakeMain, StoryLog};
use crate::typing::TypingSessions;
use crate::typing::automated_keys::{AutomatedKeys, Clearance};
use crate::typing::output_settle::{
    SettleAborted, SettleOptions, draws_nothing, wait_for_output_settle,
};
use crate::typing::paste_engine::{
    PasteEngine, PasteError, PasteFailure, PasteHeldStage, PasteOnlyOptions, PasteOptions,
    PasteOutputBucket, PasteSubmitError, SubmissionVerifier, sanitize_for_paste,
};
use crate::typing::prompt_drafts::PromptDraftLedger;
use crate::typing::safe_point::{SafePointReader, any_agent_working, quick_safe_point};
use crate::typing::slash_command::is_slash_command;

const SESSION: &str = "session-1-long";

/// `['name', ...values]`
type Action = Vec<Option<String>>;

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Script {
    at: Vec<(u64, Action)>,
    on_write: Vec<(String, usize, u64, Action)>,
    drain_ms: Option<u64>,
    #[serde(deserialize_with = "crate::testing::present")]
    screen_ms: Option<Option<u64>>,
    expects_turn: bool,
    shown_as: Option<String>,
    verifier: Option<VecDeque<(Value, u64)>>,
}

/// A long text by its length and its ends.
fn brief(text: &str) -> Value {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= 60 {
        return json!(text);
    }
    let part = String::from_utf16_lossy;
    json!([
        units.len(),
        part(&units[..12]),
        part(&units[units.len() - 12..])
    ])
}

struct Session {
    this: Weak<Self>,
    main: MainThread,
    log: StoryLog,
    script: Script,
    signal: CancellationToken,
    events: Events,
    written: RefCell<Vec<String>>,
    /// Each text the app said it sends, with how much had been written by then. 0.74.0 says nothing of it.
    announced: RefCell<Vec<(usize, String)>>,
    taps: Rc<Cell<usize>>,
    blocker: RefCell<Option<String>>,
    screen: Rc<RefCell<Option<String>>>,
}

struct OnDrop<F: Fn()>(F);

impl<F: Fn()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl Session {
    fn run(&self, action: &Action) {
        let value = |index: usize| action.get(index).cloned().flatten();
        let session = |index| value(index).unwrap_or_else(|| SESSION.to_owned());
        let event = match value(0).unwrap().as_str() {
            "tap" => ManagerEvent::DataTap {
                session_id: session(2),
                data: value(1).unwrap(),
                end_offset: 0.0,
            },
            "activity" => ManagerEvent::Activity {
                session_id: session(2),
                activity: serde_json::from_value::<ActivityState>(json!(value(1))).unwrap(),
                reason: None,
            },
            "ran" => ManagerEvent::AgentRan {
                session_id: session(1),
            },
            "event" => ManagerEvent::Event {
                session_id: session(1),
                event: serde_json::from_value::<Box<SessionEvent>>(
                    json!({ "ts": 1, "type": "tool_end" }),
                )
                .unwrap(),
            },
            "exit" => ManagerEvent::Exit {
                session_id: session(1),
                exit_code: 0,
                intentional: false,
            },
            "block" => return drop(self.blocker.replace(value(1))),
            "screen" => return drop(self.screen.replace(value(1))),
            "abort" => return self.signal.cancel(),
            other => panic!("{other}"),
        };
        self.events.emit(&event);
    }

    fn schedule(&self, delay: u64, action: &Action) {
        if delay == 0 {
            self.run(action);
            return;
        }
        let (this, action) = (self.this.clone(), action.clone());
        self.main
            .timers
            .after(Duration::from_millis(delay), move || {
                this.upgrade().unwrap().run(&action);
            });
    }

    fn wrote(&self, data: &str) {
        self.written.borrow_mut().push(data.to_owned());
        for (text, nth, delay, action) in &self.script.on_write {
            let is_any = text == "any";
            let count = {
                let written = self.written.borrow();
                written
                    .iter()
                    .filter(|earlier| is_any || *earlier == text)
                    .count()
            };
            if (is_any || text == data) && *nth == count {
                self.schedule(*delay, action);
            }
        }
    }

    fn verifier(&self) -> Option<SubmissionVerifier> {
        let answers = RefCell::new(self.script.verifier.clone()?);
        let (log, main) = (self.log.clone(), self.main.clone());
        Some(Rc::new(move |context| {
            log.note(json!([
                "verifies",
                serde_json::to_value(&context).unwrap()["type"]
            ]));
            let (answer, delay) = answers
                .borrow_mut()
                .pop_front()
                .unwrap_or((Value::Bool(false), 0));
            let main = main.clone();
            Box::pin(async move {
                if delay > 0 {
                    main.sleep(Duration::from_millis(delay)).await;
                }
                match answer {
                    Value::String(message) => Err(Caught::named("TypeError", &message)),
                    answer => Ok(answer.as_bool().unwrap()),
                }
            })
        }))
    }
}

impl TypingSessions for Session {
    fn events(&self) -> &Events {
        &self.events
    }

    fn subscribe_data_tap(&self, session_id: &str) -> Box<dyn Any> {
        if self.taps.get() == 0 {
            self.log.note(json!(["tap", session_id]));
        }
        self.taps.set(self.taps.get() + 1);
        let (taps, log) = (self.taps.clone(), self.log.clone());
        Box::new(OnDrop(move || {
            taps.set(taps.get() - 1);
            if taps.get() == 0 {
                log.note(json!(["tap ends"]));
            }
        }))
    }

    fn automated_keys_blocker(&self, _: &str) -> Option<String> {
        self.blocker.borrow().clone()
    }

    fn automated_keys_screen_blocker(&self, _: &str) -> LocalBoxFuture<'static, Option<String>> {
        self.log.note(json!(["reads the screen"]));
        let (delay, main, screen) = (
            self.script.screen_ms,
            self.main.clone(),
            self.screen.clone(),
        );
        Box::pin(async move {
            match delay {
                Some(None) => std::future::pending().await,
                Some(Some(delay)) => main.sleep(Duration::from_millis(delay)).await,
                None => {}
            }
            screen.borrow().clone()
        })
    }

    fn write(&self, session_id: &str, data: &str) {
        self.log.note(json!(["write", session_id, brief(data)]));
        self.wrote(data);
    }

    fn write_raw(&self, session_id: &str, data: &str) {
        self.log.note(json!(["raw", session_id, brief(data)]));
        self.wrote(data);
    }

    fn note_sent_text(&self, session_id: &str, text: &str) {
        assert_eq!(session_id, SESSION);
        let written = self.written.borrow().len();
        self.announced.borrow_mut().push((written, text.to_owned()));
    }

    fn drain(&self, _: &str) -> LocalBoxFuture<'static, ()> {
        self.log.note(json!(["drain"]));
        let (delay, main) = (self.script.drain_ms, self.main.clone());
        Box::pin(async move {
            if let Some(delay) = delay {
                main.sleep(Duration::from_millis(delay)).await;
            }
        })
    }

    fn expects_turn_after_submit(&self, _: &str) -> bool {
        self.script.expects_turn
    }

    fn paste_shown_as(&self, _: &str, units: usize) -> Option<Regex> {
        let shown_as = self.script.shown_as.as_ref()?;
        self.log.note(json!(["shown as", units]));
        Some(Regex::new(shown_as).unwrap())
    }
}

type Body = Box<dyn FnOnce(Rc<Session>) -> LocalBoxFuture<'static, Result<Value, Value>>>;

/// Runs `body` until it ends and 20 seconds more.
fn played(script: Script, body: Body) -> Value {
    let fake = FakeMain::new();
    let session = Rc::new_cyclic(|this| Session {
        this: this.clone(),
        main: fake.main(),
        log: fake.log.clone(),
        script,
        signal: CancellationToken::new(),
        events: Events::default(),
        written: RefCell::default(),
        announced: RefCell::default(),
        taps: Rc::default(),
        blocker: RefCell::default(),
        screen: Rc::default(),
    });
    fake.log.with_lines(|| {
        for (delay, action) in &session.script.at {
            session.schedule(*delay, action);
        }
        let ended = Rc::new(Cell::new(false));
        let (story, log, has_ended) = (body(session.clone()), fake.log.clone(), ended.clone());
        fake.main().spawn(async move {
            log.note(match story.await {
                Ok(result) => json!(["ends", result]),
                Err(failure) => json!(["fails", failure]),
            });
            has_ended.set(true);
        });
        fake.advance(0);
        for _ in 0..10_000 {
            if ended.get() {
                break;
            }
            fake.advance(500);
        }
        fake.advance(20_000);
    });
    json!({ "calls": fake.log.take(), "listeners": session.events.listener_count() })
}

fn submit_failure(error: &PasteSubmitError) -> Value {
    let mut failure = json!({
        "name": PasteSubmitError::NAME,
        "message": error.to_string(),
        "detail": error.failure.detail(),
        "code": error.failure.code(),
    });
    match &error.failure {
        PasteFailure::NoSubmissionEvidence(facts) => failure["facts"] = json!(facts),
        PasteFailure::Held { reason, stage } => {
            failure["heldReason"] = json!(reason);
            failure["heldStage"] = json!(stage);
        }
        PasteFailure::Aborted { before_write: true } => failure["beforeWrite"] = json!(true),
        PasteFailure::Aborted { .. } | PasteFailure::Timeout => {}
    }
    failure
}

fn paste_failure(error: PasteError) -> Value {
    let detail = error.user_facing_detail();
    match error {
        PasteError::Submit(error) => submit_failure(&error),
        PasteError::Verifier(caught) => {
            json!({ "name": caught.error().name, "message": caught.error().message, "detail": detail })
        }
    }
}

fn engine(session: &Rc<Session>) -> PasteEngine {
    PasteEngine {
        main: session.main.clone(),
        sessions: session.clone(),
        keys: Rc::default(),
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    bracketed: Option<bool>,
    timeout_ms: Option<u64>,
    source: Option<String>,
    allow_any_data_fallback: Option<bool>,
    retry_enter: Option<bool>,
    automated: bool,
    clearance_timeout_ms: Option<u64>,
    leading_packets: Vec<String>,
}

/// Better than the original, which cuts a long paste every 1,024 units and so cuts an emoji in two. This recorded case has
/// one there, and `paste_engine.rs` holds what is right.
const CUTS_AN_EMOJI: usize = 9;

#[test]
fn a_message_is_pasted_and_sent() {
    for (index, case) in load("paste-submit").into_iter().enumerate() {
        let (text, options): (String, Options) = (case.argument(0), case.argument(1));
        let body: Body = Box::new(move |session| {
            let log = session.log.clone();
            let options = PasteOptions {
                bracketed: options.bracketed.unwrap_or(true),
                timeout: options.timeout_ms.map(Duration::from_millis),
                signal: Some(session.signal.clone()),
                source: options.source,
                verifier: session.verifier(),
                allow_any_data_fallback: options.allow_any_data_fallback.unwrap_or(true),
                retry_enter: options.retry_enter.unwrap_or(true),
                automated: options.automated,
                clearance_timeout: options.clearance_timeout_ms.map(Duration::from_millis),
                leading_packets: options.leading_packets,
                on_entered: Some(Box::new(move || log.note(json!(["entered"])))),
                person_command: false,
            };
            Box::pin(async move {
                let submitted = engine(&session)
                    .paste_and_submit(SESSION, &text, TypedOrigin::default(), options)
                    .await;
                submitted.map(|()| Value::Null).map_err(paste_failure)
            })
        });
        let answer = played(case.argument(2), body);
        if index == CUTS_AN_EMOJI {
            assert_ne!(case.returned(), Some(answer));
        } else {
            case.assert_returns(&answer);
        }
    }
}

#[test]
fn a_message_is_sent_with_no_options() {
    for case in load("paste-submit-plain") {
        let text: String = case.argument(0);
        let body: Body = Box::new(move |session| {
            Box::pin(async move {
                let submitted = engine(&session)
                    .submit(SESSION, &text, PasteOptions::default())
                    .await;
                submitted.map(|()| Value::Null).map_err(paste_failure)
            })
        });
        case.assert_returns(&played(case.argument(1), body));
    }
}

#[test]
fn packets_are_pasted_with_no_enter() {
    for case in load("paste-packets") {
        let (packets, options): (Vec<String>, Options) = (case.argument(0), case.argument(1));
        let body: Body = Box::new(move |session| {
            let options = PasteOnlyOptions {
                bracketed: options.bracketed.unwrap_or(true),
                signal: Some(session.signal.clone()),
                source: options.source,
                timeout: options.timeout_ms.map(Duration::from_millis),
            };
            Box::pin(async move {
                let pasted = engine(&session).paste(SESSION, &packets, options).await;
                pasted.map(|()| Value::Null).map_err(paste_failure)
            })
        });
        case.assert_returns(&played(case.argument(2), body));
    }
}

/// What is announced while this is sent, or only pasted, and what was written of it.
fn announced(play: impl FnOnce(PasteEngine) -> LocalBoxFuture<'static, ()> + 'static) -> Announced {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let kept = seen.clone();
    let body: Body = Box::new(move |session| {
        let playing = play(engine(&session));
        async move {
            playing.await;
            let written = session.written.take().concat();
            kept.borrow_mut().push((session.announced.take(), written));
            Ok(Value::Null)
        }
        .boxed_local()
    });
    played(Script::default(), body);
    seen.take().remove(0)
}

/// Each text with how much was written before it, and all that was written.
type Announced = (Vec<(usize, String)>, String);

/// The terminal shows a paste again, and a piece of it can end inside an id. Whoever reads the output has to know the whole
/// id by then, or takes it for the agent's own.
#[test]
fn a_whole_text_is_announced_before_its_first_piece_is_written() {
    const ID: &str = "ses_4f1c2b7a9d30QuotedAbCdEf12";
    let text = format!("{} {ID}", "x".repeat(1010));
    let leading = "\"session-0123456789.md\" ";

    let pasted = text.clone();
    let (told, written) = announced(move |engine| {
        async move {
            let options = PasteOnlyOptions {
                bracketed: false,
                signal: None,
                source: None,
                timeout: None,
            };
            engine.paste(SESSION, &[pasted], options).await.unwrap();
        }
        .boxed_local()
    });
    assert_eq!(told, [(0, text.clone())]);
    assert_eq!(written, text);

    let sent = text.clone();
    let (told, written) = announced(move |engine| {
        async move {
            let options = PasteOptions {
                bracketed: false,
                leading_packets: vec![leading.to_owned()],
                ..PasteOptions::default()
            };
            let sending = engine.paste_and_submit(SESSION, &sent, TypedOrigin::Kangentic, options);
            // Nothing shows here that the agent took it.
            assert!(sending.await.is_err());
        }
        .boxed_local()
    });
    assert_eq!(told, [(0, format!("{leading}{text}"))]);
    assert!(written.starts_with(&format!("{leading}{text}")));
}

/// `/resume <id>` of a person names the conversation that the agent goes to, so that id has to be found.
#[test]
fn only_a_command_of_a_person_is_not_announced() {
    let command = "/resume 019d60ac-b67c-7a22-bcbb-af55c8295c38";
    for (text, origin, is_announced) in [
        (command, TypedOrigin::Person, false),
        ("resume the work", TypedOrigin::Person, true),
        (command, TypedOrigin::Kangentic, true),
    ] {
        let (told, written) = announced(move |engine| {
            async move {
                let options = PasteOptions {
                    bracketed: false,
                    ..PasteOptions::default()
                };
                let sending = engine.paste_and_submit(SESSION, text, origin, options);
                assert!(sending.await.is_err());
            }
            .boxed_local()
        });
        assert_eq!(!told.is_empty(), is_announced, "{text} of {origin:?}");
        assert!(written.starts_with(text));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settle {
    idle_ms: u64,
    cap_ms: u64,
    until: Option<String>,
    floor_ms: u64,
}

#[test]
fn output_goes_quiet() {
    for case in load("output-settle") {
        let settle: Settle = case.argument(0);
        let body: Body = Box::new(move |session| {
            let options = SettleOptions {
                idle: Duration::from_millis(settle.idle_ms),
                cap: Duration::from_millis(settle.cap_ms),
                until: settle.until.map(|until| Regex::new(&until).unwrap()),
                floor: Duration::from_millis(settle.floor_ms),
            };
            let settled = wait_for_output_settle(
                &session.main.timers,
                &*session,
                SESSION,
                options,
                &session.signal,
            );
            Box::pin(settled.map(|settled| match settled {
                Ok(settled) => Ok(json!(settled)),
                Err(stage) => {
                    let stage = match stage {
                        SettleAborted::Before => "before",
                        SettleAborted::During => "during",
                        SettleAborted::Floor => "floor",
                    };
                    Err(json!({ "name": "Error", "message": stage, "detail": null }))
                }
            }))
        });
        case.assert_returns(&played(case.argument(1), body));
    }
}

async fn cleared(
    session: &Rc<Session>,
    keys: &Rc<AutomatedKeys>,
    limit: Option<u64>,
) -> &'static str {
    let sessions: Rc<dyn TypingSessions> = session.clone();
    let signal = Some(session.signal.clone());
    let cleared = match limit {
        Some(limit) => {
            let limit = Duration::from_millis(limit);
            keys.wait_for_clearance(&session.main, &sessions, SESSION, "test", signal, limit)
                .await
        }
        None => {
            let (main, id) = (session.main.clone(), SESSION.to_owned());
            keys.clone()
                .wait_until_clear(main, sessions, id, "test".to_owned(), signal)
                .await
        }
    };
    match cleared {
        Clearance::Clear => "clear",
        Clearance::Timeout => "timeout",
        Clearance::Exited => "exited",
        Clearance::Aborted => "aborted",
    }
}

#[test]
fn keys_are_held_until_the_session_can_take_them() {
    for case in load("keys-clearance") {
        let limits: Vec<Option<u64>> = case.argument(0);
        let body: Body = Box::new(move |session| {
            Box::pin(async move {
                let keys = Rc::<AutomatedKeys>::default();
                for limit in limits {
                    let cleared = cleared(&session, &keys, limit).await;
                    let reason = keys.hold_reason(&*session, SESSION);
                    session.log.note(json!(["cleared", cleared, reason]));
                }
                Ok(Value::Null)
            })
        });
        case.assert_returns(&played(case.argument(1), body));
    }
}

#[test]
fn a_refusal_is_logged_once_for_each_reason() {
    for case in load("keys-refusals") {
        let steps: Vec<Vec<Option<String>>> = case.argument(0);
        let body: Body = Box::new(move |session| {
            Box::pin(async move {
                let keys = AutomatedKeys::default();
                for step in steps {
                    let id = step[1].clone().unwrap();
                    session.blocker.replace(step.get(2).cloned().flatten());
                    match step[0].as_deref().unwrap() {
                        "ask" => session
                            .log
                            .note(json!([keys.refusal(&*session, &id, "test")])),
                        "reason" => session.log.note(json!([keys.hold_reason(&*session, &id)])),
                        _ => keys.forget_session(&id),
                    }
                }
                Ok(Value::Null)
            })
        });
        let story = played(Script::default(), body);
        let mut entries: Vec<Value> = story["calls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| match entry.as_array().unwrap().as_slice() {
                [_, _, line] => line.clone(),
                [_, answer] => json!([answer]),
                other => panic!("{other:?}"),
            })
            .collect();
        // `["ends", null]`
        entries.pop();
        case.assert_returns(&entries);
    }
}

#[test]
fn a_failure_is_told_in_a_sentence() {
    for case in load("paste-failure-detail") {
        let error: Value = case.argument(0);
        let failure = match error["code"].as_str().unwrap() {
            "aborted" => PasteFailure::Aborted {
                before_write: false,
            },
            "timeout" => PasteFailure::Timeout,
            _ => {
                // The original has a sentence for a hold with no stage and no reason, which nothing makes.
                let Some(stage) = error.get("heldStage") else {
                    continue;
                };
                PasteFailure::Held {
                    reason: error["heldReason"].as_str().unwrap().to_owned(),
                    stage: serde_json::from_value::<PasteHeldStage>(stage.clone()).unwrap(),
                }
            }
        };
        case.assert_returns(&failure.detail());
    }
}

#[test]
fn a_failure_reaches_a_report_with_its_facts() {
    let fake = FakeMain::new();
    let session = Rc::new_cyclic(|this| Session {
        this: this.clone(),
        main: fake.main(),
        log: fake.log.clone(),
        script: Script::default(),
        signal: CancellationToken::new(),
        events: Events::default(),
        written: RefCell::default(),
        announced: RefCell::default(),
        taps: Rc::default(),
        blocker: RefCell::default(),
        screen: Rc::default(),
    });
    let failed: Rc<RefCell<Option<PasteError>>> = Rc::default();
    let result = failed.clone();
    fake.main().spawn(async move {
        let submitted = engine(&session)
            .submit(SESSION, "go", PasteOptions::default())
            .await;
        *result.borrow_mut() = submitted.err();
    });
    fake.advance(20_000);
    let caught = Caught::from(failed.take().unwrap());
    let facts = caught.facts();
    assert_eq!(facts.error.name.as_deref(), Some("PasteSubmitError"));
    let paste = facts.paste.as_ref().unwrap();
    assert_eq!(paste.reason.as_deref(), Some("no-signal"));
    assert_eq!(paste.first_window_bytes.as_deref(), Some("0"));
    assert_eq!(paste.retry_window_bytes.as_deref(), Some("0"));
    assert_eq!(
        (paste.retried, paste.settle_output),
        (Some(true), Some(false))
    );
}

fn each<Input: serde::de::DeserializeOwned, Output: serde::Serialize>(
    name: &str,
    port: impl Fn(Input) -> Output,
) {
    for case in load(name) {
        case.assert_returns(&port(case.argument(0)));
    }
}

#[test]
fn texts_are_read_as_the_original_reads_them() {
    each("paste-output-bucket", PasteOutputBucket::of);
    each("sanitize-for-paste", |text: String| {
        sanitize_for_paste(&text)
    });
    each("draws-nothing", |chunk: String| draws_nothing(&chunk));
    each("slash-command", |message: String| {
        is_slash_command(&message)
    });
}

#[test]
fn a_draft_is_what_was_typed_and_not_sent() {
    for case in load("prompt-drafts") {
        let mut ledger = PromptDraftLedger::default();
        let writes: Vec<Value> = case.argument(0);
        let drafts: Vec<Value> = writes
            .iter()
            .map(|write| {
                match write.as_array() {
                    Some(write) => {
                        let origin = if write[1] == "user" {
                            WriteOrigin::User
                        } else {
                            WriteOrigin::System
                        };
                        let session = write
                            .get(2)
                            .map_or("one", |session| session.as_str().unwrap());
                        ledger.record(session, write[0].as_str().unwrap(), origin);
                    }
                    None => ledger.clear("one"),
                }
                json!([ledger.get("one"), ledger.get("two")])
            })
            .collect();
        case.assert_returns(&drafts);
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SafePoint {
    blocker: Option<String>,
    shells: usize,
    subagents: usize,
    depth: Option<Number>,
    draft: Option<String>,
    activity: Option<ActivityState>,
}

impl SafePointReader for SafePoint {
    fn automated_keys_blocker(&self, _: &str) -> Option<String> {
        self.blocker.clone()
    }

    fn open_work(&self, _: &str) -> OpenWork {
        let shell = OpenBackgroundShell {
            id: String::new(),
            command: None,
            since: Number::ZERO,
            expires_at: None,
        };
        let subagent = OpenSubagent {
            id: String::new(),
            r#type: None,
            since: Number::ZERO,
        };
        OpenWork {
            tool_calls: Vec::new(),
            background_shells: vec![shell; self.shells],
            background_subagents: vec![subagent; self.subagents],
        }
    }

    fn activity_stats_snapshot(&self, _: &str) -> Option<ActivityStatsSnapshot> {
        let counters: serde_json::Map<String, Value> = [
            "staleThinking",
            "bgShellHatch",
            "stuckPendingTools",
            "forceThinking",
            "forceIdle",
            "unmatchedBgShellEnd",
            "ignoredInnerSubagentStop",
            "duplicateSubagentStop",
            "duplicateSubagentStart",
            "internalAgentToolEvent",
            "stuckSubagent",
        ]
        .into_iter()
        .map(|name| (name.to_owned(), json!(0)))
        .collect();
        let snapshot = json!({
            "sessionId": "one", "activity": "idle", "reason": { "kind": "turn-active" }, "pendingToolCount": 0,
            "subagentDepth": self.depth?, "backgroundShellIds": [], "anonymousBackgroundShellCount": 0,
            "exemptBackgroundShellIds": [], "turnActive": false, "permissionPending": false,
            "permissionAwaitedToolId": null, "permissionWaitKind": null, "msSinceLastSignal": null,
            "lastSignalAt": null, "lastPtyOutputAt": null, "msSincePtyOutput": null,
            "pendingIdleArmed": false, "needsUserSince": null, "idleHintPending": false,
            "retryFailurePending": false, "recentTransitions": [], "compensationCounters": counters,
            "recentPtyChunks": [],
        });
        Some(serde_json::from_value(snapshot).unwrap())
    }

    fn pending_draft(&self, _: &str) -> Option<String> {
        self.draft.clone()
    }

    fn activity(&self, _: &str) -> Option<ActivityState> {
        self.activity
    }
}

#[test]
fn an_agent_is_stopped_only_where_nothing_is_lost() {
    each("quick-safe-point", |facts: SafePoint| {
        quick_safe_point(&facts, "one")
    });
    let is_working = |case: &Case| {
        let sessions: Vec<(String, SessionStatus)> = case.argument(0);
        let activity: IndexMap<String, ActivityState> = case.argument(1);
        any_agent_working(
            sessions.iter().map(|(id, status)| (id.as_str(), *status)),
            &activity,
        )
    };
    for case in load("any-agent-working") {
        case.assert_returns(&is_working(&case));
    }
}

/// A session that does nothing but what the test tells it to.
fn quiet_session(fake: &FakeMain) -> Rc<Session> {
    Rc::new_cyclic(|this| Session {
        this: this.clone(),
        main: fake.main(),
        log: fake.log.clone(),
        script: Script::default(),
        signal: CancellationToken::new(),
        events: Events::default(),
        written: RefCell::default(),
        announced: RefCell::default(),
        taps: Rc::default(),
        blocker: RefCell::default(),
        screen: Rc::default(),
    })
}

fn exits() -> ManagerEvent {
    ManagerEvent::Exit {
        session_id: SESSION.to_owned(),
        exit_code: 0,
        intentional: false,
    }
}

/// The wait is given up, and something that would have answered it comes before anyone looks at it again.
#[test]
fn a_wait_for_quiet_output_that_was_given_up_stays_given_up() {
    let fake = FakeMain::new();
    fake.log.with_lines(|| {
        for is_exit in [true, false] {
            let session = quiet_session(&fake);
            let options = SettleOptions {
                idle: Duration::from_millis(100),
                cap: Duration::from_millis(500),
                until: None,
                floor: Duration::ZERO,
            };
            let waiting = wait_for_output_settle(
                &session.main.timers,
                &*session,
                SESSION,
                options,
                &session.signal,
            );
            session.signal.cancel();
            if is_exit {
                session.events.emit(&exits());
            } else {
                fake.advance(500);
            }
            let ended = waiting.now_or_never();
            assert!(
                matches!(ended, Some(Err(SettleAborted::During))),
                "{is_exit}"
            );
        }
    });
}

#[test]
fn a_wait_for_a_session_that_can_take_keys_that_was_given_up_stays_given_up() {
    let fake = FakeMain::new();
    fake.log.with_lines(|| {
        let session = quiet_session(&fake);
        let sessions: Rc<dyn TypingSessions> = session.clone();
        let keys = Rc::<AutomatedKeys>::default();
        let waiting = keys.wait_for_clearance(
            &session.main,
            &sessions,
            SESSION,
            "test",
            Some(session.signal.clone()),
            Duration::from_secs(5),
        );
        session.signal.cancel();
        session.events.emit(&exits());
        assert!(matches!(waiting.now_or_never(), Some(Clearance::Aborted)));
    });
}
