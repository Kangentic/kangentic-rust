//! What the app has an agent or a shell do by itself: a name for a task, the message of a commit, a summary of a finished one, the check of a
//! condition, a workflow from its start to its end, the agent of a workflow, a worktree made ahead of time, and the
//! imports that run a script or `gh`.
//!
//! The agent answers a check as `mock-claude-workflow.js` does. The expected words are those of 0.74.0.

use kangentic_artifact_viewer::bridge::messages::{
    config, sessions, tasks as task_messages, workflows,
};
use kangentic_core_link::Follower;

use super::columns::{TURN_OVER, heard, row};
use super::*;

const NAME: &str = "Paint The Garden Door";
const SUMMARY: &str = "Repaired the door so that it opens again.";

/// One line for each start of the agent that was for one answer.
const ANSWERS: &str = "answers.txt";

/// Longer than two steps of a workflow with their checks.
const TWO_STEPS: Duration = Duration::from_secs(120);

/// The agent of the other tests, which also answers when it is started for one answer.
fn write_answering_agent(folder: &Path, read: &Path) -> PathBuf {
    let agent = write_agent(folder, read);
    let whole = fs::read_to_string(&agent).unwrap();
    let (first, rest) = whole.split_once('\n').unwrap();
    let (name, summary) = (json!(NAME), json!(SUMMARY));
    let answers = json!(folder.join(ANSWERS));
    let text = format!(
        "{first}
const asked = process.argv.includes('--print') ? require('node:fs').readFileSync(0, 'utf8') : null;
const conditions = /<conditions>([\\s\\S]*?)<\\/conditions>/.exec(asked ?? '');
if (asked !== null) {{
  require('node:fs').appendFileSync({answers}, 'asked\\n');
  let answer = {name};
  if (conditions) {{
    const met = !/^Title: .*needs-you/m.test(asked);
    const labels = [...conditions[1].matchAll(/^C(\\d+):/gm)].map((match) => match[1]);
    answer = labels.map((label) => 'C' + label + ': ' + (met ? 'yes - it is done' : 'no - it asked')).join('\\n');
  }} else if (asked.includes('<task label=\"D1\">')) {{
    answer = 'D1: ' + {summary};
  }}
  const usage = {{ input_tokens: 2, cache_creation_input_tokens: 0, cache_read_input_tokens: 0, output_tokens: 4 }};
  const whole = {{ type: 'result', subtype: 'success', is_error: false, result: answer, total_cost_usd: 0.0002, usage }};
  process.stdout.write(process.argv.includes('json') ? JSON.stringify(whole) : answer);
  process.exit(0);
}}
// A Command Terminal starts without `--session-id`, and the mock plays no turn there. Its hooks write to another file than a task's.
const settingsAt = process.argv.indexOf('--settings');
if (settingsAt > 0 && !process.argv.includes('--session-id') && !process.argv.includes('--resume')) {{
  const {{ appendFileSync, writeFileSync }} = require('node:fs');
  const {{ dirname, join }} = require('node:path');
  const folder = dirname(process.argv[settingsAt + 1]);
  const tell = (event) => appendFileSync(join(folder, 'activity.json'), JSON.stringify({{ ts: Date.now(), ...event }}) + '\\n');
  setTimeout(() => {{
    tell({{ type: 'prompt', detail: 'The door in the garden needs paint.' }});
    setTimeout(() => {{ tell({{ type: 'idle' }}); writeFileSync(join(folder, 'turn-end.emitted'), ''); }}, 500);
  }}, 1500);
}}
{rest}"
    );
    fs::write(&agent, text).unwrap();
    agent
}

/// Asks until `found` has something.
async fn found<T>(what: &str, limit: Duration, mut look: impl AsyncFnMut() -> Option<T>) -> T {
    let looking = async {
        loop {
            if let Some(it) = look().await {
                break it;
            }
            sleep(Duration::from_millis(250)).await;
        }
    };
    let answer = timeout(limit, looking).await;
    assert!(answer.is_ok(), "never: {what}");
    answer.unwrap()
}

impl AgentRun {
    pub(super) async fn begin_answering() -> Self {
        let core = Self::begin(TestBox::here().unwrap()).await;
        write_answering_agent(core.folder.path(), &core.read);
        core
    }

    pub(super) async fn set(&self, settings: Value) {
        self.send::<config::Set>(json!({ "config": settings }))
            .await;
    }

    pub(super) async fn project(&self) -> kangentic_shared_types::Project {
        self.send::<projects::GetCurrent>(json!({})).await.unwrap()
    }
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn the_chosen_agent_writes_the_message_of_a_commit() {
    let mut core = AgentRun::begin_answering().await;
    let project = core.project().await;
    start_repository(&project.path);
    fs::write(Path::new(&project.path).join("door.txt"), "green\n").unwrap();
    let task = core.new_task("Fix the door").await;
    // One in To Do has nothing to commit.
    core.move_to(&task, "Executing").await;
    let asked = json!({
        "target": { "kind": "task", "taskId": task }, "input": { "kind": "commit-message" }, "projectId": project.id,
    });
    let nobody = core.ask("git:draftText", asked.clone()).await;
    assert_eq!(nobody, json!({ "text": "Fix the door", "drafted": false }));

    core.set(json!({ "automation": { "agent": "claude", "model": "haiku" } }))
        .await;
    let drafted = core.ask("git:draftText", asked).await;
    assert_eq!(drafted, json!({ "text": NAME, "drafted": true }));
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn the_chosen_agent_names_a_task_checks_a_condition_and_sums_a_finished_task_up() {
    let mut core = AgentRun::begin_answering().await;
    let project = core.project().await;
    let asked = json!({ "input": { "prompt": "The door in the garden needs paint.", "projectId": project.id } });
    let nobody = core.ask("agent:summarize", asked.clone()).await;
    assert_eq!(nobody["ok"], json!(false), "nobody is chosen: {nobody}");

    let chosen = json!({ "agent": "claude", "model": "haiku" });
    // A summary is part of the search by meaning, so that has to be on.
    let search = json!({ "agent": "claude", "model": "haiku", "enabled": true });
    core.set(json!({ "automation": chosen, "knowledgeGraph": search }))
        .await;
    let named = core.ask("agent:summarize", asked).await;
    assert_eq!(named, json!({ "ok": true, "title": NAME }));

    let only_when = |name: &str| {
        let mut row = row(
            name,
            "notify",
            "enter",
            json!({ "title": "Here", "body": "" }),
        );
        row["condition"] = json!("the agent finished its work");
        row
    };
    core.give_rows("Testing", &[only_when("Checked")]).await;
    let task = core.new_task("Fix the door").await;
    core.move_to(&task, "Executing").await;
    core.agent_with("--session-id").await;
    core.move_to(&task, "Testing").await;
    core.ran(&task, "Checked: succeeded, Shown").await;
    let asks = core.new_task("The door needs-you").await;
    core.move_to(&asks, "Testing").await;
    found("the condition is not met", LIMIT, async || {
        let runs = core.runs(&asks).await;
        runs.iter()
            .any(|run| run.starts_with("Checked: skipped"))
            .then_some(())
    })
    .await;

    core.move_to(&task, "Done").await;
    let asked = json!({ "projectId": project.id, "taskId": task });
    found("the summary is written", TWO_STEPS, async || {
        let report = core.send::<sessions::GetTaskReport>(asked.clone()).await;
        let written = TaskReportSummaryState::Written {
            text: SUMMARY.to_owned(),
        };
        (report.summary_state == written).then_some(())
    })
    .await;
    core.finish_run().await;
}

impl AgentRun {
    /// Opens a Command Terminal, and waits until the first turn of its agent is over.
    async fn terminal_after_a_turn(&self, slot: &str) -> String {
        let project = self.project().await;
        let folder = Path::new(&project.path).join(".kangentic/sessions");
        let has_ended = || {
            let folders = fs::read_dir(&folder).into_iter().flatten();
            let ended = folders.filter(|one| {
                let folder = one.as_ref().unwrap().path();
                folder.join("turn-end.emitted").exists()
            });
            ended.count()
        };
        // Counted before the start, because the turn can be over before the start has answered.
        let before = has_ended();
        let input = json!({ "input": { "projectId": project.id, "slot": slot } });
        let session = self.send::<sessions::SpawnTransient>(input).await.session;
        until("a turn is over", LIMIT, || has_ended() > before).await;
        session.id
    }

    /// The name of a Command Terminal, as the windows get it.
    async fn terminal_name(&self, session_id: &str) -> Option<String> {
        let sessions = self.send::<sessions::List>(json!({})).await;
        let ours = sessions.into_iter().find(|one| one.id == session_id);
        ours.unwrap().command_terminal_label.flatten()
    }
}

/// A name is asked for once for each terminal, at its first prompt, and only when Settings names an agent for it.
#[tokio::test]
#[ignore = "needs the VM"]
async fn the_chosen_agent_names_a_command_terminal_after_its_first_prompt() {
    let mut core = AgentRun::begin_answering().await;
    let early = core.terminal_after_a_turn("slot-1").await;
    core.set(json!({ "automation": { "agent": "claude", "model": "haiku" } }))
        .await;
    let named = core.terminal_after_a_turn("slot-2").await;
    let name = found("the terminal has a name", LIMIT, async || {
        core.terminal_name(&named).await
    })
    .await;
    assert_eq!(name, NAME);
    assert_eq!(core.terminal_name(&early).await, None);

    // The user allows no more names in this hour.
    core.set(json!({ "autoNameRateLimitPerHour": 1 })).await;
    let refused = core.terminal_after_a_turn("slot-3").await;
    let answers = fs::read_to_string(core.folder.path().join(ANSWERS)).unwrap();
    assert_eq!(answers.lines().count(), 1, "one name was asked for");
    assert_eq!(core.terminal_name(&refused).await, None);

    // A later name shows that nobody still works on the one that was refused.
    core.set(json!({ "autoNameRateLimitPerHour": 10 })).await;
    let later = core.terminal_after_a_turn("slot-4").await;
    found("the terminal has a name", LIMIT, async || {
        core.terminal_name(&later).await
    })
    .await;
    let answers = fs::read_to_string(core.folder.path().join(ANSWERS)).unwrap();
    assert_eq!(
        answers.lines().count(),
        2,
        "the refused name was not asked for"
    );
    assert_eq!(core.terminal_name(&refused).await, None);
    core.finish_run().await;
}

/// A workflow of the open project.
pub(super) struct Plan<'a> {
    pub(super) core: &'a AgentRun,
    pub(super) place: Value,
}

impl Plan<'_> {
    pub(super) async fn ask(&self, name: &str, more: Value) -> Value {
        let mut fields = self.place.clone();
        let more = more.as_object().unwrap().clone();
        fields.as_object_mut().unwrap().extend(more);
        self.core.ask(name, fields).await
    }

    pub(super) async fn add(&self, title: &str) -> Value {
        let key = self
            .ask("workflow:addTask", json!({ "input": { "title": title } }))
            .await;
        let route = json!({ "key": key, "swimlaneIds": [self.core.column("Executing").await] });
        self.ask("workflow:setRoute", route).await;
        key
    }

    /// The id of a task of the plan, once it has one.
    pub(super) async fn task(&self, title: &str) -> Option<String> {
        let detail = self.ask("workflow:get", json!({})).await;
        let tasks = detail["tasks"].as_array().unwrap().iter();
        let mut named = tasks.filter(|task| task["title"] == json!(title));
        named.next()?["task"]["id"].as_str().map(str::to_owned)
    }

    pub(super) async fn state(&self) -> Value {
        self.ask("workflow:get", json!({})).await["workflow"]["state"].clone()
    }
}

pub(super) async fn plan(core: &AgentRun) -> Plan<'_> {
    let project = core.project().await.id;
    let asked = json!({ "projectId": project, "sourceTaskId": null });
    let made = core.ask("workflow:create", asked).await;
    let place = json!({ "projectId": project, "workflowId": made["id"] });
    Plan { core, place }
}

/// What the next notice of a reopened task says, and of which workflow.
async fn reopen_notice(pushes: &mut Follower<Pushes>, plan: &Plan<'_>) -> Value {
    let told = heard(pushes, workflows_push("reopen")).await["event"].clone();
    assert_eq!(told["workflowId"], plan.place["workflowId"]);
    assert_eq!(
        told["taskDisplayIds"].as_array().unwrap().len(),
        1,
        "{told}"
    );
    told["kind"].clone()
}

/// The names of the three notices, which are of the board and not of the page of workflows.
fn workflows_push(name: &str) -> &'static str {
    match name {
        "completed" => task_messages::OnWorkflowCompleted::METHOD,
        "reopen" => task_messages::OnWorkflowReopenNotice::METHOD,
        _ => workflows::OnChanged::METHOD,
    }
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_workflow_runs_waits_for_a_reopened_task_and_tells_when_it_is_complete() {
    let mut core = AgentRun::begin_answering().await;
    core.set(json!({ "automation": { "agent": "claude", "model": "haiku" } }))
        .await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let plan = plan(&core).await;
    let (first, second) = (
        plan.add("Paint it").await,
        plan.add("Hang it needs-you").await,
    );
    let link = json!({ "blockerKey": first, "blockedKey": second, "linked": true });
    plan.ask("workflow:setLink", link).await;
    plan.ask("workflow:start", json!({ "resetTaskIds": [] }))
        .await;
    let changed = heard(&mut pushes, workflows_push("changed")).await;
    assert_eq!(changed["event"]["workflowId"], plan.place["workflowId"]);

    // Its step is done, so it goes to Done, and what waited for it starts. That one asks something and stays.
    let first = plan.task("Paint it").await.unwrap();
    let second = plan.task("Hang it needs-you").await.unwrap();
    found("the second task has started", TWO_STEPS, async || {
        core.is_in(&second, "Executing").await.then_some(())
    })
    .await;
    core.agent_with("Hang it needs-you").await;

    // A running workflow lets nobody take one back to To Do. A column that works on it opens it again.
    let input = json!({ "id": first, "targetSwimlaneId": core.column("Executing").await });
    core.ask(
        "task:unarchive",
        json!({ "input": input, "projectId": null }),
    )
    .await;
    assert_eq!(reopen_notice(&mut pushes, &plan).await, "paused");
    assert_eq!(plan.state().await, "paused");
    core.move_to(&first, "Done").await;
    assert_eq!(reopen_notice(&mut pushes, &plan).await, "resumed");

    plan.ask("workflow:pause", json!({})).await;
    assert_eq!(plan.state().await, "paused");
    let report = plan.ask("workflow:resume", json!({})).await;
    assert_eq!(report["failed"], json!([]), "{report}");
    assert_eq!(plan.state().await, "running");

    // While its agent works, a running workflow gives a task to nobody.
    let done = core.column("Done").await;
    let asked =
        json!({ "input": { "taskId": second, "targetSwimlaneId": done }, "projectId": null });
    found(
        "a person takes the task that has stopped",
        LIMIT,
        async || {
            let fields = serde_json::value::to_raw_value(&asked).unwrap();
            let moved = core
                .window
                .ask_by_name("task:move", fields)
                .await
                .unwrap()
                .await;
            moved.is_ok().then_some(())
        },
    )
    .await;
    let told = heard(&mut pushes, workflows_push("completed")).await["event"].clone();
    assert_eq!(told["workflowId"], plan.place["workflowId"]);
    assert_eq!(told["taskCount"], json!(2));
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn the_agent_of_a_workflow_opens_pauses_and_goes_on() {
    let mut core = AgentRun::begin_answering().await;
    let plan = plan(&core).await;
    let size = json!({ "cols": 100, "rows": 30 });
    let without = plan.ask("workflow:agentOpen", size.clone()).await;
    assert_eq!(
        (&without["setupNeeded"], &without["session"]),
        (&json!(true), &Value::Null)
    );

    core.set(json!({ "workflows": { "agent": "claude", "model": "haiku" } }))
        .await;
    let opened = plan.ask("workflow:agentOpen", size.clone()).await;
    assert_eq!(opened["unavailable"], Value::Null, "{opened}");
    assert_eq!(opened["session"]["status"], "running", "{opened}");
    core.agent_with("--session-id").await;
    plan.ask("workflow:agentPause", json!({})).await;
    let resumed = plan.ask("workflow:agentResume", size).await;
    assert_eq!(resumed["session"]["status"], "running", "{resumed}");
    until("its conversation goes on", LIMIT, || {
        core.started_with("--resume") == 1
    })
    .await;
    core.finish_run().await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_worktree_is_made_ahead_of_time_and_the_next_task_takes_it() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.project().await;
    start_repository(&project.path);
    // The first run in a folder takes a while, as an installation does, and one after it does not.
    let script = "test -e installed || sleep 3; echo made >> installed";
    let git_settings = json!({ "worktreesEnabled": true, "initScript": script });
    let asked = json!({ "projectPath": project.path, "overrides": { "git": git_settings } });
    core.send::<config::SetProjectOverridesByPath>(asked).await;
    let worktrees = Path::new(&project.path).join(".kangentic/worktrees");
    let spare = || {
        let mut entries = fs::read_dir(&worktrees)
            .ok()?
            .map(|entry| entry.unwrap().path());
        entries.find(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            name.starts_with("spare_") && path.join("installed").exists()
        })
    };

    let first = core.new_task("Paint the door").await;
    core.move_to(&first, "Executing").await;
    until("a spare is made after the first task", NEXT_WRITE, || {
        spare().is_some()
    })
    .await;
    // Its record is written after the script.
    sleep(TURN_OVER).await;
    let made = spare().unwrap();

    let second = core.new_task("Hang the door").await;
    core.move_to(&second, "Executing").await;
    let taken = found("the second task has its worktree", LIMIT, async || {
        let tasks = core.ask("task:list", json!({ "swimlaneId": null })).await;
        let tasks = tasks.as_array().unwrap().iter();
        let mut its = tasks.filter(|task| task["id"] == json!(second));
        its.next()?["worktree_path"].as_str().map(PathBuf::from)
    })
    .await;
    assert_eq!(taken.file_name(), made.file_name());
    until("the script ran there again", LIMIT, || {
        fs::read_to_string(taken.join("installed")).is_ok_and(|runs| runs.lines().count() == 2)
    })
    .await;
    core.finish_run().await;
}

/// A `gh` whose only answers are the recorded issues of one repository, and that it is signed in.
#[cfg(unix)]
fn write_gh_with_issues(folder: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let file = "../../main/boards/adapters/github-issues/fixtures/github-import.json";
    let recorded = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
    let recorded: Value = serde_json::from_str(&recorded).unwrap();
    let issues = &recorded["cases"][0]["input"][2][0];
    let text = format!(
        "#!/usr/bin/env node
const asked = process.argv.slice(2).join(' ');
const page = /^api repos\\/acme\\/web\\/issues\\?.*[?&]page=(\\d+)/.exec(asked);
if (page) process.stdout.write(page[1] === '1' ? {issues} : '[]');
else if (asked !== 'auth status' && asked !== '--version') {{ process.stderr.write('no such thing: ' + asked); process.exitCode = 1; }}
"
    );
    let programs = folder.join("bin");
    fs::create_dir_all(&programs).unwrap();
    let program = programs.join("gh");
    fs::write(&program, text).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_script_and_gh_give_the_backlog_its_items() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let titles_of = |answer: &Value| -> Vec<String> {
        let issues = answer["issues"].as_array().unwrap().iter();
        issues
            .map(|issue| issue["title"].as_str().unwrap().to_owned())
            .collect()
    };
    let items = r#"[{"id":"a","title":"From a script","body":"Why.","labels":["x"]}]"#;
    let script = format!("printf '%s' '{items}'");
    let asked = json!({ "input": { "source": "script", "repository": script, "mode": "full" } });
    let listed = core.ask("backlog:importReconcile", asked).await;
    assert_eq!(titles_of(&listed), ["From a script"]);
    let issue = json!({
        "externalId": "a", "externalUrl": "", "title": "From a script", "body": "Why.", "labels": ["x"],
        "assignee": null,
    });
    let input = json!({ "source": "script", "repository": script, "taskLabel": "script", "issues": [issue] });
    core.ask("backlog:importExecute", json!({ "input": input }))
        .await;
    let backlog = core.ask("backlog:list", json!({})).await;
    assert_eq!(backlog[0]["title"], "From a script", "{backlog}");
    assert_eq!(backlog[0]["external_id"], "a", "{backlog}");

    let broken = json!({ "input": { "source": "script", "repository": "exit 3", "mode": "full" } });
    let fields = serde_json::value::to_raw_value(&broken).unwrap();
    let refused = core
        .window
        .ask_by_name("backlog:importReconcile", fields)
        .await;
    let refused = refused.unwrap().await.unwrap_err().to_string();
    assert!(refused.contains("Script exited with code 3."), "{refused}");

    let asked = json!({ "source": "github_issues", "repository": "acme/web" });
    write_gh_with_issues(core.folder.path());
    let program = core.ask("backlog:importCheckCli", asked).await;
    assert_eq!(
        (&program["available"], &program["authenticated"]),
        (&json!(true), &json!(true)),
        "{program}"
    );
    let asked =
        json!({ "input": { "source": "github_issues", "repository": "acme/web", "mode": "full" } });
    let listed = core.ask("backlog:importReconcile", asked).await;
    // The third one is a pull request.
    assert_eq!(titles_of(&listed), ["Crash on save", "Crash on save"]);
    core.finish_run().await;
}
