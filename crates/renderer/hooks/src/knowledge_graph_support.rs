//! Whether the Knowledge Graph's local model runs on this computer: `lib/knowledge-graph-support.ts`.

use kangentic_i18n::{language, t};
use kangentic_shared_content::retrieval::embedding_runtime::{
    embedding_runtime_gap_name, is_embedding_runtime_supported,
};
use kangentic_shared_types::AppConfigKnowledgeGraph;

/// The computer the app was built for, in the words of Node: `win32` and `x64`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Computer {
    pub platform: String,
    pub arch: String,
}

impl Computer {
    #[must_use]
    pub fn knowledge_graph_supported(&self) -> bool {
        is_embedding_runtime_supported(&self.platform, &self.arch)
    }

    /// Whether it is switched on and can run. Ask this, and never `enabled` alone: a file from another computer
    /// can say that it is on here.
    #[must_use]
    pub fn knowledge_graph_on(&self, config: Option<&AppConfigKnowledgeGraph>) -> bool {
        config.is_some_and(|config| config.enabled == Some(true))
            && self.knowledge_graph_supported()
    }

    /// The sentence that says why it cannot run here.
    #[must_use]
    pub fn knowledge_graph_unsupported_line(&self) -> String {
        t!(
            "The local model does not run on {platformName}.",
            platformName = embedding_runtime_gap_name(&self.platform, &self.arch, language())
        )
    }
}

/// The tag of everything that needs the model, where it cannot run.
#[must_use]
pub fn knowledge_graph_unavailable_tag() -> String {
    t!("Unavailable")
}
