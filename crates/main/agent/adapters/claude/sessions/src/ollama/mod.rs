//! The Ollama adapter: a model on this computer, with no tools and no conversations to go on with.

mod adapter;
mod discovery;

pub use adapter::{DEFAULT_OLLAMA_MODEL, OllamaAdapter, OllamaRunError, think_flag};
pub use discovery::{OllamaCli, OllamaDiscovery, parse_ollama_model_list, parse_ollama_think_levels};
