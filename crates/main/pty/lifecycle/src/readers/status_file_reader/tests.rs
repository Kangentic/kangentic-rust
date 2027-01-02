//! The cases of the original's `status-file-reader.test.ts`, and those for this reader in
//! `error-reporting-pty-behavior.test.ts`. Its consumers cannot throw here, so the cases where one does are
//! left out.

use std::io::ErrorKind;
use std::path::Path;

use kangentic_activity_tracking::TraceFiles;
use kangentic_agent_common::files::Files;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use serde_json::{Value, json};

use super::*;
use crate::testing::log::StoryLog;
use crate::testing::main_thread::FakeMain;
use crate::testing::reports::session_manager_reporter;
use crate::testing::wsl_hooks::wsl_hooks;

const SESSION: &str = "session-1-long";
const STATUS: &str = "/project/sessions/one/status.json";
const EVENTS: &str = "/project/sessions/one/events.jsonl";
const FOLDER: &str = "/project/sessions/one";

struct NoTraces;

impl TraceFiles for NoTraces {
    fn append_with_rotation(&self, _: &Path, _: String, _: u64) {}
    fn reset_rotation(&self, _: &Path) {}
    fn delete(&self, _: &Path) {}
}

/// Reads made-up files whose text says what it holds.
struct Hook(StoryLog);

fn defect() -> Caught {
    Caught::named("TypeError", "cannot read it")
}

fn event(detail: &str) -> SessionEvent {
    serde_json::from_value(json!({ "ts": 1, "type": "prompt", "detail": detail })).unwrap()
}

impl StatusFileHook for Hook {
    fn parse_status(&self, raw: &str) -> Result<Option<SessionUsage>, Caught> {
        if raw.contains("usage breaks") {
            return Err(defect());
        }
        let usage = json!({
            "contextWindow": {
                "usedPercentage": 1, "usedTokens": 1, "cacheTokens": 0, "totalInputTokens": 1,
                "totalOutputTokens": 1, "contextWindowSize": 200_000,
            },
            "cost": { "totalCostUsd": 0, "totalDurationMs": 0 },
            "model": { "id": raw, "displayName": raw },
        });
        Ok(raw
            .contains("usage")
            .then(|| serde_json::from_value(usage).unwrap()))
    }

    fn parse_event(&self, line: &str) -> Result<Option<SessionEvent>, Caught> {
        match line {
            "breaks" => Err(defect()),
            "unknown" => Ok(None),
            line => Ok(Some(event(line))),
        }
    }

    fn parse_status_events(
        &self,
        raw: &str,
        previous_raw: Option<&str>,
        now_ms: f64,
    ) -> Result<Option<Vec<SessionEvent>>, Caught> {
        assert!(now_ms >= 1_700_000_000_000.0);
        self.0.push(json!(["asked", raw, previous_raw]));
        match raw {
            "torn" => Ok(None),
            raw if raw.contains("events break") => Err(defect()),
            raw if raw.contains("opens") => Ok(Some(vec![event(raw)])),
            _ => Ok(Some(Vec::new())),
        }
    }
}

struct Host(StoryLog);

impl StatusFileHost for Host {
    fn on_usage_parsed(&self, session_id: &str, usage: SessionUsage) {
        assert_eq!(session_id, SESSION);
        self.0.push(json!(["usage", usage.model.id]));
    }

    fn on_events_parsed(&self, session_id: &str, raw_lines: &[String], events: Vec<SessionEvent>) {
        assert_eq!(session_id, SESSION);
        let events: Vec<_> = events.into_iter().map(|event| event.detail).collect();
        self.0.push(json!(["events", raw_lines, events]));
    }

    fn on_first_status(&self, session_id: &str) {
        self.0.push(json!(["first status", session_id]));
    }
}

struct Story {
    main: FakeMain,
    log: StoryLog,
    reader: Rc<StatusFileReader>,
}

impl Story {
    fn new(files: &[(&str, &str)]) -> Self {
        let (main, log) = (FakeMain::with_files(files), StoryLog::default());
        let clock = Rc::new(kangentic_activity_tracking::SystemClock::default());
        let reader = StatusFileReader::new(
            main.main(),
            Rc::new(Host(log.clone())),
            Rc::new(TraceRecorder::new(clock, Rc::new(NoTraces), false)),
            session_manager_reporter(&log),
            wsl_hooks(&main, &log),
        );
        Self { main, log, reader }
    }

    fn attach_with(&self, change: impl FnOnce(&mut StatusFileAttach<'_>)) {
        let mut options = StatusFileAttach {
            session_id: SESSION,
            status_output_path: Some(STATUS),
            events_output_path: Some(EVENTS),
            events_from: ReadFrom::Beginning,
            last_status: None,
            hook: Some(Rc::new(Hook(self.log.clone()))),
            wsl_hook_session_directory: None,
        };
        change(&mut options);
        self.reader.attach(options);
    }

    /// Both files are empty, as they are after a spawn's reset, and the first read of them is done.
    fn attached() -> Self {
        let story = Self::new(&[(STATUS, ""), (EVENTS, "")]);
        story.attach_with(|_| {});
        story.main.settle();
        assert!(story.log.take().is_empty());
        story
    }

    fn write(&self, path: &str, text: &str) {
        self.main.disk.write(path, text.as_bytes()).unwrap();
    }

    /// Everything that was told and logged while `body` ran.
    fn during(&self, body: impl FnOnce()) -> Vec<Value> {
        self.log.with_warnings(body);
        self.log.take()
    }

    fn after_status(&self, text: &str) -> Vec<Value> {
        self.write(STATUS, text);
        self.during(|| {
            self.main.watches.fire_at(STATUS);
            self.main.advance(100);
        })
    }

    fn after_events(&self, text: &str) -> Vec<Value> {
        self.main.disk.append(EVENTS, text);
        self.during(|| {
            self.main.watches.fire_at(EVENTS);
            self.main.advance(50);
        })
    }

    fn after_flush(&self) -> Vec<Value> {
        self.during(|| self.reader.flush_pending_events(SESSION))
    }
}

fn reset(main: &FakeMain, status: Option<&str>, events: Option<&str>) {
    let (thread, status, events) = (
        main.main(),
        status.map(str::to_owned),
        events.map(str::to_owned),
    );
    main.main().spawn(async move {
        reset_status_files(&thread, status.as_deref(), events.as_deref()).await
    });
    main.settle();
}

#[test]
fn a_reset_empties_both_files_and_creates_one() {
    let main = FakeMain::with_files(&[(STATUS, "stale")]);
    reset(&main, Some(STATUS), Some(EVENTS));
    let texts = main.disk.texts();
    assert_eq!((texts[STATUS].as_str(), texts[EVENTS].as_str()), ("", ""));
}

#[test]
fn a_reset_skips_a_file_it_cannot_write() {
    let main = FakeMain::with_files(&[(EVENTS, "old")]);
    main.disk.set_broken(STATUS, Some(ErrorKind::NotFound));
    reset(&main, Some(STATUS), Some(EVENTS));
    assert_eq!(
        main.disk.texts(),
        [(EVENTS.to_owned(), String::new())].into()
    );
    main.disk.append(EVENTS, "new");
    reset(&main, Some(""), None);
    assert_eq!(main.disk.texts()[EVENTS], "new");
}

/// The lag report names these when they hold the loop.
#[test]
fn both_reads_are_timed_by_name() {
    let monitor = LagMonitor::global();
    monitor.relay_slow_sync_spans(Some(Arc::new(|_, _| {})));
    let story = Story::attached();
    story.after_status("usage");
    story.after_events("one\n");
    let timed = monitor.sync_work_by_label();
    for label in ["status-file:status", "status-file:events"] {
        assert!(timed.contains_key(label), "{label}");
    }
}

#[test]
fn an_attach_writes_nothing_and_reads_what_is_there() {
    let story = Story::new(&[(STATUS, "early usage"), (EVENTS, "early\n")]);
    story.attach_with(|_| {});
    let told = story.during(|| story.main.settle());
    let usage = [
        json!(["usage", "early usage"]),
        json!(["first status", SESSION]),
        json!(["asked", "early usage", null]),
    ];
    assert_eq!(told, usage);
    assert_eq!(
        story.after_flush(),
        [json!(["events", ["early"], ["early"]])]
    );
    assert_eq!(story.main.disk.texts()[STATUS], "early usage");
}

#[test]
fn a_detach_deletes_the_files_and_one_without_cleanup_keeps_them() {
    let story = Story::attached();
    story.reader.detach_without_cleanup(SESSION);
    assert!(!story.reader.is_attached(SESSION));
    assert_eq!(story.main.disk.texts().len(), 2);
    assert_eq!(story.main.watches.closed.get(), 2);
    story.attach_with(|_| {});
    story.reader.detach(SESSION);
    story.reader.detach(SESSION);
    assert!(!story.reader.is_attached(SESSION));
    assert!(story.main.disk.texts().is_empty());
    assert_eq!(story.main.watches.closed.get(), 4);
    assert!(story.during(|| story.main.advance(3000)).is_empty());
}

#[test]
fn a_second_attach_does_nothing() {
    let story = Story::attached();
    story.attach_with(|_| {});
    assert_eq!(*story.main.watches.paths.borrow(), [STATUS, EVENTS]);
}

#[test]
fn an_attach_without_files_does_nothing() {
    let story = Story::new(&[]);
    story.attach_with(|options| {
        options.status_output_path = None;
        options.events_output_path = Some("");
    });
    assert!(!story.reader.is_attached(SESSION));
}

#[test]
fn each_status_write_is_read_against_the_one_before_it() {
    let story = Story::attached();
    assert_eq!(
        story.after_status("usage 1"),
        [
            json!(["usage", "usage 1"]),
            json!(["first status", SESSION]),
            json!(["asked", "usage 1", null]),
        ]
    );
    assert_eq!(
        story.after_status("usage 2 opens"),
        [
            json!(["usage", "usage 2 opens"]),
            json!(["asked", "usage 2 opens", "usage 1"]),
            json!(["events", [], ["usage 2 opens"]]),
        ]
    );
    // One without a usage has its events all the same.
    assert_eq!(
        story.after_status("opens"),
        [
            json!(["asked", "opens", "usage 2 opens"]),
            json!(["events", [], ["opens"]])
        ]
    );
}

#[test]
fn a_status_that_cannot_be_read_is_not_what_the_next_is_compared_with() {
    let story = Story::attached();
    assert_eq!(story.after_status("a"), [json!(["asked", "a", null])]);
    assert_eq!(story.after_status("torn"), [json!(["asked", "torn", "a"])]);
    assert!(story.after_status("  \n\u{feff}").is_empty());
    assert_eq!(
        story.after_status("events break 1"),
        [
            json!(["asked", "events break 1", "a"]),
            json!("report status_parse TypeError"),
            json!(
                "[status-file-reader] Status events for session-1-long could not be read TypeError: cannot read it"
            ),
        ]
    );
    // It is reported and logged once.
    assert_eq!(
        story.after_status("events break 2"),
        [json!(["asked", "events break 2", "a"])]
    );
    assert_eq!(story.after_status("b"), [json!(["asked", "b", "a"])]);
}

#[test]
fn a_usage_that_cannot_be_read_is_reported_and_its_events_are_still_read() {
    let story = Story::attached();
    assert_eq!(
        story.after_status("usage breaks opens"),
        [
            json!("report status_usage_dispatch TypeError"),
            json!(["asked", "usage breaks opens", null]),
            json!(["events", [], ["usage breaks opens"]]),
        ]
    );
    assert!(!story.reader.has_received_status(SESSION));
}

#[test]
fn a_status_file_that_is_not_there_says_nothing() {
    let story = Story::new(&[]);
    story.attach_with(|options| options.events_output_path = None);
    assert!(story.during(|| story.main.settle()).is_empty());
}

#[test]
fn the_first_status_counts_for_one_attachment() {
    let story = Story::attached();
    assert!(!story.reader.has_received_status(SESSION));
    story.after_status("usage");
    assert!(story.reader.has_received_status(SESSION));
    story.reader.detach(SESSION);
    assert!(!story.reader.has_received_status(SESSION));
    story.attach_with(|_| {});
    assert!(!story.reader.has_received_status(SESSION));
}

#[test]
fn a_status_read_that_lands_after_a_later_one_started_is_dropped() {
    let story = Story::new(&[(STATUS, "usage old")]);
    story.attach_with(|options| options.events_output_path = None);
    // The attach's own read has the old text, and waits for its turn on this thread.
    story.reader.on_status_change(SESSION);
    assert!(
        story
            .during(|| assert!(story.main.tasks.run_job()))
            .is_empty()
    );
    story.write(STATUS, "usage new");
    let told = story.during(|| story.main.settle());
    assert_eq!(told[0], json!(["usage", "usage new"]));
    assert_eq!(told.len(), 3);
}

#[test]
fn a_status_read_of_an_earlier_attachment_is_dropped() {
    let story = Story::new(&[(STATUS, "usage old")]);
    story.attach_with(|options| options.events_output_path = None);
    story.reader.detach_without_cleanup(SESSION);
    story.attach_with(|options| {
        options.status_output_path = None;
        options.events_output_path = Some(EVENTS);
    });
    assert!(story.during(|| story.main.settle()).is_empty());
}

#[test]
fn an_events_read_of_an_earlier_attachment_is_dropped() {
    // The read under way has the file's size, or has its text.
    for jobs_done in 1..=2 {
        let story = Story::attached();
        story.main.disk.append(EVENTS, "one\n");
        story.reader.on_events_change(SESSION);
        for _ in 0..jobs_done {
            story.main.tasks.run_tasks();
            assert!(story.main.tasks.run_job_only());
        }
        story.reader.detach_without_cleanup(SESSION);
        story.attach_with(|options| options.status_output_path = None);
        assert!(
            story.during(|| story.main.settle()).is_empty(),
            "{jobs_done}"
        );
        assert_eq!(story.after_flush(), [json!(["events", ["one"], ["one"]])]);
    }
}

#[test]
fn only_what_was_appended_is_read() {
    let story = Story::attached();
    assert_eq!(
        story.after_events("one\r\nunknown\n\ntwo\n"),
        [json!(["events", ["one", "unknown", "two"], ["one", "two"]])]
    );
    assert_eq!(
        story.after_events("three\n"),
        [json!(["events", ["three"], ["three"]])]
    );
    assert!(story.after_events("").is_empty());
    assert!(story.after_events("\n\r\n").is_empty());
    assert!(story.after_flush().is_empty());
    story.main.disk.append(EVENTS, "four\n");
    assert_eq!(story.after_flush(), [json!(["events", ["four"], ["four"]])]);
    assert!(story.after_flush().is_empty());
}

/// More lines come while others are read, and each one arrives once and in its order.
#[test]
fn lines_that_come_while_others_are_read_all_arrive_once() {
    // The read under way has done nothing, has the file's size, or has its text.
    for jobs_done in 0..=2 {
        let story = Story::attached();
        let told = story.during(|| {
            story.main.disk.append(EVENTS, "one\n");
            story.reader.on_events_change(SESSION);
            story.main.tasks.run_tasks();
            for _ in 0..jobs_done {
                story.main.tasks.run_tasks();
                assert!(story.main.tasks.run_job_only());
            }
            story.main.disk.append(EVENTS, "two\n");
            story.reader.on_events_change(SESSION);
            story.main.settle();
        });
        let lines: Vec<&Value> = told
            .iter()
            .flat_map(|entry| entry[1].as_array().unwrap())
            .collect();
        assert_eq!(lines, [&json!("one"), &json!("two")], "{jobs_done}");
    }
}

#[test]
fn an_agent_taken_back_is_read_from_the_end() {
    let story = Story::new(&[(EVENTS, "handled before\n")]);
    story.attach_with(|options| {
        options.status_output_path = None;
        options.events_from = ReadFrom::End;
    });
    assert!(story.after_flush().is_empty());
    assert_eq!(
        story.after_events("new\n"),
        [json!(["events", ["new"], ["new"]])]
    );
}

#[test]
fn a_file_that_shrank_is_read_from_its_start() {
    let story = Story::attached();
    story.after_events("one\ntwo\n");
    story.write(EVENTS, "new\n");
    assert_eq!(
        story.after_events(""),
        [
            json!(
                "[status-file] /project/sessions/one/events.jsonl shrank from 8 to 4 bytes for session=session- - resetting cursor"
            ),
            json!(["events", ["new"], ["new"]]),
        ]
    );
    story.write(EVENTS, "x\n");
    // The read at the exit does the same without a word.
    assert_eq!(story.after_flush(), [json!(["events", ["x"], ["x"]])]);
}

#[test]
fn an_agent_without_a_hook_has_its_lines_passed_on() {
    let story = Story::new(&[(STATUS, "usage"), (EVENTS, "")]);
    story.attach_with(|options| options.hook = None);
    assert_eq!(*story.main.watches.paths.borrow(), [EVENTS]);
    assert_eq!(
        story.after_events("raw\n"),
        [json!(["events", ["raw"], []])]
    );
}

#[test]
fn a_line_that_cannot_be_read_is_reported_and_drops_what_was_read_with_it() {
    let story = Story::attached();
    assert_eq!(
        story.after_events("one\nbreaks\n"),
        [
            json!("report events_dispatch TypeError"),
            json!(
                "[status-file-reader] Events for session- failed to dispatch TypeError: cannot read it"
            ),
        ]
    );
    story.main.disk.append(EVENTS, "breaks\n");
    assert_eq!(
        story.after_flush(),
        [
            json!("report events_flush TypeError"),
            json!(
                "[status-file-reader] Events for session- failed to dispatch at exit TypeError: cannot read it"
            ),
        ]
    );
    assert_eq!(
        story.after_events("two\n"),
        [json!(["events", ["two"], ["two"]])]
    );
}

#[test]
fn a_missing_events_file_says_nothing_at_the_exit() {
    let story = Story::new(&[]);
    story.attach_with(|options| options.status_output_path = None);
    assert!(story.after_flush().is_empty());
}

#[test]
fn the_read_at_the_exit_takes_the_place_of_the_one_under_way() {
    // The read under way has done nothing, has the file's size, or has its text.
    for jobs_done in 0..=2 {
        let story = Story::attached();
        story.main.disk.append(EVENTS, "one\ntwo\n");
        story.reader.on_events_change(SESSION);
        story.main.tasks.run_tasks();
        for _ in 0..jobs_done {
            // The last job's answer is there, and this thread has not seen it yet.
            story.main.tasks.run_tasks();
            assert!(story.main.tasks.run_job_only());
        }
        story.main.disk.append(EVENTS, "three\n");
        let lines = json!(["one", "two", "three"]);
        assert_eq!(
            story.after_flush(),
            [json!(["events", lines, lines])],
            "{jobs_done}"
        );
        assert!(
            story.during(|| story.main.settle()).is_empty(),
            "{jobs_done}"
        );
        assert_eq!(
            story.after_events("four\n"),
            [json!(["events", ["four"], ["four"]])]
        );
    }
}

#[test]
fn a_poll_finds_lines_the_watch_did_not_tell() {
    let story = Story::attached();
    story.main.disk.append(EVENTS, "one\n");
    assert_eq!(
        story.during(|| story.main.advance(1050)),
        [json!(["events", ["one"], ["one"]])]
    );
}

#[test]
fn a_poll_finds_a_status_the_watch_did_not_tell() {
    let story = Story::attached();
    story.write(STATUS, "usage");
    let written_at = story.main.now_ms() + 500.0;
    story.main.disk.set_modified_ms(STATUS, written_at);
    assert_eq!(
        story.during(|| story.main.advance(1200)),
        [
            json!(["usage", "usage"]),
            json!(["first status", SESSION]),
            json!(["asked", "usage", null]),
        ]
    );
}

#[test]
fn a_poll_makes_a_folder_that_vanished_again() {
    let story = Story::attached();
    story.after_events("one\ntwo\n");
    story.main.disk.remove_tree(FOLDER).unwrap();
    assert!(story.after_flush().is_empty());
    assert_eq!(
        story.during(|| story.main.advance(3000)),
        [json!(
            "[status-file] recreated vanished session dir for session=session- - activity feed self-healing"
        )]
    );
    assert!(story.main.disk.exists(FOLDER));
    // The agent's hooks write again, and the new file is read from its start.
    // It is longer than the old one, so its size alone does not say that it is new.
    story.write(EVENTS, "back again\n");
    assert_eq!(
        story.after_flush(),
        [json!(["events", ["back again"], ["back again"]])]
    );
}

#[test]
fn a_folder_that_cannot_be_made_is_logged_at_each_poll() {
    let story = Story::attached();
    story.main.disk.remove_tree(FOLDER).unwrap();
    story
        .main
        .disk
        .set_broken(FOLDER, Some(ErrorKind::PermissionDenied));
    assert_eq!(
        story.during(|| story.main.advance(1000)),
        [json!(
            "[status-file] failed to recreate session dir for session=session-: permission denied"
        )]
    );
}

#[test]
fn a_folder_that_is_there_is_left_alone() {
    let story = Story::attached();
    assert!(!story.reader.repair_missing_events_folder(SESSION));
    assert!(!story.reader.repair_missing_events_folder("never attached"));
}

#[test]
fn ending_every_read_keeps_the_files() {
    let story = Story::attached();
    story.reader.dispose_all();
    assert!(!story.reader.is_attached(SESSION));
    assert_eq!(story.main.watches.closed.get(), 2);
    assert_eq!(story.main.disk.texts().len(), 2);
    assert!(story.main.timers.next_deadline().is_none());
}

/// The inbox and the signal of a CLI in a WSL distro, whose hooks publish files.
fn attached_in_wsl(is_in_wsl: bool) -> Story {
    let story = Story::new(&[(EVENTS, ""), ("/project/sessions/one/wsl-hooks/signal", "")]);
    story.attach_with(|options| {
        options.status_output_path = None;
        options.wsl_hook_session_directory = is_in_wsl.then_some(FOLDER);
    });
    story.main.settle();
    story.write(
        "/project/sessions/one/wsl-hooks/inbox/1767225600123456789-1.rec",
        "K1\nprompt\n\n{}",
    );
    story
}

const PUBLISHED_LINE: &str = r#"{"ts":1767225600123,"type":"prompt"}"#;

#[test]
fn a_hook_in_a_distro_reaches_the_events_file() {
    let story = attached_in_wsl(true);
    let told = story.during(|| {
        story
            .main
            .watches
            .fire_at("\\project\\sessions\\one\\wsl-hooks\\signal");
        story.main.advance(1);
    });
    assert_eq!(
        told,
        [
            json!(["event", "prompt", [], "{}", 1_767_225_600_123_i64]),
            json!(["events", [PUBLISHED_LINE], [PUBLISHED_LINE]]),
        ]
    );
}

#[test]
fn a_flush_takes_in_what_a_distro_published() {
    let story = attached_in_wsl(true);
    let told = story.after_flush();
    assert_eq!(
        told.last(),
        Some(&json!(["events", [PUBLISHED_LINE], [PUBLISHED_LINE]]))
    );
}

#[test]
fn no_inbox_is_read_for_a_cli_on_this_computer_or_after_a_detach() {
    let story = attached_in_wsl(false);
    assert!(story.after_flush().is_empty());
    assert!(story.during(|| story.main.advance(1000)).is_empty());

    let story = attached_in_wsl(true);
    story.reader.detach_without_cleanup(SESSION);
    assert!(story.during(|| story.main.advance(1000)).is_empty());
    assert_eq!(story.main.disk.texts()[EVENTS], "");
}

#[test]
fn a_read_that_fails_loses_no_line() {
    let story = Story::attached();
    story.main.disk.append(EVENTS, "one\n");
    // The file is there and cannot be read.
    story.main.disk.set_unreadable(EVENTS, true);
    assert!(story.after_events("").is_empty());
    assert!(story.after_flush().is_empty());
    story.main.disk.set_unreadable(EVENTS, false);
    // Nothing is known of the file.
    story
        .main
        .disk
        .set_broken(EVENTS, Some(ErrorKind::PermissionDenied));
    let told = story.during(|| {
        story.reader.on_events_change(SESSION);
        story.main.settle();
    });
    assert!(told.is_empty(), "{told:?}");
    story.main.disk.set_broken(EVENTS, None);
    assert_eq!(story.after_flush(), [json!(["events", ["one"], ["one"]])]);
}

/// A watch can tell of a change after its attachment has gone.
#[test]
fn a_change_for_a_file_that_is_not_read_does_nothing() {
    let story = Story::new(&[(STATUS, ""), (EVENTS, "one\n")]);
    story.attach_with(|options| options.events_output_path = None);
    story.main.settle();
    story.log.take();
    let told = story.during(|| {
        for session in [SESSION, "never attached"] {
            story.reader.on_events_change(session);
            story.reader.flush_pending_events(session);
        }
        story.reader.on_status_change("never attached");
        assert!(!story.reader.repair_missing_events_folder(SESSION));
        story.main.settle();
    });
    assert!(told.is_empty(), "{told:?}");
}

#[test]
fn a_read_that_was_asked_for_before_a_detach_tells_nothing() {
    let story = Story::attached();
    story.main.disk.append(EVENTS, "one\n");
    story.reader.on_events_change(SESSION);
    story.reader.detach_without_cleanup(SESSION);
    assert!(story.during(|| story.main.settle()).is_empty());
}

/// The app is replaced while an agent works, and the next one goes on at this place.
#[test]
fn another_app_goes_on_after_the_last_whole_line() {
    let story = Story::attached();
    story.after_status("usage");
    story.main.disk.append(EVENTS, "one\ntw");
    let mut position = None;
    let told = story.during(|| position = story.reader.hand_over(SESSION));
    assert_eq!(told, [json!(["events", ["one"], ["one"]])]);
    let position = position.unwrap();
    let expected = StatusFilePosition {
        events_read: 4,
        last_status: Some("usage".to_owned()),
        has_received_status: true,
    };
    assert_eq!(position, expected);
    assert_eq!(
        story.reader.status_output_path(SESSION).as_deref(),
        Some(STATUS)
    );

    // No watch tells of what was written between the two apps.
    let next = Story::new(&[(STATUS, "usage opens"), (EVENTS, "one\ntwo\nthree\n")]);
    next.attach_with(|options| {
        options.events_from = ReadFrom::At(position.events_read);
        options.last_status = position.last_status;
    });
    let told = next.during(|| next.main.settle());
    let asked = json!(["asked", "usage opens", "usage"]);
    assert!(told.contains(&asked), "{told:?}");
    let lines = json!(["events", ["two", "three"], ["two", "three"]]);
    assert!(told.contains(&lines), "{told:?}");
    assert!(next.after_flush().is_empty());
}

#[test]
fn a_session_that_is_not_read_has_no_place_to_go_on_at() {
    let story = Story::new(&[]);
    assert_eq!(story.reader.hand_over(SESSION), None);
    assert_eq!(story.reader.status_output_path(SESSION), None);
}

#[test]
fn a_line_without_an_end_is_all_left_to_the_next_app() {
    let story = Story::attached();
    story.main.disk.append(EVENTS, "half a li");
    let mut position = None;
    let told = story.during(|| position = story.reader.hand_over(SESSION));
    assert!(told.is_empty());
    assert_eq!(position.unwrap().events_read, 0);
}
