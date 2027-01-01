//! What the screens call each agent, where to install it, and how to sign in.

use kangentic_i18n::t;

use crate::js;

struct AgentNames {
    id: &'static str,
    display: &'static str,
    short: &'static str,
    install_url: &'static str,
    /// What the user runs to sign in, for an agent that has no sign-in of its own at the start.
    login_command: Option<&'static str>,
}

const fn agent(
    id: &'static str,
    display: &'static str,
    short: &'static str,
    install_url: &'static str,
    login_command: Option<&'static str>,
) -> AgentNames {
    AgentNames {
        id,
        display,
        short,
        install_url,
        login_command,
    }
}

#[rustfmt::skip]
const AGENTS: [AgentNames; 16] = [
    agent("claude", "Claude Code", "Claude", "https://docs.anthropic.com/en/docs/claude-code/overview", None),
    agent("codex", "Codex CLI", "Codex", "https://github.com/openai/codex", None),
    agent("gemini", "Gemini CLI", "Gemini", "https://github.com/google-gemini/gemini-cli", None),
    agent("aider", "Aider", "Aider", "https://aider.chat", None),
    agent("warp", "Oz CLI", "Oz", "https://docs.warp.dev/reference/cli/cli", None),
    agent("copilot", "GitHub Copilot CLI", "Copilot", "https://docs.github.com/en/copilot/how-tos/copilot-cli/cli-getting-started", None),
    agent("opencode", "OpenCode", "OpenCode", "https://opencode.ai/docs", Some("opencode auth login")),
    agent("qwen", "Qwen Code", "Qwen", "https://github.com/QwenLM/qwen-code", None),
    agent("kimi", "Kimi Code", "Kimi", "https://github.com/MoonshotAI/kimi-code", Some("kimi login")),
    agent("droid", "Droid", "Droid", "https://docs.factory.ai/cli/getting-started/overview", None),
    agent("ollama", "Ollama", "Ollama", "https://ollama.com/download", None),
    agent("cursor", "Cursor CLI", "Cursor", "https://cursor.com/cli", None),
    agent("grok", "Grok Build", "Grok", "https://github.com/xai-org/grok-build", Some("grok login")),
    agent("antigravity", "Antigravity CLI", "Antigravity", "https://antigravity.google/docs/cli/getting-started", None),
    agent("goose", "Goose CLI", "Goose", "https://github.com/aaif-goose/goose", None),
    agent("kilo", "Kilo CLI", "Kilo", "https://kilo.ai/docs/cli", Some("kilo auth login")),
];

/// The agents the setup screens put first.
pub const RECOMMENDED_AGENT_ORDER: [&str; 3] = ["claude", "codex", "gemini"];

fn known(agent_id: Option<&str>) -> Option<&'static AgentNames> {
    let agent_id = agent_id?;
    AGENTS.iter().find(|agent| agent.id == agent_id)
}

fn name(agent_id: Option<&str>, field: fn(&AgentNames) -> &'static str) -> String {
    match agent_id {
        None | Some("") => t!("Agent"),
        Some(id) => {
            known(agent_id).map_or_else(|| js::capitalize(id), |agent| field(agent).to_owned())
        }
    }
}

/// The agent's full name: `Claude Code`. An agent that is not in the list is its id with a capital.
#[must_use]
pub fn agent_display_name(agent_id: Option<&str>) -> String {
    name(agent_id, |agent| agent.display)
}

/// The agent's name where there is little room: `Claude`.
#[must_use]
pub fn agent_short_name(agent_id: Option<&str>) -> String {
    name(agent_id, |agent| agent.short)
}

#[must_use]
pub fn agent_install_url(agent_id: Option<&str>) -> Option<&'static str> {
    known(agent_id).map(|agent| agent.install_url)
}

#[must_use]
pub fn agent_login_command(agent_id: Option<&str>) -> Option<&'static str> {
    known(agent_id)?.login_command
}
