//! An agent that calls the program's tools, as a real one does over the address that the program writes down for it.
use std::fs;

use serde_json::{Value, json};

use crate::expect::poll;
use crate::folders::Project;
use crate::http;

/// What a tool answered: whether it refused, and its text.
pub struct Answer {
    pub is_error: bool,
    pub text: String,
}

/// The way to the tools that one session of an agent has. The address names the session, so the program knows who asks.
pub struct Caller {
    host: String,
    path: String,
    /// The lines of the request that the program wants to see, such as its token.
    headers: String,
}

impl Caller {
    /// Reads the address that the program wrote down for the agents of this project.
    #[track_caller]
    pub fn of(project: &Project, session: &str) -> Self {
        let file = project.path().join(".kangentic/mcp-config.json");
        poll(|| file.exists()).timeout(10_000).to_be(true);
        let text = fs::read_to_string(&file).expect("the address of the tools");
        let written: Value = serde_json::from_str(&text).expect("an address in JSON");
        let server = &written["mcpServers"]["kangentic"];
        let url = server["url"].as_str().expect("the address of the tools");
        let address = url
            .strip_prefix("http://")
            .expect("an address on this computer");
        let (host, path) = address.split_once('/').expect("an address with a path");
        let headers = server["headers"].as_object().expect("what a request needs");
        let headers = headers.iter().map(|(name, value)| {
            let value = value.as_str().expect("a header that is a text");
            format!("{name}: {value}\r\n")
        });
        let accept = "Accept: application/json, text/event-stream\r\n".to_owned();
        Self {
            host: host.to_owned(),
            path: format!("/{path}/{session}"),
            headers: std::iter::once(accept).chain(headers).collect(),
        }
    }

    /// Calls a tool, which may refuse. An error is a call that reached no tool. This claims nothing, so it can run beside the test.
    pub fn ask(&self, tool: &str, arguments: &Value) -> Result<Answer, String> {
        let body = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": arguments },
        });
        let answer = http::ask(
            &self.host,
            &self.path,
            &self.headers,
            Some(&body.to_string()),
        )
        .map_err(|error| format!("{tool}: {error}"))?;
        let whole = || format!("{tool}: {}", String::from_utf8_lossy(&answer.body));
        let said: Value = serde_json::from_slice(&answer.body).map_err(|_| whole())?;
        let result = said.get("result").ok_or_else(whole)?;
        Ok(Answer {
            is_error: result["isError"] == true,
            text: result["content"].to_string(),
        })
    }

    /// Calls a tool that has to do its work, and gives back what it says.
    #[track_caller]
    pub fn call(&self, tool: &str, arguments: &Value) -> String {
        let answer = match self.ask(tool, arguments) {
            Ok(answer) => answer,
            Err(error) => panic!("the tool did not answer: {error}"),
        };
        assert!(!answer.is_error, "{tool}: {}", answer.text);
        answer.text
    }
}
