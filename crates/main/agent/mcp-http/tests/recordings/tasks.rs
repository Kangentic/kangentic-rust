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

/// The answer of one call, and what it did. 0.74.0 did not ask whose board is meant.
async fn called(agent: &Agent, case: &Case, is_newer: bool) -> Value {
    let (name, arguments): (String, Value) = (case.argument(0), case.argument(1));
    let (world, request): (World, Value) = (World::new(case.argument(2)), case.argument(3));
    if is_newer {
        world.know_caller(request["taskId"].as_str());
    }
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
    for fixture in [
        "task-calls",
        "newer/task-relocations",
        "newer/task-routing",
        "newer/creates-on-boards",
    ] {
        let is_newer = fixture.starts_with("newer/");
        for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
            case.assert_returns(&called(&agent, &case, is_newer).await);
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

/// One call about a task from session `s1` of task `t9`: what the agent reads, and what was asked on the way.
async fn moves_task(world: Value) -> (Value, Vec<Value>) {
    let agent = Agent::start().await;
    let world = World::new(world);
    let asked = world.app.move_log.clone();
    agent.give(move || {
        let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
        let app = task_tools_of(&world, Some("t9"), Some("s1"));
        task_tools::register(&mut tools, &world.resolver, &app);
        tools.finish().unwrap()
    });
    let arguments = json!({
        "taskId": "4", "targetProject": "website", "column": "Merge", "board": "Bugfix",
    });
    let result = agent
        .call("kangentic_move_task_to_project", &arguments)
        .await;
    (result, asked.take())
}

fn look() -> Value {
    json!({
        "describe": "4", "from": ["Kangentic", null], "to": ["Website", null], "caller": "t9",
    })
}

fn moved(may_end_work: bool) -> Value {
    json!({
        "move": "4", "column": "Merge", "board": "Bugfix", "mayEndWork": may_end_work,
    })
}

#[tokio::test]
async fn a_started_task_moves_only_after_the_owner_said_yes_to_what_it_loses() {
    let (answer, asked) = moves_task(json!({
        "described": [{ "deed": "one" }], "approvals": ["Ask them."],
    }))
    .await;
    assert_eq!(answer["content"][0]["text"], "Ask them.");
    assert_eq!(answer["isError"], true);
    let ask = |key: &str| json!({ "ask": key, "session": "s1" });
    assert_eq!(asked, [look(), look(), ask("one")]);

    let (answer, asked) = moves_task(json!({
        "described": [{ "deed": "one" }], "approvals": ["yes"], "moved": { "message": "Moved." },
    }))
    .await;
    assert_eq!(answer["content"][0]["text"], "Moved.");
    let moved = moved(true);
    assert_eq!(asked, [look(), look(), ask("one"), look(), moved]);
}

/// Without leave to end work the command refuses a task that somebody started after the look.
#[tokio::test]
async fn a_task_that_was_never_started_moves_without_leave_to_end_work() {
    let (answer, asked) = moves_task(json!({ "moved": { "message": "Moved." } })).await;
    assert_eq!(answer["content"][0]["text"], "Moved.");
    assert_eq!(asked, [look(), moved(false)]);
}

/// Reading the answer takes seconds, and the agent works on meanwhile.
#[tokio::test]
async fn the_owner_is_asked_again_when_more_would_be_lost_by_then() {
    let (answer, asked) = moves_task(json!({
        "described": [{ "deed": "3 commits" }, { "deed": "3 commits" }, { "deed": "4 commits" }],
        "approvals": ["yes", "Ask about 4 commits."],
    }))
    .await;
    assert_eq!(answer["content"][0]["text"], "Ask about 4 commits.");
    let ask = |key: &str| json!({ "ask": key, "session": "s1" });
    let expected = [look(), look(), ask("3 commits"), look(), ask("4 commits")];
    assert_eq!(asked, expected);
}

/// Somebody took its session away after the first look, so the question would say what is not so.
#[tokio::test]
async fn a_task_that_changed_while_the_owner_was_asked_stays() {
    for described in [
        json!([{ "deed": "one" }, null]),
        json!([{ "deed": "one" }, { "deed": "one" }, null]),
    ] {
        let world = json!({ "described": described, "approvals": ["yes"] });
        let (answer, asked) = moves_task(world).await;
        let words = "The task changed, so it was not moved. Make the same call again.";
        assert_eq!(answer["content"][0]["text"], words);
        assert_eq!(answer["isError"], true);
        assert!(asked.iter().all(|entry| entry.get("move").is_none()));
    }
}

/// A question about "Website" has to say which of the two.
#[tokio::test]
async fn a_question_names_the_folder_of_a_project_whose_name_another_one_has() {
    let other = "bbbbbbbb-0000-4000-8000-000000000002";
    let third = "cccccccc-0000-4000-8000-000000000003";
    let host = json!({ "hostId": "h1", "path": "/srv/site" });
    let world = World::new(json!({ "projects": [
        { "id": crate::world::OWN, "name": "Kangentic", "path": "/repos/kangentic" },
        { "id": other, "name": "website", "path": "/shell/site", "remote": host },
        { "id": third, "name": "WEBSITE", "path": "/repos/second" },
    ] }));
    let shown = |id: &str| {
        let Ok(project) = world.resolver.resolve_project(Some(id)) else {
            panic!("{id} is there");
        };
        let shown = world.resolver.in_question(&project).unwrap();
        (shown.name, shown.folder_if_name_shared)
    };
    let text = str::to_owned;
    assert_eq!(shown(crate::world::OWN), (text("Kangentic"), None));
    // The folder is the one on the computer where the project's agents work.
    assert_eq!(shown(other), (text("website"), Some(text("/srv/site"))));
    assert_eq!(shown(third), (text("WEBSITE"), Some(text("/repos/second"))));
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
