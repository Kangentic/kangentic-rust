//! What a workflow does with the agents of its tasks: a pause that also holds over a restart of the
//! core, a start and a resume that fail, an agent that pauses its own workflow, the message that
//! gets a stopped agent going after a restart, a turn that hangs, the agent that plans the
//! workflow, also one that names its conversation itself, and a plan that an agent saves.

use std::time::SystemTime;

use kangentic_artifact_viewer::bridge::messages::{tasks as task_messages, workflows};

use super::agents::{also_in_the_agent, conversation_file, found, runs};
use super::between_agents::tell_hooks;
use super::by_itself::{Plan, plan};
use super::columns::{TURN_OVER, heard};
use super::designs::{
    READ_BY_CONVERSATION, begin_again, begins_a_turn, keep_conversations_by_project, read_by,
    word_after,
};
use super::each_agent::write_mock;
use super::tools::Caller;
use super::*;

/// Writes down which process has which conversation.
pub(super) const PROCESS_BY_CONVERSATION: &str = r"{
  const at = process.argv.findIndex((word) => word === '--session-id' || word === '--resume');
  const file = require('node:path').join(__dirname, 'process-' + process.argv[at + 1] + '.txt');
  if (at > 0) require('node:fs').writeFileSync(file, String(process.pid));
}";

/// Has the agent say something in its first turn, which begins after 1.5 seconds. The app reads it
/// when the terminal was quiet for 1.5 seconds after the turn. The agent of a task that is about a
/// color asks its owner.
const SAYS_SOMETHING: &str = r"{
  const { appendFileSync } = require('node:fs');
  const { join } = require('node:path');
  const at = process.argv.indexOf('--session-id');
  const home = process.env.CLAUDE_CONFIG_DIR || join(require('node:os').homedir(), '.claude');
  const asks = process.argv.join(' ').includes('Choose the color');
  const text = asks ? 'Needs owner: Which color?' : 'There is no paint left.';
  const message = { role: 'assistant', content: [{ type: 'text', text }] };
  const say = () => {
    const folder = process.env.MOCK_CLAUDE_TRANSCRIPT_FOLDER;
    const file = join(home, 'projects', folder, process.argv[at + 1] + '.jsonl');
    const timestamp = new Date().toISOString();
    const line = { type: 'assistant', uuid: 'said', timestamp, message };
    appendFileSync(file, JSON.stringify(line) + '\n');
  };
  if (at > 0) setTimeout(say, 2400);
}";

/// Writes down a variable that the app gives this agent beside its command.
const VARIABLE: &str = r"{
  const file = require('node:path').join(__dirname, 'variable.txt');
  const value = String(process.env.CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG);
  if (process.argv.includes('--session-id')) require('node:fs').writeFileSync(file, value);
}";

/// The beginning of the message that a workflow's own agent starts with.
const PLANNING: &str = "You are planning a workflow for";

/// What the user reads when the agent's program is not there.
const NOT_FOUND: &str =
    "Claude Code not found on PATH. Install it, or set its path in Settings > Agent.";

/// An agent that ends at once leaves its shell behind, so no terminal ends. The app gives a start
/// 30 seconds and then looks at the processes twice, which took 47 seconds in 0.74.0.
pub(super) const MISSED_START: Duration = Duration::from_secs(100);

/// Longer than the minute between two looks for a turn that hangs.
const NEXT_HANG_CHECK: Duration = Duration::from_secs(90);

/// The conversations that Cursor made when the app asked it for one.
pub(super) const CHATS: &str = "chats.txt";

/// Cursor does not answer that question while this file is there.
pub(super) const NO_CHAT_YET: &str = "no-chat-yet";

/// The mock of Cursor, which also writes down each conversation it makes and can take its time.
pub(super) fn write_slow_cursor(folder: &Path, _: &Path) -> PathBuf {
    let agent = write_mock(folder, "cursor");
    let text = fs::read_to_string(&agent).unwrap();
    let at_once = "console.log(require('node:crypto').randomUUID());";
    assert!(text.contains(at_once));
    let (chats, not_yet) = (json!(folder.join(CHATS)), json!(folder.join(NO_CHAT_YET)));
    let slowly = format!(
        "const {{ appendFileSync, existsSync }} = require('node:fs');
  const id = require('node:crypto').randomUUID();
  appendFileSync({chats}, id + '\\n');
  const answer = () => existsSync({not_yet}) ? setTimeout(answer, 50) : console.log(id);
  answer();"
    );
    // The file keeps its mode.
    fs::write(&agent, text.replace(at_once, &slowly)).unwrap();
    agent
}

/// The conversations that Cursor has made so far.
pub(super) fn chats_of(core: &AgentRun) -> Vec<String> {
    let chats = fs::read_to_string(core.folder.path().join(CHATS)).unwrap_or_default();
    chats.lines().map(str::to_owned).collect()
}

/// Whether the app has its lines in the two files that Cursor reads in a project.
pub(super) fn lines_for_cursor(project: &str) -> [bool; 2] {
    // What only the app writes into each: the variable of its hooks, and its server's name.
    let files = [
        ("hooks.json", "KANGENTIC_EVENTS_PATH_INTERACTIVE"),
        ("mcp.json", "\"kangentic\""),
    ];
    files.map(|(name, sign)| {
        let file = Path::new(project).join(".cursor").join(name);
        fs::read_to_string(file).is_ok_and(|text| text.contains(sign))
    })
}

/// The newest session of a task, as the database has it.
#[derive(Debug, PartialEq)]
struct Left {
    status: String,
    suspended_by: Option<String>,
    conversation: String,
}

fn left(core: &AgentRun, project_id: &str, task_id: &str) -> Left {
    let file = format!("data/projects/{project_id}.db");
    let file = core.folder.path().join(file);
    let database = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql = "SELECT status, suspended_by, agent_session_id FROM sessions WHERE task_id = ? \
               ORDER BY rowid DESC LIMIT 1";
    let read = |row: &rusqlite::Row<'_>| {
        Ok(Left {
            status: row.get(0)?,
            suspended_by: row.get(1)?,
            conversation: row.get(2)?,
        })
    };
    database.query_row(sql, [task_id], read).unwrap()
}

/// A session that the user's pause ended, with its conversation kept.
fn paused(conversation: &str) -> Left {
    Left {
        status: "suspended".to_owned(),
        suspended_by: Some("user".to_owned()),
        conversation: conversation.to_owned(),
    }
}

/// The process of the agent with this conversation. Needs [`PROCESS_BY_CONVERSATION`].
pub(super) fn process_of(core: &AgentRun, conversation: &str) -> u64 {
    let file = format!("process-{conversation}.txt");
    let process = fs::read_to_string(core.folder.path().join(file)).unwrap();
    process.parse().unwrap()
}

/// Whether the agent with this conversation still runs.
pub(super) fn is_running(core: &AgentRun, conversation: &str) -> bool {
    runs(process_of(core, conversation))
}

fn resumes_of(core: &AgentRun, conversation: &str) -> usize {
    core.started_with(&format!("--resume {conversation}"))
}

/// Starts a workflow whose tasks wait for nothing, and answers the id of each once its first turn
/// is over.
async fn start_with(plan: &Plan<'_>, titles: &[&str]) -> Vec<String> {
    for title in titles {
        plan.add(title).await;
    }
    plan.ask("workflow:start", json!({ "resetTaskIds": [] }))
        .await;
    for title in titles {
        until(title, LIMIT, || plan.core.started_with(title) > 0).await;
    }
    let sessions = Path::new(&plan.core.project().await.path).join(".kangentic/sessions");
    until("each has ended its turn", LIMIT, || {
        let sessions = fs::read_dir(&sessions).into_iter().flatten().flatten();
        let ended = sessions.filter(|session| session.path().join("turn-end.emitted").exists());
        ended.count() >= titles.len()
    })
    .await;
    sleep(TURN_OVER).await;
    let mut ids = Vec::new();
    for title in titles {
        ids.push(plan.task(title).await.unwrap());
    }
    ids
}

async fn title_of(plan: &Plan<'_>) -> String {
    let detail = plan.ask("workflow:get", json!({})).await;
    detail["workflow"]["title"].as_str().unwrap().to_owned()
}

/// The number that the user reads on a task's card.
pub(super) async fn number_of(core: &AgentRun, task_id: &str) -> i64 {
    let tasks = core.ask("task:list", json!({ "swimlaneId": null })).await;
    let mut tasks = tasks.as_array().unwrap().iter();
    let task = tasks.find(|task| task["id"] == json!(task_id)).unwrap();
    task["display_id"].as_i64().unwrap()
}

/// The name of the column that a task is in. One that is done is in no list.
async fn column_of(core: &AgentRun, task_id: &str) -> String {
    let tasks = core.ask("task:list", json!({ "swimlaneId": null })).await;
    let mut tasks = tasks.as_array().unwrap().iter();
    let Some(task) = tasks.find(|task| task["id"] == json!(task_id)) else {
        return "not on the board".to_owned();
    };
    let asked = json!({ "projectId": null });
    let mut columns = core.send::<swimlanes::List>(asked).await.into_iter();
    let column = columns.find(|column| task["swimlane_id"] == json!(column.id));
    column.unwrap().name
}

pub(super) async fn change_executing(core: &AgentRun, mut fields: Value) {
    fields["id"] = json!(core.column("Executing").await);
    let asked = json!({ "input": fields, "projectId": null });
    core.ask("swimlane:update", asked).await;
}

/// After a restart a paused workflow stays paused, while the agent of an ordinary task comes back.
/// The resume brings the agents back in a column that starts none by itself too, because it was the
/// pause that ended them.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_paused_workflow_keeps_its_conversations_over_a_restart_and_goes_on_in_them() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, PROCESS_BY_CONVERSATION);
    let project = core.project().await;
    let the_plan = plan(&core).await;
    let place = the_plan.place.clone();
    let tasks = start_with(&the_plan, &["Paint the door", "Hang the door"]).await;
    let ordinary = core.new_task("Oil the hinge").await;
    core.move_to(&ordinary, "Executing").await;
    core.agent_with("Oil the hinge").await;
    let conversation_of = |task: &String| left(&core, &project.id, task).conversation;
    let conversations: Vec<String> = tasks.iter().map(conversation_of).collect();
    let ordinary = conversation_of(&ordinary);
    assert!(conversations.iter().all(|one| is_running(&core, one)));

    let report = the_plan.ask("workflow:pause", json!({})).await;
    assert_eq!(
        report,
        json!({ "paused": 2, "notLive": 0, "failed": [] }),
        "{report}"
    );
    until("both agents have ended", LIMIT, || {
        !conversations.iter().any(|one| is_running(&core, one))
    })
    .await;
    for (task, conversation) in tasks.iter().zip(&conversations) {
        assert_eq!(left(&core, &project.id, task), paused(conversation));
    }
    assert!(is_running(&core, &ordinary));

    core.finish_run().await;
    begin_again(&mut core, &project).await;
    until("the ordinary task goes on", LIMIT, || {
        resumes_of(&core, &ordinary) == 1
    })
    .await;
    sleep(TURN_OVER).await;
    for (task, conversation) in tasks.iter().zip(&conversations) {
        assert_eq!(resumes_of(&core, conversation), 0);
        assert_eq!(left(&core, &project.id, task), paused(conversation));
    }
    let plan = Plan { core: &core, place };
    assert_eq!(plan.state().await, "paused");

    change_executing(&core, json!({ "auto_spawn": false })).await;
    let report = plan.ask("workflow:resume", json!({})).await;
    assert_eq!(
        report,
        json!({ "resumed": 2, "started": 0, "alreadyRunning": 0, "failed": [] }),
        "{report}"
    );
    until("both conversations go on", LIMIT, || {
        conversations.iter().all(|one| resumes_of(&core, one) == 1)
    })
    .await;
    for (task, conversation) in tasks.iter().zip(&conversations) {
        let now = left(&core, &project.id, task);
        assert_eq!(
            (now.status.as_str(), &now.conversation),
            ("running", conversation)
        );
    }
    assert_eq!(plan.state().await, "running");
    core.finish_run().await;
}

/// The user hears of both on the board. A tool hears of the resume, and by the number of the task.
/// The card went to its first column before its agent was to start, and stays there without one.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_start_and_a_resume_that_fail_are_told_and_the_task_keeps_its_place() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let program = core.folder.path().join("claude.js");
    let nowhere = core.folder.path().join("nowhere/claude");
    let agent_is_at = |path: &Path| json!({ "agent": { "cliPaths": { "claude": path } } });
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let plan = plan(&core).await;
    plan.add("Paint the door").await;

    core.set(agent_is_at(&nowhere)).await;
    plan.ask("workflow:start", json!({ "resetTaskIds": [] }))
        .await;
    let blocked = task_messages::OnSpawnBlocked::METHOD;
    let told = heard(&mut pushes, blocked).await;
    let task = plan.task("Paint the door").await.unwrap();
    let expected = json!({
        "taskId": task, "taskTitle": "Paint the door", "message": NOT_FOUND,
        "projectId": project.id,
    });
    assert_eq!(told, expected);
    assert_eq!(column_of(&core, &task).await, "Executing");
    assert_eq!(plan.state().await, "running");
    assert_eq!(core.started_with("--session-id"), 0);

    // The workflow's resume gives an agent to a task that has none.
    core.set(agent_is_at(&program)).await;
    plan.ask("workflow:pause", json!({})).await;
    let report = plan.ask("workflow:resume", json!({})).await;
    assert_eq!(
        report,
        json!({ "resumed": 0, "started": 1, "alreadyRunning": 0, "failed": [] }),
        "{report}"
    );
    core.agent_with("Paint the door").await;
    assert_eq!(column_of(&core, &task).await, "Executing");
    let conversation = left(&core, &project.id, &task).conversation;

    plan.ask("workflow:pause", json!({})).await;
    core.set(agent_is_at(&nowhere)).await;
    let owner = Caller::of(Path::new(&project.path), None).await;
    let of_the_workflow = json!({ "workflow": plan.place["workflowId"] });
    let resume = "kangentic_resume_workflow";
    let answer = owner.does(resume, of_the_workflow.clone()).await;
    let (title, number) = (title_of(&plan).await, number_of(&core, &task).await);
    let words = format!(
        "Resumed \"{title}\" (0 agents resumed, 0 started, 0 already running). \
         #{number} could not be brought back."
    );
    assert!(answer.starts_with(&words), "{answer}");
    assert_eq!(heard(&mut pushes, blocked).await, expected);
    assert_eq!(column_of(&core, &task).await, "Executing");
    assert_eq!(left(&core, &project.id, &task), paused(&conversation));

    core.set(agent_is_at(&program)).await;
    plan.ask("workflow:pause", json!({})).await;
    let answer = owner.does(resume, of_the_workflow).await;
    let words = format!("Resumed \"{title}\" (1 agent resumed, 0 started, 0 already running).");
    assert!(answer.starts_with(&words), "{answer}");
    assert!(!answer.contains("could not"), "{answer}");
    until("the conversation goes on", LIMIT, || {
        resumes_of(&core, &conversation) == 1
    })
    .await;
    core.finish_run().await;
}

/// Its agent still has to read the answer to its call, so its own session goes last.
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_that_pauses_its_own_workflow_ends_its_turn_first() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, PROCESS_BY_CONVERSATION);
    let project = core.project().await;
    let plan = plan(&core).await;
    let tasks = start_with(&plan, &["Paint the door", "Hang the door"]).await;
    let session = {
        let live = core.send::<sessions::List>(json!({})).await;
        let mut live = live.into_iter();
        live.find(|one| one.task_id == tasks[0]).unwrap().id
    };
    let folder = Path::new(&project.path);
    let own = Caller::of(folder, Some(&session)).await;
    let [its_own, other] =
        [&tasks[0], &tasks[1]].map(|task| left(&core, &project.id, task).conversation);

    begins_a_turn(&core, &project, &session).await;
    let asked = json!({ "workflow": plan.place["workflowId"] });
    let answer = own.does("kangentic_pause_workflow", asked).await;
    let title = title_of(&plan).await;
    let words = format!(
        "Paused \"{title}\" (2 agents paused). The workflow starts and moves nothing until it is \
         resumed. Your own session pauses when this turn ends."
    );
    assert!(answer.starts_with(&words), "{answer}");
    until("the other agent has ended", LIMIT, || {
        !is_running(&core, &other)
    })
    .await;
    assert_eq!(left(&core, &project.id, &tasks[1]), paused(&other));
    sleep(Duration::from_secs(2)).await;
    assert_eq!(left(&core, &project.id, &tasks[0]).status, "running");
    assert!(is_running(&core, &its_own));

    let settings = folder.join(".kangentic/sessions").join(&session);
    let settings = fs::read_to_string(settings.join("settings.json")).unwrap();
    let settings: Value = serde_json::from_str(&settings).unwrap();
    tell_hooks(folder, &settings, &json!({ "hook_event_name": "Stop" }));
    // Half of the time after which the app ends it in the middle of a turn.
    until("its own agent has ended", Duration::from_secs(15), || {
        !is_running(&core, &its_own)
    })
    .await;
    found("its own session is paused", async || {
        let now = left(&core, &project.id, &tasks[0]);
        (now == paused(&its_own)).then_some(())
    })
    .await;
    core.finish_run().await;
}

/// While the core runs, the first such message comes after five minutes. After a restart it comes
/// at once, but not to an agent that waits for an answer of its owner.
#[tokio::test]
#[ignore = "needs the VM"]
async fn after_a_restart_a_stopped_agent_is_told_to_go_on_and_one_that_asked_is_not() {
    let mut core = AgentRun::begin_answering().await;
    also_in_the_agent(&core, &READ_BY_CONVERSATION.replace('\n', " "));
    also_in_the_agent(&core, SAYS_SOMETHING);
    core.set(json!({ "automation": { "agent": "claude", "model": "haiku" } }))
        .await;
    let project = core.project().await;
    keep_conversations_by_project(&core, &project);
    let the_plan = plan(&core).await;
    // The agent that judges says no of a task with this word in its title.
    let titles = ["Paint it needs-you", "Choose the color"];
    let tasks = start_with(&the_plan, &titles).await;
    let has_run = async |core: &AgentRun, task: &str, start: &str| {
        let has_it = |runs: &[String]| runs.iter().any(|run| run.starts_with(start));
        let waiting = async {
            while !has_it(&core.runs(task).await) {
                sleep(Duration::from_millis(200)).await;
            }
        };
        if timeout(NEXT_WRITE, waiting).await.is_err() {
            let (runs, column) = (core.runs(task).await, column_of(core, task).await);
            panic!("never {start}, but {runs:?}, and the task is in: {column}");
        }
    };
    has_run(&core, &tasks[0], "Workflow step: skipped, Not done yet").await;
    let asked = "Workflow step: skipped, Waiting on you: Which color?";
    has_run(&core, &tasks[1], asked).await;
    let [stopped, asking] =
        [&tasks[0], &tasks[1]].map(|task| left(&core, &project.id, task).conversation);

    core.finish_run().await;
    let restarted = "Kangentic restarted, so the background commands you started before it";
    assert!(!read_by(&core, &stopped).contains(restarted));
    begin_again(&mut core, &project).await;
    until("the stopped agent is told", NEXT_WRITE, || {
        read_by(&core, &stopped).contains(restarted)
    })
    .await;
    let told = "Workflow recovery: succeeded, Recovery 1 of 4: asked the agent to carry on.";
    core.ran(&tasks[0], told).await;
    // It is typed into the conversation that came back, and is no opening message.
    assert_eq!(resumes_of(&core, &stopped), 1);
    assert_eq!(core.started_with(restarted), 0);

    until("the other agent is back too", LIMIT, || {
        resumes_of(&core, &asking) == 1
    })
    .await;
    sleep(TURN_OVER).await;
    assert!(!read_by(&core, &asking).contains(restarted));
    let runs = core.runs(&tasks[1]).await;
    assert!(
        !runs.iter().any(|run| run.starts_with("Workflow recovery")),
        "{runs:?}"
    );
    for task in &tasks {
        assert_eq!(column_of(&core, task).await, "Executing");
    }
    core.finish_run().await;
}

/// The agent that plans a workflow only reads, and has the tools of its own workflow. A
/// conversation that its program no longer has is not asked for twice.
#[tokio::test]
#[ignore = "needs the VM"]
async fn the_agent_of_a_workflow_starts_over_without_its_conversation_and_goes_with_its_workflow() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, PROCESS_BY_CONVERSATION);
    also_in_the_agent(&core, VARIABLE);
    let project = core.project().await;
    core.set(json!({ "workflows": { "agent": "claude", "model": "haiku" } }))
        .await;
    let plan = plan(&core).await;
    let workflow = plan.place["workflowId"].as_str().unwrap();
    let size = json!({ "cols": 100, "rows": 30 });
    let conversation_of = |status: &Value| {
        status["session"]["agentSessionId"]
            .as_str()
            .map(str::to_owned)
    };

    plan.ask("workflow:agentOpen", size.clone()).await;
    core.agent_with("--session-id ").await;
    let starts = fs::read_to_string(core.folder.path().join(STARTS)).unwrap();
    let first = word_after(&starts, "--session-id ").to_owned();
    // The message is in the command, and is not typed.
    assert_eq!(core.started_with(PLANNING), 1);
    assert!(!core.has_read(PLANNING));
    let variable = fs::read_to_string(core.folder.path().join("variable.txt"));
    assert_eq!(variable.unwrap(), "1");
    let reads = "--tools Read,Grep,Glob,ToolSearch";
    for option in [reads, "--strict-mcp-config", "--model haiku"] {
        assert!(starts.contains(option), "{option} is not in {starts}");
    }
    let its_folder = Path::new(&project.path).join(".kangentic/sessions");
    let its_folder = its_folder.join(workflow);
    let tools = Path::new(word_after(&starts, "--mcp-config "));
    assert_eq!(tools, its_folder.join("mcp.json"));
    let tools: Value = serde_json::from_str(&fs::read_to_string(tools).unwrap()).unwrap();
    let server = &tools["mcpServers"]["kangentic"];
    let address = server["url"].as_str().unwrap();
    assert!(address.ends_with(workflow), "{address}");
    let of_the_project = Path::new(&project.path).join(".kangentic/mcp-config.json");
    let of_the_project = fs::read_to_string(of_the_project).unwrap();
    let of_the_project: Value = serde_json::from_str(&of_the_project).unwrap();
    let token = &of_the_project["mcpServers"]["kangentic"]["headers"]["X-Kangentic-Token"];
    assert!(token.is_string());
    assert_eq!(&server["headers"]["X-Kangentic-Token"], token);

    plan.ask("workflow:agentPause", json!({})).await;
    until("the agent has ended", LIMIT, || !is_running(&core, &first)).await;
    also_in_the_agent(&core, "process.env.MOCK_CLAUDE_RESUME_MISS = '1';");
    plan.ask("workflow:agentResume", size.clone()).await;
    let starting_over = async {
        while core.started_with("--session-id") < 2 {
            sleep(Duration::from_millis(200)).await;
        }
    };
    let starts_over = timeout(MISSED_START, starting_over).await.is_ok();
    let starts = fs::read_to_string(core.folder.path().join(STARTS)).unwrap();
    assert!(starts_over, "the agent never started over: {starts}");
    assert_eq!(resumes_of(&core, &first), 1, "{starts}");
    let second = found("the new agent is the one of the workflow", async || {
        let status = plan.ask("workflow:agentOpen", size.clone()).await;
        let is_running = status["session"]["status"] == json!("running");
        conversation_of(&status).filter(|now| is_running && *now != first)
    })
    .await;
    assert_eq!(core.started_with(&format!("--session-id {second}")), 1);
    sleep(TURN_OVER).await;
    assert_eq!(core.started_with("--session-id"), 2);
    assert_eq!(resumes_of(&core, &first), 1);
    // The new conversation knows nothing, so it gets the first message once more.
    assert_eq!(core.started_with(PLANNING), 2);
    assert!(is_running(&core, &second));

    let title = title_of(&plan).await;
    let owner = Caller::of(Path::new(&project.path), None).await;
    let answer = owner
        .does("kangentic_delete_workflow", json!({ "workflow": workflow }))
        .await;
    let words = format!("Deleted \"{title}\" and its planned tasks. Nothing else changed.");
    assert!(answer.starts_with(&words), "{answer}");
    until("the agent and its files are gone", LIMIT, || {
        !is_running(&core, &second) && !its_folder.exists()
    })
    .await;
    core.finish_run().await;
}

/// A plan with something in it that is not there is refused whole. A saved one starts as many
/// agents as its column allows.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_plan_of_an_agent_is_checked_and_starts_no_more_agents_than_its_column_allows() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let owner = Caller::of(Path::new(&project.path), None).await;
    let save = "kangentic_save_workflow";
    // The tool takes any effort when the list of the agents does not come within 5 seconds. The
    // first list waits 8 for the models, which this agent never names, and is kept from then on.
    let asked = json!({ "forceRefresh": false, "projectPath": null });
    let agents = core.ask("agent:list", asked).await;
    let mut agents = agents.as_array().unwrap().iter();
    let claude = agents.find(|agent| agent["name"] == json!("claude"));
    let claude = claude.unwrap();
    let efforts = json!(["low", "medium", "high", "xhigh", "max"]);
    assert_eq!(claude["capabilities"]["effortLevels"], efforts, "{claude}");
    let door = core.new_task("Fix the door").await;
    let door_number = number_of(&core, &door).await;
    let one_task = |more: Value| {
        let mut task =
            json!({ "key": "paint", "title": "Paint the wall", "routeStart": "Executing" });
        let more = more.as_object().unwrap().clone();
        task.as_object_mut().unwrap().extend(more);
        task
    };
    for (more, words) in [
        (
            json!({ "agentOverride": "nobody" }),
            "agentOverride \"nobody\" is not a registered agent. Valid values: claude, ",
        ),
        (
            json!({ "effortOverride": "huge" }),
            "effortOverride \"huge\" is not valid for agent \"claude\"",
        ),
        (
            json!({ "profile": "Nightly" }),
            "no Board Profile matches \"Nightly\" on that task's board.",
        ),
        (
            json!({ "existingTask": "4711" }),
            "no task \"4711\" on that board.",
        ),
    ] {
        let asked = json!({ "title": "The house", "tasks": [one_task(more)] });
        let answer = owner.call(save, asked.clone()).await;
        let is_refused = answer.as_ref().is_err_and(|why| why.contains(words));
        assert!(is_refused, "{asked} got {answer:?}");
    }

    let taken_in = json!({
        "key": "door", "title": "Fix the door", "existingTask": door_number.to_string(),
        "routeStart": "Executing",
    });
    let asked = json!({ "title": "The house", "tasks": [taken_in, one_task(json!({}))] });
    let saved = owner.does(save, asked).await;
    let words = "Saved: 2 tasks, 0 links. \"The house\" (id ";
    assert!(saved.starts_with(words), "{saved}");
    let workflow = word_after(&saved, "(id ").trim_end_matches(')');

    change_executing(&core, json!({ "max_agents": 1 })).await;
    // Another workflow of the board, which only hears of what is deleted there.
    let other = plan(&core).await;
    let the_house = Plan {
        core: &core,
        place: json!({ "projectId": project.id, "workflowId": workflow }),
    };
    the_house
        .ask("workflow:start", json!({ "resetTaskIds": [] }))
        .await;
    core.agent_with("Fix the door").await;
    let paint = the_house.task("Paint the wall").await.unwrap();
    assert!(core.is_in(&door, "Executing").await);
    assert!(core.is_in(&paint, "To Do").await);
    assert_eq!(core.started_with("Paint the wall"), 0);

    let paint_number = number_of(&core, &paint).await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let asked = json!({ "workflow": workflow, "deleteNeverStarted": true });
    let answer = owner.does("kangentic_delete_workflow", asked).await;
    let words = format!(
        "Deleted \"The house\". #{door_number} stays where it is, as an ordinary task. \
         Deleted #{paint_number}, which never started."
    );
    assert!(answer.starts_with(&words), "{answer}");
    while heard(&mut pushes, workflows::OnChanged::METHOD).await["event"]["workflowId"]
        != other.place["workflowId"]
    {}
    assert!(core.is_in(&door, "Executing").await);
    assert!(!core.is_in(&paint, "To Do").await);
    core.finish_run().await;
}

/// Both agents work, and neither has written in its own conversation for 25 minutes. The second one
/// has a subagent that writes, so it does not hang.
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_whose_turn_hangs_is_interrupted_and_one_with_a_busy_subagent_is_not() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, &READ_BY_CONVERSATION.replace('\n', " "));
    let project = core.project().await;
    keep_conversations_by_project(&core, &project);
    let the_plan = plan(&core).await;
    let tasks = start_with(&the_plan, &["Paint the door", "Hang the door"]).await;
    let [hangs, waits] =
        [&tasks[0], &tasks[1]].map(|task| left(&core, &project.id, task).conversation);
    let mut in_session = Vec::new();
    for task in &tasks {
        let live = core.send::<sessions::List>(json!({})).await;
        let mut live = live.into_iter();
        let session = live.find(|one| one.task_id == *task).unwrap().id;
        begins_a_turn(&core, &project, &session).await;
        in_session.push(session);
    }
    let long_ago = SystemTime::now() - Duration::from_mins(25);
    for conversation in [&hangs, &waits] {
        let file = conversation_file(&core, &project.path, conversation);
        let file = File::options().append(true).open(file).unwrap();
        file.set_modified(long_ago).unwrap();
        assert!(!read_by(&core, conversation).contains('\x1b'));
    }
    let subagents = conversation_file(&core, &project.path, &waits).with_extension("");
    let subagents = subagents.join("subagents");
    fs::create_dir_all(&subagents).unwrap();
    fs::write(subagents.join("agent-1.jsonl"), "{}\n").unwrap();

    until("the turn is interrupted", NEXT_HANG_CHECK, || {
        read_by(&core, &hangs).contains('\x1b')
    })
    .await;
    let is_told = |run: &String| {
        let lead = "Workflow recovery: succeeded, The agent wrote nothing for ";
        let rest = run.strip_prefix(lead);
        let end = " minutes while working, so its turn was interrupted.";
        let minutes = rest.and_then(|rest| rest.strip_suffix(end));
        // The look comes up to a minute later.
        minutes.is_some_and(|minutes| ["25", "26"].contains(&minutes))
    };
    found("the board says why", async || {
        core.runs(&tasks[0]).await.iter().any(is_told).then_some(())
    })
    .await;

    // The same look asks for both agents.
    sleep(TURN_OVER).await;
    assert!(!read_by(&core, &waits).contains('\x1b'));
    let runs = core.runs(&tasks[1]).await;
    let is_recovery = |run: &String| run.starts_with("Workflow recovery");
    assert!(!runs.iter().any(is_recovery), "{runs:?}");
    let activity = core.send::<sessions::GetActivity>(json!({ "projectId": null }));
    let activity = serde_json::to_value(activity.await).unwrap();
    assert_eq!(activity[&in_session[1]], "thinking", "{activity}");
    core.finish_run().await;
}

/// Cursor makes the id of a conversation, so the app asks for one before the start. The app's lines
/// in the project's files are there for as long as an agent needs them, and no longer.
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_that_names_its_conversation_plans_a_workflow_and_none_starts_for_a_deleted_one() {
    let test_box = TestBox::here().unwrap();
    let mut core = AgentRun::begin_as(test_box, "cursor", write_slow_cursor).await;
    core.set(json!({ "workflows": { "agent": "cursor", "model": "auto" } }))
        .await;
    let project = core.project().await;
    let chats = || chats_of(&core);
    let size = json!({ "cols": 100, "rows": 30 });
    let not_yet = core.folder.path().join(NO_CHAT_YET);

    let deleted = plan(&core).await;
    fs::write(&not_yet, "").unwrap();
    let opening = deleted.ask("workflow:agentOpen", size.clone());
    let deleting = async {
        until("a conversation is asked for", LIMIT, || chats().len() == 1).await;
        deleted
            .ask("workflow:delete", json!({ "options": null }))
            .await;
        fs::remove_file(&not_yet).unwrap();
    };
    let (status, ()) = tokio::join!(opening, deleting);
    let gone = json!("This workflow no longer exists.");
    assert_eq!(status["unavailable"], gone, "{status}");
    assert_eq!(status["session"], Value::Null, "{status}");
    // Long enough for a start that was not called off to have written them.
    sleep(TURN_OVER).await;
    assert_eq!(lines_for_cursor(&project.path), [false, false]);

    let planned = plan(&core).await;
    let status = planned.ask("workflow:agentOpen", size).await;
    assert_eq!(status["unavailable"], Value::Null, "{status}");
    until("the agent has started", LIMIT, || {
        core.started_with(PLANNING) == 1
    })
    .await;
    assert_eq!(chats().len(), 2);
    let conversation = chats().remove(1);
    let its_own = &status["session"]["agentSessionId"];
    assert_eq!(*its_own, json!(conversation), "{status}");
    assert_eq!(core.started_with(&format!("--resume={conversation}")), 1);
    // Nothing was started for the workflow that was deleted.
    assert_eq!(core.started_with("--resume="), 1);
    assert_eq!(lines_for_cursor(&project.path), [true, true]);

    planned
        .ask("workflow:delete", json!({ "options": null }))
        .await;
    until("the project's files are as before", LIMIT, || {
        lines_for_cursor(&project.path) == [false, false]
    })
    .await;
    core.finish_run().await;
}

/// The branch that a task starts from is not there. The card stays where it was, the user reads
/// why, and the workflow goes on with its other task.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_task_whose_worktree_cannot_be_made_is_told_and_the_workflow_goes_on_with_the_others() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    start_repository(&project.path);
    let settings = json!({ "git": { "worktreesEnabled": true } });
    core.ask("config:setProject", json!({ "overrides": settings }))
        .await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let plan = plan(&core).await;
    let input = json!({ "title": "Paint the door", "base_branch": "no-such-branch" });
    let key = plan
        .ask("workflow:addTask", json!({ "input": input }))
        .await;
    let route = json!({ "key": key, "swimlaneIds": [core.column("Executing").await] });
    plan.ask("workflow:setRoute", route).await;
    plan.add("Hang the door").await;

    plan.ask("workflow:start", json!({ "resetTaskIds": [] }))
        .await;
    let told = heard(&mut pushes, task_messages::OnSpawnBlocked::METHOD).await;
    let task = plan.task("Paint the door").await.unwrap();
    assert_eq!(told["taskId"], json!(task), "{told}");
    assert_eq!(told["taskTitle"], "Paint the door", "{told}");
    assert_eq!(told["projectId"], json!(project.id), "{told}");
    let words = "Cannot create worktree: this task's base 'no-such-branch' is not a branch, tag \
                 or commit";
    let message = told["message"].as_str().unwrap();
    assert!(message.starts_with(words), "{message}");

    core.agent_with("Hang the door").await;
    assert_eq!(column_of(&core, &task).await, "To Do");
    assert_eq!(core.started_with("Paint the door"), 0);
    assert_eq!(plan.state().await, "running");
    core.finish_run().await;
}

/// One word of a command line takes no more than 128 KiB. A longer message is pasted once the agent
/// is there. Its Enter comes about 18 seconds later, because of its length.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_first_message_too_long_for_the_command_is_typed_once_into_the_agent_of_a_workflow() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    // In the command each apostrophe would be four signs.
    let line = format!("{}\n", "'".repeat(66));
    let prompt = format!("Plan the doors.\n{}", line.repeat(500));
    let agent = json!({ "agent": "claude", "model": "haiku", "agentPrompt": prompt });
    core.set(json!({ "workflows": agent })).await;
    let plan = plan(&core).await;
    let size = json!({ "cols": 100, "rows": 30 });
    let status = plan.ask("workflow:agentOpen", size).await;
    assert_eq!(status["unavailable"], Value::Null, "{status}");

    let read_file = core.read.clone();
    let read = || fs::read_to_string(&read_file).unwrap_or_default();
    until("the message is sent", NEXT_WRITE, || {
        let read = read();
        let message = read.split_once("Plan the doors.");
        message.is_some_and(|(_, rest)| rest.contains('\r'))
    })
    .await;
    sleep(TURN_OVER).await;
    let read = read();
    assert_eq!(read.matches("Plan the doors.").count(), 1);
    assert_eq!(read.matches(line.trim_end()).count(), 500);
    assert_eq!(core.started_with("--session-id"), 1);
    assert_eq!(core.started_with("Plan the doors."), 0);
    core.finish_run().await;
}
