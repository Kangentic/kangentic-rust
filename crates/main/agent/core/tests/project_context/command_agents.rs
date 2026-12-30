//! What the commands of a project are told about the agents of its tasks.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_commands::app::TaskAgents;
use kangentic_agent_core::project_context::{AppAgents, ProjectContext, task_agents};
use kangentic_automations::turn_app::TaskAgentState;
use kangentic_shared_domain::sessions::RunGroup;
use serde_json::{Value, json};

use super::bench::Log;
use super::rows::task;
use super::world::World;
use crate::agents::computer::Computer;

/// The task agents of project `p1`, over an app that answers as `answers` says.
fn agents_over(answers: Value, log: &Log) -> Rc<dyn TaskAgents> {
    let app = World::new(&json!({ "answers": answers }), log.clone()).app();
    let project = ProjectContext::of(app, "p1").unwrap().unwrap();
    let registry = Computer::new().agents;
    task_agents(Rc::new(project), AppAgents(Arc::new(registry)))
}

#[test]
fn a_command_hears_what_the_app_knows_of_a_tasks_agent() {
    let log = Log::default();
    let answers = json!({
        "run groups": "groups", "agent state": "running", "edit note": "queued", "turn started": 1234,
    });
    let agents = agents_over(answers, &log);
    let edited = task(&json!({ "id": "t1" }));

    assert_eq!(agents.run_groups()("t1"), RunGroup::Holding);
    assert_eq!(agents.state(&edited, None), TaskAgentState::Running);
    let noted = agents.note_edit(&edited, "The title changed.");
    assert_eq!(noted.unwrap(), TaskAgentState::Queued);
    assert_eq!(agents.turn_started_at("s1"), Some(1234));
    assert_eq!(
        agents.display_name("claude").as_deref(),
        Some("Claude Code")
    );
    assert_eq!(agents.display_name("nobody"), None);
}

#[test]
fn a_task_whose_agent_cannot_be_read_counts_as_without_one_and_is_logged() {
    let log = Log::default();
    let answers = json!({ "agent state": { "$throws": "No database for p1" } });
    let agents = agents_over(answers, &log);
    let edited = task(&json!({ "id": "t1" }));
    log.take();

    let state = tracing::subscriber::with_default(log.clone(), || agents.state(&edited, None));

    assert_eq!(state, TaskAgentState::None);
    assert!(log.take().contains(&json!([
        "error",
        "[MCP] could not read the state of a task's agent: No database for p1"
    ])));
}
