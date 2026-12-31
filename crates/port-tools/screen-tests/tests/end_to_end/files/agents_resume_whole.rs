//! A person loses a conversation when a paused task's agent comes back as a new one, and reads a card as working when an agent that
//! answers once has gone.
use serde_json::json;

use crate::agents::Desk;
use crate::board::{column_id, done_column, is_archived, move_task, set_default_agent, unarchive};
use crate::counted::present;
use crate::expect::poll;
use crate::folders::Data;
use crate::page::Page;
use crate::recorder::{Recorder, value_after};
use crate::runner::File;
use crate::sessions::{
    Row, activity, resume, scrollback, sessions_of, suspend, wait_for_task_session,
};
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "gemini: a paused task comes back to the conversation it had",
        gemini,
    ),
    (
        "grok: a paused task comes back to the conversation it had",
        grok,
    ),
    (
        "qwen: a paused task comes back to the conversation it had",
        qwen,
    ),
    (
        "opencode: a paused task comes back to the conversation it had",
        opencode,
    ),
    (
        "goose: a resume names the session as the first start did, and gives its extension once",
        goose,
    ),
    (
        "ollama: after its one answer the card is not working, and Done and back starts it anew",
        ollama,
    ),
    (
        "warp: after its one answer the card is not working, and Done and back starts it anew",
        warp,
    ),
]);

fn gemini() {
    let (run, conversation) = keeps_its_conversation("gemini", "--resume");
    // The program chose the name, so it has it even when Gemini never says one.
    assert_eq!(
        value_after(&run.launches()[0], &["--session-id"]),
        Some(conversation.as_str())
    );
}

fn grok() {
    keeps_its_conversation("grok", "--resume");
}

fn qwen() {
    keeps_its_conversation("qwen", "--resume");
}

fn opencode() {
    keeps_its_conversation("opencode", "--session");
}

fn ollama() {
    answers_once("ollama");
}

fn warp() {
    answers_once("warp");
}

/// A desk whose only agent writes down its starts.
struct Recorded {
    desk: Desk,
    recorder: Recorder,
}

impl Recorded {
    fn start(agent: &str, stays: bool) -> Self {
        let name = format!("resume-whole-{agent}");
        let data = Data::new(&name);
        let recorder = Recorder::new(&data, agent, stays);
        let settings = json!({
            "agent": { "cliPaths": { agent: recorder.program } },
            "git": { "worktreesEnabled": false },
        });
        let desk = Desk::open(data, &name, &settings, &[]);
        set_default_agent(&desk.page, agent);
        Self { desk, recorder }
    }

    /// The arguments of each start in a terminal. The program also starts an agent to ask for its version and its models.
    fn launches(&self) -> Vec<Vec<String>> {
        const QUESTIONS: [&str; 7] = [
            "--version",
            "-v",
            "-V",
            "--help",
            "models",
            "list",
            "dump-debug-info",
        ];
        let asks = |arguments: &Vec<String>| {
            let mut arguments = arguments.iter();
            arguments.any(|argument| QUESTIONS.contains(&argument.as_str()))
        };
        let launches = self.recorder.launches().into_iter();
        launches
            .map(|launch| launch.args)
            .filter(|arguments| !asks(arguments))
            .collect()
    }

    fn expect_launches(&self, count: usize, limit: u64) {
        poll(|| self.launches().len()).timeout(limit).to_be(count);
    }
}

/// The session of a task that runs, else its last one.
fn session_of(page: &Page, task: &str) -> Option<Row> {
    let mut rows = sessions_of(page, task);
    let place = rows.iter().position(|row| row.status == "running");
    match place {
        Some(place) => Some(rows.swap_remove(place)),
        None => rows.pop(),
    }
}

fn conversation_of(page: &Page, task: &str) -> Option<String> {
    session_of(page, task)?.agent_session_id
}

fn pause_and_resume(page: &Page, task: &str) {
    suspend(page, task);
    poll(|| session_of(page, task).is_some_and(|session| session.status == "running"))
        .timeout(30_000)
        .to_be(false);
    resume(page, task);
    wait_for_task_session(page, task, 30_000);
}

/// Pauses an agent and lets it go on. Gives back the conversation it had before and after.
fn keeps_its_conversation(agent: &str, flag: &str) -> (Recorded, String) {
    set_timeout(120_000);
    let run = Recorded::start(agent, true);
    let page = &run.desk.page;
    let task = run
        .desk
        .plan(&format!("Resumes on {agent}"), "Remember this task");
    wait_for_task_session(page, &task, 30_000);
    // Some agents are given an id at the start, others report one a little later.
    let conversation = poll(|| conversation_of(page, &task))
        .timeout(45_000)
        .until(Option::is_some)
        .expect("a conversation");
    run.expect_launches(1, 30_000);

    pause_and_resume(page, &task);

    run.expect_launches(2, 30_000);
    assert_eq!(
        value_after(&run.launches()[1], &[flag]),
        Some(conversation.as_str())
    );
    poll(|| conversation_of(page, &task))
        .timeout(30_000)
        .to_be(Some(conversation.clone()));
    (run, conversation)
}

fn goose() {
    set_timeout(120_000);
    let run = Recorded::start("goose", true);
    let page = &run.desk.page;
    let task = run.desk.plan("Resumes on goose", "Remember this task");
    wait_for_task_session(page, &task, 30_000);
    run.expect_launches(1, 30_000);

    pause_and_resume(page, &task);

    run.expect_launches(2, 30_000);
    let launches = run.launches();
    let (first, second) = (&launches[0], &launches[1]);
    let name = present(value_after(first, &["-n", "--name"]), "name of the session");
    assert_eq!(value_after(second, &["-n", "--name"]), Some(name));
    assert!(
        second
            .iter()
            .any(|argument| argument == "-r" || argument == "--resume")
    );
    // Goose saves the extension with the session, and a second one of that name ends the launch.
    let extension = ["--with-extension"];
    assert!(
        value_after(first, &extension).is_some_and(|extension| extension.starts_with("kangentic:"))
    );
    assert_eq!(value_after(second, &extension), None);
    let session = wait_for_task_session(page, &task, 30_000);
    let word = format!("MOCK_GOOSE_RESUMED:{name}");
    poll(|| scrollback(page, &session))
        .timeout(20_000)
        .until(|text| text.contains(&word));
}

fn answers_once(agent: &str) {
    set_timeout(150_000);
    let run = Recorded::start(agent, false);
    let page = &run.desk.page;
    let task = run
        .desk
        .plan(&format!("One answer from {agent}"), "Remember this task");
    run.expect_launches(1, 45_000);
    // Its shell stays, so the session still runs. What it does is the part that has to end.
    poll(|| activity(page).remove(&session_of(page, &task)?.id))
        .timeout(60_000)
        .to_be(Some("idle".to_owned()));

    move_task(page, &task, &done_column(page));
    poll(|| is_archived(page, &task))
        .timeout(30_000)
        .to_be(true);
    unarchive(page, &task, &column_id(page, "Planning"));

    run.expect_launches(2, 45_000);
    const GOES_ON: [&str; 5] = [
        "-r",
        "--resume",
        "--continue",
        "--session",
        "--conversation",
    ];
    let mut second = run.launches().swap_remove(1);
    second.retain(|argument| GOES_ON.iter().any(|flag| argument.starts_with(flag)));
    assert!(second.is_empty(), "{second:?}");
}
