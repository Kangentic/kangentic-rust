//! The Ollama adapter: a model on this computer, with no tools and no conversations to go on with.

mod adapter;
mod discovery;

pub use kangentic_agent_adapters_shared::claude_kilo_ollama::adapter::{
    ConfiguredModel, SettingsChangeSpec, SpawnCommandOptions,
};
use kangentic_agent_adapters_shared::claude_kilo_ollama::{adapter::filled, held, pattern};

pub use adapter::{DEFAULT_OLLAMA_MODEL, OllamaAdapter, OllamaRunError, think_flag};
pub use discovery::{
    OllamaCli, OllamaDiscovery, parse_ollama_model_list, parse_ollama_think_levels,
};
