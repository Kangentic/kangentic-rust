//! Every tool: how it is listed, and what it hands to its command and back.

use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_activity_tracking::{BackgroundShellServiceOutcome, ServiceMark};
use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::request::caller_task::McpCaller;
use kangentic_agent_mcp_http::tools::background_shell_tools::{self, BackgroundShellSessions};
use kangentic_agent_mcp_http::tools::shell_pane_tools::{
    self, ShellPanes, shell_owner_of_caller, tail_shell_output,
};
use kangentic_agent_mcp_http::tools::{
    automation_tools, board_tools, diagnostics_tools, group_tools, profile_tools, project_tools,
    prompt_tools, search_tools, session_tools, task_tools, usage_tools, workflow_tools,
};
use kangentic_agent_mcp_http::{ToolError, Toolbox};
use kangentic_mcp_server::Tools;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::ShellPaneOwner;
use serde::Deserialize;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::diagnostics::diagnostics;
use crate::registration::project_changes;
use crate::search::search_tools_of;
use crate::tasks::task_tools_of;
use crate::world::{Agent, Log, OWN, World};

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// Who calls.
#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Who {
    pub task_id: Option<String>,
    session_id: Option<String>,
}

impl Who {
    pub fn of_session(session_id: Option<&str>) -> Self {
        Self {
            task_id: None,
            session_id: session_id.map(str::to_owned),
        }
    }

    pub fn of_task(task_id: &str) -> Self {
        Self {
            task_id: Some(task_id.to_owned()),
            session_id: Some("session-1".to_owned()),
        }
    }
}

/// Adds the tools of one kind.
pub fn add_set(tools: &mut Toolbox, set: &str, world: &World, who: &Who) {
    let resolver = &world.resolver;
    let (task, session) = (who.task_id.as_deref(), who.session_id.as_deref());
    match set {
        "automation" => automation_tools::register(tools, resolver, task),
        "profile" => profile_tools::register(tools, resolver),
        "prompt" => prompt_tools::register(tools, resolver),
        "session" => session_tools::register(tools, resolver, task),
        "task" => task_tools::register(tools, resolver, &task_tools_of(world, task, session)),
        "usage" => usage_tools::register(tools, resolver),
        "workflow" => workflow_tools::register(tools, resolver, task, session),
        "background" => background_shell_tools::register(tools, Arc::new(Shells::default()), None),
        "diagnostics" => diagnostics_tools::register(tools, resolver, &diagnostics(world, None)),
        "project" => {
            project_tools::register(tools, resolver, &project_changes(world, None), session);
        }
        "board" => {
            let boards = project_changes(world, None).boards;
            board_tools::register(tools, resolver, &boards, session);
        }
        "group" => {
            let registrations = project_changes(world, None).registrations;
            group_tools::register(tools, resolver, &registrations, session);
        }
        "search" => {
            let folder = TempDir::new().unwrap();
            search_tools::register(
                tools,
                resolver,
                &search_tools_of(world, Value::Null, None, &folder),
            );
        }
        "shell" => {
            shell_pane_tools::register(
                tools,
                Arc::new(Shells::default()),
                OWN,
                &McpCaller::default(),
            );
        }
        other => panic!("{other}"),
    }
}

/// The tools of one kind.
pub fn tools_of(set: &str, world: &World, who: &Who) -> Tools {
    let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
    add_set(&mut tools, set, world, who);
    tools.finish().unwrap()
}

#[tokio::test]
async fn lists_the_tools_as_the_original_does() {
    let agent = Agent::start().await;
    for case in cases("tool-lists") {
        let set: String = case.argument(0);
        let world = World::new(json!({}));
        agent.give(move || tools_of(&set, &world, &Who::default()));
        let mut tools = agent.list().await;
        // What changed since 0.74.0 has recordings of its own.
        tools.retain(|tool| {
            let newer = newer_tools().into_iter();
            let mut newer = newer.filter(|newer| newer["name"] == tool["name"]);
            let Some(newer) = newer.next() else {
                return true;
            };
            // As text, because two objects are equal whatever the order of their keys.
            assert_eq!(tool.to_string(), newer.to_string());
            false
        });
        case.assert_returns(&tools);
    }
}

/// The tools that an agent reads something else about than in 0.74.0.
pub fn newer_tools() -> Vec<Value> {
    let recorded = |name: &str| -> Value {
        let path = format!("{}/fixtures/newer/{name}.json", env!("CARGO_MANIFEST_DIR"));
        let recorded: Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        recorded["cases"][0]["output"].clone()
    };
    let mut tools = vec![recorded("move-tool")];
    for list in ["read-tools", "write-tools", "workflow-tools", "place-tools"] {
        tools.extend(recorded(list).as_array().unwrap().iter().cloned());
    }
    tools
}

/// Each read of a board hands over which one, and its answer names the board when it covers several.
#[tokio::test]
async fn a_read_hands_over_its_board() {
    let agent = Agent::start().await;
    for case in cases("newer/read-calls") {
        let (set, name): (String, String) = (case.argument(0), case.argument(1));
        let world = World::new(case.argument(3));
        let log = world.log.clone();
        agent.give(move || tools_of(&set, &world, &Who::default()));
        let result = agent.call(&name, &case.argument(2)).await;
        case.assert_returns(&json!({ "result": result, "log": log.take() }));
    }
}

#[tokio::test]
async fn hands_a_call_to_its_command() {
    let agent = Agent::start().await;
    // The tools that write and plan hand over a board, and whose board is meant without one.
    for fixture in ["tool-calls", "newer/write-calls", "newer/workflow-calls"] {
        for case in cases(fixture) {
            let (set, name): (String, String) = (case.argument(0), case.argument(1));
            let (world, who): (World, Who) = (World::new(case.argument(3)), case.argument(4));
            if fixture != "tool-calls" {
                world.know_caller(who.task_id.as_deref());
            }
            let log = world.log.clone();
            agent.give(move || tools_of(&set, &world, &who));
            let result = agent.call(&name, &case.argument(2)).await;
            case.assert_returns(&json!({ "result": result, "log": log.take() }));
        }
    }
}

/// The sessions, for the tools that ask them something.
#[derive(Default)]
struct Shells {
    log: Log,
    pane: Value,
    outcomes: Option<Vec<BackgroundShellServiceOutcome>>,
}

impl ShellPanes for Shells {
    fn find_live_shell_pane(&self, project_id: &str, owner: &ShellPaneOwner) -> Option<String> {
        self.log.push(json!({ "find": project_id, "owner": owner }));
        (self.pane["found"] != false).then(|| "shell-1".to_owned())
    }

    fn raw_scrollback(
        &self,
        session_id: &str,
        tail_chars: usize,
    ) -> BoxFuture<'static, Result<String, ToolError>> {
        self.log
            .push(json!({ "read": session_id, "tail": tail_chars }));
        let answer = match self.pane["fails"].as_str() {
            Some(message) => Err(ToolError::new(message)),
            None => Ok(self.pane["raw"].as_str().unwrap_or_default().to_owned()),
        };
        async { answer }.boxed()
    }
}

impl BackgroundShellSessions for Shells {
    fn mark_background_shells_as_services(
        &self,
        session_id: &str,
        shell_ids: &[String],
    ) -> Option<Vec<BackgroundShellServiceOutcome>> {
        self.log
            .push(json!({ "session": session_id, "shells": shell_ids }));
        self.outcomes.clone()
    }

    fn reports_background_commands(&self, _: &str) -> bool {
        true
    }
}

fn shell_caller(case: &Case) -> McpCaller {
    let caller: Value = case.argument(0);
    let text = |name: &str| caller[name].as_str().map(str::to_owned);
    McpCaller {
        task_id: text("taskId"),
        command_terminal_slot: text("commandTerminalSlot"),
        design_agent_for: text("designAgentFor"),
    }
}

#[tokio::test]
async fn reads_the_shell_beside_the_caller() {
    for case in cases("shell-owners") {
        case.assert_returns(&shell_owner_of_caller(&shell_caller(&case)));
    }
    for case in cases("shell-tails") {
        let printed: String = case.argument(0);
        case.assert_returns(&tail_shell_output(
            &printed,
            case.argument(1),
            case.argument(2),
        ));
    }
    let agent = Agent::start().await;
    for case in cases("shell-outputs") {
        let (world, log) = (World::new(json!({})), Log::default());
        let shells = Arc::new(Shells {
            log: log.clone(),
            pane: case.argument(1),
            ..Shells::default()
        });
        let caller = shell_caller(&case);
        agent.give(move || {
            let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
            let shells: Arc<dyn ShellPanes> = Arc::<Shells>::clone(&shells);
            shell_pane_tools::register(&mut tools, shells, OWN, &caller);
            tools.finish().unwrap()
        });
        let result = agent
            .call("kangentic_get_shell_output", &case.argument(2))
            .await;
        case.assert_returns(&json!({ "result": result, "log": log.take() }));
    }
}

#[tokio::test]
async fn marks_a_background_shell_as_a_service() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Outcome {
        shell_id: String,
        outcome: String,
    }
    let agent = Agent::start().await;
    let both = ["background-marks", "newer/background-marks"];
    for case in both.into_iter().flat_map(cases) {
        let (world, log) = (World::new(json!({})), Log::default());
        let outcomes: Option<Vec<Outcome>> = case.argument(1);
        let outcome = |given: Outcome| BackgroundShellServiceOutcome {
            shell_id: given.shell_id,
            outcome: match given.outcome.as_str() {
                "marked" => ServiceMark::Marked,
                "already-marked" => ServiceMark::AlreadyMarked,
                "pending" => ServiceMark::Pending,
                other => panic!("{other}"),
            },
        };
        let shells = Arc::new(Shells {
            log: log.clone(),
            outcomes: outcomes.map(|outcomes| outcomes.into_iter().map(outcome).collect()),
            ..Shells::default()
        });
        let caller: Option<String> = case.argument(0);
        agent.give(move || {
            let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
            let shells: Arc<dyn BackgroundShellSessions> = Arc::<Shells>::clone(&shells);
            background_shell_tools::register(&mut tools, shells, caller.as_deref());
            tools.finish().unwrap()
        });
        let arguments = json!({ "shellIds": case.argument::<Value>(2) });
        let result = agent
            .call("kangentic_mark_background_service", &arguments)
            .await;
        case.assert_returns(&json!({ "result": result, "log": log.take() }));
    }
}
