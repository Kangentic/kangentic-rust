//! The cases of the original's three `session-history-reader*.test.ts` files, and those for this reader in
//! `error-reporting-pty-behavior.test.ts`.

use std::collections::VecDeque;
use std::io::ErrorKind;

use kangentic_agent_common::files::Files;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_port_fixtures::load;
use kangentic_shared_types::SessionUsage;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::*;
use crate::testing::log::StoryLog;
use crate::testing::main_thread::FakeMain;
use crate::testing::reports::session_manager_reporter;

const SESSION: &str = "session-1-long";
const FILE: &str = "/agent/history.jsonl";

struct Host(StoryLog);

impl SessionHistoryHost for Host {
    fn on_usage_update(&self, session_id: &str, usage: SessionUsagePatch) {
        // The recorded readings are whole, and in the order of a whole one.
        let sparse = serde_json::to_value(usage).unwrap();
        let whole = serde_json::from_value::<SessionUsage>(sparse.clone());
        let shown = whole.map_or(sparse, |whole| serde_json::to_value(whole).unwrap());
        self.0.push(json!(["usage", session_id, shown]));
    }

    fn on_events(&self, session_id: &str, events: Vec<SessionEvent>) {
        self.0.push(json!(["events", session_id, events]));
    }

    fn on_activity(&self, session_id: &str, activity: Activity) {
        self.0.push(json!(["activity", session_id, activity]));
    }

    fn on_first_telemetry(&self, session_id: &str) {
        self.0.push(json!(["first telemetry", session_id]));
    }
}

#[test]
fn a_result_is_passed_on_part_by_part() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "history-result") {
        let log = StoryLog::default();
        dispatch_session_history_result(
            &case.argument::<String>(0),
            case.argument(1),
            &Host(log.clone()),
        );
        case.assert_returns(&log.take());
    }
}

/// Claude's history file does not say how large the window is or what the session cost.
#[test]
fn what_a_history_file_does_not_say_is_left_out() {
    let log = StoryLog::default();
    let usage = json!({
        "model": { "id": "a-model", "displayName": "A model" },
        "contextWindow": { "usedTokens": 500, "cacheTokens": 0 },
    });
    let reading = json!({ "usage": usage, "events": [], "activity": null });
    dispatch_session_history_result(
        SESSION,
        serde_json::from_value(reading).unwrap(),
        &Host(log.clone()),
    );
    assert_eq!(json!(log.take()), json!([["usage", SESSION, usage]]));
}

type Located = LocalBoxFuture<'static, Result<Option<String>, Caught>>;

/// Finds what the test tells it to, and parses a text by noting it.
#[derive(Default)]
struct Hook {
    log: StoryLog,
    /// The answers to come. With none left there is no file.
    answers: RefCell<VecDeque<Located>>,
    is_full_rewrite: bool,
}

impl SessionHistoryHook for Hook {
    fn locate(&self, lookup: HistoryLookup) -> Located {
        self.log
            .push(json!(["locate", lookup.agent_session_id, lookup.cwd]));
        let answer = self.answers.borrow_mut().pop_front();
        answer.unwrap_or_else(|| Box::pin(std::future::ready(Ok(None))))
    }

    fn parser(&self, reports_background_commands: bool) -> HistoryParser {
        self.log
            .push(json!(["parser", reports_background_commands]));
        let log = self.log.clone();
        let mut texts = 0;
        Box::new(move |text, read| {
            texts += 1;
            log.push(json!(["parse", texts, text, format!("{read:?}")]));
            if text.contains("breaks") {
                return Err(Caught::named("TypeError", "cannot read it"));
            }
            Ok(HistoryReading {
                usage: None,
                events: Vec::new(),
                activity: text.contains("works").then_some(Activity::Thinking),
            })
        })
    }

    fn is_full_rewrite(&self) -> bool {
        self.is_full_rewrite
    }
}

fn found(path: &str) -> Located {
    let path = path.to_owned();
    Box::pin(std::future::ready(Ok(Some(path))))
}

/// An answer the test gives later.
fn later() -> (oneshot::Sender<Option<String>>, Located) {
    let (sender, receiver) = oneshot::channel();
    (sender, Box::pin(async move { Ok(receiver.await.unwrap()) }))
}

struct Story {
    main: FakeMain,
    log: StoryLog,
    reader: Rc<SessionHistoryReader>,
}

impl Story {
    fn new(text: &str) -> Self {
        let (main, log) = (FakeMain::with_files(&[(FILE, text)]), StoryLog::default());
        let host = Rc::new(Host(log.clone()));
        let reader = SessionHistoryReader::new(main.main(), host, session_manager_reporter(&log));
        Self { main, log, reader }
    }

    fn hook(&self, answers: impl IntoIterator<Item = Located>, is_full_rewrite: bool) -> Rc<Hook> {
        Rc::new(Hook {
            log: self.log.clone(),
            answers: RefCell::new(answers.into_iter().collect()),
            is_full_rewrite,
        })
    }

    fn attach_to(&self, hook: Rc<Hook>, change: impl FnOnce(&mut SessionHistoryAttach)) {
        let mut options = SessionHistoryAttach {
            session_id: SESSION.to_owned(),
            agent_session_id: "agent-1".to_owned(),
            cwd: "/project".to_owned(),
            hook,
            agent_name: Some("agent".to_owned()),
            cli_target: None,
            reports_background_commands: false,
            start: ReadFrom::Beginning,
            wait_for_file: None,
        };
        change(&mut options);
        self.reader.attach(options);
    }

    fn attach(&self, answers: impl IntoIterator<Item = Located>) {
        self.attach_to(self.hook(answers, false), |_| {});
    }

    /// Everything that was told and logged while `body` ran.
    fn during(&self, body: impl FnOnce()) -> Vec<Value> {
        self.log.with_warnings(body);
        self.log.take()
    }

    fn settled(&self) -> Vec<Value> {
        self.during(|| self.main.settle())
    }

    fn after_change(&self) -> Vec<Value> {
        self.during(|| {
            self.main.watches.fire_at(FILE);
            self.main.advance(50);
        })
    }

    fn locates(&self) -> usize {
        let told = self.log.take();
        told.iter().filter(|entry| entry[0] == "locate").count()
    }

    fn is_attached(&self) -> bool {
        self.reader.is_attached(SESSION)
    }
}

fn located() -> Value {
    json!(["locate", "agent-1", "/project"])
}

#[test]
fn a_file_is_read_at_once_and_then_only_what_is_added() {
    let story = Story::new("a\n");
    story.attach([found(FILE)]);
    assert_eq!(
        story.settled(),
        [
            located(),
            json!(["parser", false]),
            json!(["parse", 1, "a\n", "Append"]),
            json!(["first telemetry", SESSION]),
        ]
    );
    story.main.disk.append(FILE, "it works\n");
    assert_eq!(
        story.after_change(),
        [
            json!(["parse", 2, "it works\n", "Append"]),
            json!(["activity", SESSION, "thinking"]),
        ]
    );
    assert!(story.after_change().is_empty());
}

/// The lag report names these when they hold the loop.
#[test]
fn the_first_read_and_the_later_ones_are_timed_by_name() {
    let monitor = LagMonitor::global();
    monitor.relay_slow_sync_spans(Some(Arc::new(|_, _| {})));
    let story = Story::new("a\n");
    story.attach([found(FILE)]);
    story.settled();
    assert!(monitor.sync_work_by_label().contains_key("history:initial"));
    story.main.disk.append(FILE, "b\n");
    story.after_change();
    assert!(monitor.sync_work_by_label().contains_key("history:change"));
}

#[test]
fn a_file_written_anew_is_read_whole_each_time() {
    let story = Story::new("all\n");
    story.attach_to(story.hook([found(FILE)], true), |options| {
        options.start = ReadFrom::End
    });
    assert_eq!(story.settled()[2], json!(["parse", 1, "all\n", "Full"]));
    assert_eq!(story.after_change(), [json!(["parse", 2, "all\n", "Full"])]);
    story.main.disk.write(FILE, b"").unwrap();
    assert!(story.after_change().is_empty());
}

#[test]
fn each_attachment_has_a_parser_of_its_own() {
    let story = Story::new("a");
    let hook = story.hook([found(FILE), found(FILE)], false);
    story.attach_to(hook.clone(), |options| {
        options.reports_background_commands = true
    });
    story.attach_to(hook, |options| options.session_id = "other".to_owned());
    let told = story.settled();
    let parsers: Vec<_> = told.iter().filter(|entry| entry[0] == "parser").collect();
    assert_eq!(
        parsers,
        [&json!(["parser", true]), &json!(["parser", false])]
    );
    // The count is the parser's own memory.
    let parsed = told
        .iter()
        .filter(|entry| **entry == json!(["parse", 1, "a", "Append"]));
    assert_eq!(parsed.count(), 2);
}

#[test]
fn no_file_ends_the_attach() {
    for (answer, name, logged) in [
        (None, Some("agent"), "agent"),
        (Some(found("")), None, "unknown"),
    ] {
        let story = Story::new("a");
        story.attach_to(story.hook(answer, false), |options| {
            options.agent_name = name.map(str::to_owned);
        });
        let line = format!(
            "[session-history] no history file found for session=session- agent={logged} - falling back to PTY activity tracker"
        );
        assert_eq!(story.settled(), [located(), json!(line)]);
        assert!(!story.is_attached());
        story.main.advance(3000);
        assert_eq!(story.locates(), 0);
    }
}

#[test]
fn a_second_attach_does_nothing() {
    let story = Story::new("a");
    let (answer, locating) = later();
    story.attach([locating]);
    story.attach([found(FILE)]);
    story.main.settle();
    assert_eq!(story.locates(), 1);
    answer.send(Some(FILE.to_owned())).unwrap();
    story.main.settle();
    assert!(story.is_attached());
    story.log.take();
    story.attach([found(FILE)]);
    story.main.settle();
    assert_eq!(story.locates(), 0);
}

#[test]
fn a_detach_ends_the_reads_and_a_second_one_does_nothing() {
    let story = Story::new("a");
    story.attach([found(FILE)]);
    story.main.settle();
    story.log.take();
    story.reader.detach(SESSION);
    story.reader.detach(SESSION);
    assert!(!story.is_attached());
    assert_eq!(story.main.watches.closed.get(), 1);
    story.main.disk.append(FILE, "b");
    assert!(story.during(|| story.main.advance(3000)).is_empty());
}

#[test]
fn a_file_that_vanished_ends_the_reads() {
    let story = Story::new("a");
    story.attach([found(FILE)]);
    story.settled();
    story.main.disk.remove_file(FILE).unwrap();
    assert_eq!(
        story.after_change(),
        [json!(
            "[session-history] /agent/history.jsonl disappeared for session=session-, closing watcher"
        )]
    );
    assert!(!story.is_attached());
}

#[test]
fn a_file_that_cannot_be_read_is_tried_again() {
    let story = Story::new("a");
    story.attach([found(FILE)]);
    story.settled();
    story
        .main
        .disk
        .set_broken(FILE, Some(ErrorKind::PermissionDenied));
    assert_eq!(
        story.after_change(),
        [json!(
            "[session-history] processChange failed for session=session-: permission denied"
        )]
    );
    assert!(story.is_attached());
    story.main.disk.set_broken(FILE, None);
    story.main.disk.append(FILE, "b");
    assert_eq!(story.after_change(), [json!(["parse", 2, "b", "Append"])]);
}

#[test]
fn a_resume_reads_only_what_comes_after_it() {
    let story = Story::new("old old old old ");
    story.attach_to(story.hook([found(FILE)], false), |options| {
        options.start = ReadFrom::End
    });
    assert_eq!(story.settled(), [located(), json!(["parser", false])]);
    assert!(story.is_attached());
    story.main.disk.append(FILE, "new");
    assert_eq!(
        story.after_change(),
        [
            json!(["parse", 1, "new", "Append"]),
            json!(["first telemetry", SESSION])
        ]
    );
    // It shrank, and what is left is old as well.
    story.main.disk.write(FILE, b"old").unwrap();
    assert_eq!(
        story.after_change(),
        [json!(
            "[session-history] /agent/history.jsonl shrank from 19 to 3 bytes for session=session- - resetting cursor to 3"
        )]
    );
    story.main.disk.append(FILE, "+");
    assert_eq!(story.after_change(), [json!(["parse", 2, "+", "Append"])]);
}

#[test]
fn a_new_conversation_that_shrank_is_read_from_its_start() {
    let story = Story::new("a long first text");
    story.attach([found(FILE)]);
    story.settled();
    story.main.disk.write(FILE, b"short").unwrap();
    assert_eq!(
        story.after_change(),
        [
            json!(
                "[session-history] /agent/history.jsonl shrank from 17 to 5 bytes for session=session- - resetting cursor to 0"
            ),
            json!(["parse", 2, "short", "Append"]),
        ]
    );
}

#[test]
fn a_resume_that_cannot_tell_the_end_finds_it_at_the_first_read() {
    let story = Story::new("old old");
    story
        .main
        .disk
        .set_broken(FILE, Some(ErrorKind::PermissionDenied));
    story.attach_to(story.hook([found(FILE)], false), |options| {
        options.start = ReadFrom::End
    });
    let told = story.during(|| {
        // Only the look for the end fails.
        story.main.tasks.run_tasks();
        assert!(story.main.tasks.run_job_only());
        story.main.disk.set_broken(FILE, None);
        story.main.settle();
    });
    assert_eq!(
        told,
        [
            located(),
            json!(
                "[session-history] stat failed for startAtEnd resume of session=session- - deferring EOF cursor to first change: permission denied"
            ),
            json!(["parser", false]),
        ]
    );
    story.main.disk.append(FILE, "new");
    assert_eq!(
        story.after_change()[0],
        json!(["parse", 1, "new", "Append"])
    );
}

#[test]
fn ending_every_read_ends_the_searches_too() {
    let story = Story::new("a");
    let (answer, locating) = later();
    story.attach([found(FILE)]);
    story.attach_to(story.hook([locating], false), |options| {
        options.session_id = "other".to_owned();
    });
    story.main.settle();
    story.reader.dispose_all();
    let _ = answer.send(Some(FILE.to_owned()));
    story.main.settle();
    assert!(!story.is_attached() && !story.reader.is_attached("other"));
    assert_eq!(story.main.watches.closed.get(), 1);
    assert!(story.main.timers.next_deadline().is_none());
}

#[test]
fn a_detach_during_the_search_cancels_it() {
    let story = Story::new("a");
    let (answer, locating) = later();
    story.attach([locating]);
    story.main.settle();
    story.reader.detach(SESSION);
    answer.send(Some(FILE.to_owned())).unwrap();
    assert_eq!(story.settled(), [located()]);
    assert!(!story.is_attached());
}

#[test]
fn a_detach_while_the_end_is_looked_up_cancels_the_attach() {
    let story = Story::new("a");
    story.attach_to(story.hook([found(FILE)], false), |options| {
        options.start = ReadFrom::End
    });
    story.main.tasks.run_tasks();
    story.reader.detach(SESSION);
    story.main.settle();
    assert!(!story.is_attached());
    assert!(story.main.watches.paths.borrow().is_empty());
}

#[test]
fn a_cancelled_search_does_not_replace_the_attach_after_it() {
    let story = Story::new("a");
    let (answer, locating) = later();
    story.attach([locating]);
    story.reader.detach(SESSION);
    story.attach([found(FILE)]);
    story.main.settle();
    assert!(story.is_attached());
    answer.send(Some(FILE.to_owned())).unwrap();
    story.main.settle();
    assert!(story.is_attached());
    assert_eq!(*story.main.watches.paths.borrow(), [FILE]);
}

#[test]
fn a_cancelled_search_that_ends_late_leaves_the_next_one_pending() {
    let story = Story::new("a");
    let ((first, locating_first), (second, locating_second)) = (later(), later());
    story.attach([locating_first]);
    story.reader.detach(SESSION);
    story.attach([locating_second]);
    first.send(Some(FILE.to_owned())).unwrap();
    story.main.settle();
    assert_eq!(story.locates(), 2);
    story.attach([found(FILE)]);
    story.main.settle();
    assert_eq!(story.locates(), 0);
    second.send(Some(FILE.to_owned())).unwrap();
    story.main.settle();
    assert!(story.is_attached());
}

#[test]
fn a_file_is_looked_for_until_it_is_there() {
    let story = Story::new("a");
    let none = || -> Located { Box::pin(std::future::ready(Ok(None))) };
    story.attach_to(
        story.hook([none(), none(), found(FILE)], false),
        |options| {
            options.wait_for_file = Some(Box::new(|| true));
        },
    );
    for expected in [
        (0, 1, false),
        (999, 0, false),
        (1, 1, false),
        (999, 0, false),
        (1, 1, true),
    ] {
        story.main.advance(expected.0);
        assert_eq!((expected.0, story.locates(), story.is_attached()), expected);
    }
}

#[test]
fn the_search_ends_when_the_session_does() {
    let story = Story::new("a");
    let runs = Rc::new(Cell::new(true));
    let still_runs = runs.clone();
    story.attach_to(story.hook([], false), |options| {
        options.wait_for_file = Some(Box::new(move || still_runs.get()));
    });
    story.main.advance(3000);
    assert_eq!(story.locates(), 4);
    runs.set(false);
    // One look is still to come, and says that there is no file.
    story.main.advance(2000);
    assert_eq!(story.locates(), 1);
    assert!(story.main.timers.next_deadline().is_none());
}

#[test]
fn a_detach_between_two_looks_ends_the_search() {
    let story = Story::new("a");
    story.attach_to(story.hook([], false), |options| {
        options.wait_for_file = Some(Box::new(|| true));
    });
    story.main.advance(500);
    story.reader.detach(SESSION);
    story.main.advance(5000);
    assert_eq!(story.locates(), 1);
}

#[test]
fn a_read_of_an_earlier_attachment_leaves_the_new_one_alone() {
    let story = Story::new("a");
    story.attach([found(FILE)]);
    story.settled();
    // The old attachment looks at the file, and its answer comes after the new one is there.
    story.main.watches.fire_at(FILE);
    for _ in 0..50 {
        story.main.tick_without_disk();
    }
    story.main.disk.remove_file(FILE).unwrap();
    assert!(story.main.tasks.run_job_only());
    story.main.disk.append(FILE, "a");
    story.reader.detach(SESSION);
    story.attach([found(FILE)]);
    let told = story.settled();
    assert!(story.is_attached());
    assert!(!told.iter().any(Value::is_string), "{told:?}");
}

/// Tells of a change, and lets the debounce pass without any work of the disk.
fn change_without_disk(story: &Story) {
    story.main.watches.fire_at(FILE);
    for _ in 0..50 {
        story.main.tick_without_disk();
    }
}

/// Two reads side by side would both start at the old end of the file.
#[test]
fn a_change_during_a_read_waits_for_its_end() {
    let story = Story::new("a");
    story.attach([found(FILE)]);
    story.settled();
    story.main.disk.append(FILE, "b");
    let told = story.during(|| {
        change_without_disk(&story);
        change_without_disk(&story);
        story.main.settle();
    });
    assert_eq!(told, [json!(["parse", 2, "b", "Append"])]);
}

#[test]
fn a_read_that_ends_after_the_detach_is_dropped() {
    let story = Story::new("a");
    story.attach([found(FILE)]);
    story.settled();
    story.main.disk.append(FILE, "b");
    let told = story.during(|| {
        change_without_disk(&story);
        // The size, and the text, which this thread has not seen yet.
        assert!(story.main.tasks.run_job() && story.main.tasks.run_job_only());
        story.reader.detach(SESSION);
        story.main.settle();
    });
    assert!(told.is_empty(), "{told:?}");
}

#[test]
fn a_search_that_fails_is_reported_when_the_app_is_at_fault() {
    for (name, reported) in [("TypeError", true), ("Error", false)] {
        let story = Story::new("a");
        let failure = Caught::named(name, "no luck");
        story.attach([Box::pin(std::future::ready(Err(failure))) as Located]);
        let mut expected = vec![located()];
        if reported {
            expected.push(json!("report history_locate TypeError"));
        }
        expected.push(json!(format!(
            "[session-history] locate threw for session=session-: {name}: no luck"
        )));
        assert_eq!(story.settled(), expected);
        assert!(!story.is_attached());
    }
}

#[test]
fn a_text_that_cannot_be_parsed_is_reported_and_the_reads_go_on() {
    let story = Story::new("breaks\n");
    story.attach([found(FILE)]);
    assert_eq!(
        story.settled()[2..],
        [
            json!(["parse", 1, "breaks\n", "Append"]),
            json!("report history_parse TypeError"),
            json!(
                "[session-history] processChange failed for session=session-: TypeError: cannot read it"
            ),
        ]
    );
    story.main.disk.append(FILE, "b");
    assert_eq!(
        story.after_change(),
        [
            json!(["parse", 2, "b", "Append"]),
            json!(["first telemetry", SESSION])
        ]
    );
}

#[test]
fn a_read_that_a_detach_overtakes_after_the_size_tells_nothing() {
    let story = Story::new("a");
    story.attach([found(FILE)]);
    story.settled();
    story.main.disk.append(FILE, "b\n");
    story.main.watches.fire_at(FILE);
    // The debounce ends, and no work for the files gets done meanwhile.
    for _ in 0..100 {
        story.main.tick_without_disk();
    }
    // The size was asked for, and this thread has not seen the answer.
    assert!(story.main.tasks.run_job_only());
    story.reader.detach(SESSION);
    assert!(story.during(|| story.main.settle()).is_empty());
}

/// The app is replaced while an agent works. The line that was half written goes to the next one as a whole.
#[test]
fn another_app_goes_on_after_the_last_whole_line() {
    let story = Story::new("a\nhalf");
    assert_eq!(story.reader.hand_over(SESSION), None, "it is not read");
    story.attach([found(FILE)]);
    story.settled();
    assert_eq!(story.reader.hand_over(SESSION), Some(2));

    let next = Story::new("a\nhalf a line\n");
    next.attach_to(next.hook([found(FILE)], false), |options| {
        options.start = ReadFrom::At(2);
    });
    let told = next.settled();
    let parsed = json!(["parse", 1, "half a line\n", "Append"]);
    assert!(told.contains(&parsed), "{told:?}");
}

#[test]
fn a_long_line_is_looked_back_over_to_its_start() {
    let long = "x".repeat(usize::try_from(LINE_LOOK_BACK).unwrap() + 10);
    for (text, expected) in [(format!("a\n{long}"), 2), (long, 0)] {
        let story = Story::new(&text);
        story.attach([found(FILE)]);
        story.settled();
        assert_eq!(story.reader.hand_over(SESSION), Some(expected));
    }
}
