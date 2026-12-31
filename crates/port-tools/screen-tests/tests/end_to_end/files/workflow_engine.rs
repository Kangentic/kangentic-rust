//! A started workflow takes its tasks through the board by itself, and leaves alone what a person has to decide.
//!
//! If one step did not hear the one before it, a plan would stand still over night. If the check of a step meant nothing, a task whose
//! agent asked a question would go on without an answer. And a task that waits for another one has to begin with the code of that one,
//! also when it has just landed.
//!
//! This mock plays one finished turn for each start and for each line typed into it. It is asked too whether a step is done, and says yes,
//! but for a task with `needs-you` in its title. The project has a remote, so a test can see how fresh the code is.
use std::path::Path;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agents::settings;
use crate::board::{create_project, done_column, move_task};
use crate::expect::poll;
use crate::folders::{Data, Project, git, mock};
use crate::page::Page;
use crate::program::App;
use crate::runner::{File, shared};
use crate::sessions::{wait_for_task_session, wait_for_task_to_stop};
use crate::steps::{attempt, pause, set_timeout};

pub const FILE: File = File::sharing(&[
    (
        "Workflow engine > tasks advance along their routes on clean turn ends, and a dependent starts at its blocker's Done",
        runs_by_itself,
    ),
    (
        "Workflow engine > a task whose agent ends its turn on a question stays in its column",
        waits_for_an_answer,
    ),
    (
        "Workflow engine > main refuses a hand on a task in To Do, and a stopped card is the owner's: the move lands and the column's enter row runs",
        gives_a_stopped_card_to_its_owner,
    ),
    (
        "Workflow engine > Pause stops every task, a paused card moves by hand, and Resume starts its dependent from fresh code",
        goes_on_with_fresh_code,
    ),
]);

const NAME: &str = "workflow-engine";
const REMOTE: &str = "remote.git";
const PAUSES: &[u64] = &[250, 500, 1_000];
/// How long a test watches what must not move. A turn of the mock, the wait until its terminal is still, and the check of a step take less.
const WATCH: u64 = 6_000;

/// The program, its project and its data. They end in this order.
struct World {
    app: App,
    _project: Project,
    data: Data,
}

fn world() -> Rc<World> {
    shared(|| {
        let data = Data::new(NAME);
        let project = Project::new(NAME);
        let remote = data.path().join(REMOTE).display().to_string();
        git(
            project.path(),
            &["clone", "--quiet", "--bare", ".", &remote],
        );
        git(project.path(), &["remote", "add", "origin", &remote]);
        git(project.path(), &["fetch", "--quiet", "origin"]);

        let mut settings = settings(&["claude"], "default");
        settings["agent"]["cliPaths"]["claude"] = json!(mock("mock-claude-workflow"));
        settings["agent"]["maxConcurrentSessions"] = json!(6);
        settings["git"]["worktreesEnabled"] = json!(true);
        // Who is asked whether a step is done. Without one, each column waits for a person.
        settings["automation"] = json!({ "agent": "claude", "model": "haiku", "effort": null });
        data.write_settings(&settings);
        let app = App::start(&data);
        create_project(&app, &project);
        give_the_reviewer_work(&app.page());
        World {
            app,
            _project: project,
            data,
        }
    })
}

/// Code Review sends a message to each task that arrives, as on a real board. So a turn begins there.
fn give_the_reviewer_work(page: &Page) {
    page.evaluate(
        "async () => {
          const project = await window.electronAPI.projects.getCurrent();
          if (!project) throw new Error('no project is open');
          const review = (await window.electronAPI.swimlanes.list()).find((lane) => lane.name === 'Code Review');
          if (!review) throw new Error('no column has the name Code Review');
          await window.electronAPI.automations.replaceForColumn(review.id, [{
            name: 'Review',
            type: 'send_message',
            trigger: 'enter',
            enabled: true,
            config: { message: 'Review the change' },
            condition: null,
            max_runs: null,
          }], project.id);
        }",
    );
}

/// Lands an empty commit on the remote's `main`, as another computer does, and gives back its name.
fn land_a_commit(data: &Path) -> String {
    git(data, &["clone", "--quiet", REMOTE, "elsewhere"]);
    let elsewhere = data.join("elsewhere");
    let commit = [
        "-c",
        "user.email=ci@kangentic.test",
        "-c",
        "user.name=kangentic",
        "commit",
        "--allow-empty",
        "-m",
        "landed while the first task ran",
    ];
    git(&elsewhere, &commit);
    git(&elsewhere, &["push", "--quiet", "origin", "HEAD:main"]);
    git(&elsewhere, &["rev-parse", "HEAD"]).trim().to_owned()
}

/// A task of a plan, and the columns it goes through.
#[derive(Serialize)]
struct Step<'a> {
    title: &'a str,
    route: &'a [&'a str],
}

/// A task of a workflow as it is now. It has no id before it starts.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Task {
    title: String,
    id: Option<String>,
    column: Option<String>,
    worktree: Option<String>,
}

impl Task {
    #[track_caller]
    fn id(&self) -> &str {
        match &self.id {
            Some(id) => id,
            None => panic!("{self:?} has not started"),
        }
    }
}

/// A workflow that was started.
struct Workflow {
    page: Page,
    /// Its project and itself, as the program wants them.
    ids: (String, String),
}

impl Workflow {
    /// The second task waits for the first one, if there are two.
    #[track_caller]
    fn start(page: Page, steps: &[Step]) -> Self {
        let ids = page.read(
            "async (steps) => {
              const project = await window.electronAPI.projects.getCurrent();
              if (!project) throw new Error('no project is open');
              const lanes = await window.electronAPI.swimlanes.list();
              const laneId = (name) => {
                const lane = lanes.find((lane) => lane.name === name);
                if (!lane) throw new Error(`no column has the name ${name}`);
                return lane.id;
              };
              const { workflows } = window.electronAPI;
              const workflow = await workflows.create(project.id, null);
              await workflows.rename(project.id, workflow.id, `Engine ${steps[0].title}`);
              const keys = [];
              for (const { title, route } of steps) {
                const key = await workflows.addTask(project.id, workflow.id, { title });
                await workflows.setRoute(project.id, workflow.id, key, route.map(laneId));
                keys.push(key);
              }
              if (keys.length > 1) await workflows.setLink(project.id, workflow.id, keys[0], keys[1], true);
              await workflows.start(project.id, workflow.id, []);
              return [project.id, workflow.id];
            }",
            steps,
        );
        Self { page, ids }
    }

    #[track_caller]
    fn state(&self) -> String {
        self.page.read(
            "async ([project, id]) => (await window.electronAPI.workflows.get(project, id)).workflow.state",
            &self.ids,
        )
    }

    /// Done is a column here too, although a task there is put away.
    #[track_caller]
    fn tasks(&self) -> Vec<Task> {
        self.page.read(
            "async ([project, id]) => {
              const { tasks } = await window.electronAPI.workflows.get(project, id);
              const lanes = await window.electronAPI.swimlanes.list();
              return tasks.map((task) => ({
                title: task.title,
                id: task.task?.id ?? null,
                column: lanes.find((lane) => lane.id === task.swimlaneId)?.name ?? null,
                worktree: task.task?.worktree_path ?? null,
              }));
            }",
            &self.ids,
        )
    }

    #[track_caller]
    fn task(&self, title: &str) -> Task {
        let found = self.tasks().into_iter().find(|task| task.title == title);
        found.unwrap_or_else(|| panic!("no task of the workflow has the title {title}"))
    }

    #[track_caller]
    fn column(&self, title: &str) -> Option<String> {
        self.task(title).column
    }

    #[track_caller]
    fn comes_to(&self, title: &str, column: &str, limit: u64) {
        let came = attempt(|| {
            poll(|| self.column(title))
                .timeout(limit)
                .pauses(PAUSES)
                .to_be(Some(column.to_owned()));
        });
        if let Err(failure) = came {
            panic!("{title}: {}\n{}", failure.message, self.about());
        }
    }

    /// What tells at which step it went wrong: what ran for each task, what its sessions do, and the end of their terminals.
    fn about(&self) -> String {
        let known = self.tasks();
        let ids: Vec<&String> = known.iter().filter_map(|task| task.id.as_ref()).collect();
        let more: Value = self.page.read(
            "async (ids) => {
              const { automations, sessions } = window.electronAPI;
              const activity = await sessions.getActivity();
              const all = await sessions.list();
              return Promise.all(ids.map(async (id) => ({
                id,
                runs: (await automations.runsForTask(id)).map((run) => `${run.automation_name}:${run.status}:${run.detail ?? ''}`),
                sessions: await Promise.all(all.filter((session) => session.taskId === id).map(async (session) => {
                  const shown = await sessions.getScrollback(session.id).catch(() => '');
                  return `${session.status} ${activity[session.id] ?? '-'}: ${shown.slice(-400)}`;
                })),
              })));
            }",
            ids,
        );
        format!("the workflow is {}, with {known:?}\n{more:#}", self.state())
    }
}

/// How the checks of a task's steps ended, and whether each found the step done.
fn checks(page: &Page, task: &str) -> Vec<String> {
    page.read(
        "async (id) => (await window.electronAPI.automations.runsForTask(id))
          .filter((run) => run.type === 'workflow_step')
          .map((run) => `${run.status}:${run.condition_met ? 'yes' : 'no'}`)",
        task,
    )
}

/// Moves a task as a person does, and gives back why the program refused.
fn refusal(page: &Page, task: &str, column: &str) -> Option<String> {
    page.read(
        "async ({ task, column }) => {
          const lane = (await window.electronAPI.swimlanes.list()).find((lane) => lane.name === column);
          try {
            await window.electronAPI.tasks.move({ taskId: task, targetSwimlaneId: lane.id, targetPosition: 0 });
            return null;
          } catch (error) {
            return error.message;
          }
        }",
        json!({ "task": task, "column": column }),
    )
}

fn runs_by_itself() {
    set_timeout(150_000);
    let world = world();
    let page = world.app.page();
    let (first, second) = ("Route blocker", "Route dependent");
    let steps = [
        Step {
            title: first,
            route: &["Executing", "Code Review"],
        },
        Step {
            title: second,
            route: &["Executing"],
        },
    ];
    let workflow = Workflow::start(page.clone(), &steps);
    workflow.comes_to(first, "Executing", 20_000);
    assert_eq!(workflow.column(second).as_deref(), Some("To Do"));

    // The end of its turn takes it on, and at the end of its route to Done.
    workflow.comes_to(first, "Code Review", 40_000);
    workflow.comes_to(first, "Done", 40_000);
    let task = workflow.task(first);
    // The run is written down only when the move is over, and Done shows before that.
    poll(|| checks(&page, task.id()))
        .timeout(20_000)
        .to_be(["succeeded:yes", "succeeded:yes"]);

    workflow.comes_to(second, "Executing", 40_000);
    workflow.comes_to(second, "Done", 40_000);
    poll(|| workflow.state()).timeout(15_000).to_be("done");
}

fn waits_for_an_answer() {
    set_timeout(90_000);
    let world = world();
    let page = world.app.page();
    let title = "needs-you question";
    let route = &["Executing", "Code Review"];
    let workflow = Workflow::start(page.clone(), &[Step { title, route }]);
    workflow.comes_to(title, "Executing", 20_000);
    let task = workflow.task(title);
    poll(|| checks(&page, task.id()))
        .timeout(30_000)
        .until(|checks| checks.iter().any(|check| check == "skipped:no"));
    pause(WATCH);
    assert_eq!(
        workflow.column(title).as_deref(),
        Some("Executing"),
        "{}",
        workflow.about()
    );
    assert_eq!(workflow.state(), "running");
}

fn gives_a_stopped_card_to_its_owner() {
    set_timeout(90_000);
    let world = world();
    let page = world.app.page();
    let (runs, waits) = ("needs-you locked running", "Locked waiting");
    let route = &["Executing"];
    let steps = [runs, waits].map(|title| Step { title, route });
    let workflow = Workflow::start(page.clone(), &steps);
    workflow.comes_to(runs, "Executing", 20_000);

    // Only the workflow starts a task that waits for another one.
    let refused = refusal(&page, workflow.task(waits).id(), "Executing").unwrap_or_default();
    assert!(
        refused.contains("Pause the workflow to move tasks."),
        "{refused}"
    );
    assert_eq!(workflow.column(waits).as_deref(), Some("To Do"));

    // The check says that the other one is not done, so nothing moves it on. Once the check is over, a person can, also to a column that is
    // not on its route.
    let task = workflow.task(runs);
    poll(|| checks(&page, task.id()))
        .timeout(30_000)
        .to_be(["skipped:no"]);
    poll(|| refusal(&page, task.id(), "Code Review"))
        .timeout(20_000)
        .to_be(None::<String>);
    workflow.comes_to(runs, "Code Review", 40_000);
    // That column still sends its message. The turn which begins with it ends in a second check.
    poll(|| checks(&page, task.id()))
        .timeout(30_000)
        .to_be(["skipped:no", "skipped:no"]);
}

fn goes_on_with_fresh_code() {
    set_timeout(150_000);
    let world = world();
    let page = world.app.page();
    let (first, second) = ("needs-you paused blocker", "Paused dependent");
    let route = &["Executing"];
    let steps = [first, second].map(|title| Step { title, route });
    let workflow = Workflow::start(page.clone(), &steps);
    workflow.comes_to(first, "Executing", 20_000);
    let task = workflow.task(first);
    wait_for_task_session(&page, task.id(), 30_000);

    // The program asks a remote only once in 30 seconds for most things, and this lands sooner after the first start.
    let landed = land_a_commit(world.data.path());

    page.evaluate_with(
        "([project, id]) => window.electronAPI.workflows.pause(project, id)",
        &workflow.ids,
    );
    wait_for_task_to_stop(&page, task.id(), 20_000);
    poll(|| workflow.state()).timeout(10_000).to_be("paused");

    // The second task waits for this move, but a paused workflow starts nothing.
    move_task(&page, task.id(), &done_column(&page));
    workflow.comes_to(first, "Done", 20_000);
    pause(WATCH);
    assert_eq!(
        workflow.column(second).as_deref(),
        Some("To Do"),
        "{}",
        workflow.about()
    );

    page.evaluate_with(
        "([project, id]) => window.electronAPI.workflows.resume(project, id)",
        &workflow.ids,
    );
    workflow.comes_to(second, "Executing", 40_000);
    wait_for_task_session(&page, workflow.task(second).id(), 30_000);
    // The start makes the work tree, so it is known only now.
    let worktree = workflow.task(second).worktree.unwrap_or_default();
    assert_ne!(worktree, "", "the second task has no work tree");
    let commits = git(Path::new(&worktree), &["rev-list", "HEAD"]);
    assert!(
        commits.lines().any(|commit| commit == landed),
        "the work tree of the second task does not have {landed}"
    );
}
