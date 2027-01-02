//! An agent reaches another one through the tool server, over the network as its own program does: a message, the log of
//! messages, the wait for a turn, a held message, the resume that carries it, and the move that would end the other agent.
//!
//! The expected answers are those of `steering-tools.ts`, `turn-wait-tools.ts` and `background-shell-tools.ts` of 0.74.0.

use kangentic_window_api::messages::{config, sessions};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

use super::agents::{conversation_file, found};
use super::between_agents::tell_hooks;
use super::task_window::say_in;
use super::*;

/// The way to the tools that a program has, which one session of an agent calls its own.
pub(super) struct Caller {
    pub(super) host: String,
    path: String,
    token: String,
}

impl Caller {
    /// `None` is a program outside the app, such as the owner's own.
    pub(super) async fn of(project: &Path, session: Option<&str>) -> Self {
        let file = project.join(".kangentic/mcp-config.json");
        let read = || serde_json::from_str::<Value>(&fs::read_to_string(&file).ok()?).ok();
        until("the address for agents is written", LIMIT, || {
            read().is_some()
        })
        .await;
        let written = read().unwrap();
        let server = &written["mcpServers"]["kangentic"];
        let address = server["url"]
            .as_str()
            .unwrap()
            .strip_prefix("http://")
            .unwrap();
        let (host, path) = address.split_once('/').unwrap();
        let session = session.map(|id| format!("/{id}")).unwrap_or_default();
        Self {
            host: host.to_owned(),
            path: format!("/{path}{session}"),
            token: server["headers"]["X-Kangentic-Token"]
                .as_str()
                .unwrap()
                .to_owned(),
        }
    }

    /// The text of a tool's answer, or of its refusal.
    pub(super) async fn call(&self, tool: &str, arguments: Value) -> Result<String, String> {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": tool, "arguments": arguments } })
        .to_string();
        let Self { host, path, token } = self;
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: {host}\r\nX-Kangentic-Token: {token}\r\nConnection: close\r\n\
             Accept: application/json, text/event-stream\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let asking = async {
            let mut connection = TcpStream::connect(host).await.unwrap();
            connection.write_all(request.as_bytes()).await.unwrap();
            let mut answer = String::new();
            connection.read_to_string(&mut answer).await.unwrap();
            answer
        };
        let answer = timeout(NEXT_WRITE, asking).await.unwrap();
        let (_, body) = answer.split_once("\r\n\r\n").unwrap();
        let answer: Value = serde_json::from_str(body).unwrap_or_else(|_| panic!("{answer}"));
        let result = &answer["result"];
        let text = result["content"][0]["text"].as_str();
        let text = text
            .unwrap_or_else(|| panic!("{tool}: {answer}"))
            .to_owned();
        if result["isError"] == json!(true) {
            return Err(text);
        }
        Ok(text)
    }

    pub(super) async fn does(&self, tool: &str, arguments: Value) -> String {
        let answer = self.call(tool, arguments).await;
        answer.unwrap_or_else(|refusal| panic!("{tool}: {refusal}"))
    }

    /// The messages that were sent to a task's agents: the state of each, its text, and the task that sent it.
    async fn sent_to(&self, task: &Task) -> Vec<(String, String, Option<String>)> {
        let asked = json!({ "taskId": task.id });
        let log = self
            .does("kangentic_get_session_messages_sent", asked)
            .await;
        let log: Value = serde_json::from_str(&log).unwrap();
        let text = |message: &Value, name: &str| message[name].as_str().map(str::to_owned);
        let messages = log["messages"].as_array().unwrap().iter();
        messages
            .map(|message| {
                let status = text(message, "status").unwrap();
                (
                    status,
                    text(message, "message").unwrap(),
                    text(message, "caller_task_id"),
                )
            })
            .collect()
    }
}

/// The id of a task's newest session.
pub(super) fn session_of(core: &AgentRun, project_id: &str, task: &Task) -> String {
    let file = core
        .folder
        .path()
        .join(format!("data/projects/{project_id}.db"));
    let database = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql = "SELECT id FROM sessions WHERE task_id = ? ORDER BY rowid DESC LIMIT 1";
    database
        .query_row(sql, [&task.id], |row| row.get(0))
        .unwrap()
}

/// How a wait ended, from the JSON under its sentence.
fn outcome_of(answer: &str) -> Value {
    let (_, reading) = answer.split_once('\n').unwrap();
    serde_json::from_str::<Value>(reading).unwrap()["outcome"].clone()
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_steers_another_through_the_tools() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let (one, other) = (core.working_task().await, core.working_task().await);
    let conversations = core.folder.path().join("home/.claude/projects/w");
    until("both agents have a conversation", LIMIT, || {
        fs::read_dir(&conversations).is_ok_and(|files| files.count() == 2)
    })
    .await;
    let folder = Path::new(&project.path);
    let agent = Caller::of(folder, Some(&session_of(&core, &project.id, &one))).await;
    let owner = Caller::of(folder, None).await;

    // Its first turn, whenever that ended.
    let first_turn = json!({ "taskId": other.id, "since": 0, "timeoutMs": 30_000 });
    let waited = agent.does("kangentic_wait_for_turn", first_turn).await;
    assert_eq!(outcome_of(&waited), "idle", "{waited}");
    let itself = agent
        .call("kangentic_wait_for_turn", json!({ "taskId": one.id }))
        .await;
    assert!(
        itself
            .unwrap_err()
            .starts_with("Refused: you cannot wait on your own turn")
    );

    let message = json!({ "taskId": other.id, "message": "Take the blue paint." });
    let answer = agent.does("kangentic_send_session_message", message).await;
    assert!(answer.contains("\"delivered\""), "{answer}");
    assert!(core.has_read("Take the blue paint."));
    let next_turn = json!({ "taskId": other.id, "timeoutMs": 30_000 });
    let waited = agent.does("kangentic_wait_for_turn", next_turn).await;
    assert_eq!(outcome_of(&waited), "idle", "{waited}");
    let by_the_agent = Some(one.id.clone());
    let blue = (
        "delivered".to_owned(),
        "Take the blue paint.".to_owned(),
        by_the_agent.clone(),
    );
    assert_eq!(agent.sent_to(&other).await, std::slice::from_ref(&blue));
    let to_itself = json!({ "taskId": one.id, "message": "Go on." });
    let refused = agent
        .call("kangentic_send_session_message", to_itself)
        .await;
    assert!(refused.is_err(), "{refused:?}");

    // A shell that the app has not seen yet.
    let shells = json!({ "shellIds": ["shell_1"] });
    let marked = agent
        .does("kangentic_mark_background_service", shells.clone())
        .await;
    assert!(
        marked.starts_with("shell_1: Kangentic is not tracking this shell by that id."),
        "{marked}"
    );
    let nobody = owner
        .call("kangentic_mark_background_service", shells)
        .await;
    assert!(nobody.is_err(), "{nobody:?}");

    // What the tools read of an agent that runs.
    let live = serde_json::to_value(core.send::<sessions::List>(json!({})).await).unwrap();
    let mut live = live.as_array().unwrap().iter();
    let session = live.find(|one| one["taskId"] == json!(other.id)).unwrap();
    let conversation = session["agentSessionId"].as_str().unwrap();
    // Where Claude writes it. The mock's own folder is found only by a search, whose answer counts for 30 s.
    let written = conversation_file(&core, &project.path, conversation);
    say_in(&written, 1, "assistant", "The door is blue now.");
    for (tool, words) in [
        ("kangentic_get_session_history", "The door is blue now."),
        ("kangentic_get_transcript", "The door is blue now."),
        (
            "kangentic_get_session_files",
            session["id"].as_str().unwrap(),
        ),
        ("kangentic_get_session_events", "mock turn"),
    ] {
        let read = agent.does(tool, json!({ "taskId": other.id })).await;
        assert!(read.contains(words), "{tool}: {read}");
    }

    core.send::<sessions::Suspend>(json!({ "taskId": other.id, "projectId": null }))
        .await;
    let message = json!({ "taskId": other.id, "message": "Take the red paint." });
    let held = agent.does("kangentic_send_session_message", message).await;
    assert!(held.starts_with("Held for task #"), "{held}");
    // Nobody but the owner wakes a paused agent.
    let resume = json!({ "taskId": other.id });
    let refused = agent.call("kangentic_resume_task", resume.clone()).await;
    let refused = refused.unwrap_err();
    assert!(
        refused.starts_with("Refused: only the owner resumes a paused task."),
        "{refused}"
    );
    let resumed = owner.does("kangentic_resume_task", resume).await;
    assert!(resumed.starts_with("Resumed task #"), "{resumed}");
    let starts = core.folder.path().join(STARTS);
    until("the held message is in the opening message", LIMIT, || {
        let starts = fs::read_to_string(&starts).unwrap();
        starts.contains("--resume") && starts.contains("Take the red paint.")
    })
    .await;
    let red = (
        "delivered_from_hold".to_owned(),
        "Take the red paint.".to_owned(),
        by_the_agent,
    );
    let landing = async {
        while agent.sent_to(&other).await != [blue.clone(), red.clone()] {
            sleep(Duration::from_millis(200)).await;
        }
    };
    timeout(LIMIT, landing).await.unwrap();

    // Only the owner ends an agent that runs, from the board.
    let done = json!({ "taskId": other.id, "column": "Done" });
    let refused = agent.call("kangentic_move_task", done).await.unwrap_err();
    let words = "has running work: a live agent. Moving it to Done would end that work, so nothing was changed.";
    assert!(refused.contains(words), "{refused}");
    let input = json!({ "taskId": other.id, "targetSwimlaneId": core.column("Done").await });
    core.send::<tasks::Move>(json!({ "input": input, "projectId": null }))
        .await;
    let ended = json!({ "taskId": other.id, "timeoutMs": 30_000 });
    let waited = agent.does("kangentic_wait_for_turn", ended).await;
    assert!(
        ["exited", "not_running"]
            .map(Value::from)
            .contains(&outcome_of(&waited)),
        "{waited}"
    );
    core.finish_run().await;
}

/// A Claude at work queues what is pasted into it, so a message goes there at once. One that is to wait for the end of
/// the turn does.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_message_reaches_an_agent_at_work_at_once_or_when_its_turn_ends() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let (one, other) = (core.working_task().await, core.working_task().await);
    let folder = Path::new(&project.path);
    let agent = Caller::of(folder, Some(&session_of(&core, &project.id, &one))).await;
    let first_turn = json!({ "taskId": other.id, "since": 0, "timeoutMs": 30_000 });
    let waited = agent.does("kangentic_wait_for_turn", first_turn).await;
    assert_eq!(outcome_of(&waited), "idle", "{waited}");

    let session = session_of(&core, &project.id, &other);
    let settings = folder
        .join(".kangentic/sessions")
        .join(&session)
        .join("settings.json");
    let settings: Value = serde_json::from_str(&fs::read_to_string(settings).unwrap()).unwrap();
    let begins_a_turn = async || {
        let prompt = json!({ "hook_event_name": "UserPromptSubmit", "prompt": "Paint the door." });
        tell_hooks(folder, &settings, &prompt);
        found("the agent is at work", async || {
            let asked = json!({ "projectId": null });
            let activity = core.send::<sessions::GetActivity>(asked).await;
            let activity = serde_json::to_value(activity).unwrap();
            (activity[&session] == json!("thinking")).then_some(())
        })
        .await;
    };

    begins_a_turn().await;
    let now = json!({ "taskId": other.id, "message": "Take the green paint." });
    let answer = agent.does("kangentic_send_session_message", now).await;
    assert!(answer.contains("\"delivered\""), "{answer}");
    // Its turn went on until it read the message: nothing else ends it here.
    assert!(core.has_read("Take the green paint."));
    let turn = json!({ "taskId": other.id, "timeoutMs": 30_000 });
    let waited = agent.does("kangentic_wait_for_turn", turn).await;
    assert_eq!(outcome_of(&waited), "idle", "{waited}");

    begins_a_turn().await;
    let later =
        json!({ "taskId": other.id, "message": "Take the white paint.", "deliverWhen": "idle" });
    let answer = agent.does("kangentic_send_session_message", later).await;
    assert!(answer.contains("\"queued\""), "{answer}");
    sleep(Duration::from_secs(2)).await;
    assert!(!core.has_read("Take the white paint."));
    tell_hooks(folder, &settings, &json!({ "hook_event_name": "Stop" }));
    until("the message comes after the turn", LIMIT, || {
        core.has_read("Take the white paint.")
    })
    .await;
    core.finish_run().await;
}

/// `sendToDesignAgent`: the task's own agent asks, and the Design agent starts for it.
#[tokio::test]
#[ignore = "needs the VM"]
async fn the_design_agent_of_a_task_starts_for_its_first_message() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let task = core.working_task().await;
    let conversations = core.folder.path().join("home/.claude/projects/w");
    until("the agent has a conversation", LIMIT, || {
        conversations.exists()
    })
    .await;
    let session = session_of(&core, &project.id, &task);
    let agent = Caller::of(Path::new(&project.path), Some(&session)).await;

    let message = json!({ "agent": "design", "message": "Draw the door." });
    let refused = agent
        .call("kangentic_send_session_message", message.clone())
        .await;
    let refused = refused.unwrap_err();
    assert!(refused.starts_with("No Design agent is set"), "{refused}");

    let designer = json!({ "artifacts": { "designAgent": { "agent": "claude" } } });
    core.send::<config::Set>(json!({ "config": designer }))
        .await;
    let answer = agent.does("kangentic_send_session_message", message).await;
    assert!(answer.contains("Design agent is starting"), "{answer}");
    until("the Design agent has the message", LIMIT, || {
        core.has_read("Draw the door.")
    })
    .await;
    core.finish_run().await;
}
