//! What passes from one agent to the next, and what an agent does without a word of the owner: the switch to another
//! account, a task that another kind of agent takes over, a plan that approves itself, a task that an agent's tool
//! starts, the shell beside an agent, and the answer to a question of Search.
//!
//! The expected words are those of `account-task-switch.ts`, `prompt-xml.ts`, `handoff-commands.ts`,
//! `plan-approval-bridge.js` and `shell-pane-tools.ts` of 0.74.0.

use std::io::Write as _;

use kangentic_artifact_viewer::bridge::messages::{
    accounts, config, handoffs, knowledge_graph, sessions,
};

use super::agents::{also_in_the_agent, conversation_file, found, type_in_terminal};
use super::columns::heard;
use super::each_agent::{commands_of, write_mock};
use super::task_window::say_in;
use super::tools::{Caller, session_of};
use super::*;

/// Gives the default home a login, and writes down the home of each start.
const HOMES: &str = r#"{
  const { join } = require('node:path');
  process.env.CLAUDE_CONFIG_DIR ??= join(process.env.HOME, '.claude');
  if (process.stdin.isTTY && process.argv[2] !== 'auth') {
    require('node:fs').appendFileSync(join(__dirname, 'homes.txt'), process.env.CLAUDE_CONFIG_DIR + '\n');
  }
}"#;

/// The task's agent, once it has a conversation, and its way to the tools.
async fn agent_of(
    core: &AgentRun,
    project: &kangentic_shared_types::Project,
    task: &Task,
) -> Caller {
    found("the agent has a conversation", async || {
        let live = serde_json::to_value(core.send::<sessions::List>(json!({})).await).unwrap();
        let mut live = live.as_array().unwrap().iter();
        live.any(|one| one["taskId"] == json!(task.id) && one["agentSessionId"].is_string())
            .then_some(())
    })
    .await;
    let session = session_of(core, &project.id, task);
    Caller::of(Path::new(&project.path), Some(&session)).await
}

async fn change_column(core: &AgentRun, name: &str, change: Value) {
    let mut input = change;
    input["id"] = json!(core.column(name).await);
    core.send::<swimlanes::Update>(json!({ "input": input, "projectId": null }))
        .await;
}

async fn move_to(core: &AgentRun, task: &Task, column: &str) {
    let input = json!({ "taskId": task.id, "targetSwimlaneId": core.column(column).await });
    core.send::<tasks::Move>(json!({ "input": input, "projectId": null }))
        .await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_conversation_goes_on_under_the_account_that_the_owner_or_its_agent_picks() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, &HOMES.replace('\n', " "));
    let own_home = core.folder.path().join("home/.claude");
    fs::create_dir_all(&own_home).unwrap();
    let login = json!({ "email": "one@example.com" });
    fs::write(own_home.join(".mock-auth.json"), login.to_string()).unwrap();
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();

    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let asked = json!({ "request": { "agent": "claude" } });
    let started = core.send::<accounts::StartLogin>(asked).await;
    let started = serde_json::to_value(started).unwrap();
    assert_eq!(started["ok"], json!(true), "{started}");
    heard(&mut pushes, accounts::OnLoginEnded::METHOD).await;
    let accounts = async || {
        let list = core.send::<accounts::List>(json!({})).await;
        let list = serde_json::to_value(list).unwrap();
        let mut cards = list["cards"].as_array().unwrap().iter();
        let card = cards.find(|card| card["agent"] == json!("claude"))?.clone();
        let of_kind = |kind: &str| {
            let mut rows = card["accounts"].as_array().unwrap().iter();
            // A row is there before somebody has looked who is signed in.
            rows.find(|row| row["kind"] == json!(kind) && row["email"].is_string())
                .cloned()
        };
        Some((of_kind("default")?, of_kind("folder")?))
    };
    let (first, second) = found("both accounts are signed in", accounts).await;
    assert_eq!(first["email"], json!("one@example.com"));

    let task = core.working_task().await;
    agent_of(&core, &project, &task).await;
    // An agent in a turn would move only at its end.
    found("the agent has ended its first turn", async || {
        let id = session_of(&core, &project.id, &task);
        let events = core
            .send::<sessions::GetEvents>(json!({ "sessionId": id }))
            .await;
        let events = serde_json::to_value(events).unwrap();
        events
            .as_array()?
            .iter()
            .find(|one| one["type"] == json!("idle"))?;
        let activity = core
            .send::<sessions::GetActivity>(json!({ "projectId": null }))
            .await;
        let activity = serde_json::to_value(activity).unwrap();
        (activity[&id] == json!("idle")).then_some(())
    })
    .await;
    let homes = || fs::read_to_string(core.folder.path().join("homes.txt")).unwrap_or_default();
    let before = homes().lines().count();
    let starts = || fs::read_to_string(core.folder.path().join(STARTS)).unwrap();
    let account_now = async || {
        let live = serde_json::to_value(core.send::<sessions::List>(json!({})).await).unwrap();
        let mut live = live.as_array().unwrap().iter();
        let running = live.find(|one| one["status"] == json!("running"))?.clone();
        Some(running["accountId"].clone())
    };

    // The owner picks the other one than it runs on: an agent that waits moves at once.
    let is_on_first = found("the agent runs", account_now).await == first["id"];
    let (there, back) = if is_on_first {
        (&second, &first)
    } else {
        (&first, &second)
    };
    let switched = core
        .send::<accounts::SwitchTo>(json!({ "accountId": there["id"] }))
        .await;
    assert!(switched.ok, "{switched:?}");
    assert_eq!(switched.moved, 1.0, "{switched:?}");
    found("the agent runs on the account", async || {
        (account_now().await? == there["id"]).then_some(())
    })
    .await;
    until("the agent is started again", LIMIT, || {
        homes().lines().count() > before
    })
    .await;
    until("the conversation goes on", LIMIT, || {
        starts().contains("--resume")
    })
    .await;

    // Its agent goes back by itself, at the end of its turn. The restart gave it a session of its own.
    let agent = agent_of(&core, &project, &task).await;
    let name = back["email"].as_str().unwrap();
    let wrong = json!({ "account": "nobody@example.com" });
    let refused = agent.call("kangentic_switch_account", wrong).await;
    assert!(refused.is_err(), "{refused:?}");
    let answer = agent
        .does("kangentic_switch_account", json!({ "account": name }))
        .await;
    let words = format!("Switching to {name}. End your turn now:");
    assert!(answer.starts_with(&words), "{answer}");
    let message = json!({ "taskId": task.id, "message": "Go on." });
    let owner = Caller::of(Path::new(&project.path), None).await;
    owner.does("kangentic_send_session_message", message).await;
    let words = format!("Continue. This session now runs as {name}, the account you switched to.");
    until("the agent is told", LIMIT, || starts().contains(&words)).await;
    found("the agent runs on its first account again", async || {
        (account_now().await? == back["id"]).then_some(())
    })
    .await;
    let homes = homes();
    let homes: Vec<_> = homes.lines().collect();
    assert_ne!(homes[homes.len() - 1], homes[homes.len() - 2], "{homes:?}");
    core.finish_run().await;
}

/// Writes down the variables of each start in a terminal, in a file of its own.
#[cfg(unix)]
const SEEN: &str = r#"if (process.stdin.isTTY) {
  const { mkdirSync, renameSync, writeFileSync } = require('node:fs');
  const file = require('node:path').join(__dirname, 'seen', process.pid + '.json');
  mkdirSync(require('node:path').dirname(file), { recursive: true });
  writeFileSync(file + '.part', JSON.stringify(process.env));
  renameSync(file + '.part', file);
}"#;

/// `dropInheritedAccountHomes`, `restoreShellEnv` and `adoptShellHomeVariables`. Windows asks no login shell. The shell
/// takes its time, and neither the agent that comes back with its project nor one that is started meanwhile may be ahead
/// of it.
#[cfg(unix)]
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_has_the_home_that_the_login_shell_names_and_not_an_inherited_account() {
    let test_box = TestBox::here().unwrap();
    let mut core = AgentRun::begin(test_box).await;
    core.working_task().await;
    let folder = core.folder.path().to_owned();
    let conversations = folder.join("home/.claude/projects/w");
    until("the agent has a conversation", LIMIT, || {
        conversations.exists()
    })
    .await;
    core.finish_run().await;
    // The home that the shell names is one that Claude has used. No agent starts with a home that is not there.
    fs::rename(folder.join("home/.claude"), folder.join("own-claude")).unwrap();
    also_in_the_agent(&core, &SEEN.replace('\n', " "));
    // The app asks it with `-ilc <command>`, and starts it with `--login` for each terminal. There it sets nothing, so an
    // agent has only what the app gives it.
    let shell = folder.join("login-shell");
    let text = "#!/bin/sh\n[ \"$1\" = -ilc ] || exec /bin/bash --norc -i\necho hello of an rc file\nsleep 3\n\
        export CLAUDE_CONFIG_DIR=\"$(dirname \"$0\")/own-claude\"\n\
        export PATH=/opt/of-the-shell:/usr/bin:/bin\neval \"$2\"\n";
    fs::write(&shell, text).unwrap();
    assert!(
        Command::new("chmod")
            .arg("755")
            .arg(&shell)
            .status()
            .unwrap()
            .success()
    );
    let inherited = folder.join("data/accounts/claude/7");
    let variables = [
        ("CLAUDE_CONFIG_DIR", inherited.as_os_str()),
        ("SHELL", shell.as_os_str()),
    ];
    (core.process, core.window) = AgentRun::start_with(test_box, &folder, &variables).await;
    core.working_task().await;
    let seen = || -> Vec<PathBuf> {
        let files = fs::read_dir(folder.join("seen")).into_iter().flatten();
        let files = files.map(|file| file.unwrap().path());
        files
            .filter(|file| file.extension().is_some_and(|kind| kind == "json"))
            .collect()
    };
    until("both agents run", LIMIT, || seen().len() == 2).await;
    for seen in seen() {
        let seen: Value = serde_json::from_str(&fs::read_to_string(&seen).unwrap()).unwrap();
        assert_eq!(seen["CLAUDE_CONFIG_DIR"], json!(folder.join("own-claude")));
        let path = seen["PATH"].as_str().unwrap();
        assert!(
            path.split(':').any(|part| part == "/opt/of-the-shell"),
            "{path}"
        );
    }
    // The one before the restart too. The pass that brings an agent back begins before the tool server listens.
    let starts = fs::read_to_string(folder.join(STARTS)).unwrap();
    assert_eq!(starts.matches("--mcp-config").count(), 3, "{starts}");
    assert_eq!(starts.matches("--resume").count(), 1, "{starts}");
    let log = fs::read_to_string(&core.log).unwrap();
    assert!(log.contains("Ignoring an inherited CLAUDE_CONFIG_DIR"));
    assert_eq!(
        log.matches("Using CLAUDE_CONFIG_DIR from the login shell")
            .count(),
        1
    );
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn another_kind_of_agent_takes_a_task_over_and_is_told_of_the_conversation() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    // The other agent writes its starts as JSON, into a file of its own.
    let other = core.folder.path().join("other");
    fs::create_dir_all(&other).unwrap();
    let droid = write_mock(&other, "droid");
    // Settings always sends the paths of all agents.
    let claude = core.folder.path().join("claude.js");
    let paths = json!({ "agent": { "cliPaths": { "claude": claude, "droid": droid } } });
    core.send::<config::Set>(json!({ "config": paths })).await;
    change_column(
        &core,
        "Code Review",
        json!({ "agent_override": "droid", "handoff_context": true }),
    )
    .await;

    let task = core.working_task().await;
    agent_of(&core, &project, &task).await;
    let owner = Caller::of(Path::new(&project.path), None).await;
    let of_task = json!({ "taskId": task.id });
    let asked = async || {
        owner
            .does("kangentic_get_handoff_context", of_task.clone())
            .await
    };
    assert_eq!(asked().await, "No handoff history for this task.");

    let live = serde_json::to_value(core.send::<sessions::List>(json!({})).await).unwrap();
    let conversation = live[0]["agentSessionId"].as_str().unwrap();
    let conversation = conversation_file(&core, &project.path, conversation);
    say_in(&conversation, 1, "assistant", "The door is fixed.");
    move_to(&core, &task, "Code Review").await;
    let told = || fs::read_to_string(other.join(STARTS)).unwrap_or_default();
    until("the other agent starts", LIMIT, || !told().is_empty()).await;
    let told = told();
    let words = "You are continuing work on this task that was previously handled by Claude Code.";
    assert!(told.contains(words), "{told}");
    let history = format!(
        "<session_history_path>{}</session_history_path>",
        conversation.display()
    );
    assert!(told.contains(&history), "{told}");
    let context = asked().await;
    assert!(
        context.starts_with("Handoff from claude to droid at "),
        "{context}"
    );
    assert!(context.contains("Session history file: "), "{context}");
    let listed = core.send::<handoffs::List>(of_task).await;
    assert_eq!(listed.len(), 1);
    core.finish_run().await;
}

/// Runs the commands that a Claude has for an event, as it does, and gives back what they answered.
pub(super) fn tell_hooks(folder: &Path, settings: &Value, event: &Value) -> Vec<Value> {
    let mut answers = Vec::new();
    for command in commands_of(
        &settings["hooks"],
        event["hook_event_name"].as_str().unwrap(),
    ) {
        let mut process = Command::new("sh")
            .args(["-c", &command])
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        // A hook that reads nothing can be gone already.
        let _ = process
            .stdin
            .take()
            .unwrap()
            .write_all(event.to_string().as_bytes());
        let said = process.wait_with_output().unwrap().stdout;
        answers.extend(serde_json::from_slice::<Value>(&said).ok());
    }
    answers
}

/// `plan-exit` of `sessions.ts`: once a plan is approved, its task goes where the column says, and its agent goes on there.
#[tokio::test]
#[ignore = "needs the VM"]
async fn the_end_of_a_plan_moves_the_task_to_the_column_that_its_own_names() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let target = core.column("Code Review").await;
    change_column(&core, "Planning", json!({ "plan_exit_target_id": target })).await;
    let input = json!({ "title": "Fix the door", "description": "", "swimlane_id": core.column("To Do").await });
    let task = core
        .send::<tasks::Create>(json!({ "input": input, "projectId": null }))
        .await;
    move_to(&core, &task, "Planning").await;
    agent_of(&core, &project, &task).await;

    let folder = Path::new(&project.path);
    let session = folder
        .join(".kangentic/sessions")
        .join(session_of(&core, &project.id, &task));
    let settings = fs::read_to_string(session.join("settings.json")).unwrap();
    let settings: Value = serde_json::from_str(&settings).unwrap();
    let ended = |tool: &str| json!({ "hook_event_name": "PostToolUse", "tool_name": tool, "tool_use_id": tool, "tool_input": {} });
    tell_hooks(folder, &settings, &ended("Read"));
    sleep(Duration::from_secs(2)).await;
    assert!(core.is_in(&task.id, "Planning").await);
    tell_hooks(folder, &settings, &ended("ExitPlanMode"));
    found("the task has moved", async || {
        core.is_in(&task.id, "Code Review").await.then_some(())
    })
    .await;
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_plan_approves_itself_while_its_column_says_so() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    change_column(&core, "Planning", json!({ "plan_approval": "automatic" })).await;
    let input = json!({ "title": "Fix the door", "description": "", "swimlane_id": core.column("To Do").await });
    let task = core
        .send::<tasks::Create>(json!({ "input": input, "projectId": null }))
        .await;
    move_to(&core, &task, "Planning").await;
    agent_of(&core, &project, &task).await;

    let folder = Path::new(&project.path);
    let session = folder
        .join(".kangentic/sessions")
        .join(session_of(&core, &project.id, &task));
    let decision = || {
        let text = fs::read_to_string(session.join("plan-approval.json")).ok()?;
        serde_json::from_str::<Value>(&text).ok()
    };
    until("the plan may approve itself", LIMIT, || {
        decision().is_some_and(|decision| decision["approve"] == json!(true))
    })
    .await;

    let settings = fs::read_to_string(session.join("settings.json")).unwrap();
    let settings: Value = serde_json::from_str(&settings).unwrap();
    let asking = json!({
        "hook_event_name": "PermissionRequest",
        "tool_name": "ExitPlanMode",
        "tool_input": { "plan": "Paint it." },
        "permission_mode": "plan",
    });
    // Every hook of the prompt hears of it, and one of them answers.
    let ask = || {
        let mut answers = tell_hooks(folder, &settings, &asking);
        answers.retain(|answer| answer["hookSpecificOutput"]["decision"].is_object());
        answers
    };
    let answers = ask();
    assert_eq!(answers.len(), 1, "{answers:?}");
    let decided = &answers[0]["hookSpecificOutput"]["decision"];
    assert_eq!(decided["behavior"], json!("allow"));
    assert_eq!(decided["updatedInput"], json!({ "plan": "Paint it." }));
    assert_eq!(
        decided["updatedPermissions"][0]["mode"],
        decision().unwrap()["mode"]
    );
    let events = fs::read_to_string(session.join("events.jsonl")).unwrap();
    assert!(events.contains("plan_approval_sent"), "{events}");

    // The column's setting counts while the agent plans.
    change_column(&core, "Planning", json!({ "plan_approval": "manual" })).await;
    until("the plan waits for the owner", LIMIT, || {
        decision().is_some_and(|decision| decision["approve"] == json!(false))
    })
    .await;
    assert_eq!(ask(), Vec::<Value>::new());
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_tool_starts_a_task_and_an_agent_reads_the_shell_beside_it() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let owner = Caller::of(Path::new(&project.path), None).await;
    let input = json!({ "title": "Paint the door", "column": "Executing" });
    owner.does("kangentic_create_task", input).await;
    let made = core
        .send::<tasks::List>(json!({ "swimlaneId": null }))
        .await;
    let task = made
        .into_iter()
        .find(|task| task.title == "Paint the door")
        .unwrap();
    let agent = agent_of(&core, &project, &task).await;
    until("the agent gets its task", LIMIT, || {
        let started = fs::read_to_string(core.folder.path().join(STARTS));
        started.is_ok_and(|started| started.contains("Paint the door"))
    })
    .await;

    let read = "kangentic_get_shell_output";
    let refused = agent.call(read, json!({})).await.unwrap_err();
    assert!(
        refused.starts_with("No shell pane is open beside this session."),
        "{refused}"
    );
    let refused = owner.call(read, json!({})).await;
    assert!(refused.is_err(), "{refused:?}");
    let beside = json!({ "projectId": project.id, "owner": { "kind": "task", "taskId": task.id } });
    let shell = core.send::<sessions::StartShell>(beside).await;
    // The sum shows that the shell ran it, and did not only show what was typed.
    type_in_terminal(&core, &shell.id, "echo door-$((40 + 2))\r").await;
    found("the agent reads the shell", async || {
        let shown = agent.call(read, json!({ "lines": 20 })).await.ok()?;
        shown.contains("door-42").then_some(())
    })
    .await;
    core.finish_run().await;
}

/// Answers as `claude --print --output-format stream-json` does.
const ANSWERER: &str = r#"if (process.argv.includes('--print')) {
  if (process.argv.includes('--input-format')) {
    require('node:fs').appendFileSync(require('node:path').join(__dirname, 'chats.txt'), 'one ');
  }
  const say = (record) => console.log(JSON.stringify(record));
  const answer = () => {
    const text = 'The door is blue.';
    say({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text }] } });
    say({ type: 'result', subtype: 'success', is_error: false, result: text, total_cost_usd: 0.01 });
  };
  let asked = '';
  process.stdin.on('data', (data) => {
    asked += data;
    require('node:fs').writeFileSync(require('node:path').join(__dirname, 'asked.txt'), asked);
    if (process.argv.includes('--input-format') && String(data).includes('\n')) answer();
  });
  process.stdin.on('end', () => { if (!process.argv.includes('--input-format')) answer(); });
  return;
}"#;

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_question_of_search_is_answered_by_the_agent_that_was_chosen() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, &ANSWERER.replace('\n', " "));
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let task = core.working_task().await;
    agent_of(&core, &project, &task).await;
    // A map with no conversation on it, because the model that makes one from them is not in the container. The board's
    // tasks are enough to answer from.
    let map = json!({
        "nodes": [], "clusterings": [], "edges": [], "nodeNeighbors": [], "signature": "none", "modelTag": "none",
        "dimensions": 384, "storageBytes": 0, "builtAt": "2026-12-01T10:00:00.000Z",
    });
    let database = core
        .folder
        .path()
        .join(format!("data/projects/{}.db", project.id));
    let sql = "INSERT OR REPLACE INTO memory_meta (key, value) VALUES ('graph_projection_v11', ?)";
    Connection::open(database)
        .unwrap()
        .execute(sql, [map.to_string()])
        .unwrap();
    let ask = async |context: Value| {
        let asked = json!({
            "question": "What color is the door?", "projectId": project.id, "granularity": null,
            "requestId": "r", "context": context,
        });
        let answer = core.send::<knowledge_graph::AnswerFromGraph>(asked).await;
        serde_json::to_value(answer).unwrap()
    };
    let refused = ask(Value::Null).await;
    assert_eq!(refused["ok"], json!(false), "{refused}");

    let chosen = json!({ "knowledgeGraph": { "agent": "claude", "model": "sonnet" } });
    core.send::<config::Set>(json!({ "config": chosen })).await;
    let chats = || fs::read_to_string(core.folder.path().join("chats.txt")).unwrap_or_default();
    let mut started = Vec::new();
    for context in [
        Value::Null,
        json!({ "chatId": "c" }),
        json!({ "chatId": "c" }),
    ] {
        let answer = ask(context).await;
        assert_eq!(answer["answer"], json!("The door is blue."), "{answer}");
        assert_eq!(answer["agentName"], json!("Claude Code"), "{answer}");
        started.push(chats());
    }
    // The agent of a chat stays for the next question.
    assert!(
        !started[1].is_empty() && started[1] == started[2],
        "{started:?}"
    );
    let asked = fs::read_to_string(core.folder.path().join("asked.txt")).unwrap();
    assert!(asked.contains("What color is the door?"), "{asked}");
    core.send::<knowledge_graph::EndChat>(json!({ "chatId": "c" }))
        .await;
    core.finish_run().await;
}
