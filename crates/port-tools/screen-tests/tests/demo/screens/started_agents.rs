//! What a visitor starts plays a recorded start: a card dragged into a column, or a new Command Terminal.
use std::time::Duration;

use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::frame::{Demo, Requests, expect_no_errors};
use crate::locator::Find;
use crate::runner::File;
use crate::scenes::{id, list, text, value};
use crate::terminals::{first_new_stream, note_new_streams};

pub const FILE: File = File::free(&[
    (
        "dragging a To Do card into Executing starts its agent from the recorded boot",
        dragged,
    ),
    (
        "dragging a card on a host project's board starts the host's recorded boot, on the host's model",
        dragged_on_a_host,
    ),
    (
        "a new Command Terminal on a host project reports the host's model, not the sample install's",
        terminal_on_a_host,
    ),
    (
        "a new Command Terminal boots the project default agent from the recorded boot",
        new_terminal,
    ),
])
.lasting(Duration::from_secs(60));

#[track_caller]
fn drag_card(demo: &Demo, title: &str, column: &str) {
    let card = demo
        .page
        .get_by_test_id("swimlane")
        .locator(&format!("text={title}"))
        .first();
    let target = demo
        .page
        .locator(&format!("[data-swimlane-name=\"{column}\"]"));
    expect(&card).to_be_visible();
    expect(&target).to_be_visible();
    let (from, to) = (card.bounding_box(), target.bounding_box());
    let (x, y) = (from.x + from.width / 2.0, from.y + from.height / 2.0);
    demo.page.mouse_move(x, y);
    demo.page.mouse_down();
    demo.page.mouse_move_in(x + 10.0, y, 3);
    demo.page
        .mouse_move_in(to.x + to.width / 2.0, to.y + 80.0, 15);
    demo.page.mouse_up();
}

/// The session of a task, as soon as it runs.
#[track_caller]
fn running_session(demo: &Demo, task: &str) -> String {
    let session = poll(|| -> Option<String> {
        demo.page.read(
            "async (id) => {
              const task = (await window.electronAPI.tasks.list()).find((row) => row.id === id);
              const session = (await window.electronAPI.sessions.list()).find((row) => row.id === task?.session_id);
              return session?.status === 'running' ? session.id : null;
            }",
            task,
        )
    })
    .timeout(10_000)
    .until(Option::is_some);
    session.expect("it runs")
}

/// The recording with this name, once the page has asked for it.
#[track_caller]
fn recording(asked: &Requests, name: &str) -> String {
    let all = poll(|| asked.containing(&format!("/recordings/{name}-")))
        .timeout(15_000)
        .until(|all| !all.is_empty());
    all[0].clone()
}

/// The words go when the model and the context of the new agent are there.
#[track_caller]
fn has_started(demo: &Demo) {
    expect(&demo.page.get_by_text("Starting agent..."))
        .timeout(15_000)
        .to_have_count(0);
}

fn dragged() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "board")]);
    let asked = demo.requests();
    note_new_streams(&demo);
    let (task, title) = (id("TASK_AUTH"), "Add user auth flow");
    drag_card(&demo, title, "Executing");
    let session = running_session(&demo, task);

    let card = demo.page.get_by_test_id("swimlane");
    card.locator(&format!("text={title}")).first().click();
    expect(&demo.page.get_by_test_id("task-title-text")).to_have_text(title);
    let recording = recording(&asked, &format!("spawn-{task}-acceptEdits"));
    assert_eq!(first_new_stream(&demo, 20_000), session);
    has_started(&demo);
    // The Monitor's lines after the start come from the recording too. The start is too long to wait for them.
    let lines: usize = demo.page.read(
        "(address) => fetch(address).then((answer) => answer.json()).then((file) => Array.isArray(file.peek) ? file.peek.length : 0)",
        &recording,
    );
    assert!(lines > 0, "{recording} has no last lines");
    expect_no_errors();
}

/// The model that Claude has on a host, which is another one than on this computer.
fn host_model() -> &'static Value {
    &value("hostAgentModels")["claude"]
}

fn dragged_on_a_host() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "ssh-remote-project")]);
    let asked = demo.requests();
    let task = id("TASK_REDIS_OBJECT_FREQ");
    let row = list("sceneTasks").iter().find(|row| row["id"] == task);
    drag_card(&demo, text(&row.expect("the card")["title"]), "Planning");
    let session = running_session(&demo, task);
    recording(&asked, &format!("spawn-{task}-plan"));
    let model = text(&host_model()["model"]["displayName"]);
    assert_eq!(demo.monitor_field(&session, "modelDisplayName"), model);
    let card = demo.page.locator(&format!("[data-task-id=\"{task}\"]"));
    expect(&card.first()).timeout(15_000).to_contain_text(model);
    expect_no_errors();
}

/// This scene has no terminal to tile beside, so it calls what the button calls. The Monitor takes the model from the project, so the
/// usage is what shows a wrong one.
fn terminal_on_a_host() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "ssh-remote-project")]);
    let reported = demo.page.evaluate_with(
        "async (projectId) => {
          const { sessions } = window.electronAPI;
          const { session } = await sessions.spawnTransient({ projectId });
          const usage = (await sessions.getUsage())[session.id];
          return [usage?.model?.displayName ?? null, usage?.contextWindow.contextWindowSize ?? null];
        }",
        id("PROJECT_REDIS"),
    );
    let model = host_model();
    let wanted = json!([model["model"]["displayName"], model["contextWindowSize"]]);
    assert_eq!(reported, wanted);
    expect_no_errors();
}

/// The project has a terminal already, which the panel shows first. The new one opens beside it, and has the recording for that width.
fn new_terminal() {
    let demo = Demo::open();
    let asked = demo.requests();
    demo.goto_ready(&[("view", "board")]);
    demo.page.get_by_test_id("board-command-terminal").click();
    let new = demo.page.get_by_test_id("command-terminal-new");
    expect(&new).to_be_visible();
    note_new_streams(&demo);
    new.click();
    let running = poll(|| -> Vec<String> {
        demo.page.read(
            "() => window.electronAPI.sessions.list().then((all) => all
              .filter((row) => row.transient && row.status === 'running').map((row) => row.id))",
            Value::Null,
        )
    })
    .timeout(10_000)
    .until(|all| all.len() > 1);
    recording(&asked, "terminal-proj-contoso-web-tiled");
    let old = id("SESSION_CONTOSO_TERMINAL");
    let session = running.iter().find(|session| *session != old);
    assert_eq!(Some(&first_new_stream(&demo, 20_000)), session);
    has_started(&demo);
    expect_no_errors();
}
