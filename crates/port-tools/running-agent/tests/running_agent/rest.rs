//! Two agents that belong to no task: the agent of a workflow, which goes on under another account,
//! and a Command Terminal, which is back after a restart of the app and is found among the earlier
//! conversations once it is closed.
//!
//! The expected answers are those of `account-session-move.ts`, `command-terminal-restore.ts` and
//! `command-terminal-history.ts` of 0.74.0.

use kangentic_artifact_viewer::bridge::messages::accounts;

use super::agents::{also_in_the_agent, conversation_file, found, type_in_terminal};
use super::columns::heard;
use super::task_window::say_in;
use super::*;

/// Gives the default home a login, and writes down the home of each start in a terminal.
const HOME_OF_EACH_START: &str = "{ \
    const { join } = require('node:path'); \
    process.env.CLAUDE_CONFIG_DIR ??= join(process.env.HOME, '.claude'); \
    if (process.stdin.isTTY && process.argv[2] !== 'auth') \
    require('node:fs').appendFileSync(join(__dirname, 'homes.txt'), \
    process.env.CLAUDE_CONFIG_DIR + '\\n'); \
    }";

/// The sessions of the app that `is_it` picks.
pub(super) async fn sessions_that(core: &AgentRun, is_it: impl Fn(&Value) -> bool) -> Vec<Value> {
    let live = core.send::<sessions::List>(json!({})).await;
    let live = serde_json::to_value(live).unwrap();
    let live = live.as_array().unwrap().iter();
    live.filter(|one| is_it(one)).cloned().collect()
}

/// Signs in to a second account, and gives the id of the first and of the second.
pub(super) async fn two_accounts(core: &AgentRun) -> (Value, Value) {
    also_in_the_agent(core, HOME_OF_EACH_START);
    let own_home = core.folder.path().join("home/.claude");
    fs::create_dir_all(&own_home).unwrap();
    let login = json!({ "email": "one@example.com" });
    fs::write(own_home.join(".mock-auth.json"), login.to_string()).unwrap();

    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let asked = json!({ "request": { "agent": "claude" } });
    let started = core.send::<accounts::StartLogin>(asked).await;
    let started = serde_json::to_value(started).unwrap();
    assert_eq!(started["ok"], json!(true), "{started}");
    heard(&mut pushes, accounts::OnLoginEnded::METHOD).await;
    found("both accounts are signed in", async || {
        let list = core.send::<accounts::List>(json!({})).await;
        let list = serde_json::to_value(list).unwrap();
        let mut cards = list["cards"].as_array().unwrap().iter();
        let card = cards.find(|card| card["agent"] == json!("claude"))?;
        let of_kind = |kind: &str| {
            let mut rows = card["accounts"].as_array().unwrap().iter();
            // A row is there before somebody has looked who is signed in.
            let row = rows.find(|row| row["kind"] == json!(kind) && row["email"].is_string());
            row.map(|row| row["id"].clone())
        };
        Some((of_kind("default")?, of_kind("folder")?))
    })
    .await
}

/// The workflow's agent, once it runs and has a conversation.
async fn workflow_agent(core: &AgentRun, workflow: &Value) -> Option<Value> {
    let running = sessions_that(core, |one| {
        one["workflowId"] == *workflow && one["status"] == json!("running")
    });
    let mut running = running.await;
    assert!(running.len() < 2, "{running:?}");
    let agent = running.pop()?;
    agent["agentSessionId"].is_string().then_some(agent)
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn the_agent_of_a_workflow_goes_on_under_the_account_that_the_owner_picks() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let (first, second) = two_accounts(&core).await;
    core.set(json!({ "workflows": { "agent": "claude", "model": "haiku" } }))
        .await;
    let project = core.project().await;
    let asked = json!({ "projectId": project.id, "sourceTaskId": null });
    let workflow = core.ask("workflow:create", asked).await["id"].clone();
    let asked = json!({ "projectId": project.id, "workflowId": workflow, "cols": 100, "rows": 30 });
    let opened = core.ask("workflow:agentOpen", asked.clone()).await;
    assert_eq!(opened["unavailable"], Value::Null, "{opened}");

    let before = found("the agent has a conversation", async || {
        workflow_agent(&core, &workflow).await
    })
    .await;
    // An agent in a turn would move only at its end.
    let id = before["id"].as_str().unwrap();
    found("the agent has ended its first turn", async || {
        let asked = json!({ "sessionId": id });
        let events = core.send::<sessions::GetEvents>(asked).await;
        let events = serde_json::to_value(events).unwrap();
        let mut events = events.as_array()?.iter();
        events.find(|one| one["type"] == json!("idle"))?;
        let asked = json!({ "projectId": null });
        let activity = core.send::<sessions::GetActivity>(asked).await;
        let activity = serde_json::to_value(activity).unwrap();
        (activity[id] == json!("idle")).then_some(())
    })
    .await;

    let other = if before["accountId"] == first {
        &second
    } else {
        &first
    };
    let asked_to = json!({ "accountId": other });
    let switched = core.send::<accounts::SwitchTo>(asked_to).await;
    assert!(switched.ok, "{switched:?}");
    assert_eq!(switched.moved, 1.0, "{switched:?}");
    let after = found("the agent runs on the other account", async || {
        let agent = workflow_agent(&core, &workflow).await?;
        (agent["accountId"] == *other).then_some(agent)
    })
    .await;
    assert_eq!(after["agentSessionId"], before["agentSessionId"]);
    let conversation = before["agentSessionId"].as_str().unwrap();
    let words = format!("--resume {conversation}");
    until("its conversation goes on", LIMIT, || {
        core.started_with(&words) == 1
    })
    .await;
    // The program itself was given the home of the other account.
    let homes = fs::read_to_string(core.folder.path().join("homes.txt")).unwrap();
    assert_ne!(homes.lines().next(), homes.lines().last(), "{homes}");
    // The window of the workflow finds the agent that runs, and starts no other.
    let opened = core.ask("workflow:agentOpen", asked).await;
    assert_eq!(opened["session"]["id"], after["id"], "{opened}");
    core.finish_run().await;
}

/// The Command Terminals that run and have a conversation.
pub(super) async fn terminals(core: &AgentRun) -> Vec<Value> {
    sessions_that(core, |one| {
        one["transient"] == json!(true)
            && one["status"] == json!("running")
            && one["agentSessionId"].is_string()
    })
    .await
}

/// The conversations that the list of earlier ones has.
async fn earlier(core: &AgentRun, project_id: &str) -> Vec<Value> {
    let asked = json!({ "projectId": project_id });
    let listed = core
        .send::<sessions::ListCommandTerminalHistory>(asked)
        .await;
    let listed = serde_json::to_value(listed).unwrap();
    let listed = listed.as_array().unwrap().iter();
    listed.map(|one| one["agentSessionId"].clone()).collect()
}

/// What the search of the earlier conversations answers.
async fn searched(core: &AgentRun, project_id: &str, words: &str) -> Value {
    let asked = json!({ "projectId": project_id, "query": words });
    let answer = core
        .send::<sessions::SearchCommandTerminalHistory>(asked)
        .await;
    serde_json::to_value(answer).unwrap()
}

/// Has the agent keep its conversations in the folder that is named after the project's path, as
/// Claude does.
pub(super) fn keeps_conversations_by_project(core: &AgentRun, project_path: &str) {
    let kept_in = project_path.replace(|sign: char| !sign.is_ascii_alphanumeric(), "-");
    let agent = core.folder.path().join("claude.js");
    let text = fs::read_to_string(&agent).unwrap();
    fs::write(&agent, text.replace("'w'", &json!(kept_in).to_string())).unwrap();
}

/// A Command Terminal in the second slot in which somebody has typed and an agent has answered.
pub(super) async fn used_terminal(
    core: &AgentRun,
    project: &kangentic_shared_types::Project,
) -> Value {
    let input = json!({ "projectId": project.id, "slot": "slot-2" });
    core.send::<sessions::SpawnTransient>(json!({ "input": input }))
        .await;
    let terminal = found("the terminal has a conversation", async || {
        terminals(core).await.pop()
    })
    .await;
    // A conversation nobody wrote in is not worth keeping.
    type_in_terminal(core, terminal["id"].as_str().unwrap(), "hello\r").await;
    found("what was typed counts", async || {
        let terminals = terminals(core).await;
        let is_used = |one: &Value| one["hasUserInput"] == json!(true);
        terminals.iter().any(is_used).then_some(())
    })
    .await;
    let conversation = terminal["agentSessionId"].as_str().unwrap();
    let file = conversation_file(core, &project.path, conversation);
    say_in(&file, 1, "user", "Where is the purple ladder?");
    say_in(&file, 2, "assistant", "It leans on the shed.");
    terminal
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_command_terminal_is_back_after_a_restart_and_is_found_once_it_is_closed() {
    let test_box = TestBox::here().unwrap();
    let mut core = AgentRun::begin(test_box).await;
    let project = core.project().await;
    keeps_conversations_by_project(&core, &project.path);
    let before = used_terminal(&core, &project).await;
    let conversation = before["agentSessionId"].clone();
    let words = format!("--resume {}", conversation.as_str().unwrap());
    assert_eq!(core.started_with(&words), 0);

    core.finish_run().await;
    let folder = core.folder.path().to_owned();
    (core.process, core.window) = AgentRun::start(test_box, &folder).await;
    let asked = json!({ "projectId": project.id });
    let are_back = core
        .send::<sessions::WaitForCommandTerminalRestore>(asked)
        .await;
    assert!(are_back, "the panel would open without its terminals");
    let after = found("the terminal is back", async || {
        terminals(&core).await.pop()
    })
    .await;
    assert_eq!(after["agentSessionId"], conversation);
    assert_eq!(after["commandTerminalSlot"], json!("slot-2"));
    until("its conversation goes on", LIMIT, || {
        core.started_with(&words) == 1
    })
    .await;
    assert_eq!(terminals(&core).await.len(), 1);
    assert_eq!(earlier(&core, &project.id).await, Vec::<Value>::new());

    let asked = json!({ "sessionId": after["id"], "options": null });
    core.send::<sessions::KillTransient>(asked).await;
    found("the conversation is an earlier one", async || {
        (earlier(&core, &project.id).await == [conversation.clone()]).then_some(())
    })
    .await;
    assert_eq!(terminals(&core).await, Vec::<Value>::new());
    let answer = found("its words are found", async || {
        let answer = searched(&core, &project.id, "ladder").await;
        let has_hit = !answer["hits"].as_array().unwrap().is_empty();
        has_hit.then_some(answer)
    })
    .await;
    assert_eq!(answer["indexingOff"], json!(false), "{answer}");
    let hits = answer["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1, "{answer}");
    assert_eq!(hits[0]["agentSessionId"], conversation);
    let snippet = hits[0]["snippet"].as_str().unwrap();
    assert!(snippet.contains("purple ladder"), "{answer}");
    let nothing = searched(&core, &project.id, "giraffe").await;
    assert_eq!(nothing, json!({ "indexingOff": false, "hits": [] }));
    core.set(json!({ "knowledgeGraph": { "indexingEnabled": false } }))
        .await;
    let off = searched(&core, &project.id, "ladder").await;
    assert_eq!(off, json!({ "indexingOff": true, "hits": [] }));
    core.finish_run().await;
}
