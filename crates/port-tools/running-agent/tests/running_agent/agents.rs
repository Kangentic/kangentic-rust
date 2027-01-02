//! What the app does to an agent, or to what one left, without its task being moved: the pause of an agent that waited
//! too long, unless its task is open in a window, Stop on a process that an agent left, the failed checks of a pull
//! request that are typed into an agent, and a terminal that comes back when the process with the terminals is gone.
//!
//! The expected answers are those of `checkIdleTimeouts` in `session-telemetry.ts`, `leftover-processes.ts` and
//! `failed-checks-delivery.ts` of 0.74.0.

use std::io::Write as _;

use kangentic_core_link::{Follower, JoinFrom, SnapshotOf};
#[cfg(unix)]
use kangentic_shared_types::{
    LeftoverProcessOutcome, LeftoverProcessReport, LeftoverStopOutcome, PrChecksSendResultOutcome,
};
use kangentic_window_api::messages::{config, mcp_server, sessions, task_detail_ownership};
#[cfg(unix)]
use kangentic_window_api::messages::{leftover_processes, own};

use super::columns::heard;
#[cfg(unix)]
use super::columns::row;
use super::task_window::say_in;
#[cfg(unix)]
use super::task_window::{git_in, recorded, write_gh};
#[cfg(unix)]
use super::typed::start_repository_beside;
use super::*;

/// A look for agents that wait comes each minute.
const NEXT_LOOK: Duration = Duration::from_secs(90);

/// Puts a line of its own before those of the agent's program.
pub(super) fn also_in_the_agent(core: &AgentRun, line: &str) {
    let agent = core.folder.path().join("claude.js");
    let text = fs::read_to_string(&agent).unwrap();
    let (first, rest) = text.split_once('\n').unwrap();
    fs::write(&agent, format!("{first}\n{line}\n{rest}")).unwrap();
}

#[cfg(unix)]
pub(super) fn runs(process_id: u64) -> bool {
    fs::read(format!("/proc/{process_id}/cmdline")).is_ok_and(|command| !command.is_empty())
}

/// `/proc` is only in the container, where these tests run.
#[cfg(not(unix))]
pub(super) const fn runs(_: u64) -> bool {
    false
}

/// How many of all the agents that were ever started still run.
pub(super) fn agents_that_run(core: &AgentRun) -> usize {
    let started = fs::read_to_string(core.folder.path().join(PROCESSES));
    let started = started.unwrap_or_default();
    let started = started.lines().map(|line| line.parse().unwrap());
    started.filter(|process| runs(*process)).count()
}

/// The state of a task's newest session, and who paused it.
fn session_of(
    core: &AgentRun,
    project_id: &str,
    task_id: &str,
) -> Option<(String, Option<String>)> {
    let file = core
        .folder
        .path()
        .join(format!("data/projects/{project_id}.db"));
    let database = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql =
        "SELECT status, suspended_by FROM sessions WHERE task_id = ? ORDER BY rowid DESC LIMIT 1";
    database
        .query_row(sql, [task_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .ok()
}

/// The Command Terminals that run, as the core lists them.
#[cfg(unix)]
async fn terminals(core: &AgentRun) -> Vec<Value> {
    let sessions = core.send::<sessions::List>(json!({})).await;
    let sessions = serde_json::to_value(sessions).unwrap();
    let sessions = sessions.as_array().unwrap().iter();
    sessions
        .filter(|one| one["transient"] == json!(true) && one["status"] == json!("running"))
        .cloned()
        .collect()
}

/// The file that Claude keeps a conversation of this project in.
pub(super) fn conversation_file(core: &AgentRun, project: &str, conversation: &str) -> PathBuf {
    let kept_in = project.replace(|sign: char| !sign.is_ascii_alphanumeric(), "-");
    let folder = core
        .folder
        .path()
        .join("home/.claude/projects")
        .join(kept_in);
    fs::create_dir_all(&folder).unwrap();
    folder.join(format!("{conversation}.jsonl"))
}

/// The first answer of `look` that is one.
pub(super) async fn found<T>(what: &str, look: impl AsyncFn() -> Option<T>) -> T {
    let looking = async {
        loop {
            if let Some(found) = look().await {
                break found;
            }
            sleep(Duration::from_millis(200)).await;
        }
    };
    let found = timeout(NEXT_WRITE, looking).await;
    found.unwrap_or_else(|_| panic!("never: {what}"))
}

/// The processes with the terminals of this core. Each core of a test works in a folder of its own.
#[cfg(unix)]
pub(super) fn hosts_of(core: &AgentRun) -> Vec<String> {
    let data = fs::canonicalize(core.folder.path().join("data")).unwrap();
    let processes = fs::read_dir("/proc").unwrap().filter_map(Result::ok);
    let is_host = |process: &Path| {
        let command = fs::read_to_string(process.join("cmdline")).unwrap_or_default();
        command.split('\0').nth(1) == Some("terminals")
            && fs::read_link(process.join("cwd")).is_ok_and(|folder| folder == data)
    };
    processes
        .filter(|process| is_host(&process.path()))
        .map(|process| process.file_name().into_string().unwrap())
        .collect()
}

/// Types as a page does, straight into the process with the terminals.
pub(super) async fn type_in_terminal(core: &AgentRun, session_id: &str, typed: &str) {
    let guard = RunGuard::new(&core.folder.path().join("data")).unwrap();
    let window = Window::connect(&guard, Role::Terminals).await.unwrap();
    let asked = SnapshotOf {
        session_id: session_id.to_owned(),
        settle: false,
        whole: false,
    };
    let place = window.request(&asked).await.unwrap().place.unwrap();
    let joined = window
        .join_terminal(place.terminal, JoinFrom::Offset(place.offset))
        .await;
    let (_view, input) = joined.unwrap();
    input.send(typed.as_bytes()).await.unwrap();
}

/// Types into an agent, and waits until it has read that.
#[cfg(unix)]
async fn type_into(core: &AgentRun, session_id: &str, typed: &str) {
    type_in_terminal(core, session_id, typed).await;
    until("it has been read", LIMIT, || {
        core.has_read(typed.trim_end())
    })
    .await;
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_terminal_comes_back_in_its_slot_when_the_process_with_the_terminals_is_gone() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    // The agent keeps its conversations in the folder that is named after the project's path.
    let kept_in = project
        .path
        .replace(|sign: char| !sign.is_ascii_alphanumeric(), "-");
    let agent = core.folder.path().join("claude.js");
    let text = fs::read_to_string(&agent).unwrap();
    fs::write(&agent, text.replace("'w'", &json!(kept_in).to_string())).unwrap();

    let input = json!({ "projectId": project.id, "slot": "slot-2" });
    core.send::<sessions::SpawnTransient>(json!({ "input": input }))
        .await;
    let before = found("the terminal has a conversation", async || {
        let [terminal] = &terminals(&core).await[..] else {
            return None;
        };
        terminal["agentSessionId"]
            .is_string()
            .then(|| terminal.clone())
    })
    .await;
    // A conversation nobody wrote in is not worth keeping.
    type_into(&core, before["id"].as_str().unwrap(), "hello\r").await;
    found("what was typed counts", async || {
        let terminals = terminals(&core).await;
        terminals
            .iter()
            .any(|one| one["hasUserInput"] == json!(true))
            .then_some(())
    })
    .await;

    let hosts = hosts_of(&core);
    assert_eq!(hosts.len(), 1, "{hosts:?}");
    let killed = Command::new("kill")
        .args(["-KILL", &hosts[0]])
        .status()
        .unwrap();
    assert!(killed.success());

    let after = found("the terminal is back", async || {
        let terminals = terminals(&core).await;
        terminals.into_iter().find(|one| one["id"] != before["id"])
    })
    .await;
    for field in ["commandTerminalSlot", "taskId"] {
        assert_eq!(after[field], before[field], "{field}");
    }
    let conversation = before["agentSessionId"].as_str().unwrap();
    until("the agent goes on with its conversation", LIMIT, || {
        let starts = fs::read_to_string(core.folder.path().join(STARTS)).unwrap();
        starts.contains(&format!("--resume {conversation}"))
    })
    .await;
    assert_eq!(terminals(&core).await.len(), 1);
    let others = hosts_of(&core);
    assert!(others.len() == 1 && others != hosts, "{others:?}");
    let asked = json!({ "projectId": project.id });
    let earlier = core
        .send::<sessions::ListCommandTerminalHistory>(asked)
        .await;
    let earlier = serde_json::to_string(&earlier).unwrap();
    assert!(!earlier.contains(conversation), "{earlier}");
    core.finish_run().await;
}

/// Better than the original, where a Command Terminal waits for its shell's profile after it was asked for.
#[cfg(unix)]
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_shell_that_is_ready_becomes_the_next_command_terminal_or_ends_with_the_app() {
    const PROFILE_TAKES: Duration = Duration::from_secs(3);
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    // Without a commit no shell is made.
    start_repository(&project.path);
    let opened = core.folder.path().join("shells.txt");
    // Only a shell in a terminal counts, because the core asks a login shell for its variables too.
    let profile = format!(
        "if [ -t 0 ]; then echo $$ >> '{}'; sleep {}; fi\n",
        opened.display(),
        PROFILE_TAKES.as_secs()
    );
    fs::write(core.folder.path().join("home/.profile"), profile).unwrap();
    let shells = || -> Vec<u64> {
        let opened = fs::read_to_string(&opened).unwrap_or_default();
        opened.lines().map(|line| line.parse().unwrap()).collect()
    };
    let make_ready = async || {
        core.send::<own::ReadyTransient>(json!({ "projectId": project.id }))
            .await;
    };

    make_ready().await;
    until("a shell is made", LIMIT, || shells().len() == 1).await;
    assert_eq!(terminals(&core).await, Vec::<Value>::new());
    sleep(PROFILE_TAKES + Duration::from_millis(500)).await;

    let asked = std::time::Instant::now();
    let input = json!({ "projectId": project.id, "slot": "slot-1" });
    core.send::<sessions::SpawnTransient>(json!({ "input": input }))
        .await;
    let starts = core.folder.path().join(STARTS);
    // The app has asked the agent for its version before. Only a start of it has settings.
    let runs_agent =
        || fs::read_to_string(&starts).is_ok_and(|starts| starts.contains("--settings"));
    until("the agent runs", LIMIT, runs_agent).await;
    let took = asked.elapsed();
    assert!(took < PROFILE_TAKES, "it waited for a profile: {took:?}");
    assert_eq!(shells().len(), 1, "it opened a shell of its own");
    let [terminal] = &terminals(&core).await[..] else {
        unreachable!("one terminal was asked for");
    };
    type_into(&core, terminal["id"].as_str().unwrap(), "hello\r").await;

    make_ready().await;
    until("a second shell is made", LIMIT, || shells().len() == 2).await;
    let second = shells()[1];
    assert!(runs(second));
    core.finish_run().await;
    until("the second shell has ended", LIMIT, || !runs(second)).await;
    assert!(
        !runs(shells()[0]),
        "the terminal's own shell outlived the app"
    );
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_that_waits_is_paused_unless_its_task_is_open_in_a_window() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let agent = json!({ "agent": { "idleTimeoutEnabled": true, "idleTimeoutMinutes": 0.1 } });
    core.send::<config::Set>(json!({ "config": agent })).await;

    let open = core.working_task().await;
    let shows =
        json!({ "host": "board", "entries": [{ "projectId": project.id, "taskId": open.id }] });
    core.send::<task_detail_ownership::SyncOwned>(shows).await;
    let closed = core.working_task().await;
    let running = Some(("running".to_owned(), None));
    until("both agents run", LIMIT, || {
        [&open, &closed]
            .iter()
            .all(|task| session_of(&core, &project.id, &task.id) == running)
    })
    .await;

    let paused = Some(("suspended".to_owned(), Some("auto".to_owned())));
    until("the one that no window shows is paused", NEXT_LOOK, || {
        session_of(&core, &project.id, &closed.id) == paused
    })
    .await;
    let told = heard(&mut pushes, sessions::OnIdleTimeout::METHOD).await;
    assert_eq!(told["taskId"], json!(closed.id));
    // The same look passed over the other one.
    assert_eq!(session_of(&core, &project.id, &open.id), running);
    let live = core.send::<sessions::List>(json!({})).await;
    let live = serde_json::to_value(live).unwrap();
    let is_running = |task: &Task| {
        let sessions = live.as_array().unwrap();
        sessions
            .iter()
            .any(|one| one["taskId"] == json!(task.id) && one["status"] == json!("running"))
    };
    assert!(is_running(&open) && !is_running(&closed), "{live}");
    core.finish_run().await;
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_process_that_an_agent_left_is_reported_and_stop_ends_it() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    // The app stops nothing by itself then, and reports what it left.
    core.send::<config::Set>(json!({ "config": { "stopLeftoverProcesses": false } }))
        .await;
    let left = core.folder.path().join("left.json");
    let line = format!(
        "process.env.MOCK_CLAUDE_FAST_DETACH_RESULT_FILE = {};",
        json!(left)
    );
    also_in_the_agent(&core, &line);

    let task = core.working_task().await;
    until("the agent has left a process", LIMIT, || left.exists()).await;
    let record: Value = serde_json::from_str(&fs::read_to_string(&left).unwrap()).unwrap();
    assert_eq!(record["tag"], json!(task.id));
    let process_id = record["survivorPid"].as_u64().unwrap();
    assert!(runs(process_id));

    let input = json!({ "taskId": task.id, "targetSwimlaneId": core.column("Done").await });
    core.send::<tasks::Move>(json!({ "input": input, "projectId": null }))
        .await;
    let report = heard(&mut pushes, leftover_processes::OnReport::METHOD).await["report"].clone();
    let report: LeftoverProcessReport = serde_json::from_value(report).unwrap();
    assert!(!report.stopping_enabled);
    let [row] = &report.processes[..] else {
        unreachable!("{report:?}")
    };
    assert_eq!(serde_json::to_value(row.pid).unwrap(), json!(process_id));
    assert_eq!((&row.task_id, &row.task_title), (&task.id, &task.title));
    assert_eq!(
        (row.outcome, row.reason),
        (LeftoverProcessOutcome::Kept, None)
    );

    let check = async || {
        let asked = json!({ "processIds": [row.id, "one that nobody reported"] });
        core.send::<leftover_processes::Check>(asked).await
    };
    let stop = async |id: &str| {
        core.send::<leftover_processes::Stop>(json!({ "processId": id }))
            .await
    };
    assert_eq!(check().await, Vec::<String>::new());
    // Only what was reported can be stopped, and never by its number.
    assert_eq!(
        stop(&process_id.to_string()).await,
        LeftoverStopOutcome::Ended
    );
    assert!(runs(process_id));

    assert_eq!(stop(&row.id).await, LeftoverStopOutcome::Stopped);
    until("the process has ended", LIMIT, || !runs(process_id)).await;
    assert_eq!(check().await, vec![row.id.clone()]);
    assert_eq!(stop(&row.id).await, LeftoverStopOutcome::Ended);
    core.finish_run().await;
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "needs the VM"]
async fn the_failed_checks_of_a_pull_request_are_typed_into_the_agent() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let ((pull_request, found), (checks, _)) =
        (recorded("github-pull-request"), recorded("github-checks"));
    write_gh(core.folder.path(), &pull_request, &checks);
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    // Nobody answers there, so nothing of this reaches the real host.
    for words in [
        &["init", "--quiet", "--template="][..],
        &["config", "http.proxy", "http://127.0.0.1:9"],
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/owner/repo.git",
        ],
    ] {
        git_in(&project.path, words);
    }
    let task = core.working_task().await;
    let input = json!({ "id": task.id, "pr_url": found["url"], "pr_number": found["number"] });
    core.send::<tasks::Update>(json!({ "input": input, "projectId": null }))
        .await;
    let conversations = core.folder.path().join("home/.claude/projects/w");
    until("the agent has a conversation", LIMIT, || {
        conversations.exists()
    })
    .await;

    let sent = core
        .send::<tasks::SendPrChecks>(json!({ "taskId": task.id, "projectId": null }))
        .await;
    assert_eq!(sent.outcome, PrChecksSendResultOutcome::Sent);
    // `lint` alone: a later run of each other check that failed has passed.
    assert_eq!(serde_json::to_value(sent.count).unwrap(), json!(1));
    let read = || fs::read_to_string(&core.read).unwrap_or_default();
    until("the agent has read them", LIMIT, || {
        read().contains("</failed_check>")
    })
    .await;
    let read = read();
    assert!(
        read.contains("PR #7 ") && read.contains("1 failed check."),
        "{read}"
    );
    assert_eq!(
        read.matches("<failed_check name=\"lint\">").count(),
        1,
        "{read}"
    );
    core.finish_run().await;
}

/// `project-paused-tasks.ts`: nobody asks for the count again, so the core has to tell of it.
#[tokio::test]
#[ignore = "needs the VM"]
async fn the_sidebar_hears_that_an_agent_is_paused_and_that_it_runs_again() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    assert!(
        core.send::<projects::PausedTasks>(json!({}))
            .await
            .is_empty()
    );
    let task = core.working_task().await;
    let conversations = core.folder.path().join("home/.claude/projects/w");
    until("the agent has a conversation", LIMIT, || {
        conversations.exists()
    })
    .await;

    let asked = json!({ "taskId": task.id, "projectId": null });
    core.send::<sessions::Suspend>(asked.clone()).await;
    let told = heard(&mut pushes, projects::OnPausedTasksChanged::METHOD).await;
    let paused = &told["pausedTasks"][&project.id];
    assert_eq!(paused.as_array().map(Vec::len), Some(1), "{told}");
    assert_eq!(paused[0]["taskId"], json!(task.id), "{told}");

    let asked = json!({ "taskId": task.id, "resumePrompt": null, "projectId": null });
    core.send::<sessions::Resume>(asked).await;
    let told = heard(&mut pushes, projects::OnPausedTasksChanged::METHOD).await;
    assert_eq!(told["pausedTasks"], json!({}));

    // A paused card that is deleted counts no more.
    let asked = json!({ "taskId": task.id, "projectId": null });
    core.send::<sessions::Suspend>(asked).await;
    let told = heard(&mut pushes, projects::OnPausedTasksChanged::METHOD).await;
    assert_eq!(
        told["pausedTasks"][&project.id][0]["taskId"],
        json!(task.id),
        "{told}"
    );
    core.send::<tasks::Delete>(json!({ "id": task.id, "projectId": null }))
        .await;
    let told = heard(&mut pushes, projects::OnPausedTasksChanged::METHOD).await;
    assert_eq!(told["pausedTasks"], json!({}));
    core.finish_run().await;
}

/// `mcp-connection-watch.ts`: one word for a whole run of the app, at the first agent.
#[tokio::test]
#[ignore = "needs the VM"]
async fn the_window_hears_that_agents_do_not_reach_the_tools_once_an_agent_has_started() {
    let test_box = TestBox::here().unwrap();
    let mut core = AgentRun::begin(test_box).await;
    core.finish_run().await;
    let file = core.folder.path().join("data/config.json");
    let mut settings: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    // An address for documents, which no computer has. So the server cannot start on it.
    settings["mcpServer"]["bindAddress"] = json!("192.0.2.1");
    fs::write(&file, settings.to_string()).unwrap();
    (core.process, core.window) = AgentRun::start(test_box, core.folder.path()).await;

    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    core.working_task().await;
    let told = heard(&mut pushes, mcp_server::OnConnectionFailed::METHOD).await;
    let why = told["payload"]["error"].as_str().unwrap();
    assert!(why.contains("192.0.2.1"), "{why}");
    // The settings say the same when they are asked.
    let checked = core
        .send::<mcp_server::CheckConnection>(json!({ "options": null }))
        .await;
    let checked = serde_json::to_value(checked).unwrap();
    assert_eq!(
        (&checked["connected"], &checked["error"]),
        (&json!(false), &json!(why))
    );
    core.finish_run().await;
}

/// Claude's own view of its conversation (`history-view.ts`): Ctrl+O shows it and leaves it, `[` writes it out.
const HISTORY_VIEW: &str = r"{
  let view = 'own';
  process.stdin.on('data', (data) => {
    for (const key of String(data)) {
      if (key === '\x0f') {
        if (view === 'own') process.stdout.write('\x1b[2J\x1b[14;1HShowing detailed transcript');
        else process.stdout.write('\x1b[?1049h\x1b[2J\x1b[1;1Hback');
        view = view === 'own' ? 'shown' : 'own';
      } else if (key === '[' && view === 'shown') {
        process.stdout.write('\x1b[?1049lthe whole conversation\r\n');
        view = 'written';
      }
    }
  });
}";

/// What the windows ask of one session and of its task, on the running core.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_session_answers_all_that_the_windows_ask_of_it() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    also_in_the_agent(&core, &HISTORY_VIEW.replace('\n', " "));
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let task = core.working_task().await;
    let live = found("the agent has a conversation", async || {
        let live = serde_json::to_value(core.send::<sessions::List>(json!({})).await).unwrap();
        let live = live.as_array().unwrap().first()?.clone();
        live["agentSessionId"].is_string().then_some(live)
    })
    .await;
    let id = live["id"].as_str().unwrap();
    let of_session = json!({ "sessionId": id });
    let of_task = json!({ "projectId": project.id, "taskId": task.id });
    let reason = async || {
        let reason = core
            .send::<sessions::GetActivityReason>(of_session.clone())
            .await;
        serde_json::to_value(reason).unwrap()
    };

    // The find bar opens the agent's own view, and leaves it.
    found("the view opens", async || {
        let opened = core
            .send::<sessions::OpenHistoryView>(of_session.clone())
            .await;
        (serde_json::to_value(opened).unwrap() == json!("opened")).then_some(())
    })
    .await;
    assert!(core.has_read("\u{f}["));
    core.send::<sessions::CloseHistoryView>(of_session.clone())
        .await;
    until("the agent is back", LIMIT, || core.has_read("\u{f}[\u{f}")).await;

    // Its first turn is over. The next one never says that it ended, as after Ctrl+C.
    let events = Path::new(&project.path)
        .join(".kangentic/sessions")
        .join(id)
        .join("events.jsonl");
    until("the first turn is over", LIMIT, || {
        fs::read_to_string(&events).is_ok_and(|events| events.contains(r#""type":"idle""#))
    })
    .await;
    found("the agent waits", async || {
        (reason().await["kind"] == json!("idle")).then_some(())
    })
    .await;
    let say = |event: Value| {
        let mut file = File::options().append(true).open(&events).unwrap();
        writeln!(file, "{event}").unwrap();
    };
    let now = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    };
    say(json!({ "ts": now() as u64, "type": "prompt" }));
    say(json!({ "ts": now() as u64, "type": "tool_start", "tool": "Bash", "toolId": "t" }));
    found("the agent runs a tool", async || {
        let reason = reason().await;
        (reason["kind"] == json!("tool") && reason["currentTool"] == json!("Bash")).then_some(())
    })
    .await;
    let numbers = core
        .send::<sessions::GetActivityStats>(of_session.clone())
        .await;
    let numbers = serde_json::to_value(numbers).unwrap();
    assert_eq!(numbers["sessionId"], json!(id), "{numbers}");
    assert_eq!(
        (&numbers["turnActive"], &numbers["pendingToolCount"]),
        (&json!(true), &json!(1)),
        "{numbers}"
    );
    say(json!({ "ts": now() as u64, "type": "tool_end", "tool": "Bash", "toolId": "t" }));
    found("the call is counted", async || {
        let calls = core
            .send::<sessions::GetToolBreakdown>(of_session.clone())
            .await;
        let calls = serde_json::to_value(calls).unwrap();
        (calls[0]["toolName"] == json!("Bash") && calls[0]["callCount"] == json!(1)).then_some(())
    })
    .await;

    // Nothing of these is typed, and only the interrupt ends the turn.
    let read = fs::read_to_string(&core.read).unwrap();
    let settling = Duration::from_secs(1);
    core.send::<sessions::ResetTerminal>(of_session.clone())
        .await;
    sleep(settling).await;
    assert_ne!(reason().await["kind"], json!("idle"));
    core.send::<sessions::NotifyUserInterrupt>(of_session.clone())
        .await;
    found("the turn is over", async || {
        (reason().await["kind"] == json!("idle")).then_some(())
    })
    .await;
    sleep(settling).await;
    assert_eq!(fs::read_to_string(&core.read).unwrap(), read);
    let told = core.send::<sessions::GetEvents>(of_session.clone()).await;
    let told = serde_json::to_string(&told).unwrap();
    assert!(told.contains("user-ctrl-c"), "{told}");

    // The task's report, while it runs.
    let conversation = live["agentSessionId"].as_str().unwrap();
    say_in(
        &conversation_file(&core, &project.path, conversation),
        1,
        "assistant",
        "The door is fixed.",
    );
    let last = core
        .send::<sessions::GetTaskLastMessage>(of_task.clone())
        .await;
    assert_eq!(
        serde_json::to_value(last).unwrap()["text"],
        json!("The door is fixed.")
    );
    let route = core.send::<sessions::GetTaskRoute>(of_task.clone()).await;
    let route = serde_json::to_value(route).unwrap();
    let names: Vec<_> = route
        .as_array()
        .unwrap()
        .iter()
        .map(|column| &column["name"])
        .collect();
    assert!(names.contains(&&json!("Executing")), "{route}");
    let report = core.send::<sessions::GetTaskReport>(of_task).await;
    let report = serde_json::to_value(report).unwrap();
    assert_eq!(report["route"][0]["name"], json!("Executing"), "{report}");
    assert_eq!(report["endedAt"], Value::Null, "{report}");
    // An agent that told of no cost has no run to show.
    assert_eq!(report["conversations"], json!([]), "{report}");
    core.finish_run().await;
}

/// What the core asks of the window's program, as JSON (`window-link`).
struct WindowAsks;

impl Topic for WindowAsks {
    const NAME: &'static str = "window.asks";
    type State = Value;
    type Change = Value;
}

/// What the window is asked to do next of this kind.
async fn asked_of_the_window(asks: &mut Follower<WindowAsks>, what: &str) -> Value {
    let asked = async {
        loop {
            if let Update::Change { change, .. } = asks.next().await.unwrap()
                && change["call"]["do"] == json!(what)
            {
                break change["call"]["with"].clone();
            }
        }
    };
    let asked = timeout(LIMIT, asked).await;
    asked.unwrap_or_else(|_| panic!("never: {what}"))
}

/// `notify-adapter.ts` and `stop-script`: the notice of a column is one of the desktop, and what runs for a project is stopped by
/// its own script before its task is done.
#[cfg(unix)]
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_column_shows_a_notice_on_the_desktop_and_a_task_that_is_done_runs_the_stop_script() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    start_repository_beside(&project.path);
    let own_folders = json!({ "overrides": { "git": { "worktreesEnabled": true } } });
    core.send::<config::SetProjectOverrides>(own_folders).await;
    let stopped = core.folder.path().join("stopped.txt");
    let script = format!("pwd >> '{}'", stopped.display());
    let script = json!({ "projectId": project.id, "script": script });
    core.ask("boardConfig:setStopScript", script).await;
    let words = json!({ "title": "Look at {{title}}", "body": "It is ready." });
    core.give_rows("Testing", &[row("Notice", "notify", "enter", words)])
        .await;
    // The script runs only for a task that has something running.
    let left = core.folder.path().join("left.json");
    let line = format!(
        "process.env.MOCK_CLAUDE_FAST_DETACH_RESULT_FILE = {};",
        json!(left)
    );
    also_in_the_agent(&core, &line);
    let mut asks = core.window.follow::<WindowAsks>().await.unwrap();

    let task = core.working_task().await;
    until("the agent has left a process", LIMIT, || left.exists()).await;
    core.move_to(&task.id, "Testing").await;
    let notice = asked_of_the_window(&mut asks, "showNotice").await;
    assert_eq!(
        (&notice["title"], &notice["body"]),
        (
            &json!(format!("Look at {}", task.title)),
            &json!("It is ready.")
        ),
        "{notice}"
    );
    assert!(!stopped.exists());
    core.move_to(&task.id, "Done").await;
    let ran_in = || fs::read_to_string(&stopped).unwrap_or_default();
    until("the Stop script has run", LIMIT, || {
        ran_in().ends_with('\n')
    })
    .await;
    // In the task's own folder, which goes only after it.
    let own = Path::new(&project.path).join(".kangentic/worktrees");
    assert!(Path::new(ran_in().trim()).starts_with(own), "{}", ran_in());
    core.finish_run().await;
}

/// `link-path-service.ts`: Ctrl and a click on a path show the file in its folder, and a path that leads nowhere does not.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_path_that_an_agent_printed_is_shown_in_its_folder() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let task = core.working_task().await;
    let session = found("the task has a running session", async || {
        let listed = core.send::<sessions::List>(json!({})).await;
        let listed = serde_json::to_value(listed).unwrap();
        let mut listed = listed.as_array().unwrap().iter();
        listed
            .find(|one| one["taskId"] == json!(task.id) && one["status"] == json!("running"))
            .map(|one| one["id"].as_str().unwrap().to_owned())
    })
    .await;
    let file = Path::new(&project.path).join("door.txt");
    fs::write(&file, "a door").unwrap();
    let printed = json!(["door.txt", "window.txt"]);
    let asked = json!({ "sessionId": session, "printedPaths": printed });
    assert_eq!(
        core.send::<sessions::ResolveLinkPaths>(asked).await,
        [true, false]
    );

    let mut asks = core.window.follow::<WindowAsks>().await.unwrap();
    assert!(matches!(asks.next().await.unwrap(), Update::Whole { .. }));
    for (name, is_there) in [("window.txt", false), ("door.txt", true)] {
        let asked = json!({ "sessionId": session, "printedPath": name });
        assert_eq!(core.send::<sessions::RevealLinkPath>(asked).await, is_there);
    }
    assert_eq!(
        asked_of_the_window(&mut asks, "revealPath").await,
        json!(file)
    );
    core.finish_run().await;
}

/// `sweepAdaptersRemovedFolderTrust` of `index.ts`, a minute after the start. Only a folder that Kangentic makes is
/// taken out, and only when it is gone.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_minute_after_the_start_the_trust_of_folders_that_are_gone_is_taken_away() {
    let write = |folder: &Path, read: &Path| {
        let home = folder.join("home");
        let worktrees = folder.join("door/.kangentic/worktrees");
        let (gone, there) = (worktrees.join("gone-1"), worktrees.join("there-2"));
        fs::create_dir_all(&there).unwrap();
        let own = folder.join("a folder of a person");
        let trusted = json!({ "hasTrustDialogAccepted": true });
        let claude = json!({ "projects": {
            gone.to_str().unwrap(): trusted, there.to_str().unwrap(): trusted, own.to_str().unwrap(): trusted,
        } });
        fs::write(home.join(".claude.json"), claude.to_string()).unwrap();
        let codex: String = [&gone, &there, &own]
            .map(|path| format!("[projects.{}]\ntrust_level = \"trusted\"\n\n", json!(path)))
            .concat();
        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::write(home.join(".codex/config.toml"), codex).unwrap();
        write_agent(folder, read)
    };
    let mut core = AgentRun::begin_as(TestBox::here().unwrap(), "claude", write).await;
    for file in ["home/.claude.json", "home/.codex/config.toml"] {
        let file = core.folder.path().join(file);
        let known = || fs::read_to_string(&file).unwrap();
        until("the folder that is gone is forgotten", NEXT_LOOK, || {
            !known().contains("gone-1")
        })
        .await;
        let known = known();
        assert!(known.contains("there-2"), "{known}");
        assert!(known.contains("a folder of a person"), "{known}");
    }
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn the_monitor_hears_of_an_agent_that_gets_a_prompt_and_its_usage_is_written_while_it_runs() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let shown = core.send::<monitor::Subscribe>(json!({})).await;
    assert!(shown.rows.is_empty());

    let task = core.working_task().await;

    // Nobody asks for it: the core tells.
    let hearing = async {
        loop {
            let Update::Change { change, .. } = pushes.next().await.unwrap() else {
                continue;
            };
            if change["method"] != json!(monitor::OnChanged::METHOD) {
                continue;
            }
            let rows = change["params"]["snapshot"]["rows"].clone();
            let rows: Vec<MonitorSessionRow> = serde_json::from_value(rows).unwrap();
            if let Some(row) = rows.into_iter().next() {
                break row;
            }
        }
    };
    let row = timeout(LIMIT, hearing).await.unwrap();
    assert_eq!((row.task_id, row.task_title), (task.id.clone(), task.title));
    assert_eq!(row.column_name, "Executing");
    // The last lines above the cursor, which the mock leaves in row 12.
    let peeking = async {
        loop {
            let shown = core.send::<monitor::GetSnapshot>(json!({})).await;
            let peek = shown.rows.iter().flat_map(|row| &row.output_peek);
            if peek
                .into_iter()
                .any(|line| line.starts_with("line 11 at width"))
            {
                break;
            }
            sleep(Duration::from_millis(200)).await;
        }
    };
    timeout(LIMIT, peeking).await.unwrap();

    let prompt =
        json!({ "id": "p", "name": "Say it", "body": "Look at {{title}}.", "icon": "code" });
    let change = json!({ "kind": "create", "prompt": prompt, "scope": "team" });
    core.send::<board_config::ApplyPromptChange>(
        json!({ "projectPath": project.path, "change": change }),
    )
    .await;
    let saved = core
        .send::<board_config::GetPrompts>(json!({ "projectPath": project.path }))
        .await;
    let saved = serde_json::to_value(saved).unwrap()["team"][0]["id"].clone();
    let sent = core
        .send::<tasks::SendBoardPrompt>(
            json!({ "taskId": task.id, "promptId": saved, "projectId": null }),
        )
        .await;
    assert_eq!(sent.outcome, BoardPromptSendResultOutcome::Sent);
    assert!(core.has_read("Look at Fix the door."));
    let input = json!({ "file": "a.txt", "lines": "1-2", "view": "working", "diff": "+one", "comment": "Why two?" });
    let sent = core
        .send::<tasks::SendChangesComment>(
            json!({ "taskId": task.id, "input": input, "projectId": null }),
        )
        .await;
    assert_eq!(sent.outcome, ChangesCommentResultOutcome::Sent);
    assert!(core.has_read("Why two?"));

    assert_eq!(core.written_cost(&project.id), None);
    report_usage(Path::new(&project.path));
    until("the usage is written", NEXT_WRITE, || {
        core.written_cost(&project.id) == Some(0.25)
    })
    .await;
    assert!(core.written_intervals(&project.id) > 0);
    core.finish_run().await;
}
