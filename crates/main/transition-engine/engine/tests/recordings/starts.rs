use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use kangentic_agent_common::Platform;
use kangentic_agent_common::node_path::WorkingDirectory;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::{
    AutomationTrigger, OrUnknown, SessionRecord, Swimlane, SwimlaneRole, Task,
};
use kangentic_transition_engine::StoredMode;
use kangentic_transition_engine::messages::owed_messages::owed_messages_of;
use kangentic_transition_engine::messages::owed_queued_prompt::owed_queued_prompt_of;
use kangentic_transition_engine::resume::held_pause::is_held_pause;
use kangentic_transition_engine::sessions::session_paths::session_output_paths;
use kangentic_transition_engine::spawn::agent_cwd::{agent_cwd_for, automation_task_view};
use kangentic_transition_engine::spawn::agent_resolver::{
    AgentResolutionInput, resolve_target_agent,
};
use kangentic_transition_engine::spawn::early_agent::{
    EarlyAgent, EarlyAgentHandle, launch_key_of,
};
use kangentic_transition_engine::spawn::spawn_preamble::{
    PreambleFacts, SpawnPreambleProjectDefaults, keeps_session_permission_mode,
    preview_spawn_preamble, project_model_defaults_apply, resolve_effective_permission_mode,
    run_spawn_preamble,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::cases;
use super::harness::Written;

struct App;

impl WorkingDirectory for App {
    fn working_directory(&self, _: Option<&str>) -> String {
        "<app>".to_owned()
    }
}

#[test]
fn finds_the_folder_an_agent_runs_in() {
    for case in cases("agent-cwd-for") {
        let [worktree, project]: [Option<String>; 2] = [case.argument(0), case.argument(1)];
        case.assert_returns(&agent_cwd_for(
            worktree.as_deref(),
            project.as_deref(),
            &App,
        ));
    }
    for case in cases("automation-task-view") {
        let task: Task = case.argument(0);
        let role: Option<OrUnknown<SwimlaneRole>> = case.argument(1);
        let trigger: AutomationTrigger = case.argument(2);
        case.assert_returns(&automation_task_view(&task, role.as_ref(), trigger));
    }
}

#[test]
fn names_the_agent_of_a_task() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        task_agent_override: Option<String>,
        column_agent: Option<String>,
        task_agent: Option<String>,
        project_default_agent: Option<String>,
    }
    for case in cases("resolve-target-agent") {
        let input: Input = case.argument(0);
        case.assert_returns(&resolve_target_agent(&AgentResolutionInput {
            task_agent_override: input.task_agent_override.as_deref(),
            column_agent: input.column_agent.as_deref(),
            task_agent: input.task_agent.as_deref(),
            project_default_agent: input.project_default_agent.as_deref(),
        }));
    }
}

#[test]
fn names_a_launch_by_its_options() {
    for case in cases("launch-key-of") {
        let agent_name: String = case.argument(0);
        let options: Value = case.argument(1);
        case.assert_returns(&launch_key_of(&agent_name, &options).unwrap());
    }
}

#[tokio::test]
async fn an_early_agent_settles_once() {
    let written = Written::listen();
    let mut told = 0;
    for case in cases("early-agent") {
        let events: Vec<String> = case.argument(0);
        let teardown_fails: bool = case.argument(1);
        let answers = Rc::new(RefCell::new(Vec::<Value>::new()));
        let teardowns = Rc::new(Cell::new(0));
        let handle = Rc::new_cyclic(|this: &Weak<EarlyAgentHandle>| {
            let (this, answers, teardowns) =
                (this.clone(), Rc::clone(&answers), Rc::clone(&teardowns));
            EarlyAgentHandle::new(
                EarlyAgent {
                    session_id: "session-1".to_owned(),
                    task_id: "task-1".to_owned(),
                    agent_name: "claude".to_owned(),
                    agent_session_id: None,
                    command: "claude".to_owned(),
                    cwd: "/repo".to_owned(),
                    launch_key: "key".to_owned(),
                    launched_at: 1,
                },
                Box::new(move || {
                    Box::pin(async move {
                        teardowns.set(teardowns.get() + 1);
                        let settled = this.upgrade().unwrap().is_settled();
                        let line = format!("teardown, settled {settled}");
                        answers.borrow_mut().push(line.into());
                        if teardown_fails {
                            return Err(Caught::named("Error", "no such session"));
                        }
                        Ok(())
                    })
                }),
            )
        });
        for event in events {
            let answer = match event.as_str() {
                "isSettled" => Some(handle.is_settled()),
                "markAdopted" => Some(handle.mark_adopted()),
                "discard" => {
                    handle.discard().await;
                    None
                }
                _ => {
                    tokio::join!(handle.discard(), handle.discard());
                    None
                }
            };
            answers.borrow_mut().extend(answer.map(Value::from));
        }
        let answers = answers.take();
        case.assert_returns(&json!({ "answers": answers, "teardowns": teardowns.get() }));
        // An agent that could not be thrown away may still run, so it is named.
        let lines = written.take();
        if teardown_fails && teardowns.get() > 0 {
            let start = "WARN [early-agent] Discarding the early agent of task task-1 failed: ";
            let named = lines
                .iter()
                .any(|line| line.starts_with(start) && line.contains("no such session"));
            assert!(named, "{lines:?}");
            told += 1;
        } else {
            assert!(lines.is_empty(), "{lines:?}");
        }
    }
    assert!(told > 0);
}

#[test]
fn reads_what_a_session_record_holds() {
    for case in cases("is-held-pause") {
        let record: Option<SessionRecord> = case.argument(0);
        case.assert_returns(&is_held_pause(record.as_ref()));
    }
    for case in cases("owed-messages-of") {
        let stored: Option<String> = case.argument(0);
        let swimlane_id: String = case.argument(1);
        case.assert_returns(&owed_messages_of(stored.as_deref(), &swimlane_id));
    }
    for case in cases("owed-queued-prompt-of") {
        let record: Option<SessionRecord> = case.argument(0);
        let swimlane_id: String = case.argument(1);
        case.assert_returns(&owed_queued_prompt_of(record.as_ref(), &swimlane_id));
    }
}

#[test]
fn names_the_files_of_a_session() {
    for (fixture, platform) in [
        ("session-output-paths-win32", Platform::Windows),
        ("session-output-paths-linux", Platform::Linux),
    ] {
        for case in cases(fixture) {
            let session_dir: String = case.argument(0);
            let paths = session_output_paths(platform, &session_dir);
            case.assert_returns(&json!({
                "statusOutputPath": paths.status_output_path,
                "eventsOutputPath": paths.events_output_path,
            }));
        }
    }
}

#[test]
fn pins_the_settings_of_a_first_start() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        task: Task,
        has_session_record: bool,
        settings_lane: Option<Swimlane>,
        destination_lane: Option<Swimlane>,
        project: Option<SpawnPreambleProjectDefaults>,
        global_mode: StoredMode,
        #[serde(default)]
        update_fails: bool,
    }
    let written_lines = Written::listen();
    let mut told = 0;
    for case in cases("spawn-preamble") {
        let input: Input = case.argument(0);
        let global_reads = Cell::new(0);
        let global_permission_mode = || {
            global_reads.set(global_reads.get() + 1);
            input.global_mode.clone()
        };
        let facts = PreambleFacts {
            has_session_record: input.has_session_record,
            settings_lane: input.settings_lane.as_ref(),
            project: input.project.as_ref(),
            global_permission_mode: &global_permission_mode,
        };
        let destination_lane = input.destination_lane.as_ref();
        let (previewed, resolution) = preview_spawn_preamble(&input.task, &facts, destination_lane);
        let preview_reads = global_reads.get();
        let written = RefCell::new(Vec::new());
        let mut task = input.task.clone();
        let run = run_spawn_preamble(&mut task, &facts, destination_lane, |fields| {
            written.borrow_mut().push(fields);
            if input.update_fails {
                return Err("database is locked");
            }
            Ok(())
        });
        // A pin that was written is named in the log, with what was written and why.
        let written = written.into_inner();
        let pins: Vec<String> = written_lines
            .take()
            .into_iter()
            .filter(|line| line.contains("[spawn-preamble]"))
            .collect();
        match written.first().filter(|_| !input.update_fails) {
            None => assert!(pins.is_empty(), "{pins:?}"),
            Some(change) => {
                let change = serde_json::to_value(change).unwrap();
                let text = |name: &str| {
                    let value = change.get(name).and_then(Value::as_str);
                    value.unwrap_or("null").to_owned()
                };
                let why = if !input.has_session_record && input.task.agent.is_none() {
                    "on first spawn"
                } else {
                    "on leaving To Do"
                };
                let id = input.task.id.chars().take(8).collect::<String>();
                let line = format!(
                    "INFO [spawn-preamble] Locked Advanced overrides for task {id} {why}: agent={} model={} effort={} permission={}",
                    text("agent_override"),
                    text("model_override"),
                    text("effort_override"),
                    text("permission_mode"),
                );
                assert_eq!(pins, [line]);
                told += 1;
            }
        }
        case.assert_returns(&json!({
            "preview": { "task": previewed, "resolution": resolution },
            "previewReads": preview_reads,
            "run": run.map_or_else(Value::from, |resolution| json!(resolution)),
            "task": task,
            "written": written,
            "globalReads": global_reads.get(),
        }));
    }
    assert!(told > 0);
}

#[test]
fn picks_the_mode_an_agent_starts_in() {
    for case in cases("project-model-defaults-apply") {
        let agent: String = case.argument(0);
        let project_agent: Option<String> = case.argument(1);
        case.assert_returns(&project_model_defaults_apply(
            &agent,
            project_agent.as_deref(),
        ));
    }
    for case in cases("resolve-effective-permission-mode") {
        let [task, lane]: [Option<StoredMode>; 2] = [case.argument(0), case.argument(1)];
        let global: StoredMode = case.argument(2);
        case.assert_returns(&resolve_effective_permission_mode(
            task.as_ref(),
            lane.as_ref(),
            &global,
        ));
    }
    for case in cases("keeps-session-permission-mode") {
        case.assert_returns(&keeps_session_permission_mode(&case.argument(0)));
    }
}
