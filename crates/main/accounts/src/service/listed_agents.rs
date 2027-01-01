//! Remembers which agents the accounts list showed, so that the settings page opens with its cards.

use std::path::Path;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_config::outside::SafeWrite;
use kangentic_shared_domain::agent::ListedAgent;
use serde_json::{Value, json};

const LISTED_AGENTS_FILE: &str = "accounts-listed.json";

#[must_use]
pub fn listed_agents_path(platform: Platform, config_dir: &str) -> String {
    platform.join(&[config_dir, LISTED_AGENTS_FILE])
}

/// The agents of the file, or `None` when it holds no list. An entry that names no agent is left out.
pub fn read_listed_agents_file(files: &dyn Files, file_path: &str) -> Option<Vec<ListedAgent>> {
    let parsed: Value = serde_json::from_str(&files.read_text(file_path).ok()?).ok()?;
    let listed = parsed
        .get("agents")?
        .as_array()?
        .iter()
        .filter_map(|entry| {
            Some(ListedAgent {
                agent: entry.get("agent")?.as_str()?.to_owned(),
                unsupported_target: entry.get("unsupportedTarget") == Some(&Value::Bool(true)),
            })
        })
        .collect();
    Some(listed)
}

/// False when the file was not written.
pub fn write_listed_agents_file(
    writer: &dyn SafeWrite,
    file_path: &str,
    agents: &[ListedAgent],
) -> bool {
    writer.write_json(
        Path::new(file_path),
        &json!({ "agents": agents }),
        "accounts_listed",
    )
}
