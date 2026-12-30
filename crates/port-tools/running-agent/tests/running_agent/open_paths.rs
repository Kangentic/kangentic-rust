//! What happens to an agent while somebody changes something around it: a Command Terminal whose
//! account changes, an agent that moves its own task, the shells beside a task and beside a
//! terminal, a start that waits while its model is changed, an agent that asks for its owner, a
//! terminal that gets another size, a task whose agent is unknown after a restart, an agent that
//! has lost its conversation, and the last lines of an agent in the Agent Monitor.
//!
//! The expected answers are those of `command-terminal-restart.ts`, `own-call-turn-wait.ts`,
//! `shell-pane-service.ts`, `task-runtime-override.ts`, `column-stop.ts`, `session-manager.ts`,
//! `resume-suspended.ts`, `resume-miss.ts` and `monitor-peek-tracker.ts` of 0.74.0.

use kangentic_artifact_viewer::bridge::messages::accounts;
use kangentic_core_link::Follower;

#[cfg(unix)]
use super::agents::runs;
use super::agents::{also_in_the_agent, found, type_in_terminal};
use super::between_agents::tell_hooks;
use super::columns::{TURN_OVER, heard, row};
use super::designs::keep_conversations_by_project;
use super::rest::{sessions_that, terminals, two_accounts, used_terminal};
use super::tools::{Caller, session_of};
use super::*;

/// Much shorter than the half minute after which the app waits no longer for the end of a turn.
const SOON: Duration = Duration::from_secs(12);

/// `/proc` is only in the container, where these tests run.
#[cfg(not(unix))]
const fn runs(_: u64) -> bool {
    false
}

/// What the agent that was started last has in its settings.
pub(super) fn settings_of_last_start(core: &AgentRun) -> Value {
    let starts = fs::read_to_string(core.folder.path().join(STARTS)).unwrap();
    let (_, after) = starts.rsplit_once("--settings ").unwrap();
    let file = after.split_whitespace().next().unwrap();
    serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap()
}

/// Waits until an agent is in this state.
pub(super) async fn is_now(core: &AgentRun, session: &str, state: &str) {
    found(state, async || {
        let asked = json!({ "projectId": null });
        let activity = core.send::<sessions::GetActivity>(asked).await;
        let activity = serde_json::to_value(activity).unwrap();
        (activity[session] == json!(state)).then_some(())
    })
    .await;
}

/// Tells the app through the hooks of an agent that a turn begins.
pub(super) async fn begins_a_turn(core: &AgentRun, folder: &Path, settings: &Value, session: &str) {
    let prompt = json!({ "hook_event_name": "UserPromptSubmit", "prompt": "Paint the door." });
    tell_hooks(folder, settings, &prompt);
    is_now(core, session, "thinking").await;
}

/// Tells the app that the turn is over.
pub(super) fn ends_its_turn(folder: &Path, settings: &Value) {
    tell_hooks(folder, settings, &json!({ "hook_event_name": "Stop" }));
}

/// The earlier conversations of Command Terminals: the id of each, and its name.
async fn kept(core: &AgentRun, project_id: &str) -> Vec<(Value, Value)> {
    let asked = json!({ "projectId": project_id });
    let listed = core
        .send::<sessions::ListCommandTerminalHistory>(asked)
        .await;
    let listed = serde_json::to_value(listed).unwrap();
    let listed = listed.as_array().unwrap().iter();
    listed
        .map(|one| (one["agentSessionId"].clone(), one["label"].clone()))
        .collect()
}

/// The name of a terminal stays with its conversation when that is closed. It gets another one in
/// the list of the earlier ones, and is taken off that list.
async fn is_named_closed_and_forgotten(core: &AgentRun, project_id: &str, terminal: &Value) {
    let conversation = &terminal["agentSessionId"];
    let rename = async |name: &str| {
        let asked = json!({
            "projectId": project_id, "agentSessionId": conversation, "name": name,
        });
        core.send::<sessions::RenameCommandTerminalHistory>(asked)
            .await
    };
    let named = json!({ "sessionId": terminal["id"], "name": "Garden" });
    assert!(core.send::<sessions::RenameTransient>(named).await);
    let shown = terminals(core).await.remove(0);
    assert_eq!(shown["commandTerminalLabel"], json!("Garden"));
    assert!(!rename("Shed").await, "a terminal has the conversation");

    let asked = json!({ "sessionId": terminal["id"], "options": null });
    core.send::<sessions::KillTransient>(asked).await;
    let has = |name: &str| vec![(conversation.clone(), json!(name))];
    found(
        "the conversation is an earlier one, with its name",
        async || (kept(core, project_id).await == has("Garden")).then_some(()),
    )
    .await;
    assert!(rename("Shed").await);
    assert_eq!(kept(core, project_id).await, has("Shed"));

    let asked = json!({ "projectId": project_id, "agentSessionId": conversation });
    let removed = core
        .send::<sessions::RemoveCommandTerminalHistory>(asked.clone())
        .await;
    assert!(removed);
    assert!(kept(core, project_id).await.is_empty());
    let again = core
        .send::<sessions::RemoveCommandTerminalHistory>(asked)
        .await;
    assert!(!again, "it was gone already");
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_command_terminal_goes_on_in_its_slot_under_the_account_that_the_owner_picks() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let (first, second) = two_accounts(&core).await;
    keep_conversations_by_project(&core, &project);
    let before = used_terminal(&core, &project).await;
    // Its conversation was written into the home of this one.
    assert_eq!(before["accountId"], first);
    // The mock plays no turn in a Command Terminal, and one in a turn would move only at its end.
    let id = before["id"].as_str().unwrap();
    let (folder, settings) = (Path::new(&project.path), settings_of_last_start(&core));
    begins_a_turn(&core, folder, &settings, id).await;
    ends_its_turn(folder, &settings);
    is_now(&core, id, "idle").await;

    let asked = json!({ "accountId": second });
    let switched = core.send::<accounts::SwitchTo>(asked).await;
    assert!(switched.ok, "{switched:?}");
    assert_eq!(switched.moved, 1.0, "{switched:?}");
    let after = found("the terminal runs on the other account", async || {
        let mut running = terminals(&core).await;
        assert!(running.len() < 2, "{running:?}");
        running.pop().filter(|one| one["accountId"] == second)
    })
    .await;
    assert_ne!(after["id"], before["id"]);
    for field in ["agentSessionId", "commandTerminalSlot"] {
        assert_eq!(after[field], before[field], "{field}");
    }
    assert_eq!(after["commandTerminalSlot"], json!("slot-2"));
    let conversation = before["agentSessionId"].as_str().unwrap();
    let words = format!("--resume {conversation}");
    until("its conversation goes on", LIMIT, || {
        core.started_with(&words) == 1
    })
    .await;
    // The program itself was given the home of the other account.
    let homes = fs::read_to_string(core.folder.path().join("homes.txt")).unwrap();
    assert_ne!(homes.lines().next(), homes.lines().last(), "{homes}");
    // A terminal has the conversation, so it is no earlier one.
    assert!(kept(&core, &project.id).await.is_empty());

    is_named_closed_and_forgotten(&core, &project.id, &after).await;
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_that_moves_its_own_task_works_on_until_its_turn_is_over() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let folder = Path::new(&project.path);
    let parked = json!({ "id": core.column("Testing").await, "auto_spawn": false });
    let asked = json!({ "input": parked, "projectId": null });
    core.ask("swimlane:update", asked).await;
    let task = core.working_task().await;
    core.agent_with("--session-id").await;
    let session = session_of(&core, &project.id, &task);
    let agent = Caller::of(folder, Some(&session)).await;
    let settings = settings_of_last_start(&core);
    let move_to = |column: &str| json!({ "taskId": task.id, "column": column });

    // The owner moves the card on in the middle of a turn. What the agent calls the next column is
    // not the one that comes after it now.
    begins_a_turn(&core, folder, &settings, &session).await;
    core.move_to(&task.id, "Code Review").await;
    let refused = agent
        .call("kangentic_move_task", move_to("next"))
        .await
        .unwrap_err();
    let words = "already moved from Executing to Code Review, \
        so this turn is doing Code Review's step now.";
    assert!(refused.contains(words), "{refused}");
    assert!(core.is_in(&task.id, "Code Review").await);

    let moving = agent.does("kangentic_move_task", move_to("Testing")).await;
    let words = "Your session ends when this turn does.";
    assert!(moving.contains(words), "{moving}");
    found("the card is in the other column", async || {
        core.is_in(&task.id, "Testing").await.then_some(())
    })
    .await;
    let is_running = async || {
        let running = sessions_that(&core, |one| {
            one["id"] == json!(session) && one["status"] == json!("running")
        });
        !running.await.is_empty()
    };
    // Longer than an agent takes to end that nobody waits for.
    sleep(TURN_OVER).await;
    assert!(is_running().await, "it was ended in the middle of its turn");
    ends_its_turn(folder, &settings);
    let by_the_app = Some("system".to_owned());
    until("the agent is paused after its turn", SOON, || {
        let (status, by, _) = core.left_as(&project.id);
        status == "suspended" && by == by_the_app
    })
    .await;
    found("the agent has ended", async || {
        (!is_running().await).then_some(())
    })
    .await;
    core.finish_run().await;
}

/// A shell beside an agent: its session, its process, and the mark that its process carries.
struct Shell {
    session: String,
    process: u64,
    mark: String,
}

impl Shell {
    /// Opens the shell of this owner, and has it tell about itself.
    async fn of(core: &AgentRun, asked: &Value, name: &str) -> Self {
        let shell = core.send::<sessions::StartShell>(asked.clone()).await;
        let again = core.send::<sessions::StartShell>(asked.clone()).await;
        assert_eq!(shell.id, again.id, "a second press opened a second shell");
        let file = core.folder.path().join(name);
        let line = format!("echo $$ $KANGENTIC_TASK_ID > {}\r", file.display());
        type_in_terminal(core, &shell.id, &line).await;
        let told = || {
            let told = fs::read_to_string(&file).ok()?;
            let (process, mark) = told.trim_end().split_once(' ')?;
            Some((process.parse::<u64>().ok()?, mark.to_owned()))
        };
        until("the shell tells about itself", LIMIT, || told().is_some()).await;
        let (process, mark) = told().unwrap();
        assert!(runs(process));
        Self {
            session: shell.id,
            process,
            mark,
        }
    }

    async fn is_listed(&self, core: &AgentRun) -> bool {
        let own = sessions_that(core, |one| one["id"] == json!(self.session));
        !own.await.is_empty()
    }

    async fn has_ended(&self, core: &AgentRun) {
        found("the app has let go of the shell", async || {
            (!self.is_listed(core).await).then_some(())
        })
        .await;
        until("the shell has ended", LIMIT, || !runs(self.process)).await;
    }
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_shell_ends_with_the_task_or_the_command_terminal_that_it_is_beside() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let owned_by = |owner: Value| json!({ "projectId": project.id, "owner": owner });
    let beside_terminal = owned_by(json!({ "kind": "command-terminal", "slot": "slot-2" }));
    let fields = serde_json::value::to_raw_value(&beside_terminal).unwrap();
    let asking = core.window.ask_by_name(sessions::StartShell::NAME, fields);
    let refused = asking.await.unwrap().await.unwrap_err().to_string();
    let words = "This Command Terminal is not running.";
    assert!(refused.contains(words), "{refused}");

    let task = core.working_task().await;
    core.agent_with("--session-id").await;
    let input = json!({ "projectId": project.id, "slot": "slot-2" });
    let opened = core
        .send::<sessions::SpawnTransient>(json!({ "input": input }))
        .await;
    let terminal = opened.session;
    let beside_task = owned_by(json!({ "kind": "task", "taskId": task.id }));
    let of_task = Shell::of(&core, &beside_task, "of-task.txt").await;
    let of_terminal = Shell::of(&core, &beside_terminal, "of-terminal.txt").await;
    // By this mark the app finds what a shell has left running.
    assert_eq!(of_task.mark, task.id);
    assert_eq!(of_terminal.mark, terminal.task_id);
    let agent = session_of(&core, &project.id, &task);
    for shell in [&of_task, &of_terminal] {
        assert!(![&agent, &terminal.id].contains(&&shell.session));
        assert!(shell.is_listed(&core).await);
    }

    core.move_to(&task.id, "Done").await;
    of_task.has_ended(&core).await;
    assert!(of_terminal.is_listed(&core).await);
    assert!(runs(of_terminal.process), "it is not the shell of the task");
    let asked = json!({ "sessionId": terminal.id, "options": null });
    core.send::<sessions::KillTransient>(asked).await;
    of_terminal.has_ended(&core).await;
    core.finish_run().await;
}

/// The project says what its agents start with. The task that waits says something else.
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_that_waits_for_a_place_starts_with_the_model_that_was_picked_meanwhile() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let one_at_a_time = json!({ "maxConcurrentSessionsEnabled": true, "maxConcurrentSessions": 1 });
    core.set(json!({ "agent": one_at_a_time })).await;
    let model = json!({ "id": project.id, "model": "sonnet" });
    core.send::<projects::SetDefaultModel>(model).await;
    let effort = json!({ "id": project.id, "effort": "low" });
    core.send::<projects::SetDefaultEffort>(effort).await;

    let first = core.new_task("Fix the door").await;
    core.move_to(&first, "Executing").await;
    core.agent_with("Fix the door").await;
    assert_eq!(core.started_with("--model sonnet"), 1);
    assert_eq!(core.started_with("--effort low"), 1);

    let second = core.new_task("Hang the lamp").await;
    core.move_to(&second, "Executing").await;
    found("the second task waits", async || {
        let queue = core.send::<sessions::GetQueueSnapshot>(json!({})).await;
        let is_ours = queue.global.len() == 1 && queue.global[0].task_id == second;
        is_ours.then_some(())
    })
    .await;
    let input = json!({ "taskId": second, "model": "haiku" });
    let asked = json!({ "input": input, "projectId": null });
    let picked = core.send::<tasks::SetRuntimeOverride>(asked).await;
    let picked = serde_json::to_value(picked).unwrap();
    assert_eq!(picked, json!({ "ok": true, "mode": "persisted" }));
    assert_eq!(core.started_with("Hang the lamp"), 0);

    core.move_to(&first, "To Do").await;
    core.agent_with("Hang the lamp").await;
    assert_eq!(core.started_with("--model haiku"), 1);
    assert_eq!(core.started_with("--model sonnet"), 1);
    // Nobody picked another effort.
    assert_eq!(core.started_with("--effort low"), 2);
    core.finish_run().await;
}

/// The agent asks its owner at the end of its first turn, and answers when it is told to go on.
const ASKS_AND_THEN_WORKS: &str = r"{
  const { appendFileSync } = require('node:fs');
  const { join } = require('node:path');
  const at = process.argv.indexOf('--session-id');
  const home = process.env.CLAUDE_CONFIG_DIR || join(require('node:os').homedir(), '.claude');
  const say = (uuid, text) => {
    const folder = process.env.MOCK_CLAUDE_TRANSCRIPT_FOLDER;
    const file = join(home, 'projects', folder, process.argv[at + 1] + '.jsonl');
    const message = { role: 'assistant', content: [{ type: 'text', text }] };
    const line = { type: 'assistant', uuid, timestamp: new Date().toISOString(), message };
    appendFileSync(file, JSON.stringify(line) + '\n');
  };
  if (at > 0) {
    setTimeout(() => say('first', 'Needs owner: Which color?'), 2400);
    process.stdin.on('data', (data) => {
      if (String(data).includes('Take green')) say('second', 'The door is green now.');
    });
  }
}";

#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_that_asks_for_its_owner_is_marked_as_stopped_until_it_works_again() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, ASKS_AND_THEN_WORKS);
    let project = core.project().await;
    keep_conversations_by_project(&core, &project);
    // Only a column with something to do at the end of a turn looks at what the agent said.
    let notice = json!({ "title": "The turn is over", "body": "" });
    core.give_rows("Executing", &[row("Notice", "notify", "turn_end", notice)])
        .await;
    let task = core.working_task().await;
    core.agent_with("--session-id").await;
    let session = session_of(&core, &project.id, &task);
    let rests = async || {
        let asked = json!({ "projectId": null });
        let activity = core.send::<sessions::GetActivity>(asked).await;
        let activity = serde_json::to_value(activity).unwrap();
        if activity[&session] != json!("idle") {
            return None;
        }
        let asked = json!({ "sessionId": session });
        let reason = core.send::<sessions::GetActivityReason>(asked).await;
        let reason = serde_json::to_value(reason).unwrap();
        reason["since"].is_number().then_some(reason)
    };
    let first = found("the task is marked as stopped", async || {
        let reason = rests().await?;
        (reason["stopped"] == json!(true)).then_some(reason)
    })
    .await;

    type_in_terminal(&core, &session, "Take green\r").await;
    let second = found("the next turn is over", async || {
        let reason = rests().await?;
        (reason["since"] != first["since"]).then_some(reason)
    })
    .await;
    assert_eq!(second["stopped"], Value::Null, "{second}");
    // The app reads what the agent said a moment after the turn.
    sleep(TURN_OVER).await;
    let judged = rests().await.unwrap();
    assert_eq!(judged["since"], second["since"]);
    assert_eq!(judged["stopped"], Value::Null, "{judged}");
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_terminal_that_gets_another_size_tells_every_window_and_its_agent_draws_again() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let project = core.project().await;
    let task = core.working_task().await;
    core.agent_with("--session-id").await;
    let session = session_of(&core, &project.id, &task);
    let shown = core.send::<sessions::GetFirstOutput>(json!({})).await;
    assert_eq!(shown.get(&session), Some(&true));

    let size = json!({ "sessionId": session, "cols": 91, "rows": 27 });
    let resized = core.send::<sessions::Resize>(size.clone()).await;
    assert!(resized.cols_changed, "{resized:?}");
    let told = async {
        loop {
            let told = heard(&mut pushes, sessions::OnPtyResized::METHOD).await;
            if told["cols"] == json!(91) {
                break told;
            }
        }
    };
    let told = timeout(LIMIT, told).await.unwrap();
    let expected = json!({
        "sessionId": session, "cols": 91, "rows": 27, "origin": "desktop",
    });
    assert_eq!(told, expected);
    found("the agent has drawn in the new size", async || {
        let asked = json!({ "sessionId": session, "requestId": null });
        let text = core.send::<sessions::GetScrollback>(asked).await;
        let text = serde_json::to_value(text).unwrap().to_string();
        text.contains("cols=91 rows=27").then_some(())
    })
    .await;
    let again = core.send::<sessions::Resize>(size).await;
    assert!(!again.cols_changed, "{again:?}");
    core.finish_run().await;
}

/// How often an agent was started for a new conversation, and how often for one that goes on.
fn new_and_resumed(core: &AgentRun) -> (usize, usize) {
    (
        core.started_with("--session-id"),
        core.started_with("--resume"),
    )
}

/// Writes the agent of the only task into the database of an app that has ended.
fn give_the_task_an_agent(core: &AgentRun, project_id: &str, agent: Option<&str>) {
    let file = format!("data/projects/{project_id}.db");
    let database = Connection::open(core.folder.path().join(file)).unwrap();
    let sql = "UPDATE tasks SET agent_override = ?";
    assert_eq!(database.execute(sql, [agent]).unwrap(), 1);
}

/// The task is paused and the log says why. Its conversation goes on once the agent is known again.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_task_whose_agent_is_unknown_at_the_start_is_paused_and_keeps_its_conversation() {
    let test_box = TestBox::here().unwrap();
    let mut core = AgentRun::begin(test_box).await;
    let project = core.project().await;
    let task = core.working_task().await;
    core.agent_with("--session-id").await;
    assert_eq!(new_and_resumed(&core), (1, 0));
    core.finish_run().await;
    let folder = core.folder.path().to_owned();

    give_the_task_an_agent(&core, &project.id, Some("nobody"));
    (core.process, core.window) = AgentRun::start(test_box, &folder).await;
    let paused = found("the task has a session", async || {
        let own = sessions_that(&core, |one| one["taskId"] == json!(task.id));
        own.await.pop()
    })
    .await;
    assert_eq!(paused["status"], json!("suspended"), "{paused}");
    until("the failed start is reported", LIMIT, || {
        let log = fs::read_to_string(&core.log).unwrap();
        log.lines().any(|line| {
            line.contains("[AGENT-LAUNCH] stage=preflight cause=unknown_agent")
                && line.contains("start_path=startup_recovery")
        })
    })
    .await;
    // Longer than an agent takes to start.
    sleep(TURN_OVER).await;
    assert_eq!(new_and_resumed(&core), (1, 0));
    core.finish_run().await;
    assert_eq!(core.left_as(&project.id).0, "suspended");

    give_the_task_an_agent(&core, &project.id, None);
    (core.process, core.window) = AgentRun::start(test_box, &folder).await;
    until("the conversation goes on", LIMIT, || {
        new_and_resumed(&core) == (1, 1)
    })
    .await;
    core.finish_run().await;
}

/// An agent that ends at once leaves its shell open. So the app gives a start 30 seconds, and then
/// looks at the processes twice.
const MISSED_START: Duration = Duration::from_secs(100);

/// The agent never had a turn, and says at its next start that it knows no such conversation. A
/// second try with the same one would get the same answer.
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_that_finds_no_conversation_starts_a_new_one_once_with_its_first_prompt() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let agent = core.folder.path().join("claude.js");
    let text = fs::read_to_string(&agent).unwrap();
    let plays_turns = "process.env.MOCK_CLAUDE_TURN_END = '1';";
    assert!(text.contains(plays_turns));
    fs::write(&agent, text.replace(plays_turns, "")).unwrap();
    also_in_the_agent(&core, "process.env.MOCK_CLAUDE_RESUME_MISS = '1';");

    let task = core.working_task().await;
    core.agent_with("--session-id").await;
    let running = async || {
        let running = sessions_that(&core, |one| {
            one["taskId"] == json!(task.id)
                && one["status"] == json!("running")
                && one["agentSessionId"].is_string()
        });
        let mut running = running.await;
        assert!(running.len() < 2, "{running:?}");
        running.pop()
    };
    let first = found("the agent has a conversation", async || running().await).await;
    let first = first["agentSessionId"].as_str().unwrap();
    let prompts = core.started_with("Fix the door");
    assert!(prompts > 0);

    let asked = json!({ "taskId": task.id, "projectId": null });
    core.send::<sessions::Suspend>(asked).await;
    let asked = json!({ "taskId": task.id, "resumePrompt": null, "projectId": null });
    core.send::<sessions::Resume>(asked).await;
    let words = format!("--resume {first}");
    until("the agent looks for its conversation", LIMIT, || {
        core.started_with(&words) == 1
    })
    .await;
    until("the agent starts anew", MISSED_START, || {
        new_and_resumed(&core).0 == 2
    })
    .await;
    let second = found("the new agent runs", async || {
        let agent = running().await?;
        (agent["agentSessionId"] != json!(first)).then_some(agent)
    })
    .await;
    let second = second["agentSessionId"].as_str().unwrap();
    assert_eq!(core.started_with(&format!("--session-id {second}")), 1);
    // The new conversation knows nothing of the task.
    assert_eq!(core.started_with("Fix the door"), 2 * prompts);
    sleep(TURN_OVER).await;
    assert_eq!(new_and_resumed(&core), (2, 1));
    core.finish_run().await;
}

/// Waits until a window is told `words` among the last lines of this session, and of no other one.
async fn is_shown(pushes: &mut Follower<Pushes>, session: &str, words: &str) {
    let telling = async {
        loop {
            let told = heard(pushes, monitor::OnPeek::METHOD).await;
            let peeks = told["peeks"].as_object().unwrap();
            assert!(peeks.keys().all(|id| id == session), "{told}");
            if told["peeks"][session].to_string().contains(words) {
                break;
            }
        }
    };
    let told = timeout(LIMIT, telling).await;
    assert!(told.is_ok(), "never: {words}");
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn the_agent_monitor_is_told_the_last_lines_of_an_agent_as_long_as_it_looks() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let task = core.working_task().await;
    core.agent_with("--session-id").await;
    let session = session_of(&core, &project.id, &task);
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let look = async |looks: bool| {
        let asked = json!({ "subscribed": looks, "sessionIds": null });
        core.send::<monitor::SetPeekSubscribed>(asked).await;
    };
    // The agent draws again in a new size, and each of its lines names the width.
    let resize = async |columns: u32| {
        let size = json!({ "sessionId": session, "cols": columns, "rows": 27 });
        let resized = core.send::<sessions::Resize>(size).await;
        assert!(resized.cols_changed, "{resized:?}");
    };

    // What is there comes at once, and what the agent prints later comes by itself.
    look(true).await;
    is_shown(&mut pushes, &session, "at width").await;
    resize(91).await;
    is_shown(&mut pushes, &session, "at width 91").await;

    look(false).await;
    resize(77).await;
    // Several times as long as the app waits between two looks.
    let told = is_shown(&mut pushes, &session, "at width 77");
    let told = timeout(TURN_OVER, told).await;
    assert!(told.is_err(), "nobody looks any more");
    look(true).await;
    is_shown(&mut pushes, &session, "at width 77").await;
    core.finish_run().await;
}
