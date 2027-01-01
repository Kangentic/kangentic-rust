//! What the app types into an agent, and what it refuses to type: a message to an agent that is
//! still starting, one that is called off, one beside the owner's draft, one at a permission
//! prompt, and one that the agent shows no sign of. Then what counts as the owner's word: a plan
//! that may approve itself, and a yes to the reset of running work or to a move to another project.
//! Last, what decides when a turn is over and whose it is: a command in the background, an agent that left plan
//! mode by itself, a row that has used up its limit, and one that waits for the owner's words.
//! Tools for a project end the file.

use super::agents::{
    agents_that_run, also_in_the_agent, conversation_file, found, type_in_terminal,
};
use super::between_agents::tell_hooks;
use super::by_itself::{Plan, plan};
use super::columns::{TURN_OVER, heard, row};
use super::designs::keep_conversations_by_project;
use super::open_paths::is_now;
use super::task_window::{git_in, say_in};
use super::tools::Caller;
use super::workflows::number_of;
use super::*;

const SEND: &str = "kangentic_send_session_message";

/// Keeps an agent from showing that it has started until the file `go` is there. What it gets until
/// then is in `early.txt`.
pub(super) const WAITS_FOR_GO: &str = "if (process.stdin.isTTY) {
  const { existsSync, appendFileSync, writeFileSync } = require('node:fs');
  const at = (name) => require('node:path').join(__dirname, name);
  if (!existsSync(at('go'))) {
    process.stdin.setRawMode(true);
    const early = (data) => appendFileSync(at('early.txt'), data);
    process.stdin.on('data', early);
    writeFileSync(at('waits'), '');
    const looking = setInterval(() => {
      if (!existsSync(at('go'))) return;
      clearInterval(looking);
      process.stdin.off('data', early);
      delete require.cache[__filename];
      require(__filename);
    }, 100);
    return;
  }
}";

/// Turns the paste mode off when something is pasted, as an agent does that has just opened a
/// dialog.
const OPENS_A_DIALOG: &str = r"process.stdin.on('data', (data) => {
  if (String(data).includes('\x1b[200~')) process.stdout.write('\x1b[?2004l');
});";

/// An agent of a task: its session, and what its hooks run.
struct Agent {
    task: String,
    session: String,
    settings: Value,
}

/// Changes a word in the program of the agent, for the starts after it.
fn change_agent(core: &AgentRun, old: &str, new: &str) {
    let agent = core.folder.path().join("claude.js");
    let text = fs::read_to_string(&agent).unwrap();
    assert!(text.contains(old), "{text}");
    fs::write(&agent, text.replace(old, new)).unwrap();
}

/// What is written down of each message with these words, the oldest first.
fn states_of(core: &AgentRun, project_id: &str, words: &str) -> Vec<String> {
    let database = core.database(project_id);
    let sql = "SELECT status FROM session_messages_sent WHERE instr(message, ?) > 0 ORDER BY rowid";
    let mut statement = database.prepare(sql).unwrap();
    let rows = statement.query_map([words], |row| row.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

/// The newest session of a task, and the id of its conversation.
fn newest_session(core: &AgentRun, project_id: &str, task: &str) -> Option<(String, String)> {
    let database = core.database(project_id);
    let sql = "SELECT id, agent_session_id FROM sessions
        WHERE task_id = ? AND agent_session_id IS NOT NULL ORDER BY rowid DESC LIMIT 1";
    let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?));
    database.query_row(sql, [task], read).ok()
}

/// How often an agent got these words, typed or at its start.
fn times(core: &AgentRun, words: &str) -> usize {
    let read = fs::read_to_string(&core.read).unwrap_or_default();
    read.matches(words).count() + core.started_with(words)
}

/// How often Enter was pressed for a message that was pasted.
fn enters_after(core: &AgentRun, message: &str) -> usize {
    let read = fs::read_to_string(&core.read).unwrap();
    let pasted = format!("\x1b[200~{message}\x1b[201~");
    let (_, after) = read
        .split_once(&pasted)
        .unwrap_or_else(|| panic!("not pasted: {read:?}"));
    let own = after.split("\x1b[200~").next().unwrap();
    own.matches('\r').count()
}

async fn comment(core: &AgentRun, task: &str, words: &str) -> ChangesCommentResultOutcome {
    let input = json!({
        "file": "a.txt", "lines": "1-2", "view": "working", "diff": "+one", "comment": words,
    });
    let asked = json!({ "taskId": task, "input": input, "projectId": null });
    core.send::<tasks::SendChangesComment>(asked).await.outcome
}

/// A task in Executing whose agent has ended its first turn.
async fn agent_at_rest(core: &AgentRun, title: &str) -> Agent {
    let task = core.new_task(title).await;
    core.move_to(&task, "Executing").await;
    at_rest(core, task).await
}

/// The agent of a task that has just started one, once its first turn is over.
async fn at_rest(core: &AgentRun, task: String) -> Agent {
    let project = core.project().await;
    let look = async || newest_session(core, &project.id, &task);
    let (session, _) = found("the task has a session", look).await;
    let folder = Path::new(&project.path)
        .join(".kangentic/sessions")
        .join(&session);
    let ended = folder.join("turn-end.emitted");
    until("the first turn is over", LIMIT, || ended.exists()).await;
    let owner = Caller::of(Path::new(&project.path), None).await;
    let first = json!({ "taskId": task, "since": 0, "timeoutMs": 30_000 });
    owner.does("kangentic_wait_for_turn", first).await;
    is_now(core, &session, "idle").await;
    let settings = fs::read_to_string(folder.join("settings.json")).unwrap();
    Agent {
        task,
        session,
        settings: serde_json::from_str(&settings).unwrap(),
    }
}

impl Agent {
    /// Runs the hooks of the agent for an event.
    fn tells(&self, project: &Path, event: &Value) -> Vec<Value> {
        tell_hooks(project, &self.settings, event)
    }

    async fn begins_a_turn(&self, core: &AgentRun, project: &Path) {
        let prompt = json!({ "hook_event_name": "UserPromptSubmit", "prompt": "Paint the door." });
        self.tells(project, &prompt);
        is_now(core, &self.session, "thinking").await;
    }
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_that_is_still_starting_gets_a_message_once_and_one_called_off_never() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, &WAITS_FOR_GO.replace('\n', " "));
    let project = core.project().await;
    let folder = core.folder.path().to_owned();
    let (go, waits) = (folder.join("go"), folder.join("waits"));
    let early = || fs::read_to_string(folder.join("early.txt")).unwrap_or_default();
    let (called_off, kept, at_once) = ("Take the red one.", "Take the blue one.", "Hurry up.");

    // The task goes back to To Do before its agent has shown anything.
    let task = core.new_task("Fix the door").await;
    let telling = async {
        until("the agent is starting", LIMIT, || waits.exists()).await;
        let told = comment(&core, &task, called_off).await;
        assert_eq!(told, ChangesCommentResultOutcome::Sent);
    };
    tokio::join!(core.move_to(&task, "Executing"), telling);
    assert_eq!(states_of(&core, &project.id, called_off), ["held"]);
    core.move_to(&task, "To Do").await;
    until("the message is called off", LIMIT, || {
        states_of(&core, &project.id, called_off) == ["cleared"]
    })
    .await;

    fs::remove_file(&waits).unwrap();
    let telling = async {
        until("the next agent is starting", LIMIT, || waits.exists()).await;
        let told = comment(&core, &task, kept).await;
        assert_eq!(told, ChangesCommentResultOutcome::Sent);
        let owner = Caller::of(Path::new(&project.path), None).await;
        let now = json!({ "taskId": task, "message": at_once });
        let refused = owner.call(SEND, now).await.unwrap_err();
        let words = "(the agent has not shown it started)";
        assert!(refused.contains(words), "{refused}");
        // Longer than a paste takes.
        sleep(Duration::from_secs(2)).await;
        fs::write(&go, "").unwrap();
    };
    tokio::join!(core.move_to(&task, "Executing"), telling);
    until("the agent has the message", LIMIT, || {
        times(&core, kept) > 0
    })
    .await;
    until("it is written down", LIMIT, || {
        states_of(&core, &project.id, kept) == ["delivered_from_hold"]
    })
    .await;
    // Longer than the turn after which it could come once more.
    sleep(TURN_OVER).await;
    assert_eq!(times(&core, kept), 1);
    for never in [called_off, at_once] {
        assert_eq!(times(&core, never), 0, "{never}");
    }
    let early = early();
    for words in [called_off, kept, at_once] {
        assert!(!early.contains(words), "{early:?}");
    }
    assert_eq!(states_of(&core, &project.id, called_off), ["cleared"]);
    core.finish_run().await;
}

/// The column's message takes the place of a draft, and the window is told what was lost. A command
/// is typed, because an agent does not run one that is pasted. More than one line is pasted,
/// because the end of each would send it.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_message_clears_the_owners_draft_a_command_is_typed_and_lines_are_pasted() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let place = json!({ "x": 0.0, "y": 0.0, "width": 1200.0, "height": 800.0 });
    let now = json!({
        "focused": true, "minimized": false, "maximized": false, "bounds": place, "dark": true,
    });
    core.ask("window.stands", json!({ "page": null, "now": now }))
        .await;
    let columns = [
        ("Code Review", "Look at the hinge."),
        ("Testing", "/oil the hinge"),
    ];
    for (column, message) in columns {
        let message = json!({ "message": message });
        core.give_rows(column, &[row("Say", "send_message", "enter", message)])
            .await;
    }
    let agent = agent_at_rest(&core, "Fix the door").await;
    let has = |typed: &str| core.has_read(typed);

    type_in_terminal(&core, &agent.session, "my own words").await;
    until("the draft stands", LIMIT, || has("my own words")).await;
    core.move_to(&agent.task, "Code Review").await;
    until("the message takes its place", LIMIT, || {
        has("my own words\x15Look at the hinge.\r")
    })
    .await;
    let told = heard(&mut pushes, tasks::OnAutoCommandResult::METHOD).await;
    let told = &told["result"];
    assert_eq!(told["discardedDraft"], json!("my own words"), "{told}");
    assert_eq!(told["command"], json!("Look at the hinge."), "{told}");
    core.ran(&agent.task, "Say: succeeded, Sent with the move.")
        .await;
    sleep(TURN_OVER).await;
    is_now(&core, &agent.session, "idle").await;

    // The Esc closes the list of commands that an agent opens for the first sign.
    core.move_to(&agent.task, "Testing").await;
    until("the command is typed", LIMIT, || {
        has("/oil the hinge\x1b\r")
    })
    .await;
    assert!(!has("\x1b[200~/oil"));
    sleep(TURN_OVER).await;
    is_now(&core, &agent.session, "idle").await;

    let lines = "Sand the door.\nPaint it blue.";
    let say = json!({ "message": lines });
    core.give_rows("Code Review", &[row("Say", "send_message", "enter", say)])
        .await;
    core.move_to(&agent.task, "Code Review").await;
    until("both lines are pasted", LIMIT, || {
        has(&format!("\x1b[200~{lines}\x1b[201~\r"))
    })
    .await;
    sleep(TURN_OVER).await;
    assert_eq!(enters_after(&core, lines), 1);
    assert_eq!(times(&core, lines), 1);
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn nothing_is_typed_at_a_permission_prompt_or_to_an_agent_that_has_ended() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let folder = Path::new(&project.path);
    let agent = agent_at_rest(&core, "Fix the door").await;
    let owner = Caller::of(folder, None).await;
    let send = async |message: &str, when: &str| {
        let asked = json!({ "taskId": agent.task, "message": message, "deliverWhen": when });
        owner.call(SEND, asked).await
    };
    let (at_once, later, too_late) = ("Hurry up.", "Take the blue one.", "Take the red one.");

    agent.begins_a_turn(&core, folder).await;
    let call = json!({ "command": "ls" });
    for event in ["PreToolUse", "PermissionRequest"] {
        let event = json!({
            "hook_event_name": event, "tool_name": "Bash", "tool_use_id": "call-1",
            "tool_input": call, "permission_mode": "default",
        });
        agent.tells(folder, &event);
    }
    is_now(&core, &agent.session, "permission").await;
    let refused = send(at_once, "now").await.unwrap_err();
    assert!(
        refused.contains("(a permission prompt is open)"),
        "{refused}"
    );
    let waits = send(later, "idle").await.unwrap();
    assert!(waits.contains("\"queued\""), "{waits}");
    // Longer than a paste takes.
    sleep(Duration::from_secs(2)).await;
    assert_eq!((times(&core, at_once), times(&core, later)), (0, 0));

    let ended = json!({
        "hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_use_id": "call-1",
        "tool_input": call,
    });
    agent.tells(folder, &ended);
    agent.tells(folder, &json!({ "hook_event_name": "Stop" }));
    until("the one that waited comes", LIMIT, || {
        times(&core, later) == 1
    })
    .await;
    until("it is written down", LIMIT, || {
        states_of(&core, &project.id, later) == ["queued"]
    })
    .await;
    assert_eq!(states_of(&core, &project.id, at_once), ["refused"]);

    // The next one waits for the end of a turn, and the agent ends first.
    sleep(TURN_OVER).await;
    agent.begins_a_turn(&core, folder).await;
    let waits = send(too_late, "idle").await.unwrap();
    assert!(waits.contains("\"queued\""), "{waits}");
    let of_task = json!({ "taskId": agent.task, "projectId": null });
    core.send::<sessions::Suspend>(of_task).await;
    until("it has failed", LIMIT, || {
        states_of(&core, &project.id, too_late) == ["failed"]
    })
    .await;
    let again = json!({ "taskId": agent.task, "resumePrompt": null, "projectId": null });
    core.send::<sessions::Resume>(again).await;
    until("the agent is back", LIMIT, || {
        core.started_with("--resume") == 1
    })
    .await;
    sleep(TURN_OVER).await;
    assert_eq!((times(&core, at_once), times(&core, too_late)), (0, 0));
    core.finish_run().await;
}

/// The second Enter helps when the first was lost. At a dialog it could confirm what nobody has
/// read, so there it is not pressed.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_paste_without_a_sign_gets_a_second_enter_but_not_when_a_dialog_has_opened() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    // It reads what is pasted, and begins no turn.
    change_agent(&core, "TURN_ON_INPUT = '1'", "TURN_ON_INPUT = '0'");
    let project = core.project().await;
    let owner = Caller::of(Path::new(&project.path), None).await;
    let silent = agent_at_rest(&core, "Fix the door").await;
    also_in_the_agent(&core, &OPENS_A_DIALOG.replace('\n', " "));
    let in_dialog = agent_at_rest(&core, "Hang the door").await;

    let cases = [
        (
            &silent,
            "Take the blue one.",
            "but agent emitted no signal",
            2,
        ),
        (&in_dialog, "Take the red one.", "Skipped retry", 1),
    ];
    for (agent, message, words, _) in &cases {
        let asked = json!({ "taskId": agent.task, "message": message });
        let failed = owner.call(SEND, asked).await.unwrap_err();
        let start = format!("Delivery to session {} failed: ", agent.session);
        assert!(failed.starts_with(&start), "{failed}");
        assert!(failed.contains(words), "{failed}");
        assert_eq!(states_of(&core, &project.id, message), ["failed"]);
    }
    // Longer than the wait before a second Enter.
    sleep(TURN_OVER).await;
    for (_, message, _, enters) in cases {
        assert_eq!(enters_after(&core, message), enters, "{message}");
    }
    core.finish_run().await;
}

/// Adds the call of a tool and its answer to a conversation. The answer has the mark by which the
/// app finds its question.
fn add_answer_of_a_tool(conversation: &Path, answer: &str) {
    let name = "mcp__kangentic__kangentic_move_task";
    let call = json!({ "type": "tool_use", "id": "call-1", "name": name, "input": {} });
    let result = json!({ "type": "tool_result", "tool_use_id": "call-1", "content": answer });
    let line = |id: &str, role: &str, block: &Value| {
        json!({
            "type": role,
            "uuid": id,
            "timestamp": "2026-12-01T10:00:00.000Z",
            "message": { "role": role, "content": [block] },
        })
    };
    let before = fs::read_to_string(conversation).unwrap_or_default();
    let (call, result) = (
        line("call", "assistant", &call),
        line("result", "user", &result),
    );
    fs::write(conversation, format!("{before}{call}\n{result}\n")).unwrap();
}

/// An agent that sends "Yes" to another one has not said it for the owner.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_yes_that_another_agent_sends_resets_nothing_and_the_owners_does() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    start_repository_beside(&project.path);
    let folder = Path::new(&project.path);
    let working = agent_at_rest(&core, "Fix the door").await;
    let number = number_of(&core, &working.task).await.to_string();
    let (terminal, conversation) = core.command_terminal(&project.id, &project.path).await;
    let in_terminal = Caller::of(folder, Some(&terminal)).await;
    let asks = async || {
        let back = json!({ "taskId": number, "column": "To Do" });
        let answer = in_terminal.call("kangentic_move_task", back).await;
        answer.unwrap_or_else(|refusal| refusal)
    };

    let question = asks().await;
    assert!(
        question.contains("This resets 1 running task."),
        "{question}"
    );
    add_answer_of_a_tool(&conversation, &question);
    let asked = format!("This resets 1 running task.\n- Task #{number}\nDo you want to proceed?");
    say_in(&conversation, 2, "assistant", &asked);

    let other = Caller::of(folder, Some(&working.session)).await;
    let yes = json!({ "sessionId": terminal, "message": "Yes" });
    // The mock plays no turn in a Command Terminal, so the sender may hear that nothing showed.
    // What counts is that the words have gone in.
    let sent = found("the terminal takes a message", async || {
        let sent = other.call(SEND, yes.clone()).await;
        let is_starting = |refusal: &String| refusal.contains("has not shown it started");
        (!sent.as_ref().is_err_and(is_starting)).then_some(sent)
    })
    .await;
    assert!(core.has_read("\x1b[200~Yes\x1b[201~"), "{sent:?}");
    say_in(&conversation, 3, "user", "Yes");
    let waits = asks().await;
    let words = "There is no answer to this question yet.";
    assert!(waits.contains(words), "{waits}");
    assert!(core.is_in(&working.task, "Executing").await);

    say_in(&conversation, 4, "assistant", &asked);
    say_in(&conversation, 5, "user", "Yes, do it.");
    let moved = asks().await;
    assert!(core.is_in(&working.task, "To Do").await, "{moved}");
    core.finish_run().await;
}

/// The move to another project deletes the worktree with all that is in it, so it waits for the owner.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_started_task_goes_to_another_project_after_the_owners_yes_and_leaves_no_agent() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    start_repository_beside(&project.path);
    let own_folders = json!({ "overrides": { "git": { "worktreesEnabled": true } } });
    core.send::<config::SetProjectOverrides>(own_folders).await;
    let guard = RunGuard::new(&core.folder.path().join("data")).unwrap();
    let garden = guard.test_projects_dir().join("garden");
    fs::create_dir_all(&garden).unwrap();
    let path = garden.to_str().unwrap();
    start_repository_beside(path);

    let working = agent_at_rest(&core, "Fix the door").await;
    let number = number_of(&core, &working.task).await.to_string();
    let ours = async || {
        let tasks = core.ask("task:list", json!({ "swimlaneId": null })).await;
        let mut tasks = tasks.as_array().unwrap().iter();
        tasks.find(|one| one["id"] == json!(working.task)).cloned()
    };
    let worktree = ours().await.unwrap();
    let worktree = PathBuf::from(worktree["worktree_path"].as_str().unwrap());
    assert_ne!(worktree, Path::new(&project.path));
    fs::write(worktree.join("hinge.txt"), "made of brass").unwrap();

    let (terminal, conversation) = core.command_terminal(&project.id, &project.path).await;
    let in_terminal = Caller::of(Path::new(&project.path), Some(&terminal)).await;
    in_terminal
        .does("kangentic_register_project", json!({ "path": path }))
        .await;
    until("both agents run", LIMIT, || agents_that_run(&core) == 2).await;
    let asks = async || {
        let there = json!({ "taskId": number, "targetProject": "garden" });
        let answer = in_terminal.call("kangentic_move_task_to_project", there);
        answer.await.unwrap_or_else(|refusal| refusal)
    };

    let question = asks().await;
    for lost in ["a live agent", "1 uncommitted file"] {
        assert!(question.contains(lost), "{question}");
    }
    assert!(ours().await.is_some(), "{question}");
    assert!(worktree.join("hinge.txt").exists(), "{question}");
    assert_eq!(agents_that_run(&core), 2);

    add_answer_of_a_tool(&conversation, &question);
    let asked = format!(
        "This moves task #{number} \"Fix the door\" from the project \"{}\" to the project \"garden\".\n\
         Do you want to move it?",
        project.name
    );
    say_in(&conversation, 2, "assistant", &asked);
    say_in(&conversation, 3, "user", "Yes, move it.");
    let moved = asks().await;
    assert!(moved.contains("Moved \"Fix the door\""), "{moved}");
    assert!(ours().await.is_none(), "{moved}");
    until("its worktree is gone", LIMIT, || !worktree.exists()).await;
    until("its agent has ended", LIMIT, || agents_that_run(&core) == 1).await;
    let there = json!({ "project": "garden" });
    let there = in_terminal.does("kangentic_list_tasks", there).await;
    assert!(there.contains("Fix the door"), "{there}");
    core.finish_run().await;
}

/// A Command Terminal wants a repository. The core has written in it already, so nothing is copied
/// over that.
pub(super) fn start_repository_beside(path: &str) {
    git_in(
        path,
        &["init", "--quiet", "--template=", "--initial-branch=main"],
    );
    git_in(path, &["commit", "--quiet", "--allow-empty", "-m", "First"]);
}

/// The agent of a task may ask for a reset only in a turn that its owner
/// began.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_tasks_agent_may_ask_for_a_reset_only_when_its_owner_wrote_to_it() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let folder = Path::new(&project.path);
    // The mock keeps its conversation where Claude does, so the app reads one file from the start.
    keep_conversations_by_project(&core, &project);
    let asking = agent_at_rest(&core, "Fix the door").await;
    let working = agent_at_rest(&core, "Hang the door").await;
    let (_, conversation) = newest_session(&core, &project.id, &asking.task).unwrap();
    let conversation = conversation_file(&core, &project.path, &conversation);
    let number = number_of(&core, &working.task).await.to_string();
    let back = json!({ "taskId": number, "column": "To Do" });
    let agent = Caller::of(folder, Some(&asking.session)).await;
    let asks = async || {
        let answer = agent.call("kangentic_move_task", back.clone()).await;
        answer.unwrap_or_else(|refusal| refusal)
    };

    // The other agent asks for it.
    let words = "Put the other one back.";
    let other = Caller::of(folder, Some(&working.session)).await;
    let message = json!({ "taskId": asking.task, "message": words });
    let sent = other.does(SEND, message).await;
    assert!(sent.contains("\"delivered\""), "{sent}");
    sleep(TURN_OVER).await;
    is_now(&core, &asking.session, "idle").await;
    asking.begins_a_turn(&core, folder).await;
    say_in(&conversation, 1, "user", words);
    let refused = asks().await;
    assert!(
        refused.contains("has running work: a live agent."),
        "{refused}"
    );
    assert!(refused.starts_with("Refused: "), "{refused}");

    say_in(&conversation, 2, "user", "Please move the hinges first.");
    let question = asks().await;
    assert!(
        question.contains("This resets 1 running task."),
        "{question}"
    );
    assert!(core.is_in(&working.task, "Executing").await);
    core.finish_run().await;
}

/// The agent of a task that plans, and what the app has decided about its plan.
struct Planning<'a> {
    core: &'a AgentRun,
    project: kangentic_shared_types::Project,
    task: String,
}

impl<'a> Planning<'a> {
    async fn of(core: &'a AgentRun, task: &str) -> Self {
        Self {
            core,
            project: core.project().await,
            task: task.to_owned(),
        }
    }

    /// The folder of the task's newest session.
    fn session(&self) -> Option<PathBuf> {
        let (session, _) = newest_session(self.core, &self.project.id, &self.task)?;
        let sessions = Path::new(&self.project.path).join(".kangentic/sessions");
        Some(sessions.join(session))
    }

    fn may_approve(&self) -> Option<bool> {
        let text = fs::read_to_string(self.session()?.join("plan-approval.json")).ok()?;
        let decision: Value = serde_json::from_str(&text).ok()?;
        decision["approve"].as_bool()
    }

    /// What the hooks of the agent answer when it shows its plan.
    fn answers(&self) -> Vec<Value> {
        let settings = self.session().unwrap().join("settings.json");
        let settings: Value = serde_json::from_str(&fs::read_to_string(settings).unwrap()).unwrap();
        let asking = json!({
            "hook_event_name": "PermissionRequest",
            "tool_name": "ExitPlanMode",
            "tool_input": { "plan": "Paint it." },
            "permission_mode": "plan",
        });
        let mut answers = tell_hooks(Path::new(&self.project.path), &settings, &asking);
        answers.retain(|answer| answer["hookSpecificOutput"]["decision"].is_object());
        answers
    }

    async fn approves_itself(&self) {
        until("the plan may approve itself", LIMIT, || {
            self.may_approve() == Some(true)
        })
        .await;
        let answers = self.answers();
        assert_eq!(answers.len(), 1, "{answers:?}");
        let decided = &answers[0]["hookSpecificOutput"]["decision"];
        assert_eq!(decided["behavior"], json!("allow"), "{decided}");
    }

    async fn waits_for_the_owner(&self) {
        until("the plan waits for the owner", LIMIT, || {
            self.may_approve() == Some(false)
        })
        .await;
        assert_eq!(self.answers(), Vec::<Value>::new());
    }
}

/// An earlier version kept one setting for a whole workflow. Its tasks
/// take it over, and from then on each has its own, which counts for more than the column's.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_task_takes_over_the_plan_approval_of_an_older_workflow_and_then_has_its_own() {
    let test_box = TestBox::here().unwrap();
    let mut core = AgentRun::begin(test_box).await;
    // No turn ends here, so the workflow leaves its task where it plans.
    change_agent(&core, "TURN_END = '1'", "TURN_END = '0'");
    let project = core.project().await;
    let asked = json!({ "projectId": project.id, "sourceTaskId": null });
    let made = core.ask("workflow:create", asked).await;
    let of_workflow = |more: Value| {
        let mut fields = json!({ "projectId": project.id, "workflowId": made["id"] });
        let more = more.as_object().unwrap().clone();
        fields.as_object_mut().unwrap().extend(more);
        fields
    };
    let input = of_workflow(json!({ "input": { "title": "Fix the door" } }));
    let key = core.ask("workflow:addTask", input).await;
    let columns = [
        core.column("Planning").await,
        core.column("Executing").await,
    ];
    let route = of_workflow(json!({ "key": key, "swimlaneIds": columns }));
    core.ask("workflow:setRoute", route).await;
    let start = of_workflow(json!({ "resetTaskIds": [] }));
    core.ask("workflow:start", start).await;
    let task = found("the task plans", async || {
        let detail = core.ask("workflow:get", of_workflow(json!({}))).await;
        let task = detail["tasks"][0]["task"]["id"].as_str()?.to_owned();
        core.is_in(&task, "Planning").await.then_some(task)
    })
    .await;
    Planning::of(&core, &task).await.waits_for_the_owner().await;

    let folder = core.folder.path().to_owned();
    core.finish_run().await;
    let database =
        Connection::open(folder.join(format!("data/projects/{}.db", project.id))).unwrap();
    let sql = "UPDATE workflows SET plan_approval = 'automatic'";
    assert_eq!(database.execute(sql, []).unwrap(), 1);
    drop(database);
    (core.process, core.window) = AgentRun::start(test_box, &folder).await;

    let planning = Planning::of(&core, &task).await;
    planning.approves_itself().await;
    until(
        "the task has the setting, and the workflow none",
        LIMIT,
        || {
            let database = core.database(&project.id);
            let sql = "SELECT t.plan_approval, w.plan_approval
            FROM tasks t, workflows w WHERE t.id = ?";
            let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?));
            let kept: (Option<String>, Option<String>) =
                database.query_row(sql, [&task], read).unwrap();
            kept == (Some("automatic".to_owned()), None)
        },
    )
    .await;

    core.change_column("Planning", json!({ "plan_approval": "automatic" }))
        .await;
    let detail = core.ask("workflow:get", of_workflow(json!({}))).await;
    let own = json!({ "key": detail["tasks"][0]["key"], "planApproval": "manual" });
    core.ask("workflow:setTaskPlanApproval", of_workflow(own))
        .await;
    planning.waits_for_the_owner().await;
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_plan_no_longer_approves_itself_once_its_task_has_left_the_column() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    core.change_column("Planning", json!({ "plan_approval": "automatic" }))
        .await;
    // Between two columns that plan, the agent stays the same one.
    core.change_column("Code Review", json!({ "permission_mode": "plan" }))
        .await;
    let task = core.new_task("Fix the door").await;
    core.move_to(&task, "Planning").await;
    let planning = Planning::of(&core, &task).await;
    planning.approves_itself().await;
    let before = planning.session();
    core.move_to(&task, "Code Review").await;
    planning.waits_for_the_owner().await;
    assert_eq!(planning.session(), before);
    core.finish_run().await;
}

impl Agent {
    /// Starts a command in the background, which the agent calls `bash_7`, and ends the turn.
    async fn leaves_a_command_running(&self, core: &AgentRun, project: &Path) {
        self.begins_a_turn(core, project).await;
        let call = json!({ "command": "npm run watch", "run_in_background": true });
        let events = [
            json!({
                "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_use_id": "call-1",
                "tool_input": call,
            }),
            json!({
                "hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_use_id": "call-1",
                "tool_input": call, "tool_response": { "backgroundTaskId": "bash_7" },
            }),
            json!({ "hook_event_name": "Stop" }),
        ];
        for event in &events {
            self.tells(project, event);
        }
    }
}

/// The first run of a task that is written down with this start.
async fn run_beginning(core: &AgentRun, task: &str, start: &str) -> String {
    found(start, async || {
        let runs = core.runs(task).await;
        runs.into_iter().find(|run| run.starts_with(start))
    })
    .await
}

/// Starts a workflow with these tasks. The agent that judges says no of a title with `needs-you`,
/// so each task stays in its step after the first turn of its agent.
async fn steps_not_done(plan: &Plan<'_>, titles: &[&str]) -> Vec<Agent> {
    for title in titles {
        plan.add(title).await;
    }
    plan.ask("workflow:start", json!({ "resetTaskIds": [] }))
        .await;
    let mut agents = Vec::new();
    for title in titles {
        let task = found(title, async || plan.task(title).await).await;
        agents.push(at_rest(plan.core, task).await);
    }
    let not_yet = "Workflow step: skipped, Not done yet";
    for agent in &agents {
        run_beginning(plan.core, &agent.task, not_yet).await;
    }
    agents
}

/// The turn is not over while a command of the agent still runs. A message that waits for its end
/// goes on waiting, and so do the rows of the column. The step of a workflow is judged all the
/// same, and only its move waits.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_command_in_the_background_holds_the_turn_until_the_agent_calls_it_a_service() {
    let mut core = AgentRun::begin_answering().await;
    core.set(json!({ "automation": { "agent": "claude", "model": "haiku" } }))
        .await;
    let project = core.project().await;
    let folder = Path::new(&project.path);
    let notice = json!({ "title": "Here", "body": "" });
    core.give_rows("Code Review", &[row("Look", "notify", "turn_end", notice)])
        .await;
    let plan = plan(&core).await;
    let step = steps_not_done(&plan, &["Paint it needs-you"])
        .await
        .remove(0);
    // From now on the one that judges says yes.
    change_agent(&core, "needs-you", "never-said");
    let own = agent_at_rest(&core, "Fix the door").await;
    core.move_to(&own.task, "Code Review").await;

    for agent in [&own, &step] {
        agent.leaves_a_command_running(&core, folder).await;
    }
    let held = "Workflow step: succeeded, Step done. Held: the move waits until the agent's \
        background command bash_7 (npm run watch) ends. The task moves on at the agent's next turn \
        end with none left running.";
    core.ran(&step.task, held).await;
    let message = "Take the blue one.";
    let owner = Caller::of(folder, None).await;
    let asked = json!({ "taskId": own.task, "message": message, "deliverWhen": "idle" });
    let waits = owner.does(SEND, asked).await;
    assert!(waits.contains("\"queued\""), "{waits}");
    // Longer than the app takes to see that a turn is over.
    sleep(TURN_OVER).await;
    for agent in [&own, &step] {
        is_now(&core, &agent.session, "thinking").await;
    }
    assert!(core.is_in(&step.task, "Executing").await);
    assert_eq!(core.runs(&own.task).await, Vec::<String>::new());
    assert_eq!(times(&core, message), 0);

    for agent in [&own, &step] {
        let caller = Caller::of(folder, Some(&agent.session)).await;
        let service = json!({ "shellIds": ["bash_7"] });
        let marked = caller
            .does("kangentic_mark_background_service", service)
            .await;
        assert!(marked.contains("bash_7: marked as a service."), "{marked}");
    }
    until("the message comes", NEXT_WRITE, || {
        times(&core, message) == 1
    })
    .await;
    core.ran(&own.task, "Look: succeeded, Shown").await;
    let moved = "Workflow step: succeeded, Step done. The route is finished, \
        so the task moved to Done.";
    run_beginning(&core, &step.task, moved).await;
    assert!(!core.is_in(&step.task, "Executing").await);
    assert_eq!(times(&core, message), 1);
    core.finish_run().await;
}

/// The turn in which an agent stops planning is the first one of the column that the plan leads to,
/// also when it began before the card was moved. Any other turn belongs to the column it began in.
#[tokio::test]
#[ignore = "needs the VM"]
async fn the_turn_in_which_an_agent_left_plan_mode_counts_for_the_column_its_plan_leads_to() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let folder = Path::new(&project.path);
    let target = json!({ "plan_exit_target_id": core.column("Code Review").await });
    core.change_column("Planning", target).await;
    let notice = json!({ "title": "Here", "body": "" });
    core.give_rows("Code Review", &[row("Look", "notify", "turn_end", notice)])
        .await;
    let task = core.new_task("Fix the door").await;
    core.move_to(&task, "Planning").await;
    let planner = at_rest(&core, task).await;
    let other = agent_at_rest(&core, "Hang the door").await;

    let tells = |event: &str, mode: &str| {
        let event = json!({
            "hook_event_name": event, "prompt": "Paint the door.", "permission_mode": mode,
        });
        planner.tells(folder, &event);
    };
    tells("UserPromptSubmit", "plan");
    is_now(&core, &planner.session, "thinking").await;
    tells("Stop", "plan");
    is_now(&core, &planner.session, "idle").await;
    sleep(TURN_OVER).await;
    tells("UserPromptSubmit", "acceptEdits");
    is_now(&core, &planner.session, "thinking").await;
    other.begins_a_turn(&core, folder).await;
    for agent in [&planner, &other] {
        core.move_to(&agent.task, "Code Review").await;
        agent.tells(folder, &json!({ "hook_event_name": "Stop" }));
    }

    core.ran(&planner.task, "Look: succeeded, Shown").await;
    let not_its_own = "Look: skipped, The agent's turn began before the task entered this column.";
    core.ran(&other.task, not_its_own).await;
    for agent in [&planner, &other] {
        assert_eq!(core.runs(&agent.task).await.len(), 1);
        let (session, _) = newest_session(&core, &project.id, &agent.task).unwrap();
        assert_eq!(session, agent.session, "the move started another agent");
    }
    core.finish_run().await;
}

/// What the app says of an agent that waits: since when, and whether its card is stopped.
pub(super) async fn reason_at_rest(core: &AgentRun, session: &str) -> Option<Value> {
    let asked = json!({ "projectId": null });
    let activity = core.send::<sessions::GetActivity>(asked).await;
    let activity = serde_json::to_value(activity).unwrap();
    if activity[session] != json!("idle") {
        return None;
    }
    let asked = json!({ "sessionId": session });
    let reason = core.send::<sessions::GetActivityReason>(asked).await;
    let reason = serde_json::to_value(reason).unwrap();
    reason["since"].is_number().then_some(reason)
}

/// Only a move of the owner starts the count of a row over. Here the board moves the card back, so
/// the row is used up, and the card is stopped for as long as it stays. The next turn does not lift
/// that. Once the owner has taken the limit away and runs the row again, it moves the card.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_card_whose_way_on_is_used_up_stays_stopped_until_the_owner_runs_the_row_again() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let moves = |name: &str, column: &str| {
        let target = json!({ "targetColumn": column });
        row(name, "move_to_column", "turn_end", target)
    };
    let mut once = moves("Go on", "Testing");
    once["max_runs"] = json!(1);
    core.give_rows("Executing", &[once]).await;
    core.give_rows("Testing", &[moves("Back", "Executing")])
        .await;
    let agent = agent_at_rest(&core, "Fix the door").await;
    core.ran(&agent.task, "Go on: succeeded, Moved to Testing.")
        .await;
    type_in_terminal(&core, &agent.session, "Take blue\r").await;
    core.ran(&agent.task, "Back: succeeded, Moved to Executing.")
        .await;

    type_in_terminal(&core, &agent.session, "Take green\r").await;
    let spent = "Go on: skipped, Already ran once on this task, its limit.";
    core.ran(&agent.task, spent).await;
    let is_stopped = |reason: &Value| reason["stopped"] == json!(true);
    let first = found("the card is stopped", async || {
        let reason = reason_at_rest(&core, &agent.session).await?;
        is_stopped(&reason).then_some(reason)
    })
    .await;
    type_in_terminal(&core, &agent.session, "Take red\r").await;
    let second = found("the next turn is over", async || {
        let reason = reason_at_rest(&core, &agent.session).await?;
        (reason["since"] != first["since"]).then_some(reason)
    })
    .await;
    assert!(is_stopped(&second), "{second}");
    // What the end of that turn brings has to be over before the limit goes.
    sleep(TURN_OVER).await;
    assert!(core.is_in(&agent.task, "Executing").await);

    let rows = json!({
        "swimlaneId": core.column("Executing").await, "rows": [moves("Go on", "Testing")],
        "projectId": null,
    });
    let rows = core.ask("automation:replaceForColumn", rows).await;
    let again = json!({
        "automationId": rows[0]["id"], "taskId": agent.task, "projectId": null,
    });
    let answer = core.ask("automation:runAgain", again).await;
    assert_eq!(answer["ok"], json!(true), "{answer}");
    assert_eq!(answer["status"], json!("succeeded"), "{answer}");
    assert!(core.is_in(&agent.task, "Testing").await);
    core.finish_run().await;
}

/// A project that brings its board gets that one, and the board that is open
/// stays as it is.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_project_that_a_tool_adds_gets_the_board_and_the_branch_of_its_own_file() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let guard = RunGuard::new(&core.folder.path().join("data")).unwrap();
    let cloned = guard.test_projects_dir().join("cloned");
    fs::create_dir_all(&cloned).unwrap();
    let path = cloned.to_str().unwrap();
    start_repository_beside(path);
    git_in(path, &["branch", "next"]);
    let board = json!({
        "version": 1,
        "defaultBaseBranch": "next",
        "columns": [
            { "id": "of-file-1", "name": "To Do", "role": "todo" },
            { "id": "of-file-2", "name": "Sand" },
            { "id": "of-file-3", "name": "Paint" },
            { "id": "of-file-4", "name": "Done", "role": "done" },
        ],
    });
    fs::write(cloned.join("kangentic.json"), board.to_string()).unwrap();

    let owner = Caller::of(Path::new(&project.path), None).await;
    let added = owner
        .does("kangentic_register_project", json!({ "path": path }))
        .await;
    let expected = [
        "Board: set up from kangentic.json. Columns: To Do, Sand, Paint, Done.",
        "Base branch: next (from kangentic.json).",
    ];
    for words in expected {
        assert!(added.contains(words), "{added}");
    }
    let columns_of = async |project: &str| {
        let asked = json!({ "project": project });
        owner.does("kangentic_list_columns", asked).await
    };
    let of_new = columns_of("cloned").await;
    assert!(of_new.contains("Sand"), "{of_new}");
    assert!(!of_new.contains("Executing"), "{of_new}");
    let of_open = columns_of(&project.name).await;
    assert!(of_open.contains("Executing"), "{of_open}");
    assert!(!of_open.contains("Sand"), "{of_open}");
    core.finish_run().await;
}

/// What an agent has used is counted once, while it runs and after its end, on the page and by the
/// tool.
#[tokio::test]
#[ignore = "needs the VM"]
async fn the_usage_of_a_project_counts_an_agent_once_while_it_runs_and_after_its_pause() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let agent = agent_at_rest(&core, "Fix the door").await;
    let sessions = Path::new(&project.path).join(".kangentic/sessions");
    let status = sessions.join(&agent.session).join("status.json");
    until("the agent has reported", LIMIT, || {
        let status = fs::read_to_string(&status);
        status.is_ok_and(|status| serde_json::from_str::<Value>(&status).is_ok())
    })
    .await;
    report_usage(Path::new(&project.path));
    until("the usage is written", NEXT_WRITE, || {
        core.written_cost(&project.id) == Some(0.25)
    })
    .await;
    let on_the_page = async || {
        let asked = json!({
            "scope": { "kind": "project", "projectId": project.id }, "period": "all",
            "drill": null, "customWindow": null,
        });
        let page = core.ask("usage:getDashboardStats", asked).await;
        ["totalCostUsd", "sessionCount"].map(|name| page["kpis"][name].as_f64())
    };
    let once = [Some(0.25), Some(1.0)];
    assert_eq!(on_the_page().await, once);

    let of_task = json!({ "taskId": agent.task, "projectId": null });
    core.send::<sessions::Suspend>(of_task).await;
    until("the agent is paused", LIMIT, || {
        core.left_as(&project.id).0 == "suspended"
    })
    .await;
    found("the page counts it once", async || {
        (on_the_page().await == once).then_some(())
    })
    .await;
    let owner = Caller::of(Path::new(&project.path), None).await;
    let told = owner
        .does("kangentic_get_usage_stats", json!({ "period": "all" }))
        .await;
    for words in ["Cost: $0.2500 (", "Sessions: 1 - "] {
        assert!(told.contains(words), "{told}");
    }
    core.finish_run().await;
}

/// A card can move on before its agent has shown anything, and also
/// while the agent waits for a place. The message of the new column is typed once the agent runs,
/// and never before. It names the issue of the task and not the pull request linked beside it.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_columns_message_waits_for_an_agent_that_starts_and_for_one_that_waits_for_a_place() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, &WAITS_FOR_GO.replace('\n', " "));
    let one_at_a_time = json!({ "maxConcurrentSessionsEnabled": true, "maxConcurrentSessions": 1 });
    core.set(json!({ "agent": one_at_a_time })).await;
    let say = json!({ "message": "Look at {{title}}. {{issueUrl}}" });
    core.give_rows("Code Review", &[row("Say", "send_message", "enter", say)])
        .await;
    let folder = core.folder.path().to_owned();

    let link = |kind: &str, number: &str| {
        json!({
            "url": format!("https://github.com/example/door/{kind}/{number}"),
            "tracker": "github", "issue_id": number, "display_id": format!("#{number}"),
            "repository": "example/door", "title": "The hinge",
        })
    };
    let input = json!({
        "title": "the hinge", "description": "", "swimlane_id": core.column("To Do").await,
        "issueLinks": [link("pull", "7"), link("issues", "8")],
    });
    let asked = json!({ "input": input, "projectId": null });
    let first = core.send::<tasks::Create>(asked).await.id;
    core.move_to(&first, "Executing").await;
    until("the agent is starting", LIMIT, || {
        folder.join("waits").exists()
    })
    .await;
    core.move_to(&first, "Code Review").await;
    // Longer than it takes to type.
    sleep(Duration::from_secs(2)).await;
    let early = fs::read_to_string(folder.join("early.txt")).unwrap_or_default();
    assert!(!early.contains("Look at"), "{early:?}");
    fs::write(folder.join("go"), "").unwrap();
    until("the first agent has the message", LIMIT, || {
        core.has_read("Look at the hinge. https://github.com/example/door/issues/8")
    })
    .await;

    let second = core.new_task("the lamp").await;
    core.move_to(&second, "Executing").await;
    found("the second task waits", async || {
        let queue = core
            .send::<sessions::GetQueueSnapshot>(json!({}))
            .await
            .global;
        (queue.len() == 1 && queue[0].task_id == second).then_some(())
    })
    .await;
    core.move_to(&second, "Code Review").await;
    sleep(Duration::from_secs(2)).await;
    assert_eq!(times(&core, "Look at the lamp."), 0);
    core.move_to(&first, "To Do").await;
    until("the second agent has the message", LIMIT, || {
        core.has_read("Look at the lamp.")
    })
    .await;
    // Longer than the turn after which one could come once more.
    sleep(TURN_OVER).await;
    for title in ["the hinge", "the lamp"] {
        assert_eq!(times(&core, &format!("Look at {title}.")), 1, "{title}");
    }
    core.finish_run().await;
}

/// A row can wait for words of the owner in the turn that has just ended.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_row_that_waits_for_the_owners_words_runs_after_the_turn_that_has_them() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    keep_conversations_by_project(&core, &project);
    let folder = Path::new(&project.path);
    let agent = agent_at_rest(&core, "Fix the door").await;
    let (_, conversation) = newest_session(&core, &project.id, &agent.task).unwrap();
    let conversation = conversation_file(&core, &project.path, &conversation);
    let notice = json!({ "title": "Here", "body": "" });
    let mut waiting = row("Look", "notify", "turn_end", notice);
    waiting["final_line"] = json!("Paint it green.");
    waiting["text_match_source"] = json!("user");
    core.give_rows("Executing", &[waiting]).await;

    let turns = [
        (
            1,
            "Sand it first.",
            "Look: skipped, Text match not met: Your message matched no pattern.",
        ),
        (2, "Paint it green.", "Look: succeeded, Shown"),
    ];
    for (id, words, expected) in turns {
        agent.begins_a_turn(&core, folder).await;
        say_in(&conversation, id, "user", words);
        agent.tells(folder, &json!({ "hook_event_name": "Stop" }));
        core.ran(&agent.task, expected).await;
        is_now(&core, &agent.session, "idle").await;
        sleep(TURN_OVER).await;
    }
    assert_eq!(core.runs(&agent.task).await.len(), 2);
    core.finish_run().await;
}

/// Many picked lines go into a file. The agent works in a folder of its own
/// and is told the way to the file from there.
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_in_a_worktree_finds_the_file_with_the_lines_of_a_long_comment() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    start_repository_beside(&project.path);
    let own_folders = json!({ "overrides": { "git": { "worktreesEnabled": true } } });
    core.send::<config::SetProjectOverrides>(own_folders).await;
    let agent = agent_at_rest(&core, "Fix the door").await;
    let tasks = core.ask("task:list", json!({ "swimlaneId": null })).await;
    let mut tasks = tasks.as_array().unwrap().iter();
    let ours = tasks.find(|one| one["id"] == json!(agent.task)).unwrap();
    let works_in = ours["worktree_path"].as_str().unwrap();
    assert_ne!(works_in, project.path);

    let picked = "+a green door\n".repeat(200);
    let input = json!({
        "file": "a.txt", "lines": "1-200", "view": "working", "diff": picked,
        "comment": "Not so green.",
    });
    let asked = json!({ "taskId": agent.task, "input": input, "projectId": null });
    let told = core.send::<tasks::SendChangesComment>(asked).await.outcome;
    assert_eq!(told, ChangesCommentResultOutcome::Sent);
    let read = fs::read_to_string(&core.read).unwrap();
    assert!(read.contains("Not so green."), "{read:?}");
    assert!(!read.contains("+a green door"), "{read:?}");
    let (_, named) = read.rsplit_once("\n@").unwrap();
    let (named, _) = named.split_once("\x1b[201~").unwrap();
    let kept = fs::read_to_string(Path::new(works_in).join(named));
    assert_eq!(kept.unwrap(), picked, "{named}");
    core.finish_run().await;
}

/// A window that is open shows a prompt as soon as an agent has saved it.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_window_hears_of_a_prompt_that_a_tool_saves() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let owner = Caller::of(Path::new(&project.path), None).await;
    let prompt = json!({ "name": "Look twice", "message": "Look at it twice." });
    let saved = owner.does("kangentic_create_prompt", prompt).await;
    assert!(
        saved.contains("Saved team prompt \"Look twice\""),
        "{saved}"
    );
    let told = heard(&mut pushes, board_config::OnPromptsChanged::METHOD).await;
    assert_eq!(told["projectPath"], json!(project.path), "{told}");
    let asked = json!({ "projectPath": project.path });
    let prompts = core.send::<board_config::GetPrompts>(asked).await;
    let prompts = serde_json::to_value(prompts).unwrap().to_string();
    assert!(prompts.contains("Look at it twice."), "{prompts}");
    core.finish_run().await;
}
