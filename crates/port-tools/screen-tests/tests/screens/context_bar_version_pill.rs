//! The bar of the terminal panel names the agent of the task with the version of that very agent, and not with Claude's.
use serde_json::json;

use crate::expect::{expect, poll};
use crate::one_agent::{OneAgent, context_bar, update_usage, usage};
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "ContextBar version pill resolves from the task's own agent > a codex task shows codex's own version, never claude's global version",
    version_of_its_agent,
)]);

fn version_of_its_agent() {
    let page = OneAgent {
        task: json!({ "agent": "codex" }),
        before: "window.__mockAgentListOverrides = {
          claude: { found: true, path: '/usr/bin/claude', version: '2.1.72' },
          codex: { found: true, path: '/usr/bin/codex', version: '9.9.9' },
        };"
        .to_owned(),
        ..OneAgent::default()
    }
    .launch();
    let bar = context_bar(&page);
    expect(&bar).timeout(10_000).to_be_visible();
    expect(&bar).to_contain_text("Starting agent...");

    update_usage(
        &page,
        &usage(&json!({ "id": "gpt-5-codex", "displayName": "GPT-5 Codex" })),
    );
    poll(|| bar.text_content()).until(|text| text.contains("GPT-5 Codex"));
    expect(&bar).to_contain_text("v9.9.9");
    expect(&bar).to_contain_text("Codex CLI");
    expect(&bar).not().to_contain_text("v2.1.72");
}
