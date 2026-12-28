//! Serves two projects to try a client against: `shapes` has the test tools, and `app` every tool of the
//! app, without what they do. It prints its address and token.

#[expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a recording that does not fit has to stop the example"
)]
mod recorded;
mod tools;

use std::io::Write;
use std::sync::Arc;

use kangentic_mcp_server::{Caller, McpServer, NetworkConfig, ToolHost, Tools};
use serde_json::Value;

struct Projects {
    app: Value,
}

impl ToolHost for Projects {
    fn tools(&self, caller: &Caller) -> Option<Tools> {
        match caller.project_id.as_str() {
            "shapes" => Some(tools::all()),
            "app" => Some(recorded::app_server(self.app[1].as_str()?, &self.app[2])),
            _ => None,
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let network = NetworkConfig {
        callback_host: Some("mcp.example.test".to_owned()),
        ..NetworkConfig::default()
    };
    let mut servers: Value = serde_json::from_str(include_str!("../../fixtures/app-servers.json"))?;
    let app = servers["cases"][0]["input"].take();
    let server = McpServer::start(Arc::new(Projects { app }), &network).await?;
    let address = serde_json::json!({ "url": server.base_url(), "token": server.token() });
    writeln!(std::io::stdout(), "{address}")?;
    std::future::pending::<()>().await;
    Ok(())
}
