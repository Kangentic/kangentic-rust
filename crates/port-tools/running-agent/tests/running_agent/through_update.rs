//! An agent that works while a newer version takes the place of the app. 0.74.0 ends every agent then, so the expected answers
//! are those of an app that was never replaced.
//!
//! Both versions are the same program here. What the two say to each other has one number, and the host of the earlier version
//! can be told to give another one.

use std::ffi::OsStr;
use std::net::TcpListener;

use kangentic_core_link::SnapshotOf;
use kangentic_window_api::messages::sessions;

use super::agents::{agents_that_run, also_in_the_agent, found, hosts_of, type_in_terminal};
use super::between_agents::tell_hooks;
use super::tools::{Caller, session_of};
use super::*;

/// What the agent prints once this file is there.
const PRINTS: &str = "print-this.txt";

/// The agent whose process this file names ends with its shell.
const ENDS: &str = "end-this.txt";

/// A task whose agent is in the middle of a turn.
struct Working {
    core: AgentRun,
    project: kangentic_shared_types::Project,
    task: Task,
    session: String,
    /// The hooks of the agent.
    settings: Value,
    /// The tools, at the address that the agent was started with.
    tools: Caller,
    hosts: Vec<String>,
}

impl Working {
    async fn begin() -> Self {
        Self::begin_with(&[]).await
    }

    /// The same, with a version that has these variables.
    async fn begin_with(variables: &[(&str, &OsStr)]) -> Self {
        let test_box = TestBox::here().unwrap();
        let core = AgentRun::begin_with(test_box, "claude", write_agent, variables).await;
        let prints = json!(core.folder.path().join(PRINTS));
        let ends = json!(core.folder.path().join(ENDS));
        let line = format!(
            "setInterval(() => {{ try {{ const files = require('node:fs'); const text = files.readFileSync({prints}, 'utf8'); \
             files.unlinkSync({prints}); process.stdout.write('\\x1b[14;1H' + text); }} catch {{ /* Not there yet. */ }} }}, 50); \
             setInterval(() => {{ try {{ if (require('node:fs').readFileSync({ends}, 'utf8') === String(process.pid)) {{ \
             process.kill(process.ppid, 'SIGKILL'); process.exit(); }} }} catch {{ /* Not there yet. */ }} }}, 50);"
        );
        also_in_the_agent(&core, &line);
        let project = core.project().await;
        let task = core.working_task().await;
        let folder = Path::new(&project.path);
        let tools = Caller::of(folder, None).await;
        let first_turn = json!({ "taskId": task.id, "since": 0, "timeoutMs": 30_000 });
        tools.does("kangentic_wait_for_turn", first_turn).await;
        let session = session_of(&core, &project.id, &task);
        let tools = Caller::of(folder, Some(&session)).await;
        let settings = folder.join(".kangentic/sessions").join(&session);
        let settings = fs::read_to_string(settings.join("settings.json")).unwrap();
        let hosts = hosts_of(&core);
        let working = Self {
            settings: serde_json::from_str(&settings).unwrap(),
            core,
            project,
            task,
            session,
            tools,
            hosts,
        };
        let prompt = json!({ "hook_event_name": "UserPromptSubmit", "prompt": "Paint the door." });
        working.tell(&prompt);
        working.is("thinking").await;
        assert_eq!((working.starts(), working.hosts.len()), ((1, 0), 1));
        working
    }

    fn tell(&self, event: &Value) {
        tell_hooks(Path::new(&self.project.path), &self.settings, event);
    }

    async fn is(&self, state: &str) {
        found(state, async || {
            let asked = json!({ "projectId": null });
            let activity = self.core.send::<sessions::GetActivity>(asked).await;
            let activity = serde_json::to_value(activity).unwrap();
            (activity[&self.session] == json!(state)).then_some(())
        })
        .await;
    }

    /// How often an agent began, and how often one was resumed.
    fn starts(&self) -> (usize, usize) {
        let starts = fs::read_to_string(self.core.folder.path().join(STARTS)).unwrap();
        let times = |word| starts.matches(word).count();
        (times("--session-id"), times("--resume"))
    }

    async fn stops_for_an_update(&mut self) {
        let nothing = serde_json::value::to_raw_value(&json!({})).unwrap();
        let asked = self
            .core
            .window
            .ask_by_name("firstApp.stopForUpdate", nothing);
        // The core can be gone before its answer is here.
        if let Ok(answer) = asked.await {
            let _ = answer.await;
        }
        until("the core has ended", LIMIT, || {
            self.core.process.try_wait().unwrap().is_some()
        })
        .await;
    }

    /// The version that ends leaves the agent in its host.
    async fn ends_for_an_update(&mut self) {
        self.stops_for_an_update().await;
        // So a next version that does not take it over resumes it.
        let by_the_app = Some("system".to_owned());
        let left = self.core.left_as(&self.project.id);
        assert_eq!(left, ("suspended".to_owned(), by_the_app, None));
        // Longer than a host lives that nobody has left anything.
        sleep(Duration::from_secs(3)).await;
        assert_eq!(hosts_of(&self.core), self.hosts);
        assert_eq!(agents_that_run(&self.core), 1);
    }

    async fn next_starts(&mut self) {
        let folder = self.core.folder.path().to_owned();
        let started = AgentRun::start(TestBox::here().unwrap(), &folder).await;
        (self.core.process, self.core.window) = started;
        // The core answers a page only after it took the agents over.
        self.core.send::<sessions::List>(json!({})).await;
    }

    /// The one agent works in the host that it always had.
    fn is_taken_over(&self) {
        let session = Some(self.session.clone());
        let row = self.core.left_as(&self.project.id);
        assert_eq!(row, ("running".to_owned(), None, session));
        assert_eq!(hosts_of(&self.core), self.hosts);
        assert_eq!(agents_that_run(&self.core), 1);
        assert_eq!(self.starts(), (1, 0), "an agent was started again");
    }

    /// As after every other end of the app.
    async fn is_resumed(&self) {
        until("the agent is resumed", LIMIT, || {
            self.starts() == (1, 1) && agents_that_run(&self.core) == 1
        })
        .await;
        assert_eq!(hosts_of(&self.core).len(), 1);
    }

    async fn screen(&self) -> String {
        let guard = RunGuard::new(&self.core.folder.path().join("data")).unwrap();
        let window = Window::connect(&guard, Role::Terminals).await.unwrap();
        let asked = SnapshotOf {
            session_id: self.session.clone(),
            settle: false,
        };
        window.request(&asked).await.unwrap().data
    }

    async fn finish(mut self) {
        self.core.finish_run().await;
        until("no program is left", LIMIT, || {
            hosts_of(&self.core).is_empty() && agents_that_run(&self.core) == 0
        })
        .await;
    }
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_goes_on_while_a_newer_version_takes_the_place_of_the_app() {
    let mut working = Working::begin().await;
    working.ends_for_an_update().await;
    // Its turn ends and it prints something while no app runs.
    fs::write(working.core.folder.path().join(PRINTS), "PAINTED MEANWHILE").unwrap();
    working.tell(&json!({ "hook_event_name": "Stop" }));
    sleep(Duration::from_secs(1)).await;

    working.next_starts().await;
    working.is_taken_over();
    working.is("idle").await;
    let screen = working.screen().await;
    assert!(screen.contains("PAINTED MEANWHILE"), "{screen}");

    // It reaches its tools at the address it knows, and the user reaches it.
    let itself = working
        .tools
        .does("kangentic_get_current_task", json!({}))
        .await;
    assert!(itself.contains("Fix the door"), "{itself}");
    type_in_terminal(&working.core, &working.session, "Take the blue paint.\r").await;
    until("the agent has read it", LIMIT, || {
        working.core.has_read("Take the blue paint.")
    })
    .await;
    working.is_taken_over();

    // Once more, as with an update a day later.
    working.is("idle").await;
    working.ends_for_an_update().await;
    working.next_starts().await;
    working.is_taken_over();
    working.finish().await;
}

/// Nobody opens the second project after the update, and its agent ended while no app ran.
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_of_another_project_that_ended_meanwhile_is_noticed() {
    let mut working = Working::begin().await;
    let core = &working.core;
    let guard = RunGuard::new(&core.folder.path().join("data")).unwrap();
    let elsewhere = guard.test_projects_dir().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let input = json!({ "name": "elsewhere", "path": elsewhere });
    let other = core
        .send::<projects::Create>(json!({ "input": input }))
        .await;
    core.send::<projects::Open>(json!({ "id": other.id })).await;
    core.working_task().await;
    until("the other agent works", LIMIT, || {
        agents_that_run(core) == 2 && core.left_as(&other.id).0 == "running"
    })
    .await;
    let processes = fs::read_to_string(core.folder.path().join(PROCESSES)).unwrap();
    let agent = processes.lines().last().unwrap().to_owned();
    core.send::<projects::Open>(json!({ "id": working.project.id }))
        .await;

    working.stops_for_an_update().await;
    assert_eq!(
        (agents_that_run(&working.core), working.starts()),
        (2, (2, 0))
    );
    fs::write(working.core.folder.path().join(ENDS), agent).unwrap();
    until("the other agent has ended", LIMIT, || {
        agents_that_run(&working.core) == 1
    })
    .await;

    working.next_starts().await;
    until("its end is written", LIMIT, || {
        working.core.left_as(&other.id).0 == "exited"
    })
    .await;
    let session = Some(working.session.clone());
    let row = working.core.left_as(&working.project.id);
    assert_eq!(row, ("running".to_owned(), None, session));
    assert_eq!(
        (agents_that_run(&working.core), working.starts()),
        (1, (2, 0))
    );
    working.finish().await;
}

/// A move right after the start, as from somebody who waited for the new version. It asks for the agent of the task.
#[tokio::test]
#[ignore = "needs the VM"]
async fn two_cores_that_start_at_once_and_a_move_start_no_second_agent() {
    let mut working = Working::begin().await;
    working.ends_for_an_update().await;
    let data = working.core.folder.path().join("data");
    let mut other = Command::new(the_app())
        .args(["core", "running-agent"])
        .current_dir(&data)
        .env("KANGENTIC_DATA_DIR", &data)
        .env("HOME", working.core.folder.path().join("home"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    working.next_starts().await;
    let column = working.core.column("Testing").await;
    let input = json!({ "taskId": working.task.id, "targetSwimlaneId": column });
    let asked = json!({ "input": input, "projectId": null });
    working.core.send::<tasks::Move>(asked).await;
    sleep(Duration::from_secs(3)).await;
    assert_eq!(working.starts(), (1, 0), "an agent was started again");
    assert_eq!(agents_that_run(&working.core), 1);
    assert_eq!(hosts_of(&working.core), working.hosts);
    working.core.finish_run().await;
    until("the other core has ended", LIMIT, || {
        other.try_wait().unwrap().is_some()
    })
    .await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_newer_version_that_crashes_after_it_took_the_agent_over_has_it_resumed() {
    let mut working = Working::begin().await;
    working.ends_for_an_update().await;
    working.next_starts().await;
    working.is_taken_over();
    working.core.process.kill().unwrap();
    until("the crashed version's programs have ended", LIMIT, || {
        working.core.process.try_wait().unwrap().is_some()
            && hosts_of(&working.core).is_empty()
            && agents_that_run(&working.core) == 0
    })
    .await;
    working.next_starts().await;
    working.is_resumed().await;
    working.finish().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn agents_are_resumed_when_the_two_versions_do_not_understand_each_other() {
    let of_another = [("KANGENTIC_TEST_HANDOVER_NUMBER", OsStr::new("4000"))];
    let mut working = Working::begin_with(&of_another).await;
    working.ends_for_an_update().await;
    working.next_starts().await;
    working.is_resumed().await;
    let log = fs::read_to_string(&working.core.log).unwrap();
    assert!(log.contains("speaks version 4000"), "{log}");
    assert_ne!(hosts_of(&working.core), working.hosts);
    working.finish().await;
}

/// The agents know one address. Another program has it now, so they would work on without their tools.
#[tokio::test]
#[ignore = "needs the VM"]
async fn agents_are_resumed_when_their_tool_server_cannot_come_back() {
    let mut working = Working::begin().await;
    working.ends_for_an_update().await;
    let taken = TcpListener::bind(&working.tools.host).unwrap();
    working.next_starts().await;
    working.is_resumed().await;
    drop(taken);
    working.finish().await;
}
