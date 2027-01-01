//! The shell that is ready before a Command Terminal is asked for. 0.74.0 has none.

use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;

use super::*;

/// What a start with the shell that is ready may not differ in: all that decides which shell opens.
const OF_THE_SHELL: [&str; 11] = [
    "id",
    "taskId",
    "projectId",
    "processTag",
    "cwd",
    "env",
    "shell",
    "agentName",
    "transient",
    "exitSequence",
    "agentSessionId",
];

struct Story {
    bench: Rc<Bench>,
    app: App,
}

impl Story {
    fn new(answers: &Value) -> Self {
        Self::of_project(
            answers,
            json!({ "id": "p", "path": "/p", "default_agent": "claude" }),
        )
    }

    fn of_project(answers: &Value, project: Value) -> Self {
        Self::with_rows(answers, project, &[])
    }

    fn with_rows(answers: &Value, project: Value, rows: &[&str]) -> Self {
        let mut world = json!({
            "projects": [project], "sql": { "p": rows },
            "answers": {
                "agent-name": "claude", "available": true, "commit": "one",
                "agents": { "$by": { "claude": { "env": { "OWN": "1" } } } },
            },
        });
        let known = world["answers"].as_object_mut().unwrap();
        known.extend(answers.as_object().unwrap().clone());
        let bench = Bench::new();
        let app = app(
            &bench,
            serde_json::from_value(world).unwrap(),
            Platform::Linux,
        );
        Self { bench, app }
    }

    fn hint(&self) {
        let terminals = self.app.terminals.clone();
        let hint = Box::pin(async move { terminals.make_ready("p").await });
        self.bench.spawn_asking(&self.app, hint);
    }

    fn start(&self, more: Value) {
        let mut input = json!({ "projectId": "p" });
        input
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let (terminals, asked) = (
            self.app.terminals.clone(),
            serde_json::from_value(input).unwrap(),
        );
        let start = Box::pin(async move { drop(terminals.spawn_transient(asked).await.unwrap()) });
        self.bench.spawn_asking(&self.app, start);
    }

    fn start_that_fails(&self) {
        let asked = serde_json::from_value(json!({ "projectId": "p" })).unwrap();
        let terminals = self.app.terminals.clone();
        let start =
            Box::pin(async move { drop(terminals.spawn_transient(asked).await.unwrap_err()) });
        self.bench.spawn_asking(&self.app, start);
    }

    fn claimed(&self) -> Vec<String> {
        self.app.sessions.claimed_shells.borrow().clone()
    }

    fn ready_id(&self) -> Option<String> {
        self.ready(|request| request.input.id.clone())
    }

    fn ready<T>(&self, of: impl Fn(&SpawnRequest) -> Option<T>) -> Option<T> {
        self.app.sessions.ready_shell.borrow().as_ref().and_then(of)
    }

    /// The input of the last terminal that was started.
    fn started(&self) -> Value {
        let events = self.bench.events();
        let starts: Vec<&Value> = events.iter().filter(|event| event[0] == "spawn").collect();
        assert_eq!(starts.len(), 1, "{events:?}");
        starts[0][1].clone()
    }
}

trait SpawnAsking {
    fn spawn_asking(&self, app: &App, work: LocalBoxFuture<'static, ()>);
}

impl SpawnAsking for Rc<Bench> {
    fn spawn_asking(&self, app: &App, work: LocalBoxFuture<'static, ()>) {
        use kangentic_workflows::agent::agent_app::Background as _;
        self.spawn(asks_disk(&app.runtime, work));
        self.settle();
    }
}

#[test]
fn a_fresh_terminal_asks_for_the_shell_that_is_ready() {
    let story = Story::new(&json!({}));
    story.hint();
    let ready = story.ready(|request| Some(json!(request.input))).unwrap();
    assert_eq!(ready["env"]["OWN"], "1");
    story.bench.events();

    story.start(json!({ "cols": 132, "rows": 40 }));
    let started = story.started();
    for name in OF_THE_SHELL {
        assert_eq!(started.get(name), ready.get(name), "{name}");
    }
    assert_eq!(started["cols"], 132);
    assert_eq!(
        started["command"], "/usr/bin/claude run",
        "the whole command is typed"
    );
}

#[test]
fn a_second_hint_keeps_the_shell_and_a_start_uses_it_up() {
    let story = Story::new(&json!({}));
    story.hint();
    let first = story.ready_id();
    story.hint();
    assert_eq!(story.ready_id(), first);

    story.start(json!({}));
    assert_eq!(story.started()["id"], json!(first));
    assert_eq!((story.ready_id(), story.claimed().len()), (None, 0));
    story.start(json!({}));
    assert_ne!(story.started()["id"], json!(first));
}

#[test]
fn a_shell_from_another_commit_is_ended() {
    let story = Story::new(&json!({}));
    story.hint();
    let ready = story.ready_id();
    assert!(ready.is_some());
    story.bench.events();
    // Files that a shell reads as it starts can have changed with the pull.
    story.app.fake.now_answers("commit", json!("two"));
    story.start(json!({}));
    assert_ne!(story.started()["id"], json!(ready));
    assert_eq!((story.ready_id(), story.claimed().len()), (None, 0));
}

/// Its shell would wait a minute for nobody, in the folder of the project.
#[test]
fn a_start_that_fails_ends_the_shell_it_took() {
    let story = Story::new(&json!({ "spawn": { "$throws": "no shell" } }));
    story.hint();
    assert!(story.ready_id().is_some());
    story.start_that_fails();
    assert_eq!((story.ready_id(), story.claimed().len()), (None, 0));
}

/// The terminal it was for has its own shell by then.
#[test]
fn a_hint_that_a_start_overtakes_leaves_no_shell() {
    for slow in ["find-cli", "open-ready-shell"] {
        let story = Story::new(&json!({ slow: { "$after": 100, "$value": {} } }));
        story.hint();
        assert_eq!(story.ready_id(), None);
        story.app.fake.now_answers(slow, json!({}));
        story.start(json!({}));
        story.started();
        story.bench.tick(100.0);
        story.bench.settle();
        assert_eq!(story.ready_id(), None, "{slow}");
        // The next hint is for the next terminal.
        story.hint();
        assert!(story.ready_id().is_some(), "{slow}");
    }
}

/// A conversation that goes on has a tag, an environment and perhaps a folder of its own.
#[test]
fn a_terminal_that_goes_on_with_a_conversation_leaves_the_shell_for_the_next() {
    let ended = "INSERT INTO command_terminal_history (agent_session_id, agent_name, cwd, started_at, touched_at, \
         ended_at, updated_at) VALUES ('aaaaaaaa-0000-4000-8000-000000000001', 'claude', '/p', \
         '2026-12-01T00:00:00.000Z', '2026-12-01T00:00:01.000Z', '2026-12-01T00:00:02.000Z', \
         '2026-12-01T00:00:03.000Z')";
    let project = json!({ "id": "p", "path": "/p", "default_agent": "claude" });
    let story = Story::with_rows(&json!({}), project, &[ended]);
    story.hint();
    let ready = story.ready_id();
    assert!(ready.is_some());
    story.bench.events();
    story.start(json!({ "resumeAgentSessionId": "aaaaaaaa-0000-4000-8000-000000000001" }));
    assert_ne!(story.started()["id"], json!(ready));
    assert_eq!(story.ready_id(), ready);
}

#[test]
fn a_terminal_on_a_host_or_in_wsl_gets_no_shell_ahead() {
    let on_host = json!({
        "id": "p", "path": "/p", "default_agent": "claude", "remote": { "hostId": "host", "path": "/home/dev/app" },
    });
    let wsl = json!({ "find-cli": { "target": {
        "kind": "wsl", "distro": "Ubuntu", "homeLinux": "/home/dev", "linuxCliPath": "/usr/bin/claude",
        "homeUnc": r"\\wsl.localhost\Ubuntu\home\dev", "uncRoot": r"\\wsl.localhost\Ubuntu",
    } } });
    for story in [Story::of_project(&json!({}), on_host), Story::new(&wsl)] {
        story.hint();
        assert_eq!(story.ready_id(), None);
        let events = story.bench.events();
        assert!(
            events.iter().all(|event| event[0] != "open-ready-shell"),
            "{events:?}"
        );
    }
}

#[test]
fn nothing_is_opened_where_the_shell_could_be_another() {
    let same_id = json!({ "agents": { "$by": { "claude": { "byId": false, "creates": true } } } });
    for (why, answers) in [
        ("no commit", json!({ "commit": null })),
        ("the agent makes its conversation first", same_id),
    ] {
        let story = Story::new(&answers);
        story.hint();
        assert_eq!(story.ready_id(), None, "{why}");
        story.bench.events();
        story.start(json!({}));
        story.started();
    }
}

#[test]
fn no_shell_opens_for_a_project_or_a_program_that_is_not_there() {
    let claude = json!({ "id": "p", "path": "/p", "default_agent": "claude" });
    let gone = json!({ "id": "other", "path": "/p", "default_agent": "claude" });
    let unknown = json!({ "id": "p", "path": "/p", "default_agent": "gone" });
    let missing = json!({ "find-cli": { "missing": true } });
    for story in [
        Story::of_project(&json!({}), gone),
        Story::of_project(&json!({}), unknown),
        Story::of_project(&missing, claude),
    ] {
        story.hint();
        assert_eq!(story.ready_id(), None);
        let events = story.bench.events();
        assert!(
            events.iter().all(|event| event[0] != "open-ready-shell"),
            "{events:?}"
        );
    }
}

/// The window asks again each time its panel is shown.
#[test]
fn a_hint_while_a_shell_is_being_made_makes_no_second_one() {
    let story = Story::new(&json!({ "find-cli": { "$after": 100, "$value": {} } }));
    story.hint();
    story.hint();
    let events = story.bench.events();
    let searches = events.iter().filter(|event| event[0] == "find-cli").count();
    assert_eq!(searches, 1, "{events:?}");
}

#[test]
fn a_start_opens_its_own_shell_when_the_one_ahead_is_gone() {
    let story = Story::new(&json!({}));
    story.hint();
    let ready = story.ready_id();
    assert!(ready.is_some());
    story.app.sessions.ready_shell.borrow_mut().take();
    story.bench.events();
    story.start(json!({}));
    assert_ne!(story.started()["id"], json!(ready));
}

#[test]
fn a_failure_ahead_of_time_is_quiet() {
    let story = Story::new(&json!({ "shell": { "$throws": "no shell" } }));
    story.hint();
    assert_eq!(story.ready_id(), None);
    let reports = story.bench.events().into_iter();
    assert_eq!(reports.filter(|event| event[0] == "report").count(), 0);
    // The next hint tries again.
    story.app.fake.now_answers("shell", json!("bash"));
    story.hint();
    assert!(story.ready_id().is_some());
}
