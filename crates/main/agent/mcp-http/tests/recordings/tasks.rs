//! The tools for tasks and columns, and which agents, models and efforts a task may start with.

use std::sync::Arc;

use kangentic_agent_mcp_http::Toolbox;
use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::request::handler_helpers::TaskCounter;
use kangentic_agent_mcp_http::request::project_resolver::AgentValidationConfig;
use kangentic_agent_mcp_http::request::tool_call_logging::{
    ToolArgumentNotices, log_mcp_tool_arguments,
};
use kangentic_agent_mcp_http::tools::spawn_override_validation::{
    SpawnOverrides, validate_spawn_overrides,
};
use kangentic_agent_mcp_http::tools::task_tools::{self, TaskTools};
use kangentic_port_fixtures::{Case, load};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::world::{Agent, World};

pub fn task_tools_of(world: &World, task_id: Option<&str>, session_id: Option<&str>) -> TaskTools {
    TaskTools {
        counter: Arc::new(TaskCounter::default()),
        agents: Arc::new(world.app.clone()),
        notices: None,
        task_id: task_id.map(str::to_owned),
        session_id: session_id.map(str::to_owned),
        move_message_max_length: 20_000,
    }
}

/// The answer of one call, and what it did.
async fn called(agent: &Agent, case: &Case) -> Value {
    let (name, arguments): (String, Value) = (case.argument(0), case.argument(1));
    let (world, request): (World, Value) = (World::new(case.argument(2)), case.argument(3));
    let log = world.log.clone();
    agent.give(move || {
        let mut app = task_tools_of(
            &world,
            request["taskId"].as_str(),
            request["sessionId"].as_str(),
        );
        if let Some(limit) = request["limit"].as_u64() {
            app.counter = Arc::new(TaskCounter::new(limit.try_into().unwrap()));
        }
        let notices = Arc::new(ToolArgumentNotices::new());
        if request["raw"] == true {
            app.notices = Some(Arc::clone(&notices));
        }
        let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
        task_tools::register(&mut tools, &world.resolver, &app);
        let tools = tools.finish().unwrap();
        // The way the app hands over what an agent sent, before any tool runs.
        tools.on_message(move |body| log_mcp_tool_arguments(body, Some(&notices)))
    });
    let result = agent.call(&name, &arguments).await;
    json!({ "result": result, "log": log.take() })
}

#[tokio::test]
async fn answers_about_tasks_as_the_original_does() {
    let agent = Agent::start().await;
    for fixture in ["task-calls", "task-relocations"] {
        for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
            case.assert_returns(&called(&agent, &case).await);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn checks_what_a_task_may_start_with() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "spawn-overrides") {
        let given: Value = case.argument(0);
        let world = World::new(json!({
            "agents": case.argument::<Value>(1), "listing": case.argument::<Value>(3),
        }));
        let overrides = SpawnOverrides {
            agent: given["agentOverride"].as_str(),
            model: given["modelOverride"].as_str(),
            effort: given["effortOverride"].as_str(),
            task_agent: given["taskAgentOverride"].as_str(),
            column_agent: given["laneAgentOverride"].as_str(),
            project_agent: given["projectDefaultAgent"].as_str(),
        };
        let config = AgentValidationConfig {
            discovered_models_by_agent: case.argument(2),
            ..AgentValidationConfig::default()
        };
        let started_at = Instant::now();
        let rejection = validate_spawn_overrides(&overrides, &config, &world.app).await;
        let waited = u64::try_from(started_at.elapsed().as_millis()).unwrap();
        case.assert_returns(
            &json!({ "rejection": rejection, "waited": (waited > 0).then_some(waited) }),
        );
    }
}

/// The original also says by how many characters, which a schema of `mcp-server` cannot.
#[tokio::test]
async fn refuses_a_description_that_is_too_long() {
    let agent = Agent::start().await;
    let world = World::new(json!({}));
    agent.give(move || {
        let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
        task_tools::register(
            &mut tools,
            &world.resolver,
            &task_tools_of(&world, None, None),
        );
        tools.finish().unwrap()
    });
    let arguments = json!({ "title": "T", "description": "d".repeat(27_501) });
    let result = agent.call("kangentic_create_task", &arguments).await;
    let text = result["content"][0]["text"].as_str().unwrap();
    let words = "The description is over the 27500 character limit. Shorten it, or attach the rest as a file.";
    assert!(text.contains(words), "{text}");
}

/// The original's schema wants a number and turns no text into one. A refused call reaches no command.
#[tokio::test]
async fn refuses_a_number_given_as_text() {
    let agent = Agent::start().await;
    let world = World::new(json!({}));
    let log = world.log.clone();
    agent.give(move || {
        let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
        task_tools::register(
            &mut tools,
            &world.resolver,
            &task_tools_of(&world, None, None),
        );
        tools.finish().unwrap()
    });
    let arguments = json!({ "title": "T", "priority": "2" });
    let result = agent.call("kangentic_create_task", &arguments).await;
    assert_eq!(result["isError"], json!(true), "{result}");
    let text = result["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Input validation error"), "{text}");
    assert_eq!(json!(log.take()), json!([]));
    // The same call with a number does reach one.
    let arguments = json!({ "title": "T", "priority": 2 });
    agent.call("kangentic_create_task", &arguments).await;
    assert_ne!(json!(log.take()), json!([]));
}

/// Two tools of one name would leave it to chance which of them an agent calls.
#[test]
fn refuses_two_tools_of_one_name() {
    let world = World::new(json!({}));
    let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
    let app = task_tools_of(&world, None, None);
    task_tools::register(&mut tools, &world.resolver, &app);
    task_tools::register(&mut tools, &world.resolver, &app);
    assert!(tools.finish().is_err());
}

/// The command says why it failed or what it did. The words for one that does not are those of `task-tools.ts`.
#[tokio::test]
async fn answers_a_move_that_says_nothing_about_itself() {
    let agent = Agent::start().await;
    let done = json!({ "taskId": "t1", "displayId": 1 });
    for (moved, words, failed) in [
        (
            json!({ "success": false }),
            "Failed to move task to project",
            true,
        ),
        (json!({}), "{}", false),
        (
            json!({ "data": done }),
            r#"{"taskId":"t1","displayId":1}"#,
            false,
        ),
    ] {
        let world = World::new(json!({ "moved": moved }));
        agent.give(move || {
            let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
            let app = task_tools_of(&world, None, None);
            task_tools::register(&mut tools, &world.resolver, &app);
            tools.finish().unwrap()
        });
        let arguments = json!({ "taskId": "1", "targetProject": "website" });
        let result = agent
            .call("kangentic_move_task_to_project", &arguments)
            .await;
        assert_eq!(result["content"][0]["text"], words, "{result}");
        assert_eq!(result["isError"] == true, failed, "{result}");
    }
}
