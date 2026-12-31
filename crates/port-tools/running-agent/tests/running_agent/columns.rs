//! What a column does to a task and its agent: each type of automation at work and what it writes down, a failed one that
//! runs again, the settings that an agent starts with or gets while it runs, and an agent that starts because its task
//! left the backlog or its column began to start agents. Last, what an agent keeps by its project's path.
//!
//! The words are those of the adapters in `src/main/automations/adapters` of 0.74.0.

#![expect(
    clippy::panic,
    reason = "a test that waits for nothing says what there was"
)]

use kangentic_artifact_viewer::bridge::messages::automations;
use kangentic_core_link::Follower;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::*;

/// Every character that a shell, a JSON text or a command line reads in a way of its own.
const TITLE: &str = r#"Fix "the" $HOME 'door' & go"#;

/// The same as `{{title}}` in a script: `stripShellMetacharacters` of the original takes out what a shell could read.
const TITLE_IN_A_SCRIPT: &str = "Fix the HOME 'door'  go";

/// Longer than a turn of the mock and the silence that has to follow it.
pub(super) const TURN_OVER: Duration = Duration::from_secs(4);

pub(super) fn row(name: &str, kind: &str, trigger: &str, config: Value) -> Value {
    json!({
        "name": name, "type": kind, "trigger": trigger, "enabled": true, "config": config, "condition": null,
        "final_line": null, "text_match_source": "agent", "filter": null, "max_runs": null,
    })
}

impl AgentRun {
    pub(super) async fn ask(&self, name: &str, fields: Value) -> Value {
        let fields = serde_json::value::to_raw_value(&fields).unwrap();
        let answer = self.window.ask_by_name(name, fields).await.unwrap().await;
        let answer = answer.unwrap_or_else(|error| panic!("{name}: {error}"));
        serde_json::from_str(answer.get()).unwrap()
    }

    pub(super) async fn give_rows(&self, column: &str, rows: &[Value]) {
        let asked =
            json!({ "swimlaneId": self.column(column).await, "rows": rows, "projectId": null });
        self.ask("automation:replaceForColumn", asked).await;
    }

    pub(super) async fn change_column(&self, column: &str, mut fields: Value) {
        fields["id"] = json!(self.column(column).await);
        self.ask(
            "swimlane:update",
            json!({ "input": fields, "projectId": null }),
        )
        .await;
    }

    pub(super) async fn new_task(&self, title: &str) -> String {
        let input =
            json!({ "title": title, "description": "", "swimlane_id": self.column("To Do").await });
        let task = self
            .ask("task:create", json!({ "input": input, "projectId": null }))
            .await;
        task["id"].as_str().unwrap().to_owned()
    }

    pub(super) async fn move_to(&self, task: &str, column: &str) {
        let input = json!({ "taskId": task, "targetSwimlaneId": self.column(column).await });
        self.ask("task:move", json!({ "input": input, "projectId": null }))
            .await;
    }

    pub(super) async fn is_in(&self, task: &str, column: &str) -> bool {
        let column = self.column(column).await;
        let tasks = self.ask("task:list", json!({ "swimlaneId": null })).await;
        let tasks = tasks.as_array().unwrap();
        tasks
            .iter()
            .any(|one| one["id"] == json!(task) && one["swimlane_id"] == json!(column))
    }

    /// The rows that ran for a task, as `name: status, detail`.
    pub(super) async fn runs(&self, task: &str) -> Vec<String> {
        let runs = self
            .ask(
                "automation:runsForTask",
                json!({ "taskId": task, "projectId": null }),
            )
            .await;
        let words = |run: &Value| {
            let [name, status, detail] = ["automation_name", "status", "detail"]
                .map(|key| run[key].as_str().unwrap_or("nothing"));
            format!("{name}: {status}, {detail}")
        };
        runs.as_array().unwrap().iter().map(words).collect()
    }

    /// Waits until a run is written down as `expected`.
    pub(super) async fn ran(&self, task: &str, expected: &str) {
        let waiting = async {
            while !self.runs(task).await.iter().any(|run| run == expected) {
                sleep(Duration::from_millis(200)).await;
            }
        };
        if timeout(LIMIT, waiting).await.is_err() {
            panic!("never {expected}, but {:?}", self.runs(task).await);
        }
    }

    fn starts(&self) -> String {
        fs::read_to_string(self.folder.path().join(STARTS)).unwrap_or_default()
    }

    /// How many starts of an agent have `text` in their arguments.
    pub(super) fn started_with(&self, text: &str) -> usize {
        self.starts().matches(text).count()
    }

    /// Waits until an agent has started that knows `text`, and for the end of its first turn.
    pub(super) async fn agent_with(&self, text: &str) {
        until(text, LIMIT, || self.started_with(text) > 0).await;
        sleep(TURN_OVER).await;
    }
}

/// The next push of this name.
pub(super) async fn heard(pushes: &mut Follower<Pushes>, method: &str) -> Value {
    let hearing = async {
        loop {
            if let Update::Change { change, .. } = pushes.next().await.unwrap()
                && change["method"] == json!(method)
            {
                break change["params"].clone();
            }
        }
    };
    timeout(LIMIT, hearing).await.unwrap()
}

/// Answers one request with 204 and gives back what it said.
async fn one_request(listener: TcpListener) -> String {
    let (mut connection, _) = listener.accept().await.unwrap();
    let mut said = Vec::new();
    let mut piece = [0; 4096];
    while !said.ends_with(b"}") {
        let length = connection.read(&mut piece).await.unwrap();
        assert!(length > 0, "{}", String::from_utf8_lossy(&said));
        said.extend_from_slice(&piece[..length]);
    }
    let answer = b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n";
    connection.write_all(answer).await.unwrap();
    String::from_utf8(said).unwrap()
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn each_type_of_automation_does_its_work_and_a_failed_one_runs_again() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let folder = core.folder.path().to_owned();
    let (written, allowed) = (folder.join("script.txt"), folder.join("allowed"));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/hook", listener.local_addr().unwrap());
    let request = tokio::spawn(one_request(listener));

    let script = format!(
        "printf '%s\\n' \"{{{{title}}}}\" \"$KANGENTIC_TITLE\" > {}",
        written.display()
    );
    let hook = json!({ "url": address, "method": "PUT", "headers": { "X-One": "1" }, "body": r#"{"task": "{{title}}"}"# });
    let rows = [
        row("Script", "run_script", "enter", json!({ "script": script })),
        row("Hook", "webhook", "enter", hook),
        row(
            "Notice",
            "notify",
            "enter",
            json!({ "title": "Here", "body": "{{title}}" }),
        ),
        row(
            "Message",
            "send_message",
            "enter",
            json!({ "message": "Look at {{title}}" }),
        ),
        row(
            "Left",
            "notify",
            "exit",
            json!({ "title": "Left", "body": "" }),
        ),
        row(
            "Go on",
            "move_to_column",
            "turn_end",
            json!({ "targetColumn": "Testing" }),
        ),
    ];
    core.give_rows("Code Review", &rows).await;
    let script = format!("test -e {}", allowed.display());
    core.give_rows(
        "Testing",
        &[row(
            "Check",
            "run_script",
            "enter",
            json!({ "script": script }),
        )],
    )
    .await;

    let task = core.new_task(TITLE).await;
    core.move_to(&task, "Executing").await;
    core.agent_with("--session-id").await;
    assert_eq!(core.runs(&task).await, Vec::<String>::new());
    core.move_to(&task, "Code Review").await;

    core.ran(&task, "Script: succeeded, exit 0").await;
    let titles = fs::read_to_string(&written).unwrap();
    assert_eq!(titles, format!("{TITLE_IN_A_SCRIPT}\n{TITLE}\n"));
    core.ran(&task, "Hook: succeeded, HTTP 204").await;
    let request = request.await.unwrap();
    assert!(request.starts_with("PUT /hook HTTP/1.1\r\n"), "{request}");
    assert!(
        request.to_lowercase().contains("\r\nx-one: 1\r\n"),
        "{request}"
    );
    let (_, body) = request.split_once("\r\n\r\n").unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(body).unwrap(),
        json!({ "task": TITLE })
    );
    core.ran(&task, "Notice: succeeded, Shown").await;
    let message = format!("Look at {TITLE}");
    until("the agent has the message", LIMIT, || {
        core.has_read(&message)
    })
    .await;
    core.ran(&task, "Message: succeeded, Sent with the move.")
        .await;

    // The message starts a turn, and at its end the card goes on.
    core.ran(&task, "Go on: succeeded, Moved to Testing.").await;
    core.ran(&task, "Left: succeeded, Shown").await;
    assert!(core.is_in(&task, "Testing").await);

    core.ran(&task, "Check: failed, Script exited with code 1.")
        .await;
    let failed = heard(&mut pushes, automations::OnRunFailed::METHOD).await["notice"].clone();
    let facts =
        ["automationName", "columnName", "taskTitle", "status"].map(|key| failed[key].clone());
    assert_eq!(
        facts,
        ["Check", "Testing", TITLE, "failed"].map(|word| json!(word))
    );
    let again =
        json!({ "automationId": failed["automationId"], "taskId": task, "projectId": null });
    let answer = core.ask("automation:runAgain", again.clone()).await;
    assert_eq!(
        (&answer["ok"], &answer["status"]),
        (&json!(true), &json!("failed"))
    );
    File::create(&allowed).unwrap();
    let answer = core.ask("automation:runAgain", again).await;
    assert_eq!(
        (&answer["ok"], &answer["status"]),
        (&json!(true), &json!("succeeded"))
    );
    core.ran(&task, "Check: succeeded, exit 0").await;
    core.finish_run().await;
}

/// What the core asks of the window's program, as JSON.
struct WindowAsks;

impl Topic for WindowAsks {
    const NAME: &'static str = "window.asks";
    type State = Value;
    type Change = Value;
}

/// The title and the text of the next notice of the system that the window is asked for.
async fn next_notice(asks: &mut Follower<WindowAsks>) -> (Value, Value) {
    let asking = async {
        loop {
            if let Update::Change { change, .. } = asks.next().await.unwrap()
                && change["call"]["do"] == json!("showNotice")
            {
                let notice = &change["call"]["with"];
                break (notice["title"].clone(), notice["body"].clone());
            }
        }
    };
    timeout(LIMIT, asking).await.unwrap()
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_notify_me_row_and_an_agent_that_waits_each_ask_the_window_for_a_notice() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let desktop = json!({ "onAgentIdle": true });
    core.set(json!({ "notifications": { "desktop": desktop, "cooldownSeconds": 0 } }))
        .await;
    let project = core.project().await;
    let notice = json!({ "title": "Here", "body": "{{title}}" });
    let message = json!({ "message": "Look at {{title}}" });
    let rows = [
        row("Notice", "notify", "enter", notice),
        row("Message", "send_message", "enter", message),
    ];
    core.give_rows("Code Review", &rows).await;
    let task = core.new_task(TITLE).await;
    core.move_to(&task, "Executing").await;
    core.agent_with("--session-id").await;

    let mut asks = core.window.follow::<WindowAsks>().await.unwrap();
    core.move_to(&task, "Code Review").await;
    let mut notices = vec![next_notice(&mut asks).await, next_notice(&mut asks).await];
    // The agent can have ended its first turn before it moves.
    notices.sort_by_key(|(title, _)| *title != json!("Here"));
    let of_the_row = (json!("Here"), json!(TITLE));
    let of_the_agent = (
        json!("Agent went idle"),
        json!(format!("{TITLE} - {}", project.name)),
    );
    assert_eq!(notices, [of_the_row, of_the_agent]);
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_column_gives_its_message_and_settings_to_a_new_agent_and_to_one_that_runs() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let first = json!({ "first_message_enabled": true, "first_message": "Open {{title}}", "model_override": "haiku" });
    core.change_column("Executing", first).await;
    core.change_column(
        "Code Review",
        json!({ "model_override": "sonnet", "effort_override": "high" }),
    )
    .await;
    let notice = row(
        "Notice",
        "notify",
        "enter",
        json!({ "title": "Here", "body": "" }),
    );
    core.give_rows("Testing", &[notice]).await;

    let task = core.new_task(TITLE).await;
    core.move_to(&task, "Executing").await;
    core.agent_with(&format!("Open {TITLE}")).await;
    assert_eq!(core.started_with("--model haiku"), 1, "{}", core.starts());

    core.move_to(&task, "Code Review").await;
    // Never typed: 0.74.0 ends the agent and lets it go on in its conversation with the flags of the new column.
    core.agent_with("--resume").await;
    let starts = core.starts();
    let (_, resumed) = starts.split_once("--resume").unwrap();
    assert!(
        resumed.contains("--model sonnet") && resumed.contains("--effort high"),
        "{starts}"
    );
    assert!(!core.has_read("/model") && !core.has_read("/effort"));
    assert_eq!(core.started_with("--session-id"), 1, "{starts}");

    let paused =
        json!({ "input": { "id": task, "automations_disabled": true }, "projectId": null });
    core.ask("task:update", paused).await;
    core.move_to(&task, "Testing").await;
    core.ran(
        &task,
        "Notice: skipped, Automations are paused for this task.",
    )
    .await;
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_starts_from_the_backlog_and_in_a_column_that_begins_to_and_moves_with_its_project()
 {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let item = core
        .ask(
            "backlog:create",
            json!({ "input": { "title": "From the backlog" } }),
        )
        .await;
    let promoted = json!({ "backlogTaskIds": [item["id"]], "targetSwimlaneId": core.column("Executing").await });
    core.ask("backlog:promote", json!({ "input": promoted }))
        .await;
    core.agent_with("From the backlog").await;

    core.change_column("Testing", json!({ "auto_spawn": false }))
        .await;
    let task = core.new_task("Waits for its column").await;
    core.move_to(&task, "Testing").await;
    sleep(TURN_OVER).await;
    assert_eq!(
        core.started_with("Waits for its column"),
        0,
        "{}",
        core.starts()
    );
    core.change_column("Testing", json!({ "auto_spawn": true }))
        .await;
    core.agent_with("Waits for its column").await;

    // Claude keeps the conversations of a project in a folder that is named after the project's path.
    let project = core.ask("project:getCurrent", json!({})).await;
    let from = PathBuf::from(project["path"].as_str().unwrap());
    let to = from.with_file_name("moved");
    let conversations = |project: &Path| {
        let name = project
            .to_str()
            .unwrap()
            .replace(|one: char| !one.is_ascii_alphanumeric(), "-");
        core.folder.path().join("home/.claude/projects").join(name)
    };
    fs::create_dir_all(conversations(&from)).unwrap();
    fs::write(conversations(&from).join("kept.jsonl"), "{}\n").unwrap();
    let asked = json!({ "id": project["id"], "newPath": to, "options": { "mode": "move" } });
    let moved = core.ask("project:relocate", asked).await;
    assert_eq!(moved["project"]["path"], json!(to));
    until("the conversations have moved", LIMIT, || {
        conversations(&to).join("kept.jsonl").exists()
    })
    .await;
    assert!(!conversations(&from).exists());
    core.finish_run().await;
}
