//! What the adapters of more than one agent use, one module for each group of agents.
//!
//! What an agent uses alone is in its own crate, and what the rest of the app uses too is in `kangentic-agent-common`.

pub mod antigravity_qwen;
pub mod claude_droid_warp;
pub mod claude_kilo_ollama;
pub mod codex_aider;
pub mod copilot_kimi_cursor;
pub mod gemini_grok;
pub mod opencode_goose;
