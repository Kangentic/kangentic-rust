//! How the core ends while an agent works: when the system tells it to, by force in the middle of a
//! move, and right after a move that starts one. And a second core on the same folder, which ends at once.

use super::agents::{also_in_the_agent, hosts_of, runs};
use super::*;

/// A start of the agent for a task. The app also starts it to ask for its version.
const FOR_A_TASK: &str = "--session-id";

fn signal_process(process: &str, signal: &str) {
    let sent = Command::new("kill").args([signal, process]).status();
    assert!(sent.unwrap().success(), "{signal} {process}");
}

fn starts(core: &AgentRun, text: &str) -> usize {
    let starts = fs::read_to_string(core.folder.path().join(STARTS));
    starts.unwrap_or_default().matches(text).count()
}

/// How many of all the agents that were ever started still run.
fn agents_that_run(core: &AgentRun) -> usize {
    let started = fs::read_to_string(core.folder.path().join(PROCESSES));
    let started = started.unwrap_or_default();
    let started = started.lines().map(|line| line.parse().unwrap());
    started.filter(|process| runs(*process)).count()
}

async fn has_ended(core: &mut AgentRun) {
    until("the core has ended", LIMIT, || {
        core.process.try_wait().unwrap().is_some()
    })
    .await;
}

/// Asks for a move and does not wait for it.
async fn begin_move(core: &AgentRun, task: &Task, column: &str) {
    let input = json!({ "taskId": task.id, "targetSwimlaneId": core.column(column).await });
    let asked = json!({ "input": input, "projectId": null });
    let asked = serde_json::value::to_raw_value(&asked).unwrap();
    let answer = core.window.ask_by_name(tasks::Move::NAME, asked).await;
    drop(answer.unwrap());
}

/// Two windows that open at once can each start a core. Only the first may write.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_second_core_on_one_folder_ends_without_a_word_and_the_first_goes_on() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    let data = core.folder.path().join("data");
    let second = Command::new(the_app())
        .args(["core", "running-agent"])
        .current_dir(&data)
        .env("KANGENTIC_DATA_DIR", &data)
        .env("HOME", core.folder.path().join("home"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut second = second.unwrap();
    until("the second core has ended", LIMIT, || {
        second.try_wait().unwrap().is_some()
    })
    .await;
    assert!(second.wait().unwrap().success());
    assert_eq!(core.project().await.id, project.id);
    core.finish_run().await;
}

/// As when the computer shuts down. What an agent has let go of on purpose, such as a script of the
/// user, may live on.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_shutdown_of_the_system_notes_the_agent_and_leaves_none_of_the_apps_programs() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let let_go = core.folder.path().join("let-go.json");
    let line = format!(
        "process.env.MOCK_CLAUDE_FAST_DETACH_RESULT_FILE = {};",
        json!(let_go)
    );
    also_in_the_agent(&core, &line);
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    core.working_task().await;
    until("the agent runs, and what it let go of", LIMIT, || {
        let_go.exists() && core.left_as(&project.id).0 == "running"
    })
    .await;
    assert_eq!((agents_that_run(&core), hosts_of(&core).len()), (1, 1));

    signal_process(&core.process.id().to_string(), "-TERM");
    has_ended(&mut core).await;
    let by_the_app = Some("system".to_owned());
    assert_eq!(
        core.left_as(&project.id),
        ("suspended".to_owned(), by_the_app, None)
    );
    until("the app's programs have ended", LIMIT, || {
        hosts_of(&core).is_empty() && agents_that_run(&core) == 0
    })
    .await;
    let let_go: Value = serde_json::from_str(&fs::read_to_string(&let_go).unwrap()).unwrap();
    let let_go = let_go["survivorPid"].as_u64().unwrap();
    assert!(runs(let_go), "a program of the user was ended");
    signal_process(&let_go.to_string(), "-KILL");
}

/// The end is asked for right after the move. How far the start is by then differs from run to run, and
/// whatever it began has to be gone.
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_that_was_still_starting_does_not_outlive_the_app() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let to_do = core.column("To Do").await;
    let input = json!({ "title": "Fix the door", "description": "", "swimlane_id": to_do });
    let asked = json!({ "input": input, "projectId": null });
    let task = core.send::<tasks::Create>(asked).await;
    begin_move(&core, &task, "Executing").await;
    core.finish_run().await;
    // Without the program of the terminals nobody can start an agent any more.
    until("the program of the terminals has ended", LIMIT, || {
        hosts_of(&core).is_empty()
    })
    .await;
    until("no agent runs", LIMIT, || agents_that_run(&core) == 0).await;
}

/// It crashes twice, the second time right after its start. The board is whole, and the agent has its
/// conversation.
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_app_that_crashed_during_a_move_and_again_at_its_start_goes_on_with_the_agent() {
    let test_box = TestBox::here().unwrap();
    let mut core = AgentRun::begin(test_box).await;
    let folder = core.folder.path().to_owned();
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let task = core.working_task().await;
    until("the agent has a conversation", LIMIT, || {
        folder.join("home/.claude/projects/w").exists() && starts(&core, FOR_A_TASK) > 0
    })
    .await;

    begin_move(&core, &task, "Testing").await;
    for crash in 1..=2 {
        core.process.kill().unwrap();
        has_ended(&mut core).await;
        until("the crashed app's programs have ended", LIMIT, || {
            hosts_of(&core).is_empty() && agents_that_run(&core) == 0
        })
        .await;
        (core.process, core.window) = AgentRun::start(test_box, &folder).await;
        until("the agent goes on", LIMIT, || {
            starts(&core, "--resume") >= crash && agents_that_run(&core) == 1
        })
        .await;
    }

    let listed = core
        .send::<tasks::List>(json!({ "swimlaneId": null }))
        .await;
    let [kept] = &listed[..] else {
        unreachable!("there was one task: {listed:?}");
    };
    assert_eq!((&kept.id, &kept.title), (&task.id, &task.title));
    let places = [core.column("Executing").await, core.column("Testing").await];
    assert!(places.contains(&kept.swimlane_id), "{kept:?}");
    core.finish_run().await;
    let file = folder.join(format!("data/projects/{}.db", project.id));
    let database = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let conversations: u32 = database
        .query_row(
            "SELECT COUNT(DISTINCT agent_session_id) FROM sessions",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(conversations, 1, "it began a new conversation");
}
