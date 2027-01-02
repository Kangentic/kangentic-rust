//! What the cleanup of a project ends, resets and keeps.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::join_all;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_config::databases::{Databases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_database::SystemStamps;
use kangentic_shared_types::{Task, Workflow};
use kangentic_transition_engine::cleanup::orphan_worktree_facts::OrphanWorktreeFacts;
use kangentic_transition_engine::cleanup::resource_cleanup::workflows_of_projects;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cases;
use crate::cleanup_world::{
    FakeGit, FakeWorktrees, Look, NoFailures, PROJECT, RemovalAnswers, World,
};
use crate::harness::{Written, wait_for};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FactsScenario {
    #[serde(default)]
    tasks: Vec<Task>,
    asks: Vec<String>,
    orphans: Vec<String>,
    listing: Option<String>,
    #[serde(default)]
    on_host: bool,
}

#[test]
fn orphaned_worktrees_are_told_apart() {
    let written = Written::listen();
    for case in cases("newer/orphan-worktree-facts") {
        let scenario: FactsScenario = case.argument(0);
        let world = World::with_rows(&[]);
        world.disk.add_files(case.files());
        world.listing.replace(scenario.listing);
        world.is_on_host.set(scenario.on_host);
        let (worktrees, git) = (FakeWorktrees(Rc::clone(&world)), FakeGit(Rc::clone(&world)));
        let disk = world.session_disk();
        let mut facts = OrphanWorktreeFacts::new(&worktrees, &git, &disk, PROJECT, &scenario.tasks);
        let asked_of_git = || -> Vec<String> {
            let asked = world.log.take();
            let words = asked.iter().map(|entry| {
                let words: Vec<String> = serde_json::from_value(entry.clone()).unwrap();
                words[1..].join(" ")
            });
            words.collect()
        };
        let answer = wait_for(async {
            let mut keeps = Vec::new();
            for name in &scenario.asks {
                let folder = format!("{PROJECT}/.kangentic/worktrees/{name}");
                let kept_for = if facts.keeps_for_mark(&folder, name).await {
                    Some("mark")
                } else {
                    let is_foreign = facts.keeps_foreign_worktree(&folder, name).await;
                    is_foreign.then_some("foreign")
                };
                keeps.push(kept_for);
            }
            let for_the_sweep = asked_of_git();
            let told = written.take();
            let counts = facts.refusal_counts(&scenario.orphans).await;
            let all = [for_the_sweep.clone(), asked_of_git()].concat();
            json!({
                "keeps": keeps, "kept": facts.kept_count(), "told": told,
                "gitForTheSweep": for_the_sweep, "counts": counts, "git": all,
            })
        });
        case.assert_returns(&answer);
    }
}

#[test]
fn processes_of_finished_tasks_are_looked_for_once() {
    let recorded = ["left-process-sweeps", "newer/left-process-sweeps-on-boards"];
    for case in recorded.into_iter().flat_map(cases) {
        let scenario = case.raw_argument(0).unwrap();
        let world = World::with_rows(
            &serde_json::from_value::<Vec<String>>(scenario["sql"].clone()).unwrap(),
        );
        let cleanup = world.cleanup();
        let verdicts = wait_for(async {
            let mut verdicts = Vec::new();
            for open in scenario["opens"].as_array().unwrap() {
                let entries = |name: &str| match &open[name] {
                    entries @ Value::Array(_) => serde_json::from_value(entries.clone()).unwrap(),
                    _ => Vec::new(),
                };
                world
                    .is_stopping_enabled
                    .set(open["stopping"].as_bool().unwrap());
                world.distros.replace(match open.get("distros") {
                    None => Some(Vec::new()),
                    Some(distros) => serde_json::from_value(distros.clone()).unwrap(),
                });
                world.looks.replace(
                    [Look {
                        found: entries("found"),
                        late: entries("late"),
                        fails_with: open["found"].as_str().map(str::to_owned),
                    }]
                    .into(),
                );
                let askers = if open["twice"] == true { 2 } else { 1 };
                let looks = (0..askers).map(|_| cleanup.sweep_left_processes(PROJECT));
                for left_running in join_all(looks).await {
                    let mut ids: Vec<String> = left_running.iter().cloned().collect();
                    ids.sort();
                    verdicts.push(ids);
                }
            }
            verdicts
        });
        case.assert_returns(&json!({ "log": world.log.take(), "verdicts": verdicts }));
    }
}

#[test]
fn runs_of_an_earlier_run_of_the_app_are_marked_and_pruned() {
    for case in cases("automation-run-sweeps") {
        let scenario = case.raw_argument(0).unwrap().clone();
        let world = World::with_rows(
            &serde_json::from_value::<Vec<String>>(scenario["sql"].clone()).unwrap(),
        );
        let mut cleanup = world.cleanup();
        let home = scenario.get("home").cloned().unwrap_or(Value::Null);
        cleanup.workflows = Rc::new(move |project_id, workflow_id| {
            assert_eq!((project_id, workflow_id), ("home", "flow"));
            match &home {
                Value::Bool(_) => Err(Caught::named(
                    "Error",
                    "The database connection is not open",
                )),
                Value::Null => Ok(None),
                home => Ok(Some(workflow(home))),
            }
        });
        let interrupted = cleanup.sweep_automation_runs();
        let rows = world
            .select("SELECT id, status FROM automation_runs WHERE id NOT LIKE 'new-%' ORDER BY id");
        let count = world.ids_left("automation_runs").len();
        case.assert_returns(&json!({ "interrupted": interrupted, "rows": rows, "count": count }));
    }
}

/// A workflow as its own project's database gives it.
fn workflow(facts: &Value) -> Workflow {
    let world = World::with_rows(&[format!(
        "INSERT INTO workflows (id, title, created_at, state, finished_at) VALUES ('flow', 'Flow', 't', '{}', {})",
        facts["state"].as_str().unwrap(),
        facts["finished_at"]
            .as_str()
            .map_or_else(|| "NULL".to_owned(), |at| format!("'{at}'")),
    )]);
    world.workflow("flow")
}

/// The app's own databases, in a folder of the test's own.
#[test]
fn a_workflow_is_read_from_the_database_of_its_project() {
    let folder = tempfile::tempdir().unwrap();
    let text = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        arguments: Vec::new(),
        data_dir: Some(text("data")),
        app_data: Some(text("settings")),
        home: text("home"),
    });
    let stamps = Arc::new(SystemStamps);
    let open = || {
        let access = ProjectAccess::Owner;
        Databases::new(
            paths.as_ref().unwrap().clone(),
            Arc::new(LocalDisk),
            stamps.clone(),
            access,
        )
    };
    let databases = open();
    databases
        .project("home")
        .unwrap()
        .execute_batch(
            "INSERT INTO workflows (id, title, created_at, state) VALUES ('flow', 'Flow', 't', 'running')",
        )
        .unwrap();
    databases.close_all();

    let read = workflows_of_projects(open(), Rc::new(SystemStamps), Rc::new(NoFailures));
    assert_eq!(read("home", "flow").unwrap().unwrap().title, "Flow");
    assert!(read("home", "gone").unwrap().is_none());
    // A look never makes a database, so the second one finds none either.
    assert!(read("elsewhere", "flow").unwrap().is_none());
    assert!(read("elsewhere", "flow").unwrap().is_none());
}

#[test]
fn worktrees_of_finished_tasks_are_removed_again() {
    let written = Written::listen();
    let mut summed_up = 0;
    let recorded = [
        "done-removal-retries",
        "newer/done-removal-retries-on-boards",
    ];
    for case in recorded.into_iter().flat_map(cases) {
        let scenario = case.raw_argument(0).unwrap();
        let world = World::with_rows(
            &serde_json::from_value::<Vec<String>>(scenario["sql"].clone()).unwrap(),
        );
        let answers = scenario["answers"].as_object().unwrap();
        let answers: HashMap<String, RemovalAnswers> = answers
            .iter()
            .map(|(id, answer)| {
                let answers = RemovalAnswers {
                    aside: answer["aside"].clone(),
                    removed: answer["removed"].clone(),
                    meanwhile: answer["meanwhile"].as_str().map(str::to_owned),
                };
                (id.clone(), answers)
            })
            .collect();
        world.removals.replace(answers);
        let left_running: HashSet<String> = match &scenario["leftRunning"] {
            Value::Null => HashSet::new(),
            ids => serde_json::from_value(ids.clone()).unwrap(),
        };
        let cleanup = world.cleanup();
        let cleaned =
            wait_for(cleanup.retry_done_removals(PROJECT, &Rc::new(left_running))).unwrap();
        case.assert_returns(
            &json!({ "cleaned": cleaned, "log": world.log.take(), "tasks": world.tasks_left() }),
        );
        // The count of what is still there is told only in the log.
        let start = format!("INFO [RESOURCE_CLEANUP] Retry pass: cleaned {cleaned}, still-stuck ");
        let lines = written.take();
        if cleaned > 0 {
            assert!(
                lines.iter().any(|line| line.starts_with(&start)),
                "{lines:?}"
            );
            summed_up += 1;
        }
    }
    assert!(summed_up > 0);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[derive(Default)]
struct ToDoScenario {
    sql: Vec<String>,
    branches: HashMap<String, String>,
    held: HashSet<String>,
    held_once_ended: Vec<String>,
    fails_at: Option<String>,
    running: Vec<String>,
    prune_fails: bool,
}

#[test]
fn tasks_in_to_do_are_reset() {
    let recorded = ["to-do-cleanups", "newer/to-do-cleanups-on-boards"];
    for case in recorded.into_iter().flat_map(cases) {
        let scenario: ToDoScenario = case.argument(0);
        let world = World::with_rows(&scenario.sql);
        world.disk.add_files(case.files());
        world.branches.replace(scenario.branches);
        world.held.replace(scenario.held);
        world.held_once_ended.replace(scenario.held_once_ended);
        world.fails_at.replace(scenario.fails_at);
        world.running.replace(scenario.running);
        if scenario.prune_fails {
            world.failing_git.replace(vec!["prune"]);
        }
        let cleaned = wait_for(world.cleanup().clean_to_do_tasks(PROJECT));
        case.assert_returns(&json!({
            "outcome": cleaned.map_or_else(|error| json!(error.to_string()), |count| json!(count)),
            "log": world.log.take(),
            "tasks": world.tasks_left(),
            "sessions": world.ids_left("sessions"),
        }));
        case.assert_files(&world.disk.files());
    }
}
