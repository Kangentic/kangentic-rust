use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;

use kangentic_agent_common::files::Files;
use kangentic_port_fixtures::load;
use serde::Deserialize;
use serde_json::json;

use super::*;
use crate::readers::file_watcher::WatchEvent;
use crate::testing::log::StoryLog;
use crate::testing::main_thread::FakeMain;
use crate::testing::reports::session_manager_reporter;
use crate::testing::steps;
use crate::testing::wsl_hooks::{WaitingPosts, wsl_hooks_with};

const SESSION: &str = "/project/sessions/one";
const EVENTS: &str = "/project/sessions/one/events.jsonl";
const SIGNAL: &str = "/project/sessions/one/wsl-hooks/signal";

/// A path counts from the session's folder.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Step {
    Start,
    Close,
    Drain,
    Signal,
    Wait(u64),
    Publish(String, String),
    Delete(String),
    Answer(String),
    Break(String, Option<String>),
}

struct Story {
    main: FakeMain,
    log: StoryLog,
    posts: Rc<WaitingPosts>,
    inbox: Rc<WslHookInbox>,
    broken: RefCell<BTreeSet<String>>,
}

impl Story {
    fn new() -> Self {
        let (main, log) = (
            FakeMain::with_files(&[(EVENTS, ""), (SIGNAL, "")]),
            StoryLog::default(),
        );
        let posts = WaitingPosts::new(&log);
        let appended = log.clone();
        let options = WslHookInboxOptions {
            session_directory: SESSION.to_owned(),
            events_output_path: EVENTS.to_owned(),
            on_appended: Box::new(move || appended.push(json!(["appended"]))),
        };
        let hooks = wsl_hooks_with(&main, &log, posts.clone());
        let inbox = WslHookInbox::new(main.main(), hooks, session_manager_reporter(&log), options);
        Self {
            main,
            log,
            posts,
            inbox,
            broken: RefCell::default(),
        }
    }

    fn publish(&self, file: &str, text: &str) {
        self.main
            .disk
            .write(&format!("{SESSION}/{file}"), text.as_bytes())
            .unwrap();
    }

    /// The files that can be read.
    fn texts(&self) -> BTreeMap<String, String> {
        let mut texts = self.main.disk.texts();
        texts.retain(|path, _| !self.broken.borrow().contains(path));
        texts
    }

    fn run(&self, step: Step) {
        match step {
            Step::Start => self.inbox.start(),
            Step::Close => self.inbox.close(),
            Step::Drain => self.inbox.drain_now(),
            Step::Signal => self.main.watches.fire(WatchEvent::Changed(None)),
            Step::Wait(milliseconds) => self.main.advance(milliseconds),
            Step::Publish(file, text) => self.publish(&file, &text),
            Step::Delete(file) => self
                .main
                .disk
                .remove_file(&format!("{SESSION}/{file}"))
                .unwrap(),
            Step::Answer(answer) => self.posts.answer_oldest(&answer),
            Step::Break(file, code) => {
                let path = format!("{SESSION}/{file}");
                let kind = code.map(|code| match code.as_str() {
                    "ENOENT" => ErrorKind::NotFound,
                    _ => ErrorKind::PermissionDenied,
                });
                self.main.disk.set_broken(&path, kind);
                match kind {
                    Some(_) => self.broken.borrow_mut().insert(path),
                    None => self.broken.borrow_mut().remove(&path),
                };
            }
        }
        self.main.settle();
    }
}

#[test]
fn an_inbox_does_what_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "wsl-hook-inbox") {
        let story = Story::new();
        let mut before = story.texts();
        let told = steps::<Step>(&case).into_iter().map(|step| {
            story.log.with_warnings(|| story.run(step));
            let after = story.texts();
            let paths: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
            let changed = paths
                .into_iter()
                .filter(|path| before.get(*path) != after.get(*path))
                .map(|path| json!([path[SESSION.len() + 1..], after.get(path)]));
            let files: Vec<Value> = changed.collect();
            before = after;
            json!({ "calls": story.log.take(), "files": files })
        });
        case.assert_returns(&told.collect::<Vec<_>>());
    }
}

#[test]
fn a_fixed_reply_is_the_one_of_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "wsl-fixed-reply") {
        case.assert_returns(&fixed_reply_of(&case.argument::<String>(0)));
    }
}

const REQUEST: &str = "wsl-hooks/requests/1767225600000000001-7.req";
const PUBLISHED: &str = "wsl-hooks/inbox/1767225600000000001-7.rec";

/// The original's case: the session ends while the decision is read.
#[test]
fn a_plan_is_not_approved_after_the_inbox_closed() {
    let story = Story::new();
    story.publish("plan-approval.json", r#"{"approve":true}"#);
    story.publish(REQUEST, "K1\nplan-approval\nspec\nplan");
    story.inbox.start();
    story.main.tasks.run_tasks();
    // The list of requests, the request, and the decision, whose answer this thread has not seen yet.
    assert!(story.main.tasks.run_job() && story.main.tasks.run_job());
    assert!(story.main.tasks.run_job_only());
    story.inbox.close();
    story.main.settle();
    assert!(story.log.take().is_empty());
    let texts = story.texts();
    assert_eq!(texts[EVENTS], "");
    assert!(!texts.keys().any(|path| path.contains("responses")));
}

/// At an exit the events are taken in while a drain has read them already.
#[test]
fn an_event_is_taken_in_once() {
    let story = Story::new();
    story.publish(PUBLISHED, "K1\nsession_end\n\n{}");
    story.inbox.start();
    story.main.tasks.run_tasks();
    assert!(story.main.tasks.run_job());
    assert!(story.main.tasks.run_job_only());
    story.inbox.drain_now();
    story.main.settle();
    assert_eq!(story.texts()[EVENTS].lines().count(), 1);
    let appended = story.log.take().into_iter();
    assert_eq!(
        appended
            .filter(|entry| *entry == json!(["appended"]))
            .count(),
        1
    );
}

#[test]
fn an_event_read_when_the_inbox_closes_is_left_there() {
    let story = Story::new();
    story.publish(PUBLISHED, "K1\nsession_end\n\n{}");
    story.inbox.start();
    story.main.tasks.run_tasks();
    assert!(story.main.tasks.run_job());
    assert!(story.main.tasks.run_job_only());
    story.inbox.close();
    story.main.settle();
    assert!(!story.log.take().contains(&json!(["appended"])));
    let texts = story.texts();
    assert_eq!(texts[EVENTS], "");
    assert!(texts.contains_key(&format!("{SESSION}/{PUBLISHED}")));
}

/// The removal tells the bridge that its call was taken. Without it the bridge gives up on the call, which
/// must not run then.
#[test]
fn a_call_that_cannot_be_taken_is_not_relayed() {
    let story = Story::new();
    let request = format!("{SESSION}/{REQUEST}");
    story.publish(REQUEST, "K1\nmcp\ntoken http://127.0.0.1:1/mcp/project\n{}");
    story.main.disk.set_kept(&request, true);
    story.inbox.start();
    story.main.settle();
    assert!(story.log.take().is_empty());
    assert!(story.texts().contains_key(&request));

    story.main.disk.set_kept(&request, false);
    story.inbox.schedule_drain();
    story.main.settle();
    assert_eq!(story.log.take()[0][0], "relay");
}

/// A change while a drain runs makes it run once more.
#[test]
fn a_file_published_during_a_drain_waits_for_no_poll() {
    let story = Story::new();
    story.inbox.start();
    story.main.tasks.run_tasks();
    assert!(story.main.tasks.run_job() && story.main.tasks.run_job_only());
    story.publish(PUBLISHED, "K1\nprompt\n\n{}");
    story.inbox.schedule_drain();
    story.main.settle();
    assert_eq!(story.texts()[EVENTS].lines().count(), 1);
}

fn was_reported(told: &[Value], stage: &str) -> bool {
    let start = format!("report {stage} ");
    told.iter()
        .any(|entry| entry.as_str().is_some_and(|text| text.starts_with(&start)))
}

#[test]
fn a_file_that_cannot_be_removed_is_reported() {
    for (file, content) in [
        (PUBLISHED, "K1\nsession_end\n\n{}"),
        (REQUEST, "K1\nplan-approval\nspec\nplan"),
    ] {
        let story = Story::new();
        story.publish(file, content);
        story.main.disk.set_kept(&format!("{SESSION}/{file}"), true);
        story.log.with_warnings(|| {
            story.inbox.start();
            story.main.settle();
        });
        let told = story.log.take();
        assert!(was_reported(&told, "wsl_hook_remove"), "{file}: {told:?}");
    }
}

#[test]
fn a_request_that_cannot_be_read_does_not_hold_up_the_next() {
    let story = Story::new();
    let first = "wsl-hooks/requests/1767225600000000000-7.req";
    story.publish(first, "K1\nplan-approval\nspec\nplan");
    story.publish(REQUEST, "K1\nplan-approval\nspec\nplan");
    let broken = format!("{SESSION}/{first}");
    story
        .main
        .disk
        .set_broken(&broken, Some(ErrorKind::PermissionDenied));
    story.inbox.start();
    story.main.settle();
    let texts = story.texts();
    assert!(
        texts.keys().any(|path| path.contains("responses")),
        "{texts:?}"
    );
    assert!(!texts.contains_key(&format!("{SESSION}/{REQUEST}")));
}

#[test]
fn a_call_under_way_is_not_relayed_again() {
    let story = Story::new();
    let call = "K1\nmcp\ntoken http://127.0.0.1:1/mcp/project\n{}";
    story.publish(REQUEST, call);
    story.inbox.start();
    story.main.settle();
    assert_eq!(story.log.take()[0][0], "relay");
    story.publish(REQUEST, call);
    story.inbox.schedule_drain();
    story.main.settle();
    assert!(story.log.take().is_empty());
    assert!(story.texts().contains_key(&format!("{SESSION}/{REQUEST}")));
}

#[test]
fn an_inbox_that_closed_takes_nothing_in() {
    let story = Story::new();
    story.inbox.start();
    story.main.settle();
    story.inbox.close();
    story.publish(PUBLISHED, "K1\nsession_end\n\n{}");
    story.inbox.schedule_drain();
    story.main.settle();
    assert_eq!(story.texts()[EVENTS], "");
}

/// The session ends between the list of requests and the first of them.
#[test]
fn a_request_is_left_when_the_inbox_closes_after_the_list_was_read() {
    let story = Story::new();
    story.publish(REQUEST, "K1\nplan-approval\nspec\nplan");
    story.inbox.start();
    story.main.tasks.run_tasks();
    // The requests are listed, and this thread has not seen the answer yet.
    assert!(story.main.tasks.run_job_only());
    story.inbox.close();
    story.main.settle();
    assert!(story.texts().contains_key(&format!("{SESSION}/{REQUEST}")));
}
