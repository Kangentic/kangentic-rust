//! The port's half of `node scripts/port-speed.mjs mcp-server`. The tools are built from the recording of the
//! app's own.
#![expect(clippy::unwrap_used, clippy::panic, reason = "a measuring program")]

#[path = "test_tools/recorded.rs"]
mod recorded;

use kangentic_speed_kit::{Counted, Speed};
use serde_json::Value;

#[global_allocator]
static COUNTED: Counted = Counted;

/// JavaScript's `length`.
fn length(text: &str) -> String {
    text.encode_utf16().count().to_string()
}

fn main() {
    let speed = Speed::start();
    let recorded: Value = serde_json::from_str(&speed.read("app-servers.json")).unwrap();
    let full = &recorded["cases"][0]["input"];
    let tools = recorded::app_server(full[1].as_str().unwrap(), &full[2]);
    let calls: Vec<Value> = serde_json::from_str(&speed.read("calls.json")).unwrap();
    let new_task = tools
        .iter()
        .find(|tool| tool.definition().name() == "kangentic_create_task")
        .unwrap();
    let schema = new_task.definition().argument_schema().unwrap();

    speed.case(
        "write the list of 116 tools",
        || {
            Value::Array(
                tools
                    .iter()
                    .map(|tool| tool.definition().to_json())
                    .collect(),
            )
            .to_string()
        },
        |text| length(text),
    );
    speed.case(
        "check the arguments of 100 new tasks",
        || {
            calls
                .iter()
                .map(|call| schema.check(call))
                .collect::<Vec<_>>()
        },
        |checked| {
            let values = checked
                .iter()
                .map(|result| result.as_ref().unwrap().clone());
            length(&Value::Array(values.collect()).to_string())
        },
    );
}
