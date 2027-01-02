//! The port's half of `node scripts/port-speed.mjs tool-server`. The made-up app is the one of the tests.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    dead_code,
    unused_imports,
    reason = "a measuring program, which needs less of the made-up app than the tests"
)]

#[path = "../../../browser/sessions/tests/sessions/app_windows.rs"]
mod app_windows;
#[path = "../tests/recordings/artifacts.rs"]
mod artifacts;
#[path = "../tests/recordings/basics.rs"]
mod basics;
#[path = "../tests/recordings/browser.rs"]
mod browser;
#[path = "../../../browser/sessions/tests/sessions/desk.rs"]
mod desk;
#[path = "../tests/recordings/diagnostics.rs"]
mod diagnostics;
#[path = "../../../browser/sessions/tests/sessions/fakes.rs"]
mod fakes;
#[path = "../tests/recordings/memory.rs"]
mod memory;
#[path = "../tests/recordings/place_tools.rs"]
mod place_tools;
#[path = "../tests/recordings/project_deletes.rs"]
mod project_deletes;
#[path = "../tests/recordings/registration.rs"]
mod registration;
#[path = "../tests/recordings/scripted_page.rs"]
mod scripted_page;
#[path = "../tests/recordings/search.rs"]
mod search;
#[path = "../tests/recordings/steering.rs"]
mod steering;
#[path = "../tests/recordings/stores.rs"]
mod stores;
#[path = "../tests/recordings/tasks.rs"]
mod tasks;
#[path = "../tests/recordings/tools.rs"]
mod tools;
#[path = "../tests/recordings/world.rs"]
mod world;

use std::sync::Arc;

use kangentic_agent_common::clock::Clock;
use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::request::project_resolver::ToolApp;
use kangentic_agent_mcp_http::server_instructions::{
    BrowserInstructions, ServerInstructionsOptions, build_server_instructions,
};
use kangentic_agent_mcp_http::tools::artifact_tools::ArtifactTools;
use kangentic_agent_mcp_http::tools::browser_tools::BrowserTools;
use kangentic_agent_mcp_http::tools::search_tools::SearchTools;
use kangentic_agent_mcp_http::tools::steering_tools::SteeringTools;
use kangentic_artifacts::artifacts::design_roles::DesignRole;
use kangentic_mcp_server::{Caller, McpServer, NetworkConfig, ToolHost, Tools};
use kangentic_speed_kit::{Counted, Speed};

use kangentic_agent_mcp_http::tools::{
    artifact_tools, browser_tools, search_tools, steering_tools, turn_wait_tools,
};
use kangentic_agent_mcp_http::{RequestResolver, Toolbox};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;

use crate::tools::{Who, add_set};
use crate::world::World;

#[global_allocator]
static COUNTED: Counted = Counted;

/// Builds every tool for each request, as the app does. What stands for the app behind them is made once.
struct Host {
    world: World,
    artifacts: ArtifactTools,
    browser: BrowserTools,
    search: SearchTools,
    steering: SteeringTools,
    clock: Arc<dyn Clock>,
}

impl Host {
    fn new(projects: &Value, folder: &TempDir) -> Self {
        let world = World::new(json!({ "projects": projects }));
        let (steering, clock) =
            steering::steering_tools_of(&json!({}), &world.log, DesignRole::Unset, None);
        Self {
            artifacts: artifacts::listed_artifact_tools(&world, DesignRole::Unset, true),
            browser: browser::listed_browser_tools(),
            search: search::search_tools_of(&world, Value::Null, None, folder),
            steering,
            clock,
            world,
        }
    }
}

impl ToolHost for Host {
    fn tools(&self, _: &Caller) -> Option<Tools> {
        // What the made-up app notes of each read would only grow.
        self.world.log.take();
        let own = self.world.resolver.default_project();
        let app: Arc<dyn ToolApp> = Arc::new(self.world.app.clone());
        let reports = Arc::clone(&self.world.reports);
        let (id, name) = (&own.project_id, &own.project_name);
        let resolver = RequestResolver::new(app, reports, own.context, id, name);
        let world = World {
            app: self.world.app.clone(),
            resolver: Arc::new(resolver),
            reports: Arc::clone(&self.world.reports),
            log: self.world.log.clone(),
        };
        let resolver = &world.resolver;
        let pane = BrowserInstructions {
            owner: None,
            panes: &[],
        };
        let projects = resolver.list_projects().unwrap();
        let options = ServerInstructionsOptions {
            browser: Some(pane),
            design_role: DesignRole::Unset,
            can_start_workflows: true,
        };
        let instructions = build_server_instructions(&projects, options);
        let mut tools = Toolbox::new(
            instructions,
            Arc::clone(&world.reports),
            ToolCaller::External,
        );
        let mut add = |set: &str| add_set(&mut tools, set, &world, &Who::default());
        for set in [
            "task",
            "profile",
            "prompt",
            "automation",
            "workflow",
            "session",
            "project",
        ] {
            add(set);
        }
        search_tools::register(&mut tools, resolver, &self.search);
        for set in ["usage", "diagnostics"] {
            add_set(&mut tools, set, &world, &Who::default());
        }
        artifact_tools::register(&mut tools, resolver, &self.artifacts);
        browser_tools::register(&mut tools, &self.browser);
        steering_tools::register(&mut tools, resolver, &self.steering);
        turn_wait_tools::register(&mut tools, resolver, &self.steering, &self.clock);
        for set in ["background", "shell"] {
            add_set(&mut tools, set, &world, &Who::default());
        }
        Some(tools.finish().unwrap())
    }
}

async fn ask(server: &McpServer, method: &str, params: &Value) -> String {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
    let host = server.base_url().strip_prefix("http://").unwrap();
    let host = host.strip_suffix("/mcp").unwrap();
    let head = format!(
        "POST /mcp/project/session-1 HTTP/1.1\r\nHost: {host}\r\nX-Kangentic-Token: {}\r\nConnection: close\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        server.token(),
        body.len()
    );
    let mut connection = TcpStream::connect(host).await.unwrap();
    connection
        .write_all((head + &body).as_bytes())
        .await
        .unwrap();
    let mut answer = String::new();
    connection.read_to_string(&mut answer).await.unwrap();
    answer
}

fn result_of(answer: &str) -> Value {
    let (_, body) = answer.split_once("\r\n\r\n").unwrap();
    let answer: Value = serde_json::from_str(body).unwrap();
    answer["result"].clone()
}

fn main() {
    let speed = Speed::start();
    let projects: Value = serde_json::from_str(&speed.read("projects.json")).unwrap();
    let folder = TempDir::new().unwrap();
    let runtime = Runtime::new().unwrap();
    // The made-up app starts work of its own.
    let _inside = runtime.enter();
    let host = Arc::new(Host::new(&projects, &folder));
    let server = runtime
        .block_on(McpServer::start(host, &NetworkConfig::default()))
        .unwrap();
    let no_arguments = json!({});
    speed.case(
        "answer tools/list",
        || runtime.block_on(ask(&server, "tools/list", &no_arguments)),
        |answer| {
            let tools = result_of(answer)["tools"].take();
            let length = kangentic_shared_domain::js::length(&tools.to_string());
            format!("{} {length}", tools.as_array().unwrap().len())
        },
    );
    let call = json!({ "name": "kangentic_list_projects", "arguments": {} });
    speed.case(
        "answer a call of kangentic_list_projects",
        || runtime.block_on(ask(&server, "tools/call", &call)),
        |answer| result_of(answer)["content"].to_string(),
    );
    server.close();
}
