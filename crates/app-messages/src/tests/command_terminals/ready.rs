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
        let mut world = json!({
            "projects": [project], "sql": { "p": [] },
            "answers": {
                "agent-name": "claude", "available": true, "commit": "one",
                "agents": { "$by": { "claude": { "env": { "OWN": "1" } } } },
            },
        });
        let known = world["answers"].as_object_mut().unwrap();
        known.extend(answers.as_object().unwrap().clone());
        let bench = Bench::new();
        let app = app(&bench, serde_json::from_value(world).unwrap(), Platform::Linux);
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
        let (terminals, asked) = (self.app.terminals.clone(), serde_json::from_value(input).unwrap());
        let start = Box::pin(async move { drop(terminals.spawn_transient(asked).await.unwrap()) });
        self.bench.spawn_asking(&self.app, start);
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
        use kangentic_workflow_core::agent_app::Background as _;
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
    // The session manager gave it away.
    story.app.sessions.ready_shell.take();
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
    assert_eq!(story.ready_id(), None);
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
