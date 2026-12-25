//! The `runtime` of each agent, one module for each. Claude's has parts no other has, and is in [`crate::claude`].

mod aider;
mod antigravity;
mod codex;
mod copilot;
mod cursor;
mod droid;
mod gemini;
mod goose;
mod grok;
mod kilo;
mod kimi;
mod ollama;
mod opencode;
mod qwen;
mod warp;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_claude::droid::DroidAdapter;
use kangentic_agent_claude::droid::droid_adapter::DROID;
use kangentic_agent_claude::warp::warp_adapter::WARP;
use kangentic_agent_claude_sessions::claude::ClaudeAdapter;
use kangentic_agent_claude_sessions::kilo::KiloAdapter;
use kangentic_agent_claude_sessions::ollama::OllamaAdapter;
use kangentic_agents_antigravity_qwen::antigravity::AntigravityAdapter;
use kangentic_agents_antigravity_qwen::qwen_code::QwenAdapter;
use kangentic_agents_codex_aider::aider::AiderAdapter;
use kangentic_agents_codex_aider::codex::CodexAdapter;
use kangentic_agents_codex_aider::launch::HistoryParse;
use kangentic_agents_copilot_kimi_cursor::copilot::CopilotAdapter;
use kangentic_agents_copilot_kimi_cursor::cursor::CursorAdapter;
use kangentic_agents_copilot_kimi_cursor::kimi::KimiAdapter;
use kangentic_agents_copilot_kimi_cursor::{SessionIdSearch, SessionReading};
use kangentic_agents_gemini_grok::gemini::GeminiAdapter;
use kangentic_agents_gemini_grok::grok::GrokAdapter;
use kangentic_agents_opencode_goose::goose::GooseAdapter;
use kangentic_agents_opencode_goose::opencode::OpenCodeAdapter;
use kangentic_pty_host::core::agent::TerminalAgent;
use kangentic_pty_host::entry::system::AgentNamed;
use kangentic_pty_lifecycle::readers::session_history_reader::HistoryReading;

use crate::claude::{ClaudeRuntime, ClaudeTerminal};
use crate::folder_scan::Search;
use crate::runtime::AgentRuntime;

/// The adapters that the registry has, and the computers they were made with. Of an agent that is not here, the
/// `runtime` reads nothing of its adapter.
#[derive(Clone)]
pub struct KnownAdapters {
    pub claude: Arc<ClaudeAdapter>,
    pub claude_machine: kangentic_agent_claude::Machine,
    pub codex: Arc<CodexAdapter>,
    /// Aider's too.
    pub codex_machine: kangentic_agents_codex_aider::Machine,
    pub gemini: Arc<GeminiAdapter>,
    pub opencode: Arc<OpenCodeAdapter>,
    pub qwen: Arc<QwenAdapter>,
    pub kimi: Arc<KimiAdapter>,
    pub droid: Arc<DroidAdapter>,
    pub grok: Arc<GrokAdapter>,
    pub antigravity: Arc<AntigravityAdapter>,
    pub kilo: Arc<KiloAdapter>,
}

impl KnownAdapters {
    /// The `runtime` of the agent with this name.
    #[must_use]
    pub fn runtime_of(&self, name: &str) -> Option<Rc<dyn AgentRuntime>> {
        let runtime = match name {
            ClaudeAdapter::NAME => {
                let claude = ClaudeRuntime::new(Arc::clone(&self.claude), self.claude_machine.clone());
                return Some(Rc::new(claude));
            }
            CodexAdapter::NAME => codex::runtime(&self.codex, &self.codex_machine),
            GeminiAdapter::NAME => gemini::runtime(&self.gemini),
            AiderAdapter::NAME => aider::runtime(self.codex_machine.clone()),
            CursorAdapter::NAME => cursor::runtime(),
            CopilotAdapter::NAME => copilot::runtime(),
            OpenCodeAdapter::NAME => opencode::runtime(&self.opencode),
            QwenAdapter::NAME => qwen::runtime(&self.qwen),
            KimiAdapter::NAME => kimi::runtime(&self.kimi),
            OllamaAdapter::NAME => ollama::runtime(),
            GrokAdapter::NAME => grok::runtime(&self.grok),
            AntigravityAdapter::NAME => antigravity::runtime(&self.antigravity),
            GooseAdapter::NAME => goose::runtime(),
            KiloAdapter::NAME => kilo::runtime(&self.kilo),
            name if name == DROID.name => droid::runtime(&self.droid),
            name if name == WARP.name => warp::runtime(),
            _ => return None,
        };
        Some(Rc::new(runtime))
    }
}

/// `agentRegistry.get(name)` of the terminal host, which makes no adapter. `machine` is this computer, where Grok keeps
/// the file with its models.
#[must_use]
pub fn agents_of_host(machine: kangentic_agents_gemini_grok::Machine) -> AgentNamed {
    let claude: Rc<dyn TerminalAgent> = Rc::new(ClaudeTerminal);
    let agents = HashMap::from([
        (ClaudeAdapter::NAME, claude),
        (CodexAdapter::NAME, codex::terminal()),
        (GeminiAdapter::NAME, gemini::terminal()),
        (AiderAdapter::NAME, aider::terminal()),
        (CursorAdapter::NAME, cursor::terminal()),
        (CopilotAdapter::NAME, copilot::terminal()),
        (OpenCodeAdapter::NAME, opencode::terminal()),
        (QwenAdapter::NAME, qwen::terminal()),
        (KimiAdapter::NAME, kimi::terminal()),
        (OllamaAdapter::NAME, ollama::terminal()),
        (GrokAdapter::NAME, grok::terminal(machine)),
        (AntigravityAdapter::NAME, antigravity::terminal()),
        (GooseAdapter::NAME, goose::terminal()),
        (KiloAdapter::NAME, kilo::terminal()),
        (DROID.name, droid::terminal()),
        (WARP.name, warp::terminal()),
    ]);
    Box::new(move |name| agents.get(name).cloned())
}

fn reading_of_launch(told: HistoryParse) -> HistoryReading {
    HistoryReading {
        usage: told.usage,
        events: told.events,
        activity: told.activity,
    }
}

fn reading_of_session(told: SessionReading) -> HistoryReading {
    HistoryReading {
        usage: told.usage,
        events: told.events,
        activity: told.activity,
    }
}

fn session_id_search(search: Search) -> SessionIdSearch {
    SessionIdSearch {
        should_continue: Some(search.asks.should_continue()),
        claimed_session_ids: Some(search.asks.claimed_session_ids()),
        spawned_at_ms: search.spawned_at_ms,
        cwd: search.cwd,
        cli_target: search.cli_target,
        max_attempts: None,
    }
}
