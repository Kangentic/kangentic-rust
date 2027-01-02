//! The whole list of each kind of agent, put together as the app does.

use std::sync::Arc;

use kangentic_agent_mcp_http::Toolbox;
use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::tools::{
    artifact_tools, browser_tools, steering_tools, turn_wait_tools,
};
use kangentic_artifacts::artifacts::design_roles::DesignRole;
use serde_json::{Value, json};

use crate::artifacts::listed_artifact_tools;
use crate::browser::{listed_browser_tools, with_the_texts_of_a_page_that_reloads};
use crate::steering::steering_tools_of;
use crate::tools::{Who, add_set, newer_tools};
use crate::world::{Agent, World};

/// The tools of an agent at work, in the order the app registers them.
fn all_tools(world: &World) -> Toolbox {
    let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
    let sets = [
        "task",
        "profile",
        "prompt",
        "automation",
        "workflow",
        "session",
        "project",
        "board",
        "group",
        "search",
        "usage",
        "diagnostics",
    ];
    for set in sets {
        add_set(&mut tools, set, world, &Who::default());
    }
    let artifacts = listed_artifact_tools(world, DesignRole::Unset, true);
    artifact_tools::register(&mut tools, &world.resolver, &artifacts);
    browser_tools::register(&mut tools, &listed_browser_tools());
    let (steering, clock) = steering_tools_of(&json!({}), &world.log, DesignRole::Unset, None);
    steering_tools::register(&mut tools, &world.resolver, &steering);
    turn_wait_tools::register(&mut tools, &world.resolver, &steering, &clock);
    add_set(&mut tools, "background", world, &Who::default());
    add_set(&mut tools, "shell", world, &Who::default());
    tools
}

/// The tools of the agent that plans `workflow-1`.
fn planning_tools(world: &World) -> Toolbox {
    let mut tools = Toolbox::for_workflow_agent("", Arc::clone(&world.reports), "workflow-1");
    let sets = [
        "task",
        "profile",
        "automation",
        "workflow",
        "session",
        "project",
        "search",
        "usage",
        "diagnostics",
    ];
    for set in sets {
        add_set(&mut tools, set, world, &Who::default());
    }
    tools
}

fn answer_tools(world: &World) -> Toolbox {
    let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::AnswerAgent);
    add_set(&mut tools, "search", world, &Who::default());
    tools
}

/// `crates/libraries/mcp-server` has the recording of the app's own three servers in 0.74.0. What changed since has one
/// of its own.
#[tokio::test]
async fn every_agent_gets_the_list_the_app_gives_it() {
    let recorded = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../libraries/mcp-server/fixtures/app-servers.json"
    ));
    let recorded: Value = serde_json::from_str(&recorded.unwrap()).unwrap();
    let lists = kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "newer/artifact-lists");
    let guide_tools: Vec<String> = lists
        .iter()
        .flat_map(|case| serde_json::from_value::<Vec<Value>>(case.returned().unwrap()).unwrap())
        .filter(|tool| tool["name"] == "kangentic_design_guide")
        .map(|tool| tool.to_string())
        .collect();
    let newer = newer_tools();
    let agent = Agent::start().await;
    let mut counts = Vec::new();
    for case in recorded["cases"].as_array().unwrap() {
        let make = match case["input"][0].as_str().unwrap() {
            "full" => all_tools,
            "answer" => answer_tools,
            "workflow" => planning_tools,
            other => panic!("{other}"),
        };
        let world = World::new(json!({}));
        agent.give(move || make(&world).finish().unwrap());
        let listed = with_the_texts_of_a_page_that_reloads(agent.list().await);
        let expected = case["output"]["list"]["tools"].as_array().unwrap();
        let names = |tools: &[Value]| {
            tools
                .iter()
                .map(|tool| tool["name"].clone())
                .collect::<Vec<_>>()
        };
        let known = names(expected);
        // As text, because two objects are equal whatever the order of their keys.
        let (listed, added): (Vec<_>, Vec<_>) = listed
            .into_iter()
            .partition(|tool| known.contains(&tool["name"]));
        assert_eq!(names(&listed), known);
        for tool in added {
            let recorded = newer.iter().find(|newer| newer["name"] == tool["name"]);
            assert_eq!(Some(tool.to_string()), recorded.map(Value::to_string));
        }
        for (tool, this) in listed.iter().zip(expected) {
            let expected = this;
            if tool["name"] == "kangentic_design_guide" {
                // Its words came after 0.74.0, and `newer/` has them for each caller.
                assert!(guide_tools.contains(&tool.to_string()), "{tool}");
                continue;
            }
            let mut newer = newer.iter().filter(|tool| tool["name"] == expected["name"]);
            let mut expected = newer.next().unwrap_or(expected).clone();
            // The agent that plans a workflow names neither it nor a project, and only that is its own.
            let own = &this["inputSchema"]["properties"]["workflow"];
            if case["input"][0] == "workflow" && !own.is_null() {
                expected["inputSchema"]["properties"]["workflow"] = own.clone();
                let schema = expected["inputSchema"].as_object_mut().unwrap();
                match this["inputSchema"].get("required") {
                    Some(required) => schema["required"] = required.clone(),
                    None => drop(schema.shift_remove("required")),
                }
                if this["inputSchema"]["properties"]["project"].is_null() {
                    let properties = schema["properties"].as_object_mut().unwrap();
                    properties.shift_remove("project");
                }
            }
            assert_eq!(tool.to_string(), expected.to_string());
        }
        counts.push(listed.len());
    }
    assert_eq!(counts[0], 116);
}
