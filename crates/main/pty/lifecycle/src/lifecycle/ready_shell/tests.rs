use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_agent_common::shared::child_env::Environment;
use kangentic_remote_link::error::RemoteError;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::*;
use crate::testing::host::FakeHost;
use crate::testing::log::StoryLog;
use crate::testing::main_thread::FakeMain;
use crate::testing::pty::FakePty;

const GRID: Grid = Grid { cols: 80, rows: 24 };
const EXIT: PtyExit = PtyExit {
    exit_code: 0,
    signal: None,
};

fn params(session_id: &str, cwd: &str, grid: Grid) -> SpawnParams {
    SpawnParams {
        session_id: session_id.to_owned(),
        project_id: "p".to_owned(),
        agent_name: Some("agent".to_owned()),
        transient: true,
        file: "/bin/bash".to_owned(),
        args: vec!["--login".to_owned()],
        cwd: cwd.to_owned(),
        env: Environment::default(),
        grid,
        carryover_from_session_id: None,
        agent_session_id_known: true,
        exit_sequence: Vec::new(),
        task_id: "tag".to_owned(),
        host_id: None,
        quoted_session_ids: Vec::new(),
    }
}

struct Story {
    log: StoryLog,
    host: Rc<FakeHost>,
    main: FakeMain,
    ready: Rc<ReadyShells>,
}

impl Story {
    /// Each start of the host answers with the next terminal: 1, 2 and so on.
    fn new() -> Self {
        let log = StoryLog::default();
        let host = Rc::new(FakeHost::new(&log));
        host.starts.borrow_mut().extend([Ok(1), Ok(2), Ok(3)]);
        let main = FakeMain::new();
        let ready = ReadyShells::new(host.clone(), main.main());
        Self {
            log,
            host,
            main,
            ready,
        }
    }

    /// A story with a shell for `session` in `/repo`.
    fn with_shell() -> Self {
        let story = Self::new();
        story.ready.open(params("session", "/repo", GRID));
        story.main.settle();
        story.log.take();
        story
    }

    /// Starts a session, and answers with the number of its terminal once there is one.
    fn start(&self, params: SpawnParams) -> Rc<RefCell<Option<u64>>> {
        let started = Rc::new(RefCell::new(None));
        let (spawning, answer) = (self.ready.spawn(params), started.clone());
        self.main.main().spawn(async move {
            let pty = spawning.await.ok().unwrap();
            *answer.borrow_mut() = Some(pty.pty_id().0);
        });
        self.main.settle();
        started
    }

    /// The names of the calls since the last look.
    fn calls(&self) -> Vec<String> {
        let name = |entry: Value| match (&entry[0], &entry[1]["type"]) {
            (_, Value::String(command)) => command.clone(),
            (Value::String(call), _) => call.clone(),
            _ => entry.to_string(),
        };
        self.log.take().into_iter().map(name).collect()
    }
}

#[test]
fn a_start_gets_the_shell_that_was_opened_for_it() {
    let story = Story::with_shell();
    assert!(story.ready.is_ready("session"));

    let started = story.start(params("session", "/repo", GRID));
    assert_eq!(*started.borrow(), Some(1));
    assert_eq!(
        story.calls(),
        Vec::<String>::new(),
        "nothing was started or resized"
    );
    assert!(!story.ready.is_ready("session"));
    assert!(story.ready.was_taken_by("session"));
    assert!(!story.ready.was_taken_by("session"), "it is told once");

    story.main.advance(2 * 60_000);
    assert_eq!(
        story.calls(),
        Vec::<String>::new(),
        "a taken shell is not ended"
    );
}

/// The command is typed into the shell, so what it holds says nothing of the shell.
#[test]
fn a_shell_is_kept_when_only_the_ids_in_the_command_are_others() {
    let story = Story::with_shell();
    let naming_a_session = SpawnParams {
        quoted_session_ids: vec!["019d60ac-b67c-7a22-bcbb-af55c8295c38".to_owned()],
        ..params("session", "/repo", GRID)
    };
    let started = story.start(naming_a_session);
    assert_eq!(*started.borrow(), Some(1));
    assert_eq!(story.calls(), Vec::<String>::new());
}

#[test]
fn a_start_waits_for_a_shell_that_is_still_opening() {
    let story = Story::new();
    story.ready.open(params("session", "/repo", GRID));
    assert!(story.ready.is_ready("session"));
    let started = story.start(params("session", "/repo", GRID));
    assert_eq!(*started.borrow(), Some(1));
    assert_eq!(story.calls(), ["host.spawn", "host.onPtyExit"]);
}

#[test]
fn a_shell_gets_the_size_of_its_terminal() {
    let story = Story::with_shell();
    let wide = Grid {
        cols: 132,
        rows: 40,
    };
    let started = story.start(params("session", "/repo", wide));
    assert_eq!(*started.borrow(), Some(1));
    assert_eq!(
        story.log.take(),
        [
            json!(["host", { "type": "resizeBuffer", "sessionId": "session", "cols": 132, "rows": 40 }]),
            json!(["pty.resize", 1, 132, 40]),
        ]
    );
}

#[test]
fn a_start_that_needs_another_shell_waits_for_the_end_of_this_one() {
    let story = Story::with_shell();
    let started = story.start(params("session", "/other", GRID));
    assert_eq!(story.calls(), ["pty.kill"]);
    assert_eq!(*started.borrow(), None);

    story.host.exit(1, EXIT);
    story.main.settle();
    assert_eq!(*started.borrow(), Some(2));
    assert_eq!(story.calls(), ["removeSession", "host.spawn"]);
    assert!(!story.ready.was_taken_by("session"));
}

#[test]
fn a_shell_that_does_not_end_holds_a_start_for_two_seconds() {
    let story = Story::with_shell();
    let started = story.start(params("session", "/other", GRID));
    story.main.advance(1_999);
    assert_eq!(*started.borrow(), None);
    story.main.advance(1);
    assert_eq!(*started.borrow(), Some(2));
    story.calls();

    story.host.exit(1, EXIT);
    assert_eq!(
        story.calls(),
        Vec::<String>::new(),
        "the session belongs to the second terminal"
    );
}

#[test]
fn a_session_of_another_id_leaves_the_shell_alone() {
    let story = Story::with_shell();
    let started = story.start(params("task", "/repo", GRID));
    assert_eq!(*started.borrow(), Some(2));
    assert_eq!(story.calls(), ["host.spawn"]);
    assert!(story.ready.is_ready("session"));
}

#[test]
fn a_shell_that_nobody_takes_ends_after_a_minute() {
    let story = Story::with_shell();
    story.main.advance(59_999);
    assert!(story.ready.is_ready("session"));
    story.main.advance(1);
    assert!(!story.ready.is_ready("session"));
    assert_eq!(story.calls(), ["pty.kill"]);
    story.host.exit(1, EXIT);
    assert_eq!(story.calls(), ["removeSession"]);
}

#[test]
fn a_shell_that_ended_by_itself_is_not_given_away() {
    let story = Story::with_shell();
    story.host.exit(1, EXIT);
    assert!(!story.ready.is_ready("session"));
    assert_eq!(story.calls(), ["removeSession"]);
    let started = story.start(params("session", "/repo", GRID));
    assert_eq!(*started.borrow(), Some(2));
}

#[test]
fn a_shell_that_did_not_open_costs_a_start_nothing() {
    let story = Story::new();
    story.host.starts.borrow_mut().clear();
    let failure = SpawnFailure {
        error: RemoteError::new("no shell").into(),
        previous_scrollback: String::new(),
    };
    story.host.starts.borrow_mut().extend([Err(failure), Ok(7)]);
    story.ready.open(params("session", "/repo", GRID));
    story.main.settle();
    assert!(!story.ready.is_ready("session"));
    let started = story.start(params("session", "/repo", GRID));
    assert_eq!(*started.borrow(), Some(7));
}

#[test]
fn there_is_one_shell_at_most() {
    let story = Story::with_shell();
    story.ready.open(params("next", "/repo", GRID));
    story.main.settle();
    assert_eq!(story.calls(), ["pty.kill", "host.spawn", "host.onPtyExit"]);
    assert!(!story.ready.is_ready("session"));
    assert!(story.ready.is_ready("next"));
}

#[test]
fn a_project_takes_only_its_own_shell_with_it() {
    let story = Story::with_shell();
    drop(story.ready.end_of_project("another"));
    assert!(story.ready.is_ready("session"));
    drop(story.ready.end_of_project("p"));
    assert_eq!(story.calls(), ["pty.kill"]);
}

/// Windows moves no folder that a shell works in, so whoever moves it waits.
#[test]
fn the_end_of_a_projects_shells_is_told_when_they_are_gone() {
    let end = |story: &Story| {
        let is_over = Rc::new(Cell::new(false));
        let (ending, over) = (story.ready.end_of_project("p"), is_over.clone());
        story.main.main().spawn(async move {
            ending.await;
            over.set(true);
        });
        story.main.settle();
        is_over
    };
    for is_claimed in [false, true] {
        let story = Story::with_shell();
        if is_claimed {
            assert!(story.ready.claim("session"));
        }
        let is_over = end(&story);
        assert_eq!(story.calls(), ["pty.kill"]);
        assert!(!is_over.get());
        story.host.exit(1, EXIT);
        story.main.settle();
        assert!(is_over.get());
    }

    // One that does not end holds nobody for longer than it would hold a start.
    let story = Story::with_shell();
    let is_over = end(&story);
    story.main.advance(1_999);
    assert!(!is_over.get());
    story.main.advance(1);
    assert!(is_over.get());
}

/// A start has files to write before it asks for the shell, and the window may give the next hint meanwhile.
#[test]
fn a_hint_for_the_next_terminal_leaves_a_claimed_shell_alone() {
    let story = Story::with_shell();
    assert!(story.ready.claim("session"));
    assert!(
        !story.ready.is_ready("session"),
        "the next hint opens another"
    );
    assert!(story.ready.is_claimed("session"));
    story.ready.open(params("next", "/repo", GRID));
    story.main.settle();
    assert_eq!(story.calls(), ["host.spawn", "host.onPtyExit"]);

    let started = story.start(params("session", "/repo", GRID));
    assert_eq!(*started.borrow(), Some(1));
    assert!(story.ready.was_taken_by("session"));
    assert!(!story.ready.is_claimed("session"));
    assert!(story.ready.is_ready("next"));
    assert!(!story.ready.claim("session"), "it is gone");
}

/// The host knows both terminals by the one session. So the end of the first may not come after the second opened.
#[test]
fn a_start_waits_for_a_claimed_shell_that_was_ended() {
    let story = Story::with_shell();
    story.main.advance(59_999);
    assert!(story.ready.claim("session"));
    story.main.advance(59_999);
    assert_eq!(
        story.calls(),
        Vec::<String>::new(),
        "a claim gives it a new minute"
    );
    story.main.advance(1);
    assert_eq!(story.calls(), ["pty.kill"]);

    let started = story.start(params("session", "/repo", GRID));
    assert_eq!(*started.borrow(), None);
    story.host.exit(1, EXIT);
    story.main.settle();
    assert_eq!(*started.borrow(), Some(2));
    assert_eq!(story.calls(), ["removeSession", "host.spawn"]);
    assert!(!story.ready.was_taken_by("session"));
}

#[test]
fn a_start_that_fails_ends_the_shell_it_claimed() {
    let story = Story::with_shell();
    assert!(story.ready.claim("session"));
    story.ready.open(params("next", "/repo", GRID));
    story.main.settle();
    story.calls();
    story.ready.end_of_session("session");
    assert_eq!(story.calls(), ["pty.kill"]);
    assert!(!story.ready.is_claimed("session"));
    assert!(story.ready.is_ready("next"));
}

#[test]
fn the_end_of_the_app_ends_every_shell_without_a_session() {
    let story = Story::with_shell();
    assert!(story.ready.claim("session"));
    story.ready.open(params("next", "/repo", GRID));
    story.main.settle();
    story.calls();
    story.ready.end_all();
    assert_eq!(story.calls(), ["pty.kill", "pty.kill"]);
    assert!(!story.ready.is_ready("next"), "it was told to end");
}

/// A host whose terminals open when the test says so.
struct SlowHost {
    fake: FakeHost,
    opened: RefCell<Vec<oneshot::Receiver<Rc<dyn PtyHandle>>>>,
}

impl SessionHost for SlowHost {
    fn spawn(
        &self,
        _: SpawnParams,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn PtyHandle>, SpawnFailure>> {
        let opened = self.opened.borrow_mut().remove(0);
        Box::pin(async { Ok(opened.await.unwrap()) })
    }

    fn on_pty_exit(&self, pty_id: PtyId, listener: Box<dyn FnOnce(PtyExit)>) -> PtyDisposable {
        self.fake.on_pty_exit(pty_id, listener)
    }

    fn init_session(&self, _: &str, _: String, _: u32) {
        unreachable!()
    }

    fn resize_session(&self, session_id: &str, grid: Grid) {
        self.fake.resize_session(session_id, grid);
    }

    fn remove_session(&self, session_id: &str) {
        self.fake.remove_session(session_id);
    }

    fn raw_scrollback(&self, _: &str) -> LocalBoxFuture<'static, Option<String>> {
        unreachable!()
    }

    fn live_remote_sessions(&self, _: &str) -> Vec<String> {
        unreachable!()
    }
}

/// A shell nobody wants any longer may still be on its way. It ends when it comes, and never as a session's own.
#[test]
fn a_shell_that_opens_too_late_ends_at_once() {
    let (log, main) = (StoryLog::default(), FakeMain::new());
    let (first, first_opened) = oneshot::channel();
    let (second, second_opened) = oneshot::channel();
    let host = Rc::new(SlowHost {
        fake: FakeHost::new(&log),
        opened: RefCell::new(vec![first_opened, second_opened]),
    });
    let ready = ReadyShells::new(host.clone(), main.main());
    ready.open(params("session", "/repo", GRID));
    main.settle();

    // A start of the same session needs another folder, and gives up on the shell after two seconds.
    let started = Rc::new(RefCell::new(None));
    let (spawning, answer) = (
        ready.spawn(params("session", "/other", GRID)),
        started.clone(),
    );
    main.main().spawn(async move {
        *answer.borrow_mut() = spawning.await.ok().map(|pty| pty.pty_id().0);
    });
    main.advance(2_000);
    second
        .send(FakePty::logged(2, &log) as Rc<dyn PtyHandle>)
        .ok()
        .unwrap();
    main.settle();
    assert_eq!(*started.borrow(), Some(2));
    log.take();

    first
        .send(FakePty::logged(1, &log) as Rc<dyn PtyHandle>)
        .ok()
        .unwrap();
    main.settle();
    assert_eq!(
        log.take(),
        [json!(["host.onPtyExit", 1]), json!(["pty.kill", 1])]
    );
    host.fake.exit(1, EXIT);
    assert!(
        log.take().is_empty(),
        "the session belongs to the second terminal"
    );
}

#[test]
fn a_shell_that_is_ended_while_it_opens_ends_as_it_comes() {
    let story = Story::new();
    story.ready.open(params("session", "/repo", GRID));
    story.ready.end_all();
    story.main.settle();
    assert!(story.calls().contains(&"pty.kill".to_owned()));
    assert!(!story.ready.is_ready("session"));
}

#[test]
fn a_shell_that_ended_as_it_was_taken_is_noted_and_still_given() {
    let (log, main) = (StoryLog::default(), FakeMain::new());
    let (opening, opened) = oneshot::channel();
    let host = Rc::new(SlowHost {
        fake: FakeHost::new(&log),
        opened: RefCell::new(vec![opened]),
    });
    let ready = ReadyShells::new(host, main.main());
    ready.open(params("session", "/repo", GRID));
    opening
        .send(FakePty::exited(1, &log) as Rc<dyn PtyHandle>)
        .ok()
        .unwrap();
    main.settle();
    let wide = Grid {
        cols: 132,
        rows: 40,
    };
    let started = Rc::new(Cell::new(None));
    log.with_warnings(|| {
        let spawning = ready.spawn(params("session", "/repo", wide));
        let answer = started.clone();
        main.main().spawn(async move {
            answer.set(spawning.await.ok().map(|pty| pty.pty_id().0));
        });
        main.settle();
    });
    assert_eq!(started.get(), Some(1));
    let noted = json!("[PTY] the shell that was ready ended as it was taken");
    let told = log.take();
    assert!(told.contains(&noted), "{told:?}");
}

#[test]
fn what_is_no_start_goes_to_the_host_as_it_is() {
    let story = Story::new();
    story.host.scrollback.replace(Some("a screen".to_owned()));
    story.ready.resize_session("session", GRID);
    let asked = story.ready.raw_scrollback("session");
    let told = Rc::new(RefCell::new(None));
    let answer = told.clone();
    story.main.main().spawn(async move {
        *answer.borrow_mut() = asked.await;
    });
    story.main.settle();
    assert_eq!(told.borrow().as_deref(), Some("a screen"));
    assert_eq!(
        story.log.take(),
        [
            json!(["host", { "type": "resizeBuffer", "sessionId": "session", "cols": 80, "rows": 24 }]),
            json!(["host.getRawScrollback", "session"]),
        ]
    );
}
