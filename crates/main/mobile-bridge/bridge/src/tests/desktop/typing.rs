//! What a phone has typed into an agent, or held for one, goes through the real typing, held messages and
//! session manager. The terminal host starts nothing.

use std::any::Any;
use std::cell::RefCell;
use std::error::Error;
use std::io;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointReporter, ErrorReports, ReportDetails,
};
use kangentic_automations::AbortSignal;
use kangentic_automations::app::{Failure, FixedTags, PasteErrors, Reports};
use kangentic_automations::held_messages::{HeldMessages, HeldParts};
use kangentic_automations::turn_end::turn_app::{
    AgentMessage, AgentSessions, KeyScheduler, KeysIdle, MessageRules, OnReport, PasteOptions,
    PromptVariables, TerminalPaste, TurnCompletion, TurnWait, TurnWaits,
};
use kangentic_automations::turn_end::{
    AbandonedTurns, AgentMessages, MessageParts, RecapTurns, TurnEndPasses,
};
use kangentic_mobile_bridge_relay::uploads::paste::PasteSessions as _;
use kangentic_pty_lifecycle::main_thread::{MainThread, TokioTasks};
use kangentic_pty_lifecycle::readers::file_watcher::{FileWatches, WatchEvent};
use kangentic_pty_lifecycle::terminal_submit::{
    EventListener, KeysClearance, OutputSettle, SubmitSessions, TerminalSubmit,
};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_pty_sessions::typing::paste_engine::PasteEngine;
use kangentic_quiet_sessions::{QuietSessions, play, settle};
use kangentic_shared_types::{Session, SessionRecord, SwimlaneRole, Task};
use kangentic_workflows::agent::agent_app::Background;
use serde_json::{Value, json};

use super::boards::{Desk, desk};
use crate::app::PhoneBoards as _;
use crate::desktop_actions::{DesktopMessages, DesktopPaste};
use crate::phone_tasks::{Held, MessageToHold, PhoneMessages as _};
use crate::testing::ManualClock;

/// No task has a live session.
pub(in crate::tests) struct NoAgents;

impl AgentSessions for NoAgents {
    fn get(&self, _: &str) -> Option<Session> {
        unreachable!()
    }

    fn find_live_by_task(&self, _: &str) -> Option<Session> {
        None
    }

    fn is_writable(&self, _: &str) -> bool {
        unreachable!()
    }

    fn is_agent_starting(&self, _: &str) -> bool {
        unreachable!()
    }

    fn agent_name(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn command_folder(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn queues_paste_mid_turn(&self, _: &str) -> bool {
        unreachable!()
    }

    fn is_in_bracketed_paste_mode(&self, _: &str) -> bool {
        unreachable!()
    }

    fn agent_launched(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, bool> {
        unreachable!()
    }

    fn agent_ready(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        unreachable!()
    }

    fn input_ready(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, bool> {
        unreachable!()
    }

    fn read_pending_draft(
        &self,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        unreachable!()
    }

    fn current_turn_anchor(&self, _: &str) -> Option<TranscriptAnchor> {
        unreachable!()
    }
}

/// What a held message asks for only once an agent is there.
struct NotReached;

impl TurnWaits for NotReached {
    fn completion(&self, _: &str, _: TurnWait) -> LocalBoxFuture<'static, TurnCompletion> {
        unreachable!()
    }

    fn paint_give_up_ms(&self) -> f64 {
        unreachable!()
    }
}

impl KeyScheduler for NotReached {
    fn schedule(&self, _: AgentMessage, _: OnReport) {
        unreachable!()
    }

    fn deliver(
        &self,
        _: AgentMessage,
        _: &AbortSignal,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }

    fn has_pending(&self, _: &str) -> bool {
        unreachable!()
    }

    fn idle(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, KeysIdle> {
        unreachable!()
    }
}

impl TerminalPaste for NotReached {
    fn submit(
        &self,
        _: &str,
        _: &str,
        _: PasteOptions,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

impl PasteErrors for NotReached {
    fn user_facing_detail(&self, _: &(dyn Error + 'static)) -> Option<String> {
        unreachable!()
    }

    fn wrote_nothing(&self, _: &(dyn Error + 'static)) -> bool {
        unreachable!()
    }

    fn reached_permission_prompt(&self, _: &(dyn Error + 'static)) -> bool {
        unreachable!()
    }

    fn sender_message(&self, _: &(dyn Error + 'static)) -> Option<String> {
        unreachable!()
    }
}

impl MessageRules for NotReached {
    fn is_slash_command(&self, _: &str) -> bool {
        false
    }

    fn longest_message(&self) -> usize {
        20_000
    }

    fn agent_can_run(&self, _: &Task, role: Option<SwimlaneRole>) -> bool {
        !matches!(role, Some(SwimlaneRole::Todo | SwimlaneRole::Done))
    }

    fn can_resume(&self, _: Option<&SessionRecord>) -> bool {
        true
    }
}

impl PromptVariables for NotReached {
    fn for_task(&self, _: &str, _: &Task) -> Result<TemplateVars, Failure> {
        unreachable!()
    }
}

impl Reports for NotReached {
    fn report(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        _: FixedTags<'_>,
        _: FixedTags<'_>,
    ) {
        panic!("{source}: {error}")
    }
}

pub(in crate::tests) struct OnThisThread;

impl Background for OnThisThread {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        tokio::task::spawn_local(work);
    }
}

struct NoWatches;

impl FileWatches for NoWatches {
    fn watch(&self, _: &str, _: Box<dyn Fn(WatchEvent)>) -> io::Result<Box<dyn Any>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

impl ErrorReports for NoWatches {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// What typing tells the manager: whether a message was sent, or only text put there.
struct Marks {
    manager: Rc<SessionManager>,
    told: RefCell<Vec<(String, bool)>>,
}

impl SubmitSessions for Marks {
    fn mark_user_input(&self, session_id: &str, message_sent: bool) {
        self.told
            .borrow_mut()
            .push((session_id.to_owned(), message_sent));
        self.manager.mark_user_input(session_id);
    }

    fn mark_system_submit(&self, _: &str) {
        unreachable!()
    }

    fn write(&self, _: &str, _: &str) -> Result<(), Caught> {
        unreachable!()
    }

    fn drain(&self, _: &str) -> LocalBoxFuture<'static, Result<(), Caught>> {
        unreachable!()
    }

    fn subscribe_data_tap(&self, _: &str) -> Box<dyn Any> {
        unreachable!()
    }

    fn on_event(&self, _: EventListener) -> Box<dyn Any> {
        unreachable!()
    }

    fn wait_for_output_settle(&self, _: &str, _: OutputSettle) -> LocalBoxFuture<'static, ()> {
        unreachable!()
    }

    fn wait_until_automated_keys_clear(
        &self,
        _: &str,
        _: &str,
    ) -> LocalBoxFuture<'static, KeysClearance> {
        unreachable!()
    }
}

/// Two shells run, and the typing is the app's.
struct World {
    quiet: QuietSessions,
    clock: Rc<ManualClock>,
    timers: Rc<Timers>,
    marks: Rc<Marks>,
    terminal: Rc<TerminalSubmit<PasteEngine>>,
    /// The texts noted as the app's own, and as not delivered.
    noted: Rc<RefCell<Vec<String>>>,
    desk: Desk,
    held: Rc<HeldMessages>,
}

/// The messages held for the tasks of a desk where no agent runs.
pub(in crate::tests) fn held_messages(
    desk: &Desk,
    timers: &Rc<Timers>,
    recaps: Rc<RecapTurns>,
) -> Rc<HeldMessages> {
    let not_reached = Rc::new(NotReached);
    let messages = AgentMessages::new(MessageParts {
        sessions: Rc::new(NoAgents),
        turns: not_reached.clone(),
        keys: not_reached.clone(),
        terminal: not_reached.clone(),
        paste_errors: not_reached.clone(),
        rules: not_reached.clone(),
        passes: TurnEndPasses::new(Rc::new(AbandonedTurns::default())),
        timers: Rc::clone(timers),
        background: Rc::new(OnThisThread),
    });
    HeldMessages::new(HeldParts {
        databases: desk.boards.repos.databases.clone(),
        stamps: desk.boards.repos.stamps.clone(),
        variables: not_reached.clone(),
        reports: not_reached,
        messages,
        recaps,
    })
}

async fn world() -> World {
    let quiet = QuietSessions::new().await.unwrap();
    for number in ["1", "2"] {
        let input = quiet
            .input(
                &format!("s-{number}"),
                &format!("task-{number}"),
                &format!("project-{number}"),
            )
            .unwrap();
        quiet.start(input).await.unwrap();
    }
    let _ = quiet.take_asked();
    let (clock, timers) = ManualClock::with_timers();
    let main = MainThread {
        timers: Rc::clone(&timers),
        tasks: Rc::new(TokioTasks),
        files: Arc::new(SystemFiles),
        watches: Rc::new(NoWatches),
    };
    let marks = Rc::new(Marks {
        manager: Rc::clone(&quiet.manager),
        told: RefCell::default(),
    });
    let noted = Rc::new(RefCell::new(Vec::new()));
    let (typed, lost) = (Rc::clone(&noted), Rc::clone(&noted));
    let terminal = Rc::new(TerminalSubmit {
        main: main.clone(),
        sessions: Rc::clone(&marks) as _,
        paste_engine: PasteEngine {
            main,
            sessions: Rc::clone(&quiet.manager) as _,
            keys: Rc::default(),
        },
        record_typed: Some(Box::new(move |_, text| {
            typed.borrow_mut().push(text.to_owned());
            Ok(())
        })),
        record_not_delivered: Some(Box::new(move |_, text| {
            lost.borrow_mut().push(text.to_owned());
            Ok(())
        })),
        reporter: Arc::new(ChokepointReporter::new("handler_step", Arc::new(NoWatches))),
    });
    let desk = desk();
    let held = held_messages(&desk, &timers, RecapTurns::new(Rc::clone(&timers)));
    World {
        quiet,
        clock,
        timers,
        marks,
        terminal,
        noted,
        desk,
        held,
    }
}

impl World {
    fn messages(&self) -> DesktopMessages {
        DesktopMessages {
            held: Rc::clone(&self.held),
            terminal: Rc::clone(&self.terminal),
        }
    }

    /// Lets the time pass until the work ends.
    async fn play<T>(&self, work: impl Future<Output = T>) -> T {
        let mut work = std::pin::pin!(work);
        for _ in 0..600 {
            settle().await;
            if let Some(answer) = (&mut work).now_or_never() {
                return answer;
            }
            self.clock.advance(&self.timers, 100);
        }
        panic!("it never ended")
    }

    /// What was written into the session's terminal, in order. Nothing may go into the other one.
    fn written(&self, asked: &[Value], session_id: &str) -> Vec<String> {
        let pty_id = self.quiet.terminal_of(session_id).unwrap();
        let writes = asked.iter().filter(|entry| entry["data"].is_string());
        writes
            .map(|entry| {
                assert_eq!(entry["ptyId"], pty_id, "{entry}");
                entry["data"].as_str().unwrap().to_owned()
            })
            .collect()
    }
}

fn pasted(text: &str) -> String {
    format!("\u{1b}[200~{text}\u{1b}[201~")
}

#[test]
fn a_phones_message_is_typed_after_its_files_and_sent_as_the_persons_own() {
    play(async {
        let world = world().await;
        let mut sent =
            world
                .messages()
                .submit("s-1", "please go", vec!["/tmp/shot.png".to_owned()]);

        let mut asked = Vec::new();
        for _ in 0..100 {
            settle().await;
            asked.extend(world.quiet.take_asked());
            if asked.iter().any(|entry| entry["data"] == "\r") {
                break;
            }
            assert!((&mut sent).now_or_never().is_none());
            world.clock.advance(&world.timers, 100);
        }
        assert_eq!(
            world.written(&asked, "s-1"),
            [
                pasted("/tmp/shot.png"),
                pasted("please go"),
                "\r".to_owned()
            ]
        );
        // The agent draws once the message waits for it.
        for _ in 0..2 {
            settle().await;
            assert!((&mut sent).now_or_never().is_none());
        }
        let drawn = json!({
            "type": "tap", "sessionId": "s-1", "data": "x".repeat(60), "endOffset": 60,
        });
        assert!(world.quiet.host.tell(drawn));
        world.play(sent).await.unwrap();

        assert_eq!(*world.marks.told.borrow(), [("s-1".to_owned(), true)]);
        assert!(
            world.noted.borrow().is_empty(),
            "these are the person's words"
        );
    })
    .unwrap();
}

#[test]
fn a_message_the_agent_shows_no_sign_of_taking_fails_after_it_was_told_as_sent() {
    play(async {
        let world = world().await;
        let sent = world.messages().submit("s-2", "anybody there", Vec::new());

        let error = world.play(sent).await.unwrap_err().to_string();

        assert!(error.contains("mobile-bridge"), "{error}");
        assert!(error.contains("no signal"), "{error}");
        let asked = world.quiet.take_asked();
        assert_eq!(
            world.written(&asked, "s-2"),
            [pasted("anybody there"), "\r".to_owned(), "\r".to_owned()]
        );
        assert_eq!(*world.marks.told.borrow(), [("s-2".to_owned(), true)]);
    })
    .unwrap();
}

#[test]
fn a_message_for_a_task_with_no_agent_waits_in_its_rows_or_is_refused_with_why() {
    play(async {
        let world = world().await;
        let messages = world.messages();
        let column = world.desk.boards.columns("one").unwrap()[1].id.clone();
        let task = world.desk.task("one", &column, "Waits");
        let message = |task_id: &str| MessageToHold {
            project_id: "one".to_owned(),
            task_id: task_id.to_owned(),
            text: "run the tests".to_owned(),
            sent_to_session: None,
        };
        let database = || world.desk.boards.repos.databases.get("one").unwrap();

        assert_eq!(messages.hold(message(&task)).unwrap(), Held::Kept);
        let row: (String, String) = database()
            .query_row(
                "SELECT task_id, message FROM session_messages_sent",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(row, (task.clone(), "run the tests".to_owned()));

        assert_eq!(
            messages.hold(message("nope")).unwrap(),
            Held::Refused {
                error: "No task found for \"nope\".".to_owned()
            }
        );

        database()
            .execute("DROP TABLE session_messages_sent", [])
            .unwrap();
        assert!(messages.hold(message(&task)).is_err());
    })
    .unwrap();
}

#[test]
fn files_from_a_phone_are_put_into_the_named_terminal_and_not_sent() {
    play(async {
        let world = world().await;
        let paste = DesktopPaste::new(
            Rc::clone(&world.quiet.manager),
            Rc::clone(&world.terminal),
            Arc::new(AgentRegistry::default()),
            Rc::new(OnThisThread),
        );

        let files = vec!["/tmp/a.png".to_owned(), "/tmp/b.png".to_owned()];
        let pasting = paste.paste_content("s-2", files);
        world.play(pasting).await.unwrap();

        let asked = world.quiet.take_asked();
        assert_eq!(
            world.written(&asked, "s-2"),
            [pasted("/tmp/a.png"), pasted("/tmp/b.png")]
        );
        assert_eq!(*world.marks.told.borrow(), [("s-2".to_owned(), false)]);
    })
    .unwrap();
}

#[test]
fn an_upload_is_told_how_the_named_terminal_takes_a_paste() {
    play(async {
        let world = world().await;
        let manager = &world.quiet.manager;
        let paste = DesktopPaste::new(
            Rc::clone(manager),
            Rc::clone(&world.terminal),
            Arc::new(AgentRegistry::default()),
            Rc::new(OnThisThread),
        );
        let events = [
            json!({ "ts": 1, "type": "tool_start", "tool": "Bash", "toolId": "call" }),
            json!({ "ts": 2, "type": "idle", "detail": "permission" }),
        ];
        let events = events.map(|event| serde_json::from_value(event).unwrap());
        manager
            .telemetry()
            .ingest_events("s-1", events.into(), false);
        let mode = json!({ "type": "pasteMode", "sessionId": "s-2", "bracketed": true });
        assert!(world.quiet.host.tell(mode));
        settle().await;

        assert!(paste.permission_prompt_open("s-1"));
        assert!(!paste.permission_prompt_open("s-2"));
        assert_eq!(paste.bracketed_paste_mode("s-2"), Some(true));
        assert_eq!(paste.bracketed_paste_mode("s-1"), None);
        let context = paste.path_context("s-2").unwrap();
        let held = manager.path_context("s-2").unwrap();
        assert!(held.shell.contains("bash"), "{}", held.shell);
        assert_eq!(context.shell, held.shell);
        assert_eq!(context.cli_target, held.cli_target);
        assert!(paste.path_context("none").is_none());
        // Neither a shell nor an agent that nobody knows says what it does with a picture.
        assert!(paste.pasted_images("s-1").is_none());
    })
    .unwrap();
}
