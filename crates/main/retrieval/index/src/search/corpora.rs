//! What the index holds, and which table keeps its vectors (`corpora.ts`).

pub use kangentic_shared_types::KnowledgeGraphIndexCorpus as IndexCorpus;

/// Every corpus, in the order the Index panel lists them.
pub const INDEX_CORPORA: [IndexCorpus; 6] = [
    IndexCorpus::Conversation,
    IndexCorpus::Task,
    IndexCorpus::Change,
    IndexCorpus::Commit,
    IndexCorpus::Code,
    IndexCorpus::CommandTerminal,
];

pub const CONVERSATION_CORPUS: &[IndexCorpus] = &[IndexCorpus::Conversation];

pub const COMMAND_TERMINAL_CORPUS: IndexCorpus = IndexCorpus::CommandTerminal;

/// The corpora that get vectors, in the order they are embedded. The others are searched by their words only.
pub const EMBEDDED_CORPORA: &[IndexCorpus] = &[
    IndexCorpus::Conversation,
    IndexCorpus::Task,
    IndexCorpus::Code,
];

#[must_use]
pub fn is_embedded_corpus(corpus: IndexCorpus) -> bool {
    EMBEDDED_CORPORA.contains(&corpus)
}

#[must_use]
pub fn vec_table_name(corpus: IndexCorpus) -> String {
    format!("memory_vec_{corpus}")
}

/// The corpus a stored row names (`isIndexCorpus`). None for one this version does not know.
#[must_use]
pub fn index_corpus(value: &str) -> Option<IndexCorpus> {
    value.parse().ok()
}
